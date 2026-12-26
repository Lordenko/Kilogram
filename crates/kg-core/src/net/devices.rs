//! Сам акаунт: пристрої, хмарний пароль, ім'я й Premium, приватність ([`super::privacy`]). Список
//! сесій, новий вхід, завершення чужих
//! (<https://core.telegram.org/api/auth#confirming-login>, `FEATURES.md` F316).
//!
//! Живе, лише поки профіль відкрито: заблоковане ядро про пристрої не питає. Запити йдуть поруч із
//! запитами чатів, як і запити дзвінка ([`super::calls::Wire`]). Джерело стану одне — список із
//! сервера: оновлення про новий вхід лише каже, що список застарів.

use std::collections::VecDeque;
use std::time::Duration;

use grammers_mtsender::RpcError;
use grammers_session::updates::UpdatesLike;
use grammers_tl_types::{Deserializable, RemoteCall, Serializable, enums, functions, types};
use kg_ipc::{DEVICE_TEXT_MAX, DEVICES_MAX, Device, DeviceRefusal, PrivacyRefusal};
use tokio::sync::oneshot::error::TryRecvError;
use tokio::time::Instant;

use super::link::{ANSWER, Answer, CallError, Link};
use super::login::{clean, full_name};
use super::privacy::{Privacy, PrivacyAsk, Step};
use super::{Context, News};

/// Пауза після відмови, коли сервер не сказав своєї.
const PAUSE: Duration = Duration::from_secs(60);

/// Чого хоче людина.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DeviceAsk {
    List,
    End(i64),
    EndOthers,
    /// Новий вхід — це я.
    Confirm(i64),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Want {
    Ask(DeviceAsk),
    /// Чи є хмарний пароль.
    Password,
    /// Як звуть людину і чи має вона Premium: від цього — рядок у списку й межа акаунтів.
    Me,
    Privacy(Step),
}

/// Запит без подробиць: пауза, про яку просить сервер, — у кожного своя.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Method {
    List,
    End,
    EndOthers,
    Confirm,
    Password,
    Me,
    LastSeen,
    SetLastSeen,
    Settings,
    SetSettings,
}

impl Want {
    const fn method(self) -> Method {
        match self {
            Self::Ask(DeviceAsk::List) => Method::List,
            Self::Ask(DeviceAsk::End(_)) => Method::End,
            Self::Ask(DeviceAsk::EndOthers) => Method::EndOthers,
            Self::Ask(DeviceAsk::Confirm(_)) => Method::Confirm,
            Self::Password => Method::Password,
            Self::Me => Method::Me,
            Self::Privacy(Step::Seen) => Method::LastSeen,
            Self::Privacy(Step::SetSeen(_)) => Method::SetLastSeen,
            Self::Privacy(Step::Settings) => Method::Settings,
            Self::Privacy(Step::HideRead(_)) => Method::SetSettings,
        }
    }
}

struct Flight {
    want: Want,
    /// Далі не чекати.
    by: Instant,
    answer: Answer,
}

pub(super) struct Devices {
    context: Context,
    waiting: VecDeque<Want>,
    flights: Vec<Flight>,
    /// Чого й до якого часу сервер просив не питати. Не спільна пауза: «це не я» не мусить чекати
    /// через відмову на запит, якого людина не робила (`AUDIT.md` C160).
    pauses: Vec<(Method, Instant)>,
    /// Останній список, який знає екран.
    list: Option<Vec<Device>>,
    /// Ми самі, як щойно сказав сервер: чатам звідси потрібне фото.
    me: Option<enums::User>,
    privacy: Privacy,
}

impl Devices {
    /// Список і пароль — одразу: про чужий вхід людина мусить дізнатись, не шукаючи.
    pub(super) fn new(context: &Context) -> Self {
        Self {
            context: context.clone(),
            waiting: [Want::Ask(DeviceAsk::List), Want::Password, Want::Me].into(),
            flights: Vec::new(),
            pauses: Vec::new(),
            list: None,
            me: None,
            privacy: Privacy::default(),
        }
    }

