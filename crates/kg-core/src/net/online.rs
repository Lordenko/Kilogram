//! З'єднання акаунта, що увійшов. Поки профіль відкрито, працює постійний ключ: він прив'язує
//! тимчасові. Заблоковане ядро тримає лише тимчасові (`SECURITY.md`, «Режими блокування»).

use std::time::{Duration, SystemTime};

use grammers_crypto::AuthKey;
use grammers_mtsender::RpcError;
use grammers_tl_types::{enums, functions};
use kg_crypto::wipe_call_stack;
use kg_ipc::{Link as State, LoginRefusal};
use tokio::sync::mpsc;
use tokio::sync::oneshot::error::TryRecvError;
use tokio::time::{Instant, sleep, sleep_until, timeout_at};

use super::calls::Wire;
use super::devices::{DeviceAsk, Devices};
use super::files::Home;
use super::keys::{Reserve, Temporary, server_now};
use super::letters::{self, Letters};
use super::link::{ANSWER, CallError, Link, spare_key};
use super::privacy::PrivacyAsk;
use super::sync::{Pauses, Sync, Work};
use super::{Account, Context, Dc, FAREWELL, Follow, News};

/// Найдовша пауза між спробами.
const PAUSE_MAX: Duration = Duration::from_secs(60);
/// Пауза після невдалої заміни ключа: старий ще працює.
const RENEW_PAUSE: Duration = Duration::from_secs(60);
/// Пауза, коли до сервера не достукались.
const REACH_PAUSE: Duration = Duration::from_secs(5);
/// Пауза, коли сервер відмовив у листах. Поспішати нікуди: він тримає їх 7 днів.
const LETTERS_PAUSE: Duration = Duration::from_secs(60);
/// Скільки разів поспіль сервер мусить сказати, що ключа не знає, щоб заблоковане ядро в це
/// повірило. Відповідь `-404` не підписано: раз підставити її може будь-хто на шляху, а нового
/// ключа без постійного вже не прив'язати.
const STRIKES: u32 = 8;
/// Годинник пішов уперед, а таймери стояли на стільки: комп'ютер спав.
const SLEPT: Duration = Duration::from_secs(15);

/// Роботи від людини і номер синхронізації, якій вони призначені.
pub(super) type Works = mpsc::Receiver<(u32, Box<Work>)>;

/// Скільки секунд дзвонить той, хто дзвонить.
const RINGS: i32 = 90;

/// Скільки з'єднань витратити на прощання: перше могло обірватись непомітно, друге — на ньому ж.
const FAREWELLS: u32 = 3;

/// Чим закінчився оберт.
pub(super) enum Turn {
    On,
    /// Заблоковане ядро більше нічим не з'єднається.
    Expired,
    /// Цього входу на сервері немає; чому — якщо людина не просила про це сама.
    LoggedOut(Option<LoginRefusal>),
    /// Вийти не вдалось: сервер мовчить. Акаунт лишається, інакше сесія жила б на сервері, а
    /// людина вважала б, що вийшла.
    Stayed,
}

pub(super) struct Online {
    context: Context,
    dc: Dc,
    user_id: i64,
    saved: bool,
    /// Строк, до якого треба вийти.
    leave_by: Option<Instant>,
    name: String,
    premium: bool,
    /// `None` — профіль заблоковано.
    permanent: Option<AuthKey>,
    working: Option<Temporary>,
    /// Ключ на другу половину строку після блокування.
    spare: Option<Temporary>,
    /// Він же з підписаними прив'язками: лише поки заблоковано.
    reserve: Option<Reserve>,
    link: Option<Link>,
    /// Наскільки годинник сервера попереду.
    offset: i32,
    /// Профіль щойно розблоковано, а сервер ще не відповів.
    unproven: bool,
    failures: u32,
    /// Скільки разів поспіль сервер не впізнав ключа.
    strikes: u32,
    retry_at: Instant,
    renew_at: Instant,
    /// До якого часу сервер просив не питати.
    flood_until: Instant,
    /// Коли востаннє дивились на обидва годинники.
    seen: (Instant, SystemTime),
    /// Чати: лише поки профіль відкрито.
    sync: Option<Sync>,
    /// Пристрої акаунта й хмарний пароль: теж.
    devices: Option<Devices>,
    /// Секретні листи: лише поки заблоковано і є куди їх класти. Решти оновлень заблоковане ядро
    /// не розбирає.
    letters: Option<Letters>,
    /// Паузи від останньої синхронізації, поки нової немає.
    pauses: Pauses,
    /// Сервер вважає, що людина в мережі, а профіль уже заблоковано.
    goodbye: bool,
    shown: State,
}

