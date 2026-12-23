//! Одне з'єднання з датацентром: ключ, прив'язка, перший запит.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use grammers_crypto::AuthKey;
use grammers_mtproto::authentication::KeyRequest;
use grammers_mtproto::mtp::{DeserializeError, Encrypted, Plain};
use grammers_mtproto::pfs::Binding;
use grammers_mtproto::transport::{self, Wire};
use grammers_mtsender::{InvocationError, ReadError, RpcError, Sender, ServerAddr};
use grammers_session::updates::UpdatesLike;
use grammers_tl_types::{Deserializable, LAYER, RemoteCall, functions};
use kg_crypto::wipe_call_stack;
use tokio::sync::oneshot;
use tokio::sync::oneshot::error::TryRecvError;
use tokio::time::timeout;

use super::keys::{Temporary, account_key, server_now};
use super::route::{self, Road, Route};
use super::{Api, Context, Dc};

/// Скільки чекати на з'єднання TCP.
const DIAL: Duration = Duration::from_secs(8);
/// Скільки чекати на відповідь.
pub(super) const ANSWER: Duration = Duration::from_secs(20);

/// Відповідь на [`Link::post`]. Прийде, доки хтось викликає [`Link::step`].
pub(super) type Answer = oneshot::Receiver<Result<Vec<u8>, InvocationError>>;

/// Чому запит не вдався.
pub(super) enum CallError {
    /// Сервер відмовив.
    Rpc(RpcError),
    /// Сервер не знає ключа, яким ми шифруємо.
    NoKey,
    /// До сервера не достукались: він нічого від нас не отримав.
    Unreachable,
    /// З'єднання зламалось або сервер мовчить.
    Lost,
}

impl From<InvocationError> for CallError {
    fn from(error: InvocationError) -> Self {
        match error {
            InvocationError::Rpc(error) => Self::Rpc(error),
            InvocationError::Transport(error)
            | InvocationError::Deserialize(DeserializeError::Transport(error)) => error.into(),
            _ => Self::Lost,
        }
    }
}

impl From<ReadError> for CallError {
    fn from(error: ReadError) -> Self {
        InvocationError::from(error).into()
    }
}

impl From<transport::Error> for CallError {
    fn from(error: transport::Error) -> Self {
        match error {
            transport::Error::BadStatus { status: 404 } => Self::NoKey,
            _ => Self::Lost,
        }
    }
}

impl CallError {
    /// Скільки сервер просить зачекати (`FLOOD_WAIT_X`). Раніше не питаємо (`CLAUDE.md`, «Правила
    /// Telegram API»).
    pub(super) fn flood(&self) -> Option<Duration> {
        match self {
            Self::Rpc(e) if e.name.contains("FLOOD") => {
                e.value.map(|seconds| Duration::from_secs(seconds.into()))
            }
            _ => None,
        }
    }

    /// Чи сервер каже, що цього входу вже немає.
    pub(super) fn is_logged_out(&self) -> bool {
        const NAMES: [&str; 7] = [
            "AUTH_KEY_UNREGISTERED",
            "AUTH_KEY_INVALID",
            "AUTH_KEY_DUPLICATED",
            "SESSION_REVOKED",
            "SESSION_EXPIRED",
            "USER_DEACTIVATED",
            "USER_DEACTIVATED_BAN",
        ];
        matches!(self, Self::Rpc(e) if NAMES.contains(&e.name.as_str()))
    }
}

impl Dc {
    /// Відомий нам датацентр.
    pub(crate) fn known(id: i32, test: bool) -> Option<Self> {
        let dc = Self { id, test };
        dc.addresses().map(|_| dc)
    }

