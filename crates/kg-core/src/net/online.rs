//! З'єднання акаунта, що увійшов. Поки профіль відкрито, працює постійний ключ: він прив'язує
//! тимчасові. Заблоковане ядро тримає лише тимчасові (`SECURITY.md`, «Режими блокування»).

use std::time::{Duration, SystemTime};

use grammers_crypto::AuthKey;
use grammers_mtsender::RpcError;
use grammers_tl_types::functions;
use kg_crypto::wipe_call_stack;
use kg_ipc::{Link as State, LoginRefusal};
use tokio::time::{Instant, sleep, sleep_until, timeout_at};

use super::keys::{Reserve, Temporary, server_now};
use super::link::{CallError, Link, spare_key};
use super::{Account, Context, Dc, FAREWELL, News};

/// Найдовша пауза між спробами.
const PAUSE_MAX: Duration = Duration::from_secs(60);
/// Пауза після невдалої заміни ключа: старий ще працює.
const RENEW_PAUSE: Duration = Duration::from_secs(60);
/// Пауза, коли до сервера не достукались.
const REACH_PAUSE: Duration = Duration::from_secs(5);
/// Скільки разів поспіль сервер мусить сказати, що ключа не знає, щоб заблоковане ядро в це
/// повірило. Відповідь `-404` не підписано: раз підставити її може будь-хто на шляху, а нового
/// ключа без постійного вже не прив'язати.
const STRIKES: u32 = 8;
/// Годинник пішов уперед, а таймери стояли на стільки: комп'ютер спав.
const SLEPT: Duration = Duration::from_secs(15);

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
    shown: State,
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
            shown,
        }
    }

    pub(super) fn is(&self, account: &Account) -> bool {
        (self.dc, self.user_id) == (account.dc, account.user_id)
    }

    /// Для запису в профіль; `None` — ключа вже немає.
    pub(super) fn account(&self) -> Option<Account> {
        Some(Account {
            dc: self.dc,
            user_id: self.user_id,
            name: self.name.clone(),
            key: self.permanent.clone()?,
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

    pub(super) const fn is_leaving(&self) -> bool {
        self.leave_by.is_some()
    }

    /// Профіль знову відкрито: з'єднання лишається тим самим, але на зв'язку ми — коли сервер
    /// відповість. Інакше відразу «на зв'язку» відрізняло б цей профіль від резервного, який
    /// після примусу з'єднується з нуля.
    pub(super) fn unlock(&mut self, account: Account) {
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
        self.name = String::new();
        self.permanent = None;
        self.spare = None;
        self.reserve = None;
    }

    /// Серверні дії наостанок. `true` — цього входу на сервері вже немає.
    pub(super) async fn leave(&mut self, log_out: bool, end_others: bool) -> bool {
        if self.link.is_none() {
            let _ = self.connect().await;
        }
        let Some(link) = &mut self.link else {
            return false;
        };
        if end_others {
            let _ = link.call(&functions::auth::ResetAuthorizations {}).await;
        }
        if !log_out {
            return false;
        }
        match link.call(&functions::auth::LogOut {}).await {
            Ok(_) => true,
            Err(error) => error.is_logged_out(),
        }
    }

    /// Один крок. Обірвати можна будь-де: незакінчене почнеться спочатку.
    pub(super) async fn turn(&mut self) -> Turn {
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
            sleep_until(next).await;
            if Instant::now() < self.retry_at {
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
        let Some(link) = &mut self.link else {
            return Turn::On;
        };
        let heard = tokio::select! {
            heard = link.listen() => heard,
            () = sleep(tick) => return Turn::On,
        };
        match heard {
            // Оновлення почне розбирати PR B: до бази чатів вони нікому не потрібні.
            Ok(_updates) => Turn::On,
            Err(error) => self.failed(&error),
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
            Link::with_key(dc, &reserve.key.key, reserve.key.salt, offset).await
        } else {
            let binding = reserve.ready(now)?;
            // Наперед: наказ може обірвати нас, коли прив'язка вже дійшла.
            reserve.uncertain = true;
            Link::with_binding(dc, &reserve.key, &binding, offset).await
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
                match Link::with_key(self.dc, &key.key, key.salt, self.offset).await {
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
                let link = Link::with_key(self.dc, permanent, 0, self.offset).await;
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
        answer
    }

    fn adopt(&mut self, link: Link) {
        self.offset = link.offset();
        self.link = Some(link);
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