async fn farewell(link: &mut Link, log_out: bool, end_others: bool) -> Result<(), CallError> {
    if end_others {
        match link.call(&functions::auth::ResetAuthorizations {}).await {
            // Відмова — не привід лишити ще й цей вхід.
            Ok(_) | Err(CallError::Rpc(_)) => {}
            Err(error) => return Err(error),
        }
    }
    if log_out {
        link.call(&functions::auth::LogOut {}).await?;
    }
    Ok(())
}

impl Online {
    /// `link` — уже відкрите з'єднання і його ключ: вхід щойно закінчився, і його ще не записано.
    pub(super) fn new(
        context: &Context,
        account: Account,
        link: Option<(Link, Temporary)>,
    ) -> Self {
        let saved = link.is_none();
        let (link, working) = link.unzip();
        let offset = link.as_ref().map_or(0, Link::offset);
        let shown = if link.is_some() {
            State::Online
        } else {
            State::Off
        };
        let now = Instant::now();
        Self {
            context: context.clone(),
            dc: account.dc,
            user_id: account.user_id,
            saved,
            leave_by: None,
            name: account.name,
            premium: account.premium,
            permanent: Some(account.key),
            working,
            spare: None,
            reserve: None,
            link,
            offset,
            unproven: false,
            failures: 0,
            strikes: 0,
            retry_at: now,
            renew_at: now,
            flood_until: now,
            seen: (now, SystemTime::now()),
            sync: None,
            devices: None,
            letters: None,
            pauses: Pauses::new(),
            goodbye: false,
            shown,
        }
    }

    pub(super) const fn who(&self) -> (Dc, i64) {
        (self.dc, self.user_id)
    }

    /// Для запису в профіль; `None` — ключа вже немає.
    pub(super) fn account(&self) -> Option<Account> {
        Some(Account {
            dc: self.dc,
            user_id: self.user_id,
            name: self.name.clone(),
            premium: self.premium,
            key: self.permanent.clone()?,
            lines: Vec::new(),
        })
    }

    /// Не записано — цьому входу тут не місце.
    pub(super) fn saved(&mut self, done: bool) {
        self.saved = done;
        if !done {
            self.log_out();
        }
    }

    pub(super) const fn is_saved(&self) -> bool {
        self.saved
    }

    /// Вийти: зробить [`turn`](Self::turn), тож блокування на це не чекає.
    pub(super) fn log_out(&mut self) {
        self.leave_by = Some(later(FAREWELL));
    }

    /// Почати чати з того, що записано.
    pub(super) fn follow(&mut self, from: Follow) {
        let mut works = from.works;
        let mut lost = Vec::new();
        if let Some(mut old) = self.sync.take() {
            lost = old.grounded();
            works.extend(old.posted());
            self.pauses = old.into_pauses();
        }
        let mut sync = Sync::new(self.user_id, from.epoch, from.snapshot);
        sync.recall(lost);
        for work in works {
            sync.take(from.epoch, work);
        }
        sync.inherit(std::mem::take(&mut self.pauses));
        sync.rest(from.pause);
        self.sync = Some(sync);
        self.devices
            .get_or_insert_with(|| Devices::new(&self.context));
        self.goodbye = false;
    }

    /// Чого людина хоче від пристроїв. Профіль уже закривають — нічого.
    pub(super) fn ask_devices(&mut self, ask: DeviceAsk) {
        let online = self.link.is_some();
        if let Some(devices) = &mut self.devices {
            devices.ask(ask, online);
        }
    }