    /// Адреси зі списку `help.getConfig`, позначені `static`: IPv4, тоді IPv6.
    fn addresses(self) -> Option<[SocketAddr; 2]> {
        let (v4, v6) = match (self.test, self.id) {
            (false, 1) => ([149, 154, 175, 53], [0xb28, 0xf23d, 0xf001, 0xa]),
            (false, 2) => ([149, 154, 167, 41], [0x67c, 0x4e8, 0xf002, 0xa]),
            (false, 3) => ([149, 154, 175, 100], [0xb28, 0xf23d, 0xf003, 0xa]),
            (false, 4) => ([149, 154, 167, 92], [0x67c, 0x4e8, 0xf004, 0xa]),
            (false, 5) => ([91, 108, 56, 104], [0xb28, 0xf23f, 0xf005, 0xa]),
            (true, 1) => ([149, 154, 175, 10], [0xb28, 0xf23d, 0xf001, 0xe]),
            (true, 2) => ([149, 154, 167, 40], [0x67c, 0x4e8, 0xf002, 0xe]),
            (true, 3) => ([149, 154, 175, 117], [0xb28, 0xf23d, 0xf003, 0xe]),
            _ => return None,
        };
        let [a, b, c, d] = v6;
        let v6 = Ipv6Addr::new(0x2001, a, b, c, 0, 0, 0, d);
        Some([
            SocketAddr::new(IpAddr::V4(Ipv4Addr::from(v4)), 443),
            SocketAddr::new(IpAddr::V6(v6), 443),
        ])
    }

    /// Номер, яким датацентр зветься всередині обміну ключами.
    pub(super) const fn wire(self) -> i32 {
        if self.test {
            self.id.saturating_add(10_000)
        } else {
            self.id
        }
    }
}

/// Не відповіла одна адреса — пробуємо другу: де немає IPv4, там є IPv6, і навпаки. Дорога, якою
/// пішли, — разом із з'єднанням: змінить її людина — воно більше не потрібне.
async fn dial<M: grammers_mtproto::mtp::Mtp>(
    dc: Dc,
    context: &Context,
    mtp: impl Fn() -> M,
) -> Result<(Sender<Wire, M>, Road), CallError> {
    let mut road = context.road.clone();
    let route = road.now();
    let connect = async {
        let (addresses, proxy) = match &route {
            Route::Unknown => return Err(CallError::Unreachable),
            Route::Direct => (direct(dc)?, None),
            Route::Through(proxy) => {
                let addresses = route::through(proxy, context.clock.get()).await;
                (addresses, Some(proxy))
            }
        };
        for address in addresses {
            let wire = proxy.map_or_else(Wire::direct, |proxy| route::wire(proxy, dc));
            let connect = Sender::connect(wire, mtp(), address);
            if let Ok(Ok(sender)) = timeout(DIAL, connect).await {
                return Ok(sender);
            }
        }
        Err(CallError::Unreachable)
    };
    let sender = road.hold(connect, CallError::Unreachable).await?;
    Ok((sender, road))
}

fn direct(dc: Dc) -> Result<Vec<ServerAddr>, CallError> {
    let addresses = dc.addresses().ok_or(CallError::Lost)?;
    #[cfg(feature = "dev")]
    let addresses = fake::address().map_or(addresses, |address| [address; 2]);
    Ok(addresses
        .map(|address| ServerAddr::Tcp { address })
        .to_vec())
}

/// Ключ, про який щойно домовились.
struct Made {
    key: AuthKey,
    offset: i32,
    salt: i64,
}

async fn make_key(
    sender: &mut Sender<Wire, Plain>,
    request: KeyRequest,
    context: &Context,
) -> Result<Made, CallError> {
    #[cfg(feature = "dev")]
    if fake::address().is_some() {
        return fake::meet(sender, context).await;
    }
    let made = timeout(ANSWER, sender.create_key(request)).await;
    let made = made.map_err(|_| CallError::Lost)??;
    let key = account_key(&context.arena, made.auth_key.expose());
    context.clock.set(made.time_offset);
    let made = Made {
        key: key.map_err(|_| CallError::Lost)?,
        offset: made.time_offset,
        salt: made.first_salt,
    };
    wipe_call_stack();
    Ok(made)
}

/// Підставний сервер живих перевірок. Лише петля: за межі комп'ютера з ним нічого не йде.
#[cfg(feature = "dev")]
pub(super) mod fake {
    use kg_crypto::{Entropy, OsEntropy};

    use super::*;

    pub(in crate::net) fn address() -> Option<SocketAddr> {
        let port = std::env::var(crate::process::dev::SERVER).ok()?;
        Some((Ipv4Addr::LOCALHOST, port.parse().ok()?).into())
    }