    pub(super) const fn take_me(&mut self) -> Option<enums::User> {
        self.me.take()
    }

    /// Поки зв'язку не було, міг увійти чужий, а оновлень про це сервер удруге не шле
    /// (`AUDIT.md` S169).
    pub(super) fn renew(&mut self) {
        self.want(Want::Ask(DeviceAsk::List));
    }

    /// `online` — чи є зв'язок: чекати на нього з «завершити сесію» людина не мусить.
    pub(super) fn ask(&mut self, ask: DeviceAsk, online: bool) {
        if !online && ask != DeviceAsk::List {
            return self.refuse(DeviceRefusal::Offline, Duration::ZERO);
        }
        let want = Want::Ask(ask);
        if let Some(until) = self.paused(want) {
            let wait = until.saturating_duration_since(Instant::now());
            self.refuse(DeviceRefusal::TooMany, wait);
            // Список спитаємо й самі, а дію людина повторить, якщо ще захоче.
            if ask != DeviceAsk::List {
                return;
            }
        }
        self.want(want);
        if ask == DeviceAsk::List {
            // Пароль могли поставити з іншого пристрою.
            self.want(Want::Password);
        }
    }

    /// Приватність питаємо, лише коли людина відкрила її екран. Відповідь — завжди.
    pub(super) fn ask_privacy(&mut self, ask: PrivacyAsk, online: bool) {
        if !online {
            return self.refuse_privacy(PrivacyRefusal::Offline);
        }
        let steps = self.privacy.plan(ask).clone();
        if steps
            .into_iter()
            .any(|step| self.paused(Want::Privacy(step)).is_some())
        {
            return self.refuse_privacy(PrivacyRefusal::TooMany);
        }
        self.go_on_with_privacy();
    }

    /// Наступний запит або, коли їх більше немає, відповідь людині.
    fn go_on_with_privacy(&mut self) {
        if let Some(step) = self.privacy.next() {
            return self.want(Want::Privacy(step));
        }
        match self.privacy.shown() {
            None => self.refuse_privacy(PrivacyRefusal::Failed),
            now => self.context.tell(News::Privacy { now, refused: None }),
        }
    }

    /// Далі — нічого з того, що чекало: одна відповідь на одне прохання.
    fn refuse_privacy(&mut self, why: PrivacyRefusal) {
        let mine = |want: &Want| matches!(want, Want::Privacy(_));
        self.waiting.retain(|want| !mine(want));
        self.flights.retain(|flight| !mine(&flight.want));
        self.privacy.give_up();
        self.context.tell(News::Privacy {
            now: self.privacy.shown(),
            refused: Some(why),
        });
    }

    fn know_privacy(&mut self, step: Step, body: &[u8]) {
        if !self.privacy.answered(step, body) {
            return self.refuse_privacy(PrivacyRefusal::Failed);
        }
        self.go_on_with_privacy();
    }

    /// Те, що вже чекає, удруге не потрібне.
    fn want(&mut self, want: Want) {
        if !self.waiting.contains(&want) {
            self.waiting.push_back(want);
        }
    }

    /// Розбирає відповіді й надсилає все, що чекає.
    pub(super) fn post(&mut self, link: &mut Link) {
        self.land();
        let now = Instant::now();
        for want in std::mem::take(&mut self.waiting) {
            if self.paused(want).is_some() {
                self.waiting.push_back(want);
                continue;
            }
            let posted = request(want, &self.privacy).and_then(|body| link.post(body).ok());
            match (posted, now.checked_add(ANSWER), want) {
                (Some(answer), Some(by), _) => self.flights.push(Flight { want, by, answer }),
                // Головний потік чекає на відповідь: без неї він не взяв би наступного прохання.
                (.., Want::Privacy(_)) => self.refuse_privacy(PrivacyRefusal::Failed),
                _ => self.refuse(DeviceRefusal::Failed, Duration::ZERO),
            }
        }
    }