    /// Так само — від приватності.
    pub(super) fn ask_privacy(&mut self, ask: PrivacyAsk) {
        let online = self.link.is_some();
        if let Some(devices) = &mut self.devices {
            devices.ask_privacy(ask, online);
        }
    }

    /// Слухати листи секретних чатів, поки профіль заблоковано; `None` — перестати.
    pub(super) fn mind_letters(&mut self, place: Option<(i32, i32)>) {
        let place = place.filter(|_| self.permanent.is_none());
        self.letters = place.map(|place| Letters::new(place, self.soon()));
    }

    /// Листи, які віддали, вже на диску.
    pub(super) fn kept(&mut self) {
        if let Some(letters) = &mut self.letters {
            letters.kept();
        }
    }

    /// Чим возити файли; `None` — зв'язку немає.
    pub(super) fn home(&self) -> Option<Home> {
        self.link.as_ref()?;
        Some(Home {
            dc: self.dc,
            key: self.working.clone()?,
            offset: self.offset,
        })
    }

    pub(super) const fn is_leaving(&self) -> bool {
        self.leave_by.is_some()
    }

    /// Профіль знову відкрито: з'єднання лишається тим самим, але на зв'язку ми — коли сервер
    /// відповість. Інакше відразу «на зв'язку» відрізняло б цей профіль від резервного, який
    /// після примусу з'єднується з нуля.
    pub(super) fn unlock(&mut self, account: Account) {
        self.letters = None;
        self.name = account.name;
        self.permanent = Some(account.key);
        // Ключа, який сервер, може, вже прив'язав, удруге не прив'язати: `renew` зробить новий.
        if let Some(reserve) = self.reserve.take().filter(|reserve| !reserve.uncertain) {
            self.spare = Some(reserve.key);
        }
        self.retry_at = self.soon();
        self.unproven = true;
        self.shown = State::Connecting;
        self.context.tell(News::Link(self.shown));
    }

    /// Забуває постійний ключ, підписавши ним усе, що знадобиться без нього. `false` —
    /// триматись нема на чому.
    pub(super) fn hold(&mut self) -> bool {
        self.forget_chats();
        self.name = String::new();
        let now = server_now(self.offset);
        self.renew_at = self.soon();
        let working = self.working.as_ref().map_or(0, |key| key.ends);
        if let Some(permanent) = self.permanent.take() {
            let times = self.context.times;
            let spare = self.spare.take();
            self.reserve = spare.map(|key| Reserve::sign(key, &permanent, now, working, times));
        }
        wipe_call_stack();
        working > now || self.reserve.as_ref().is_some_and(|r| !r.is_over(now))
    }

    /// Лишає тільки робочий ключ: на прощання з сервером вистачить.
    pub(super) fn forget(&mut self) {
        self.forget_chats();
        self.name = String::new();
        self.permanent = None;
        self.spare = None;
        self.reserve = None;
    }

    /// Разом із профілем закриваються й чати: ні тексту, ні прав звертатись не лишається.
    fn forget_chats(&mut self) {
        self.goodbye = false;
        self.letters = None;
        self.devices = None;
        if let Some(sync) = self.sync.take() {
            self.goodbye = sync.is_present();
            self.pauses = sync.into_pauses();
        }
        if let Some(link) = &mut self.link {
            link.forget();
        }
    }

    /// Серверні дії наостанок. `true` — цього входу на сервері вже немає.
    ///
    /// Про обрив ядро часто дізнається саме з цього запиту, тож далі пробує на новому з'єднанні.
    /// Повторити не страшно: про вже виконаний вихід скаже сам сервер.
    pub(super) async fn leave(&mut self, log_out: bool, end_others: bool) -> bool {
        for _ in 0..FAREWELLS {
            if self.link.is_none()
                && matches!(self.connect().await, Turn::LoggedOut(_) | Turn::Expired)
            {
                return log_out;
            }
            // Не достукались чи сервер просить зачекати: одразу питати знову немає сенсу.
            let Some(link) = &mut self.link else {
                return false;
            };
            match farewell(link, log_out, end_others).await {
                Ok(()) => return log_out,
                Err(error @ CallError::Rpc(_)) => return log_out && error.is_logged_out(),
                Err(_) => self.drop_link(),
            }
        }
        false
    }