    /// Замість обміну ключами: сервер бере той ключ, який йому назвали.
    pub(super) async fn meet(
        sender: &mut Sender<Wire, Plain>,
        context: &Context,
    ) -> Result<Made, CallError> {
        let mut key = context.arena.array::<256>().map_err(|_| CallError::Lost)?;
        OsEntropy
            .fill(key.expose_mut())
            .map_err(|_| CallError::Lost)?;
        let request = functions::ReqDhParams {
            nonce: [0; 16],
            server_nonce: [0; 16],
            p: Vec::new(),
            q: Vec::new(),
            public_key_fingerprint: 0,
            encrypted_data: key.expose().to_vec(),
        };
        sender.invoke(&request).await?;
        let key = account_key(&context.arena, key.expose()).map_err(|_| CallError::Lost)?;
        Ok(Made {
            key,
            offset: 0,
            salt: 0,
        })
    }
}

/// Новий постійний ключ датацентру.
pub(super) async fn permanent_key(dc: Dc, context: &Context) -> Result<AuthKey, CallError> {
    let (mut sender, mut road) = dial(dc, context, Plain::new).await?;
    let request = KeyRequest::Permanent { dc: dc.wire() };
    let made = make_key(&mut sender, request, context);
    Ok(road.hold(made, CallError::Lost).await?.key)
}

/// Новий тимчасовий ключ, ще ні до чого не прив'язаний, і різниця годинників.
pub(super) async fn spare_key(dc: Dc, context: &Context) -> Result<(Temporary, i32), CallError> {
    let (mut sender, mut road) = dial(dc, context, Plain::new).await?;
    let request = KeyRequest::Temporary {
        dc: dc.wire(),
        expires_in: context.times.spare,
    };
    let made = make_key(&mut sender, request, context);
    let made = road.hold(made, CallError::Lost).await?;
    let key = Temporary {
        key: made.key,
        salt: made.salt,
        ends: server_now(made.offset).saturating_add(context.times.spare),
    };
    Ok((key, made.offset))
}

/// З'єднання, готове до запитів.
pub(super) struct Link {
    sender: Sender<Wire, Encrypted>,
    road: Road,
    /// Оновлення, що прийшли разом із відповідями.
    updates: Vec<UpdatesLike>,
    /// Скільки з них уже переглянув дзвінок; чати заберуть усі разом.
    seen: usize,
}

impl Link {
    const fn new(sender: Sender<Wire, Encrypted>, road: Road) -> Self {
        Self {
            sender,
            road,
            updates: Vec::new(),
            seen: 0,
        }
    }

    /// Новий робочий ключ, прив'язаний до `permanent`.
    pub(super) async fn with_new_key(
        dc: Dc,
        permanent: &AuthKey,
        context: &Context,
    ) -> Result<(Self, Temporary), CallError> {
        let (mut plain, mut road) = dial(dc, context, Plain::new).await?;
        let request = KeyRequest::Temporary {
            dc: dc.wire(),
            expires_in: context.times.life,
        };
        let made = make_key(&mut plain, request, context);
        let made = road.hold(made, CallError::Lost).await?;
        let ends = server_now(made.offset).saturating_add(context.times.life);
        let mtp = Encrypted::build()
            .time_offset(made.offset)
            .first_salt(made.salt)
            .finish(made.key.clone());
        let mut link = Self::new(plain.into_encrypted(mtp), road);
        let bind = async {
            let bound = timeout(ANSWER, link.sender.bind(permanent, ends)).await;
            Ok(bound.map_err(|_| CallError::Lost)??)
        };
        if !link.road.hold(bind, CallError::Lost).await? {
            return Err(CallError::Lost);
        }
        let key = Temporary {
            key: made.key,
            salt: made.salt,
            ends,
        };
        Ok((link, key))
    }

    /// З'єднання з ключем, який сервер уже знає.
    pub(super) async fn with_key(
        dc: Dc,
        key: &AuthKey,
        salt: i64,
        offset: i32,
        context: &Context,
    ) -> Result<Self, CallError> {
        let build = || {
            Encrypted::build()
                .time_offset(offset)
                .first_salt(salt)
                .finish(key.clone())
        };
        let (sender, road) = dial(dc, context, build).await?;
        Ok(Self::new(sender, road))
    }