    /// Коли прокинутись самому: минула пауза, про яку просив сервер, або строк відповіді.
    pub(super) fn deadline(&self) -> Option<Instant> {
        let waiting = self.waiting.iter();
        let waiting = waiting.map(|want| self.paused(*want).unwrap_or_else(Instant::now));
        self.flights.iter().map(|f| f.by).chain(waiting).min()
    }

    /// До якого часу цього запиту не робити.
    fn paused(&self, want: Want) -> Option<Instant> {
        let mut own = self.pauses.iter().filter(|(m, _)| *m == want.method());
        own.find_map(|(_, until)| (*until > Instant::now()).then_some(*until))
    }

    /// Чи є серед оновлень новий вхід.
    pub(super) fn heard(&mut self, updates: &[UpdatesLike]) {
        if updates.iter().any(is_new_login) {
            self.renew();
        }
    }

    fn land(&mut self) {
        let now = Instant::now();
        for mut flight in std::mem::take(&mut self.flights) {
            match flight.answer.try_recv() {
                Ok(answer) => match answer.map_err(CallError::from) {
                    Ok(body) => self.answered(flight.want, &body),
                    Err(CallError::Rpc(error)) => self.refused(flight.want, &error),
                    Err(_) => self.lost(flight.want),
                },
                Err(TryRecvError::Empty) if now < flight.by => self.flights.push(flight),
                Err(TryRecvError::Empty | TryRecvError::Closed) => self.lost(flight.want),
            }
        }
    }

    /// Зв'язок обірвався посеред запиту. Повторити не страшно: про вже завершену сесію сервер скаже
    /// сам. Але людина чекає, тож її дію — раз, а далі хай вирішує вона.
    fn lost(&mut self, want: Want) {
        match want {
            Want::Ask(DeviceAsk::List) | Want::Password | Want::Me => self.want(want),
            // Дійшло чи ні, видно буде, коли екран відкриють знову.
            Want::Privacy(_) => self.refuse_privacy(PrivacyRefusal::Offline),
            Want::Ask(_) => {
                self.refuse(DeviceRefusal::Offline, Duration::ZERO);
                // Дійшло чи ні, видно зі списку.
                self.want(Want::Ask(DeviceAsk::List));
            }
        }
    }

    fn answered(&mut self, want: Want, body: &[u8]) {
        match want {
            Want::Ask(DeviceAsk::List) => {
                match <functions::account::GetAuthorizations as RemoteCall>::Return::from_bytes(
                    body,
                ) {
                    Ok(list) => {
                        self.list = Some(devices(list));
                        self.tell_list();
                    }
                    Err(_) => self.refuse(DeviceRefusal::Failed, Duration::ZERO),
                }
            }
            Want::Ask(ask) => self.obeyed(ask),
            Want::Privacy(step) => self.know_privacy(step, body),
            Want::Password => {
                let state =
                    <functions::account::GetPassword as RemoteCall>::Return::from_bytes(body);
                // Не зрозуміли — мовчимо: нагадати про пароль, який є, гірше, ніж не нагадати.
                if let Ok(enums::account::Password::Password(state)) = state {
                    self.context.tell(News::TwoFactor {
                        missing: !state.has_password,
                    });
                }
            }
            Want::Me => {
                let users = <functions::users::GetUsers as RemoteCall>::Return::from_bytes(body);
                let me = users.ok().and_then(|users| users.into_iter().next());
                if let Some(enums::User::User(me)) = me
                    && me.is_self
                {
                    self.context.tell(News::Me {
                        name: full_name(&me),
                        premium: me.premium,
                    });
                    self.me = Some(me.into());
                }
            }
        }
    }

    /// Зроблено. Список показуємо одразу: сервер міг попросити новим зачекати, а людина чекає.
    fn obeyed(&mut self, ask: DeviceAsk) {
        if let Some(list) = &mut self.list {
            match ask {
                DeviceAsk::List => {}
                DeviceAsk::End(id) => list.retain(|device| device.id != id),
                DeviceAsk::EndOthers => list.retain(|device| device.current),
                DeviceAsk::Confirm(id) => {
                    let own = list.iter_mut().filter(|device| device.id == id);
                    own.for_each(|device| device.unconfirmed = false);
                }
            }
            self.tell_list();
        }
        self.renew();
    }