    /// Один крок. Обірвати можна будь-де: незакінчене почнеться спочатку.
    pub(super) async fn turn(&mut self, works: &mut Works, wire: &mut Wire) -> Turn {
        if let Some(by) = self.leave_by {
            let left = timeout_at(by, self.leave(true, false)).await == Ok(true);
            self.leave_by = None;
            return match (self.saved, left) {
                (true, true) => Turn::LoggedOut(None),
                (true, false) => Turn::Stayed,
                (false, _) => Turn::LoggedOut(Some(LoginRefusal::Failed)),
            };
        }
        if self.slept() {
            self.drop_link();
            self.retry_at = self.soon();
        }
        if self.permanent.is_none() && self.is_over() {
            return Turn::Expired;
        }
        if Instant::now() >= self.renew_at
            && let Some(turn) = self.renew().await
        {
            return turn;
        }
        let tick = self.context.times.tick;
        if self.link.is_none() {
            // У сні таймери стоять, тож довгої паузи одним шматком не чекаємо.
            let next = Instant::now().checked_add(tick);
            let next = next.map_or(self.retry_at, |next| next.min(self.retry_at));
            tokio::select! {
                () = sleep_until(next) => {}
                Some(work) = works.recv() => self.take(work),
                // Іншою дорогою — одразу: пауза була про стару.
                () = self.context.road.changed() => {
                    self.failures = 0;
                    self.retry_at = self.soon();
                }
            }
            if Instant::now() < self.retry_at {
                // Перший обрив — ще не «без зв'язку»: з'єднання зазвичай за секунду є знову.
                if self.failures > 1
                    && let Some(sync) = &mut self.sync
                {
                    sync.offline();
                    self.tell_chats();
                }
                return Turn::On;
            }
            return self.connect().await;
        }
        if self.unproven
            && let Some(link) = self.link.take()
        {
            return match self.greet(link).await {
                Ok(()) => Turn::On,
                Err(error) => self.failed(&error),
            };
        }
        let result = if self.goodbye {
            self.say_goodbye().await
        } else {
            self.follow_chats(works, wire, tick).await
        };
        self.tell_chats();
        match result {
            Ok(()) => Turn::On,
            Err(error) => self.failed(&error),
        }
    }

    /// Людини вже немає: без цього її бачили б у мережі ще кілька хвилин.
    async fn say_goodbye(&mut self) -> Result<(), CallError> {
        let Some(link) = &mut self.link else {
            return Ok(());
        };
        let status = functions::account::UpdateStatus { offline: true };
        let answer = link.call(&status).await;
        self.goodbye = false;
        match answer {
            Err(error) if !matches!(error, CallError::Rpc(_)) => Err(error),
            _ => Ok(()),
        }
    }