    /// З'єднання із запасним ключем, який прив'язує заготовка. Удруге ту саму не надсилай: на
    /// повтор сервер не відповідає.
    pub(super) async fn with_binding(
        dc: Dc,
        key: &Temporary,
        binding: &Binding,
        offset: i32,
        context: &Context,
    ) -> Result<Self, CallError> {
        let build = || {
            Encrypted::build()
                .time_offset(offset)
                .first_salt(key.salt)
                .session_id(binding.session_id())
                .finish(key.key.clone())
        };
        let (sender, road) = dial(dc, context, build).await?;
        let mut link = Self::new(sender, road);
        let bind = async {
            let bound = timeout(ANSWER, link.sender.send_binding(binding)).await;
            Ok(bound.map_err(|_| CallError::Lost)??)
        };
        if link.road.hold(bind, CallError::Lost).await? {
            Ok(link)
        } else {
            Err(CallError::Lost)
        }
    }

    pub(super) fn offset(&self) -> i32 {
        self.sender.mtp().time_offset()
    }

    pub(super) fn salt(&self) -> i64 {
        self.sender.mtp().salt()
    }

    /// Перший запит з'єднання: разом із ним сервер дізнається шар TL і хто ми. Про пристрій —
    /// лише те, без чого не можна (інваріант 18).
    pub(super) async fn greet<R: RemoteCall>(
        &mut self,
        api: Api,
        query: R,
    ) -> Result<R::Return, CallError> {
        self.call(&functions::InvokeWithLayer {
            layer: LAYER,
            query: functions::InitConnection {
                api_id: api.id,
                device_model: "Desktop".into(),
                system_version: "Linux".into(),
                app_version: env!("CARGO_PKG_VERSION").into(),
                system_lang_code: "en".into(),
                lang_pack: String::new(),
                lang_code: "en".into(),
                proxy: None,
                params: None,
                query,
            },
        })
        .await
    }

    pub(super) async fn call<R: RemoteCall>(
        &mut self,
        request: &R,
    ) -> Result<R::Return, CallError> {
        let body = self.send(request.to_bytes()).await?;
        R::Return::from_bytes(&body).map_err(|_| CallError::Lost)
    }

    /// Запит і відповідь байтами.
    pub(super) async fn send(&mut self, body: Vec<u8>) -> Result<Vec<u8>, CallError> {
        let mut answer = self.sender.enqueue(body)?;
        let receive = async {
            loop {
                let updates = self.sender.step().await?;
                self.updates.extend(updates);
                match answer.try_recv() {
                    Ok(answer) => return Ok(answer?),
                    Err(TryRecvError::Empty) => {}
                    Err(TryRecvError::Closed) => return Err(CallError::Lost),
                }
            }
        };
        let receive = async {
            let answer = timeout(ANSWER, receive).await;
            answer.unwrap_or(Err(CallError::Lost))
        };
        self.road.hold(receive, CallError::Lost).await
    }

    /// Оновлення, що прийшли разом із відповідями.
    pub(super) fn take_updates(&mut self) -> Vec<UpdatesLike> {
        self.seen = 0;
        std::mem::take(&mut self.updates)
    }

    /// Оновлення, яких тут іще не бачили. Самі вони лишаються для [`Self::take_updates`].
    pub(super) fn unseen(&mut self) -> &[UpdatesLike] {
        let from = std::mem::replace(&mut self.seen, self.updates.len());
        self.updates.get(from..).unwrap_or_default()
    }

    /// Забуває все, що могло б видати вміст: з'єднання переживає блокування.
    pub(super) fn forget(&mut self) {
        self.updates = Vec::new();
        self.seen = 0;
        self.sender.forget_requests();
    }

    /// Кладе запит у чергу, не чекаючи на відповідь.
    pub(super) fn post(&mut self, body: Vec<u8>) -> Result<Answer, CallError> {
        Ok(self.sender.enqueue(body)?)
    }