    fn tell_list(&self) {
        if let Some(list) = &self.list {
            self.context.tell(News::Devices(list.clone()));
        }
    }

    fn refused(&mut self, want: Want, error: &RpcError) {
        // Такої сесії вже немає — того людина й хотіла.
        if error.is("HASH_INVALID")
            && let Want::Ask(DeviceAsk::End(id) | DeviceAsk::Confirm(id)) = want
        {
            return self.obeyed(DeviceAsk::End(id));
        }
        let error = CallError::Rpc(error.clone());
        let flood = error.flood();
        let pause = flood.unwrap_or(PAUSE);
        match want {
            // Про це людина не просила: спитаємо згодом самі.
            Want::Password | Want::Me => {
                self.rest(want, pause);
                self.want(want);
            }
            Want::Privacy(_) => {
                if let Some(pause) = flood {
                    self.rest(want, pause);
                    return self.refuse_privacy(PrivacyRefusal::TooMany);
                }
                self.refuse_privacy(PrivacyRefusal::Failed);
            }
            Want::Ask(ask) => {
                self.refuse(refusal(&error), flood.unwrap_or_default());
                if ask == DeviceAsk::List {
                    self.want(want);
                    self.rest(want, pause);
                } else if flood.is_some() {
                    self.rest(want, pause);
                }
            }
        }
    }

    fn rest(&mut self, want: Want, pause: Duration) {
        let now = Instant::now();
        let method = want.method();
        self.pauses.retain(|(old, _)| *old != method);
        self.pauses
            .extend(now.checked_add(pause).map(|until| (method, until)));
    }

    fn refuse(&self, why: DeviceRefusal, wait: Duration) {
        let wait = u32::try_from(wait.as_secs()).unwrap_or(u32::MAX);
        self.context.tell(News::DeviceRefused { why, wait });
    }
}

fn request(want: Want, privacy: &Privacy) -> Option<Vec<u8>> {
    Some(match want {
        Want::Ask(DeviceAsk::List) => functions::account::GetAuthorizations {}.to_bytes(),
        Want::Ask(DeviceAsk::End(hash)) => {
            functions::account::ResetAuthorization { hash }.to_bytes()
        }
        Want::Ask(DeviceAsk::EndOthers) => functions::auth::ResetAuthorizations {}.to_bytes(),
        Want::Ask(DeviceAsk::Confirm(hash)) => functions::account::ChangeAuthorizationSettings {
            confirmed: true,
            hash,
            encrypted_requests_disabled: None,
            call_requests_disabled: None,
        }
        .to_bytes(),
        Want::Password => functions::account::GetPassword {}.to_bytes(),
        Want::Me => functions::users::GetUsers {
            id: vec![enums::InputUser::UserSelf],
        }
        .to_bytes(),
        Want::Privacy(step) => return privacy.request(step),
    })
}

fn refusal(error: &CallError) -> DeviceRefusal {
    match error {
        CallError::Rpc(e) if e.is("FRESH_RESET_AUTHORISATION_FORBIDDEN") => DeviceRefusal::TooFresh,
        CallError::Rpc(e) if e.name.contains("FLOOD") => DeviceRefusal::TooMany,
        CallError::Rpc(_) => DeviceRefusal::Failed,
        _ => DeviceRefusal::Offline,
    }
}

fn is_new_login(updates: &UpdatesLike) -> bool {
    let UpdatesLike::Updates(updates) = updates else {
        return false;
    };
    let parts = match updates {
        enums::Updates::Updates(all) => all.updates.as_slice(),
        enums::Updates::Combined(all) => all.updates.as_slice(),
        enums::Updates::UpdateShort(one) => std::slice::from_ref(&one.update),
        _ => return false,
    };
    let new = |update: &enums::Update| matches!(update, enums::Update::NewAuthorization(_));
    parts.iter().any(new)
}