    /// Один запит чатів чи чекання, доки щось прийде; запити дзвінка йдуть поруч. Обірвати можна
    /// будь-де: запит лишається в черзі, доки на нього не відповіли.
    async fn follow_chats(
        &mut self,
        works: &mut Works,
        wire: &mut Wire,
        tick: Duration,
    ) -> Result<(), CallError> {
        while let Ok(work) = works.try_recv() {
            self.take(work);
        }
        // Попередній оберт могли обірвати, коли оновлення вже прийшли.
        self.hear(wire);
        let Some(link) = &mut self.link else {
            return Ok(());
        };
        let Some(sync) = &mut self.sync else {
            return self.follow_locked(wire, tick).await;
        };
        sync.post_asides(link);
        let Some((ask, body)) = sync.next() else {
            // Зміни, які щойно знайшла сама `next`, не мусять чекати на сервер.
            if sync.has_news() {
                return Ok(());
            }
            let tick = later(tick);
            let until = Instant::from_std(sync.deadline()).min(tick);
            wire.post(link, Some(sync));
            let mut until = until;
            if let Some(devices) = &mut self.devices {
                devices.post(link);
                until = devices.deadline().map_or(until, |own| own.min(until));
            }
            tokio::select! {
                stepped = link.step() => stepped?,
                () = wire.asked() => {}
                Some((epoch, work)) = works.recv() => sync.take(epoch, *work),
                () = sleep_until(until) => {}
            }
            self.hear(wire);
            return Ok(());
        };
        let answer = match link.post(body) {
            Ok(mut answer) => {
                let limit = later(ANSWER);
                loop {
                    wire.post(link, Some(sync));
                    sync.post_asides(link);
                    if let Some(devices) = &mut self.devices {
                        devices.post(link);
                    }
                    let stepped = tokio::select! {
                        stepped = link.step() => stepped,
                        () = wire.asked() => Ok(()),
                        Some((epoch, work)) = works.recv() => {
                            sync.take(epoch, *work);
                            Ok(())
                        }
                        () = sleep_until(limit) => Err(CallError::Lost),
                    };
                    wire.look(link);
                    if let Err(error) = stepped {
                        break Err(error);
                    }
                    match answer.try_recv() {
                        Ok(answer) => break answer.map_err(CallError::from),
                        Err(TryRecvError::Empty) => {}
                        Err(TryRecvError::Closed) => break Err(CallError::Lost),
                    }
                }
            }
            Err(error) => Err(error),
        };
        // Оновлення — першими: у них уже номер щойно надісланого.
        let updates = link.take_updates();
        if let Some(devices) = &mut self.devices {
            devices.heard(&updates);
        }
        sync.heard(updates);
        match answer {
            Ok(body) => sync.answered(ask, Ok(body)),
            Err(error) if error.is_logged_out() => return Err(error),
            Err(CallError::Rpc(error)) => sync.answered(ask, Err(error)),
            Err(error) => {
                sync.interrupted(&ask);
                return Err(error);
            }
        }
        if sync.take_new_login()
            && let Some(devices) = &mut self.devices
        {
            devices.renew();
        }
        // Поки нас не було, могли подзвонити; хто дзвонив давно, той уже поклав слухавку.
        let now = server_now(self.offset);
        let mut rings = sync.take_rings();
        rings.retain(|ring| match ring {
            enums::Update::PhoneCall(u) => match &u.phone_call {
                enums::PhoneCall::Requested(call) => now.saturating_sub(call.date) < RINGS,
                _ => true,
            },
            _ => true,
        });
        wire.hear(&rings);
        Ok(())
    }