    /// Тримає з'єднання живим, доки щось станеться; оновлення — у [`Self::unseen`] і
    /// [`Self::take_updates`]. Обірвати можна будь-де.
    pub(super) async fn step(&mut self) -> Result<(), CallError> {
        if self.updates.len() == self.seen {
            let step = async { Ok(self.sender.step().await?) };
            self.updates
                .extend(self.road.hold(step, CallError::Lost).await?);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_data_center_has_two_addresses() {
        for (test, count) in [(false, 5), (true, 3)] {
            for id in 1..=count {
                let [v4, v6] = Dc::known(id, test).unwrap().addresses().unwrap();
                assert!(v4.is_ipv4() && v6.is_ipv6());
            }
            assert!(Dc::known(0, test).is_none() && Dc::known(count + 1, test).is_none());
        }
    }

    #[test]
    fn unknown_key_is_told_apart_from_a_broken_link() {
        let status = |status| {
            CallError::from(ReadError::Deserialize(DeserializeError::Transport(
                transport::Error::BadStatus { status },
            )))
        };
        assert!(matches!(status(404), CallError::NoKey));
        assert!(matches!(status(429), CallError::Lost));
    }
}

/// Наживо, на тестовому датацентрі; `api_id` для цього не треба:
/// `cargo test -p kg-core --lib live_ -- --ignored`.
#[cfg(test)]
mod live {
    use super::*;
    use crate::mailbox::mailbox;
    use crate::net::keys::{HASTY, Reserve, Times};

    /// Сервер відповів на зашифроване — хай і відмовою: без `initConnection` інакше не вийде.
    async fn answers(link: &mut Link) -> bool {
        let answer = link.call(&functions::updates::GetState {}).await;
        matches!(answer, Err(CallError::Rpc(e)) if e.is("CONNECTION_NOT_INITED"))
    }

    /// Увесь шлях заблокованого ядра: запасний ключ створено на довше, а прив'язано на коротше і
    /// вже без постійного.
    #[test]
    #[ignore = "потрібна мережа"]
    fn live_spare_key_works_without_the_permanent_one() {
        static TIMES: Times = Times { first: 0, ..HASTY };
        let (news, _inbox) = mailbox().unwrap();
        let context = Context {
            arena: crate::test_arena(16 * 1024),
            news,
            seat: std::rc::Rc::default(),
            road: Road::new(Route::Direct).0,
            clock: std::rc::Rc::default(),
            api: None,
            times: &TIMES,
            test: true,
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let dc = Dc::known(2, true).unwrap();
            let Ok(permanent) = permanent_key(dc, &context).await else {
                panic!("no permanent key");
            };
            let Ok((mut link, working)) = Link::with_new_key(dc, &permanent, &context).await else {
                panic!("no working key");
            };
            assert!(answers(&mut link).await);
            // Обрив: той самий ключ, інше з'єднання.
            let again =
                Link::with_key(dc, &working.key, link.salt(), link.offset(), &context).await;
            assert!(answers(&mut again.ok().unwrap()).await);

            let Ok((spare, offset)) = spare_key(dc, &context).await else {
                panic!("no spare key");
            };
            let now = server_now(offset);
            let mut reserve = Reserve::sign(spare, &permanent, now, now + TIMES.life, &TIMES);
            drop(permanent);
            assert!(reserve.ends < reserve.key.ends);
            let binding = reserve.ready(now).unwrap();
            let link = Link::with_binding(dc, &reserve.key, &binding, offset, &context).await;
            assert!(answers(&mut link.ok().unwrap()).await);
            // Обрив після прив'язки: ключ і без неї вже свій, а неприв'язаний сервер розрізняє.
            let again =
                Link::with_key(dc, &reserve.key.key, reserve.key.salt, offset, &context).await;
            assert!(answers(&mut again.ok().unwrap()).await);
            let (unbound, _) = spare_key(dc, &context).await.ok().unwrap();
            let link = Link::with_key(dc, &unbound.key, unbound.salt, offset, &context).await;
            let mut link = link.ok().unwrap();
            let answer = link.call(&functions::updates::GetState {});
            assert!(matches!(answer.await, Err(CallError::Rpc(e)) if e.is("AUTH_KEY_PERM_EMPTY")));
        });
    }
}