/// Спершу цей пристрій, далі непідтверджені, решта — від останнього в мережі. Зайвих не показуємо:
/// непідтверджені й свіжі за межу не випадуть.
fn devices(list: enums::account::Authorizations) -> Vec<Device> {
    let enums::account::Authorizations::Authorizations(list) = list;
    let mut all: Vec<Device> = list.authorizations.into_iter().map(device).collect();
    all.sort_by_key(|d| (!d.current, !d.unconfirmed, std::cmp::Reverse(d.seen)));
    all.truncate(DEVICES_MAX);
    all
}

fn device(enums::Authorization::Authorization(a): enums::Authorization) -> Device {
    let types::Authorization {
        current,
        password_pending,
        unconfirmed,
        hash,
        device_model,
        platform,
        system_version,
        app_name,
        app_version,
        date_active,
        ip,
        country,
        region,
        ..
    } = a;
    let line = |parts: [&str; 2], between: &str| {
        let parts: Vec<&str> = parts.into_iter().filter(|part| !part.is_empty()).collect();
        clean(&parts.join(between), DEVICE_TEXT_MAX)
    };
    Device {
        id: hash,
        current,
        unconfirmed,
        half: password_pending,
        name: clean(&device_model, DEVICE_TEXT_MAX),
        app: line([&app_name, &app_version], " "),
        system: line([&platform, &system_version], " "),
        place: line([&region, &country], ", "),
        address: clean(&ip, DEVICE_TEXT_MAX),
        seen: date_active.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(hash: i64, seen: i32) -> types::Authorization {
        types::Authorization {
            current: false,
            official_app: true,
            password_pending: false,
            encrypted_requests_disabled: false,
            call_requests_disabled: false,
            unconfirmed: false,
            sim_bind_primary: false,
            hash,
            device_model: "Pixel\u{202e} 9\n".into(),
            platform: "Android".into(),
            system_version: String::new(),
            api_id: 1,
            app_name: "Telegram".into(),
            app_version: "x".repeat(4 * DEVICE_TEXT_MAX),
            date_created: 0,
            date_active: seen,
            ip: "192.0.2.7".into(),
            country: "Ukraine".into(),
            region: "Kyiv".into(),
        }
    }

    fn list(sessions: Vec<types::Authorization>) -> Vec<Device> {
        devices(
            types::account::Authorizations {
                authorization_ttl_days: 180,
                authorizations: sessions.into_iter().map(Into::into).collect(),
            }
            .into(),
        )
    }

    #[test]
    fn text_of_the_server_is_cleaned_and_cut() {
        let device = list(vec![session(5, 1)]).remove(0);
        assert_eq!(device.name, "Pixel 9");
        assert_eq!(device.system, "Android");
        assert_eq!(device.place, "Kyiv, Ukraine");
        assert_eq!(device.app.len(), DEVICE_TEXT_MAX);
    }

    /// Непідтверджений вхід видно завжди, хоч скільки сесій зверху.
    #[test]
    fn a_new_login_never_falls_out_of_the_list() {
        let mut sessions: Vec<_> = (0..150).map(|n| session(n, 1_000)).collect();
        sessions.push(types::Authorization {
            unconfirmed: true,
            ..session(500, 1)
        });
        sessions.push(types::Authorization {
            current: true,
            ..session(0, 2)
        });
        let shown = list(sessions);
        assert_eq!(shown.len(), DEVICES_MAX);
        let first: Vec<_> = shown.iter().take(2).map(|d| (d.id, d.current)).collect();
        assert_eq!(first, [(0, true), (500, false)]);
    }

    #[test]
    fn a_new_login_is_noticed_among_updates() {
        let update = types::UpdateNewAuthorization {
            unconfirmed: true,
            hash: 5,
            date: None,
            device: None,
            location: None,
        };
        let short = types::UpdateShort {
            update: update.into(),
            date: 0,
        };
        assert!(is_new_login(&UpdatesLike::Updates(short.into())));
        let other = types::UpdateShort {
            update: enums::Update::Config,
            date: 0,
        };
        assert!(!is_new_login(&UpdatesLike::Updates(other.into())));
    }
}