    /// Заблоковано: з'єднання живе, а з прочитаного йдуть далі лише дзвінки й листи секретних чатів,
    /// та й листи — не для нас. Обірвати можна будь-де, як і [`Self::follow_chats`].
    async fn follow_locked(&mut self, wire: &mut Wire, tick: Duration) -> Result<(), CallError> {
        let Some(link) = &mut self.link else {
            return Ok(());
        };
        let asked = self.letters.as_mut().and_then(|letters| {
            if let Some(batch) = letters.batch() {
                self.context.tell(News::Letters(batch));
            }
            if letters.take_stir() {
                self.context.tell(News::Stirred { loud: true });
            }
            letters.next(Instant::now())
        });
        let Some((ask, body)) = asked else {
            wire.post(link, None);
            tokio::select! {
                stepped = link.step() => stepped?,
                () = wire.asked() => {}
                () = sleep(tick) => {}
            }
            self.hear(wire);
            return Ok(());
        };
        let mut answer = link.post(body)?;
        let limit = later(ANSWER);
        // Подзвонити можуть і тоді, коли сервер мовчить про листи.
        let answer = loop {
            wire.post(link, None);
            let stepped = tokio::select! {
                stepped = link.step() => stepped,
                () = wire.asked() => Ok(()),
                () = sleep_until(limit) => Err(CallError::Lost),
            };
            wire.look(link);
            if let Err(error) = stepped {
                break Err(error);
            }
            match answer.try_recv() {
                Ok(answer) => break answer.map_err(CallError::from),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Closed) => break Err(CallError::Lost),
            }
        };
        self.hear(wire);
        match answer {
            Ok(body) => {
                if self
                    .letters
                    .as_mut()
                    .is_some_and(|l| !l.answered(ask, &body))
                {
                    self.letters = None;
                }
            }
            Err(error @ CallError::Rpc(_)) if !error.is_logged_out() => {
                let after = self.after_refusal(&error, LETTERS_PAUSE);
                if let Some(letters) = &mut self.letters {
                    letters.after = after;
                }
            }
            Err(error) => return Err(error),
        }
        Ok(())
    }

    /// Усе, що прийшло: дзвінкові — завжди, чатам — лише за відкритого профілю, а за закритого —
    /// тільки листи для скриньки й «щось прийшло» для сповіщення.
    fn hear(&mut self, wire: &mut Wire) {
        let Some(link) = &mut self.link else {
            return;
        };
        wire.look(link);
        let updates = link.take_updates();
        if let Some(devices) = &mut self.devices {
            devices.heard(&updates);
        }
        if let Some(sync) = &mut self.sync {
            sync.heard(updates);
            return;
        }
        if let Some(loud) = letters::stirs(&updates) {
            self.context.tell(News::Stirred { loud });
        }
        if let Some(letters) = &mut self.letters {
            letters.heard(updates);
        }
    }

    fn take(&mut self, (epoch, work): (u32, Box<Work>)) {
        if let Some(sync) = &mut self.sync {
            sync.take(epoch, *work);
        }
    }

    /// Віддає все, що треба записати й сказати.
    fn tell_chats(&mut self) {
        let Some(sync) = &mut self.sync else {
            return;
        };
        if let Some(me) = self.devices.as_mut().and_then(Devices::take_me) {
            sync.know(&me);
        }
        if let Some(batch) = sync.flush() {
            self.context.tell(News::Batch(batch));
        }
        let (epoch, told) = (sync.epoch(), sync.told());
        if !told.is_empty() {
            self.context.tell(News::Told { epoch, told });
        }
    }

    /// Чи заблокованому ядру вже нічим з'єднатись.
    fn is_over(&mut self) -> bool {
        let now = server_now(self.offset);
        if self.working.as_ref().is_some_and(|key| key.ends <= now) {
            self.working = None;
            self.drop_link();
        }
        if self.reserve.as_ref().is_some_and(|r| r.is_over(now)) {
            self.reserve = None;
        }
        self.working.is_none() && self.reserve.is_none()
    }

    /// Замінює ключі, яким час. `None` — нічого не робив.
    async fn renew(&mut self) -> Option<Turn> {
        let now = server_now(self.offset);
        let result = match self.permanent.clone() {
            None => return self.bind_reserve(now).await,
            Some(permanent) => {
                // Доки немає з'єднання, робочий ключ — справа `connect`.
                self.link.as_ref()?;
                let times = self.context.times;
                let left = |key: &Temporary| key.ends.saturating_sub(now);
                if self.working.as_ref().is_none_or(|k| left(k) < times.fresh) {
                    self.new_working(&permanent).await
                } else if self.spare.as_ref().is_none_or(|k| {
                    // Блокування може статись будь-коли, а ключ мусить пережити весь строк.
                    left(k) < times.hold.saturating_add(times.step)
                }) {
                    spare_key(self.dc, &self.context)
                        .await
                        .map(|(key, offset)| {
                            self.spare = Some(key);
                            self.offset = offset;
                        })
                } else {
                    return None;
                }
            }
        };
        let Err(error) = result else {
            return Some(Turn::On);
        };
        if error.is_logged_out() {
            return Some(self.failed(&error));
        }
        // Старий ключ іще діє: з'єднання не рвемо.
        self.renew_at = self.after_refusal(&error, RENEW_PAUSE);
        Some(Turn::On)
    }

    /// Заблоковане ядро переходить на запасний ключ. `None` — ще не час.
    async fn bind_reserve(&mut self, now: i32) -> Option<Turn> {
        let (dc, offset) = (self.dc, self.offset);
        let reserve = self.reserve.as_mut()?;
        let doubted = reserve.uncertain;
        let link = if doubted {
            // Відповіді на прив'язку не було, а на повтор сервер мовчить. Чи встиг він її
            // отримати, видно з самого ключа.
            Link::with_key(
                dc,
                &reserve.key.key,
                reserve.key.salt,
                offset,
                &self.context,
            )
            .await
        } else {
            let binding = reserve.ready(now)?;
            // Наперед: наказ може обірвати нас, коли прив'язка вже дійшла.
            reserve.uncertain = true;
            Link::with_binding(dc, &reserve.key, &binding, offset, &self.context).await
        };
        let error = match link {
            Ok(mut link) => match self.prove(&mut link).await {
                Ok(()) => {
                    let reserve = self.reserve.take()?;
                    self.working = Some(Temporary {
                        ends: reserve.ends,
                        ..reserve.key
                    });
                    self.adopt(link);
                    return Some(Turn::On);
                }
                Err(error) => error,
            },
            Err(error) => error,
        };
        if error.is_logged_out() {
            return Some(self.failed(&error));
        }
        self.renew_at = self.after_refusal(&error, REACH_PAUSE);
        let forgotten = matches!(error, CallError::NoKey) && self.struck_out();
        let reserve = self.reserve.as_mut()?;
        match error {
            // Мережі ще немає — комп'ютер щойно прокинувся: та сама прив'язка ще свіжа.
            CallError::Unreachable => reserve.uncertain = doubted,
            // Сервер забув неприв'язаний ключ раніше, ніж обіцяв.
            CallError::NoKey if forgotten => self.reserve = None,
            CallError::NoKey => {
                reserve.uncertain = doubted;
                self.renew_at = later(self.pause());
            }
            CallError::Rpc(e) if e.is("AUTH_KEY_PERM_EMPTY") => reserve.skip(),
            _ => {}
        }
        Some(Turn::On)
    }

    pub(super) async fn connect(&mut self) -> Turn {
        self.show(State::Connecting);
        let result = match (self.working.clone(), self.permanent.clone()) {
            (Some(key), _) if key.ends > server_now(self.offset) => {
                match Link::with_key(self.dc, &key.key, key.salt, self.offset, &self.context).await
                {
                    Ok(link) => self.greet(link).await,
                    Err(error) => Err(error),
                }
            }
            (_, Some(permanent)) => self.new_working(&permanent).await,
            // Чекає на час першої прив'язки: `renew`.
            (_, None) => Err(CallError::Lost),
        };
        match result {
            Ok(()) => Turn::On,
            Err(error) => self.failed(&error),
        }
    }

    async fn new_working(&mut self, permanent: &AuthKey) -> Result<(), CallError> {
        match Link::with_new_key(self.dc, permanent, &self.context).await {
            Ok((link, key)) => {
                self.working = Some(key);
                self.greet(link).await
            }
            // Сервер не зміг прочитати прив'язку: або збій, або постійного ключа вже немає.
            Err(CallError::Rpc(e)) if e.is("ENCRYPTED_MESSAGE_INVALID") => {
                let link = Link::with_key(self.dc, permanent, 0, self.offset, &self.context).await;
                let error = match link {
                    Ok(mut link) => self.first_call(&mut link).await.err(),
                    Err(error) => Some(error),
                };
                Err(match error {
                    Some(CallError::NoKey) => CallError::Rpc(gone()),
                    Some(error) => error,
                    None => CallError::Lost,
                })
            }
            Err(error) => Err(error),
        }
    }

    /// Перший запит — і доказ, що вхід живий, і підписка на оновлення.
    async fn first_call(&self, link: &mut Link) -> Result<(), CallError> {
        let api = self.context.api.ok_or(CallError::Lost)?;
        link.greet(api, functions::updates::GetState {}).await?;
        Ok(())
    }

    async fn greet(&mut self, mut link: Link) -> Result<(), CallError> {
        self.prove(&mut link).await?;
        self.adopt(link);
        Ok(())
    }

    /// Перший запит. Годинник сервера запам'ятовуємо й після невдачі: з'єднання могло впасти саме
    /// через нього, коли годинник комп'ютера перевели.
    async fn prove(&mut self, link: &mut Link) -> Result<(), CallError> {
        let answer = self.first_call(link).await;
        self.offset = link.offset();
        self.context.clock.set(self.offset);
        answer
    }

    fn adopt(&mut self, link: Link) {
        self.offset = link.offset();
        self.link = Some(link);
        if let Some(sync) = &mut self.sync {
            sync.reconnected();
        }
        if let Some(letters) = &mut self.letters {
            letters.reconnected();
        }
        if let Some(devices) = &mut self.devices {
            devices.renew();
        }
        self.unproven = false;
        self.failures = 0;
        self.strikes = 0;
        self.show(State::Online);
    }

    fn failed(&mut self, error: &CallError) -> Turn {
        self.drop_link();
        if error.is_logged_out() {
            // Заблоковане ядро стерти акаунт не може: скаже про це після входу.
            return if self.permanent.is_some() {
                Turn::LoggedOut(Some(LoginRefusal::SignedOut))
            } else {
                Turn::Expired
            };
        }
        if matches!(error, CallError::NoKey) && (self.permanent.is_some() || self.struck_out()) {
            self.working = None;
        }
        self.show(State::Connecting);
        let pause = self.pause();
        self.retry_at = self.after_refusal(error, pause);
        Turn::On
    }

    /// Коли питати далі: за `pause`, але не раніше, ніж просив сервер.
    fn after_refusal(&mut self, error: &CallError, pause: Duration) -> Instant {
        if let Some(wait) = error.flood() {
            self.flood_until = later(wait);
        }
        later(pause).max(self.flood_until)
    }

    /// Щойно можна.
    fn soon(&self) -> Instant {
        Instant::now().max(self.flood_until)
    }

    /// Чи досить разів поспіль сервер не впізнав ключа.
    fn struck_out(&mut self) -> bool {
        self.strikes = self.strikes.saturating_add(1);
        let out = self.strikes >= STRIKES;
        if out {
            self.strikes = 0;
        }
        out
    }

    /// Пауза після ще однієї невдачі поспіль: 1, 2, 4… с.
    fn pause(&mut self) -> Duration {
        let pause = Duration::from_secs(1 << self.failures.min(6)).min(PAUSE_MAX);
        self.failures = self.failures.saturating_add(1);
        pause
    }

    /// Сіль міняється, поки з'єднання живе: наступне почне з останньої.
    fn drop_link(&mut self) {
        if let Some(link) = self.link.take() {
            self.offset = link.offset();
            if let Some(working) = &mut self.working {
                working.salt = link.salt();
            }
        }
    }

    /// Про зв'язок заблокованого ядра екран блокування не каже: там це лише підказка чужому.
    fn show(&mut self, state: State) {
        if self.shown != state {
            self.shown = state;
            if self.permanent.is_some() {
                self.context.tell(News::Link(state));
            }
        }
    }

    /// Чи спав комп'ютер відтоді, як питали востаннє.
    fn slept(&mut self) -> bool {
        let now = (Instant::now(), SystemTime::now());
        let (ticked, clock) = std::mem::replace(&mut self.seen, now);
        let passed = now.1.duration_since(clock).unwrap_or_default();
        passed.saturating_sub(now.0.duration_since(ticked)) > SLEPT
    }
}

/// Відповідь, якої сервер дати вже не може: ключа він не знає.
fn gone() -> RpcError {
    RpcError {
        code: 401,
        name: "AUTH_KEY_UNREGISTERED".into(),
        value: None,
        caused_by: None,
    }
}

fn later(pause: Duration) -> Instant {
    let now = Instant::now();
    now.checked_add(pause).unwrap_or(now)
}
