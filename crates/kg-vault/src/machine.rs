//! Стан-машина блокування (`SECURITY.md`, «Режими блокування»; рішення власника 15/12/2026).
//!
//! Сама нічого не робить: ядро повідомляє [`Event`], а машина каже, які [`Action`] виконати і в
//! якому порядку. Перевірка пароля триває секунди й не скасовується, тож тригер, що прийшов за цей
//! час, вона запам'ятовує і виконує, щойно є відповідь.

use std::fmt;
use std::ops::RangeInclusive;

use kg_platform::LockTrigger;

/// Що лишається після блокування.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LockMode {
    /// У ядрі — лише перелік із `SECURITY.md`: дзвінки й сповіщення працюють.
    #[default]
    Online,
    /// Нічого: мережу закрито, процеси вбито, ядро запускається наново.
    Strict,
}

/// Налаштування блокування профілю.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LockSettings {
    /// Режим звичайного блокування.
    pub mode: LockMode,
    /// Чи стирає паніка все. За замовчуванням — лише суворий режим.
    pub panic_erases: bool,
    /// Чи блокувати, щойно вікно втратило фокус або згорнуте.
    pub on_blur: bool,
    /// Скільки хвилин без дій до блокування: у межах [`Self::IDLE`].
    pub idle_minutes: u8,
}

const VERSION: u8 = 2;

impl Default for LockSettings {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl LockSettings {
    /// Нового профілю (рішення власника 22/12/2026).
    pub const DEFAULT: Self = Self {
        mode: LockMode::Online,
        panic_erases: false,
        on_blur: false,
        idle_minutes: 5,
    };

    /// Незрозумілий запис чи непрочитаний — суворий режим: помилитись у бік безпеки.
    pub const DOUBT: Self = Self {
        mode: LockMode::Strict,
        ..Self::DEFAULT
    };

    /// Межі [`Self::idle_minutes`]. «Ніколи» немає: автоблокування — інваріант 4.
    pub const IDLE: RangeInclusive<u8> = 1..=60;

    /// Суворіше з двох у кожному налаштуванні: діє, поки нове ще не записано.
    #[must_use]
    pub const fn stricter(self, other: Self) -> Self {
        Self {
            mode: match (self.mode, other.mode) {
                (LockMode::Online, LockMode::Online) => LockMode::Online,
                _ => LockMode::Strict,
            },
            panic_erases: self.panic_erases || other.panic_erases,
            on_blur: self.on_blur || other.on_blur,
            idle_minutes: if self.idle_minutes < other.idle_minutes {
                self.idle_minutes
            } else {
                other.idle_minutes
            },
        }
    }

    /// Прихований профіль блокується лише в суворий режим: онлайн лишив би в пам'яті ключі його
    /// акаунтів.
    const fn for_profile(self, hidden: bool) -> Self {
        Self {
            mode: if hidden { LockMode::Strict } else { self.mode },
            ..self
        }
    }

    pub(crate) const fn encode(self) -> [u8; 5] {
        [
            VERSION,
            matches!(self.mode, LockMode::Strict) as u8,
            self.panic_erases as u8,
            self.on_blur as u8,
            self.idle_minutes,
        ]
    }

    pub(crate) fn decode(bytes: &[u8]) -> Self {
        let &[
            VERSION,
            strict @ 0..=1,
            erases @ 0..=1,
            blur @ 0..=1,
            idle_minutes,
        ] = bytes
        else {
            return Self::DOUBT;
        };
        if !Self::IDLE.contains(&idle_minutes) {
            return Self::DOUBT;
        }
        Self {
            mode: if strict == 1 {
                LockMode::Strict
            } else {
                LockMode::Online
            },
            panic_erases: erases == 1,
            on_blur: blur == 1,
            idle_minutes,
        }
    }
}

/// Що знайшов пароль. Лише для [`Machine`]: ні в журнал, ні в UI (`AUDIT.md` S20).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Found {
    /// Основний профіль.
    Main,
    /// Прихований.
    Hidden,
    /// Примус.
    Duress,
}

/// Що сталося.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// Введено пароль: ядро починає [`crate::Vault::check`] чи [`crate::Vault::create`].
    Password,
    /// Пароль не підійшов або перевірка не вдалася; `erase` — з
    /// [`crate::VaultError::WrongPassword`].
    CheckFailed {
        /// Чи досягнуто межі невдач.
        erase: bool,
    },
    /// Пароль щось відкрив.
    CheckPassed(Found),
    /// Профіль відкрито або щойно створено; його налаштування.
    Opened(LockSettings),
    /// [`crate::Vault::open`] чи створення закінчились помилкою.
    OpenFailed,
    /// Примус не відкрив профілю: стерто все ([`crate::Opened::profile`] — `None`).
    Gone {
        /// [`crate::Opened::erase_failed`]: тоді стирання ще треба повторити.
        erase_failed: bool,
    },
    /// Налаштування відкритого профілю змінено.
    Settings(LockSettings),
    /// Час блокуватись (інваріант 4) або паніка.
    Lock(LockTrigger),
    /// [`crate::Unlocked::lock`] закрив профіль — чисто чи з помилкою, але ключів уже немає.
    Closed,
    /// Профіль лишився відкритим ([`crate::LockError::still_open`]).
    StillOpen,
    /// Закриття триває надто довго: диск завис, а ключі живі.
    Stuck,
    /// [`crate::Vault::erase_all`] стер усе.
    Erased {
        /// Старий заголовок видалено, але не затерто ([`crate::Erased::header_wiped`]).
        header_left: bool,
    },
    /// Щось лишилось.
    EraseFailed,
    /// Людина просить стерти сховище, заголовок якого не читається: пароля до нього вже не буде.
    StartOver,
}

/// Що стирання лишило по собі (`AUDIT.md` D62).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Leftover {
    /// Сховище: стерти не вдалося й удруге.
    Store,
    /// Лише копія старого заголовка на диску.
    Header,
}

// Стан, подія чи дія в журналі сказали б, що пароль був примусом чи прихованим (`AUDIT.md` S20).
macro_rules! opaque_debug {
    ($($name:ident),*) => {$(
        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(concat!(stringify!($name), "(..)"))
            }
        }
    )*};
}

opaque_debug!(Found, Event, Action, Leftover, Machine);

const PANIC: Event = Event::Lock(LockTrigger::Panic);

/// Що зробити ядру. Дії одного виклику — по порядку.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Запустити екран створення сховища.
    StartSetup,
    /// Запустити свіжий процес екрана блокування.
    StartLockScreen,
    /// Запустити UI відкритого профілю.
    StartUi,
    /// Убити UI-процес, хоч що він показує.
    KillUi,
    /// Зупинити хост плагінів.
    StopPlugins,
    /// Завершити дзвінок і вбити рушій.
    StopCalls,
    /// Закрити з'єднання.
    StopNetwork,
    /// Лишитись на зв'язку, але без постійного ключа авторизації: лише тимчасовий, на 48 годин
    /// (рішення власника 22/12/2026).
    HoldNetwork,
    /// Серверні дії примусу ([`crate::Opened::server`]) ключами, що лишились онлайн, — з
    /// коротким таймаутом. Інших ключів основного профілю вже немає.
    RunServer,
    /// Закрити з'єднання заблокованого профілю і стерти все, що ядро тримало в режимі «онлайн при
    /// блокуванні».
    WipeOnline,
    /// Відкрити профіль, знайдений паролем.
    Open,
    /// Не дописувати наостанок, що людина переглядала: профіль закривають поспіхом або щоб стерти
    /// (`AUDIT.md` S260). Іде перед [`Self::CloseStore`].
    ForgetViews,
    /// [`crate::Unlocked::lock`].
    CloseStore,
    /// Кинути профіль, що не закривається: його `Drop` стирає ключі.
    DropStore,
    /// [`crate::Vault::erase_all`].
    EraseAll,
    /// Сказати на наступному екрані, що стерто не все. Після примусу такого не буває: напис
    /// видав би його.
    Tell(Leftover),
    /// Запустити ядро наново (`execve`): те, чого не стерли бібліотеки, лишається старому образу.
    Restart,
}

/// Чим закінчиться блокування. Порядок — від м'якшого до жорсткішого.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum End {
    Online,
    Strict,
    Erase,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    /// Сховища немає.
    Empty,
    Locked(Held),
    /// Триває перевірка, відкриття чи створення.
    Opening {
        from: Option<Held>,
        /// Що знайшла перевірка. `None` — ще триває або це створення.
        found: Option<Found>,
        /// Тригер, що прийшов тим часом.
        then: Option<End>,
    },
    Unlocked {
        settings: LockSettings,
        hidden: bool,
    },
    Locking {
        end: End,
        panic_erases: bool,
        retried: bool,
    },
    Erasing {
        retried: bool,
        /// Стирає примус: про невдачу — ні слова (інваріант 6).
        quiet: bool,
    },
    /// Чекає на перезапуск; нічого вже не слухає.
    Restarting,
}

/// Що заблоковане ядро тримає.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Held {
    online: bool,
    /// Відомо лише онлайн: до першого входу й у суворому режимі паніка нічого не стирає.
    panic_erases: bool,
}

impl Held {
    /// Онлайн-стану немає: щойно запущене ядро.
    const COLD: Self = Self {
        online: false,
        panic_erases: false,
    };
}

/// Стан блокування ядра.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Machine(State);

const STRICT: [Action; 4] = [
    Action::KillUi,
    Action::StopPlugins,
    Action::StopCalls,
    Action::StopNetwork,
];

impl Machine {
    /// Щойно запущене ядро; `exists` — чи є сховище.
    #[must_use]
    pub fn new(exists: bool) -> (Self, Vec<Action>) {
        if exists {
            (
                Self(State::Locked(Held::COLD)),
                vec![Action::StartLockScreen],
            )
        } else {
            (Self(State::Empty), vec![Action::StartSetup])
        }
    }

    /// Чи відкрито профіль і UI можна показувати дані.
    #[must_use]
    pub const fn is_unlocked(&self) -> bool {
        matches!(self.0, State::Unlocked { .. })
    }

    /// Чи нічого не триває й нічого не відкрито: процес може завершитись, нікого не обірвавши.
    #[must_use]
    pub const fn is_settled(&self) -> bool {
        matches!(self.0, State::Empty | State::Locked(_) | State::Restarting)
    }

    /// Чи можна показувати екран пароля й брати пароль: нічого не відкрито, не закривається й не
    /// стирається.
    #[must_use]
    pub const fn awaits_password(&self) -> bool {
        matches!(self.0, State::Empty | State::Locked(_))
    }

    /// Подія. Та, що в цьому стані нічого не означає, нічого й не робить.
    #[must_use]
    pub fn on(&mut self, event: Event) -> Vec<Action> {
        let (next, actions) = match self.0 {
            State::Empty => empty(event),
            State::Locked(held) => locked(held, event),
            State::Opening { from, found, then } => opening(from, found, then, event),
            State::Unlocked { settings, hidden } => unlocked(settings, hidden, event),
            State::Locking {
                end,
                panic_erases,
                retried,
            } => locking(end, panic_erases, retried, event),
            State::Erasing { retried, quiet } => erasing(retried, quiet, event),
            State::Restarting => return Vec::new(),
        }
        .unwrap_or((self.0, Vec::new()));
        self.0 = next;
        actions
    }
}

type Step = Option<(State, Vec<Action>)>;

fn empty(event: Event) -> Step {
    (event == Event::Password).then(|| {
        let next = State::Opening {
            from: None,
            found: None,
            then: None,
        };
        (next, Vec::new())
    })
}

fn locked(held: Held, event: Event) -> Step {
    match event {
        Event::Password => Some((
            State::Opening {
                from: Some(held),
                found: None,
                then: None,
            },
            Vec::new(),
        )),
        PANIC if held.online => Some(leave(panic_end(held.panic_erases))),
        Event::StartOver => Some(leave(End::Erase)),
        _ => None,
    }
}

const fn panic_end(erases: bool) -> End {
    if erases { End::Erase } else { End::Strict }
}

/// Стирання, якого вимагав примус.
fn erase_quietly() -> (State, Vec<Action>) {
    let (_, actions) = leave(End::Erase);
    let next = State::Erasing {
        retried: false,
        quiet: true,
    };
    (next, actions)
}

/// З місця, де профіль уже закрито, — у суворий режим чи до стирання.
fn leave(end: End) -> (State, Vec<Action>) {
    after_close(end, STRICT.to_vec())
}

fn opening(from: Option<Held>, found: Option<Found>, then: Option<End>, event: Event) -> Step {
    let online = from.is_some_and(|held| held.online);
    // Нічого не відкрилось: туди, звідки прийшли, або далі за тригером.
    let back = || match (then, from) {
        (Some(end @ (End::Strict | End::Erase)), _) => leave(end),
        (_, Some(held)) => (State::Locked(held), Vec::new()),
        (_, None) => (State::Empty, Vec::new()),
    };
    Some(match event {
        Event::CheckFailed { erase: true } => leave(End::Erase),
        Event::CheckFailed { erase: false } => back(),
        // Примус не доробив свого — доробити, а не показувати екран блокування.
        Event::OpenFailed if found == Some(Found::Duress) => erase_quietly(),
        Event::OpenFailed => back(),
        // Будь-який знайдений профіль відкривається, навіть якщо тим часом прийшов тригер, і тоді
        // одразу блокується. Примус мусить виконатись, а якби звичайний пароль тихо скасовувався,
        // нападник, що гасить екран після введення, бачив би різницю (інваріант 6).
        Event::CheckPassed(found) => {
            let mut actions = Vec::new();
            let mut from = from;
            // Онлайн лишився основний профіль: поруч із прихованим йому не місце.
            if online && found == Found::Hidden {
                actions.extend([Action::StopCalls, Action::StopNetwork, Action::WipeOnline]);
                from = Some(Held::COLD);
            }
            actions.push(Action::Open);
            let next = State::Opening {
                from,
                found: Some(found),
                then,
            };
            (next, actions)
        }
        Event::Opened(settings) => {
            let hidden = found == Some(Found::Hidden);
            let settings = settings.for_profile(hidden);
            let retire: &[Action] = if online && found == Some(Found::Duress) {
                &[Action::StopCalls, Action::RunServer, Action::WipeOnline]
            } else {
                &[]
            };
            if let Some(end) = then {
                let (state, lock) =
                    begin_lock(end.max(end_of(settings.mode)), settings.panic_erases);
                (state, [retire, &lock].concat())
            } else {
                // Екран — першим: затримка на мережу видала б примус.
                let start = [Action::KillUi, Action::StartUi];
                let next = State::Unlocked { settings, hidden };
                (next, [&start, retire].concat())
            }
        }
        Event::Gone { erase_failed } => {
            let (state, mut actions) = if erase_failed {
                erase_quietly()
            } else {
                leave(End::Strict)
            };
            if online {
                actions.insert(0, Action::RunServer);
            }
            (state, actions)
        }
        Event::Lock(trigger) => {
            let end = if trigger == LockTrigger::Panic {
                panic_end(from.is_some_and(|held| held.panic_erases))
            } else {
                End::Online
            };
            let next = State::Opening {
                from,
                found,
                then: then.max(Some(end)),
            };
            (next, Vec::new())
        }
        _ => return None,
    })
}

const fn end_of(mode: LockMode) -> End {
    match mode {
        LockMode::Online => End::Online,
        LockMode::Strict => End::Strict,
    }
}

fn begin_lock(end: End, panic_erases: bool) -> (State, Vec<Action>) {
    let mut actions = if end == End::Online {
        vec![Action::KillUi, Action::StopPlugins, Action::HoldNetwork]
    } else {
        STRICT.to_vec()
    };
    actions.push(Action::CloseStore);
    let next = State::Locking {
        end,
        panic_erases,
        retried: false,
    };
    (next, actions)
}

/// Блокування, після якого про переглянуте не має лишитись нічого нового.
fn bury(end: End, panic_erases: bool) -> (State, Vec<Action>) {
    let (next, mut actions) = begin_lock(end, panic_erases);
    actions.insert(0, Action::ForgetViews);
    (next, actions)
}

fn unlocked(settings: LockSettings, hidden: bool, event: Event) -> Step {
    match event {
        PANIC => {
            let end = panic_end(settings.panic_erases);
            Some(bury(end, settings.panic_erases))
        }
        Event::Lock(_) => Some(begin_lock(end_of(settings.mode), settings.panic_erases)),
        // Поточний пароль питають і відкритого профілю: межа невдач діє й тут (`AUDIT.md` S161).
        Event::CheckFailed { erase: true } => Some(bury(End::Erase, settings.panic_erases)),
        Event::Settings(settings) => {
            let settings = settings.for_profile(hidden);
            Some((State::Unlocked { settings, hidden }, Vec::new()))
        }
        _ => None,
    }
}

fn locking(end: End, panic_erases: bool, retried: bool, event: Event) -> Step {
    Some(match event {
        Event::Closed if end == End::Online => {
            let held = Held {
                online: true,
                panic_erases,
            };
            (State::Locked(held), vec![Action::StartLockScreen])
        }
        Event::Closed => after_close(end, Vec::new()),
        Event::StillOpen if !retried => (
            State::Locking {
                end,
                panic_erases,
                retried: true,
            },
            vec![Action::CloseStore],
        ),
        // База не закривається, тож ключ лишився б у SQLCipher: онлайн-режиму вже не буде.
        Event::StillOpen => {
            let mut actions = if end == End::Online {
                vec![Action::StopCalls, Action::StopNetwork]
            } else {
                Vec::new()
            };
            actions.push(Action::DropStore);
            after_close(end.max(End::Strict), actions)
        }
        // Чекати ключам не можна, а новий образ пам'яті не успадкує. Незлитий журнал доробить
        // наступне відкриття. Обіцяне стирання перезапуском не губиться: чекає далі.
        Event::Stuck if end != End::Erase => {
            let mut actions = if end == End::Online {
                vec![Action::StopCalls, Action::StopNetwork]
            } else {
                Vec::new()
            };
            actions.extend([Action::WipeOnline, Action::Restart]);
            (State::Restarting, actions)
        }
        // Перевірка поточного пароля могла скінчитись уже після тригера: межа діє й тоді.
        PANIC | Event::CheckFailed { erase: true } => {
            let next = if matches!(event, PANIC) {
                end.max(panic_end(panic_erases))
            } else {
                End::Erase
            };
            let actions = if end == End::Online {
                vec![Action::StopCalls, Action::StopNetwork]
            } else {
                Vec::new()
            };
            let state = State::Locking {
                end: next,
                panic_erases,
                retried,
            };
            (state, actions)
        }
        _ => return None,
    })
}

/// Профіль закрито, решту вже зупинено.
fn after_close(end: End, mut actions: Vec<Action>) -> (State, Vec<Action>) {
    actions.push(Action::WipeOnline);
    if end == End::Erase {
        actions.push(Action::EraseAll);
        let next = State::Erasing {
            retried: false,
            quiet: false,
        };
        (next, actions)
    } else {
        actions.push(Action::Restart);
        (State::Restarting, actions)
    }
}

fn erasing(retried: bool, quiet: bool, event: Event) -> Step {
    let left = match event {
        Event::EraseFailed if !retried => {
            let next = State::Erasing {
                retried: true,
                quiet,
            };
            return Some((next, vec![Action::EraseAll]));
        }
        // Не стерлось і вдруге — перезапуск однаково: пам'ять чиста, а решту стереже пароль.
        Event::EraseFailed => Some(Leftover::Store),
        Event::Erased { header_left } => header_left.then_some(Leftover::Header),
        _ => return None,
    };
    let tell = left.filter(|_| !quiet).map(Action::Tell);
    let actions = tell.into_iter().chain([Action::Restart]).collect();
    Some((State::Restarting, actions))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCK: Event = Event::Lock(LockTrigger::Idle);
    const ONLINE: LockSettings = LockSettings::DEFAULT;
    const ERASING: LockSettings = LockSettings {
        panic_erases: true,
        ..ONLINE
    };
    const PASS: Event = Event::CheckPassed(Found::Main);
    const DURESS: Event = Event::CheckPassed(Found::Duress);
    const HIDDEN: Event = Event::CheckPassed(Found::Hidden);
    const FAIL: Event = Event::CheckFailed { erase: false };

    /// Дії останньої події після решти.
    fn last(exists: bool, events: &[Event]) -> Vec<Action> {
        let (mut machine, mut actions) = Machine::new(exists);
        for event in events {
            actions = machine.on(*event);
        }
        actions
    }

    #[test]
    fn unlock_and_online_lock() {
        use Action::{
            CloseStore, HoldNetwork, KillUi, Open, StartLockScreen, StartUi, StopPlugins,
        };
        let open = [Event::Password, PASS, Event::Opened(ONLINE)];
        assert_eq!(last(true, &open[..2]), [Open]);
        assert_eq!(last(true, &open), [KillUi, StartUi]);
        let lock = [open[0], open[1], open[2], LOCK, Event::Closed];
        assert_eq!(
            last(true, &lock[..4]),
            [KillUi, StopPlugins, HoldNetwork, CloseStore]
        );
        assert_eq!(last(true, &lock), [StartLockScreen]);
    }

    /// Паніка й стирання про переглянуте не дописують, звичайне блокування — дописує.
    #[test]
    fn what_was_viewed_is_forgotten_only_in_a_hurry() {
        let open = [Event::Password, PASS, Event::Opened(ONLINE)];
        let forgets = |event| {
            let actions = last(true, &[&open[..], &[event]].concat());
            let at = |what| actions.iter().position(|action| *action == what);
            let forget = at(Action::ForgetViews);
            assert!(forget.is_none() || forget < at(Action::CloseStore));
            forget.is_some()
        };
        assert!(forgets(PANIC) && forgets(Event::CheckFailed { erase: true }));
        assert!(!forgets(LOCK));
    }

    /// Тригер під час перевірки: що б не знайшов пароль, видно те саме — відкрито й одразу
    /// заблоковано, UI з даними не запускався.
    #[test]
    fn trigger_during_the_check_looks_the_same_for_any_password() {
        let seen = |found: Event| {
            let start = [Event::Password, LOCK, found];
            let opened = [&start[..], &[Event::Opened(ONLINE)]].concat();
            let closed = [&opened[..], &[Event::Closed]].concat();
            [last(true, &start), last(true, &opened), last(true, &closed)]
        };
        let main = seen(PASS);
        assert_eq!(main, seen(DURESS));
        assert_eq!(main[0], [Action::Open]);
        assert!(main[1].contains(&Action::CloseStore) && !main[1].contains(&Action::StartUi));
        assert_eq!(main[2], [Action::StartLockScreen]);
        // Тригер, коли профіль уже відкривається.
        let late = [Event::Password, PASS, LOCK, Event::Opened(ONLINE)];
        assert!(last(true, &late).contains(&Action::CloseStore));
        // Онлайн-стан основного: звичайний пароль і примус до відкриття однакові.
        let online = [
            Event::Password,
            PASS,
            Event::Opened(ONLINE),
            LOCK,
            Event::Closed,
        ];
        let entered = |found| last(true, &[&online[..], &[Event::Password, found]].concat());
        assert_eq!(entered(PASS), entered(DURESS));
    }

    /// Паролем, якого питають налаштування, теж можна перебирати: межа невдач стирає все й тоді, а
    /// решта невдач відкритого профілю не чіпає.
    #[test]
    fn the_limit_of_failures_holds_with_a_profile_open() {
        for found in [PASS, HIDDEN] {
            let open = [Event::Password, found, Event::Opened(ONLINE)];
            assert_eq!(last(true, &[&open[..], &[FAIL]].concat()), []);
            let limit = [&open[..], &[Event::CheckFailed { erase: true }]].concat();
            let actions = last(true, &limit);
            assert!(
                actions.contains(&Action::StopNetwork) && actions.contains(&Action::CloseStore)
            );
            let closed = [&limit[..], &[Event::Closed]].concat();
            assert_eq!(last(true, &closed), [Action::WipeOnline, Action::EraseAll]);
            // Тригер випередив відповідь.
            let late = [&open[..], &[LOCK, Event::CheckFailed { erase: true }]].concat();
            assert_eq!(
                last(true, &late).contains(&Action::StopNetwork),
                found == PASS
            );
            let closed = [&late[..], &[Event::Closed]].concat();
            assert_eq!(last(true, &closed), [Action::WipeOnline, Action::EraseAll]);
        }
    }

    /// Диск завис посеред закриття: без ключів у пам'яті, але стирання не губиться.
    #[test]
    fn stuck_close_restarts_unless_it_has_to_erase() {
        let open = [Event::Password, PASS, Event::Opened(ERASING)];
        let stuck = [&open[..], &[LOCK, Event::Stuck]].concat();
        assert_eq!(last(true, &stuck).last(), Some(&Action::Restart));
        let erasing = [&open[..], &[PANIC, Event::Stuck]].concat();
        assert_eq!(last(true, &erasing), []);
        let closed = [&erasing[..], &[Event::Closed]].concat();
        assert_eq!(last(true, &closed), [Action::WipeOnline, Action::EraseAll]);
    }

    #[test]
    fn password_is_awaited_only_when_everything_is_closed() {
        let (mut machine, _) = Machine::new(true);
        assert!(machine.awaits_password());
        for event in [Event::Password, PASS, Event::Opened(ERASING), PANIC] {
            let _ = machine.on(event);
            assert!(!machine.awaits_password());
        }
        let _ = machine.on(Event::Closed);
        assert!(!machine.awaits_password() && !machine.is_settled());
        let _ = machine.on(Event::Erased { header_left: false });
        assert!(!machine.awaits_password() && machine.is_settled());
    }

    #[test]
    fn stricter_settings_win_one_by_one() {
        let strict = LockSettings {
            mode: LockMode::Strict,
            idle_minutes: 1,
            ..ONLINE
        };
        let both = LockSettings {
            panic_erases: true,
            on_blur: true,
            ..strict
        };
        let other = LockSettings {
            on_blur: true,
            ..ERASING
        };
        assert_eq!(strict.stricter(other), both);
        assert_eq!(other.stricter(strict), both);
        assert_eq!(ONLINE.stricter(ONLINE), ONLINE);
    }

    #[test]
    fn hidden_profile_always_locks_strictly() {
        let open = [Event::Password, HIDDEN, Event::Opened(ONLINE)];
        let lock = [&open[..], &[LOCK]].concat();
        assert!(last(true, &lock).contains(&Action::StopNetwork));
        let closed = [&lock[..], &[Event::Closed]].concat();
        assert_eq!(last(true, &closed), [Action::WipeOnline, Action::Restart]);
        let changed = [&open[..], &[Event::Settings(ONLINE), LOCK]].concat();
        assert!(last(true, &changed).contains(&Action::StopNetwork));
    }

    /// Онлайн лишився основний профіль, а пароль відкриває не його.
    #[test]
    fn another_profile_never_runs_next_to_the_online_one() {
        use Action::{KillUi, Open, RunServer, StartUi, StopCalls, StopNetwork, WipeOnline};
        let online = [
            Event::Password,
            PASS,
            Event::Opened(ERASING),
            LOCK,
            Event::Closed,
            Event::Password,
        ];
        let then = |events: &[Event]| last(true, &[&online[..], events].concat());
        assert_eq!(then(&[PASS]), [Open]);
        assert_eq!(then(&[HIDDEN]), [StopCalls, StopNetwork, WipeOnline, Open]);
        assert_eq!(then(&[HIDDEN, Event::OpenFailed, PANIC]), []);
        assert_eq!(then(&[DURESS]), [Open]);
        assert_eq!(
            then(&[DURESS, Event::Opened(ONLINE)]),
            [KillUi, StartUi, StopCalls, RunServer, WipeOnline]
        );
        let locked = then(&[LOCK, DURESS, Event::Opened(ONLINE)]);
        assert!(locked.starts_with(&[StopCalls, RunServer, WipeOnline]));
        assert_eq!(
            then(&[
                DURESS,
                Event::Gone {
                    erase_failed: false
                }
            ])
            .first(),
            Some(&RunServer)
        );
        // Не стерлось — серверні дії однаково, і стирання ще раз.
        let failed = then(&[DURESS, Event::Gone { erase_failed: true }]);
        assert_eq!(failed.first(), Some(&RunServer));
        assert_eq!(failed.last(), Some(&Action::EraseAll));
        // Без онлайн-стану серверних дій немає чим робити.
        let cold = [
            Event::Password,
            DURESS,
            Event::Gone {
                erase_failed: false,
            },
        ];
        assert!(!last(true, &cold).contains(&RunServer));
    }

    #[test]
    fn duress_that_failed_erases_again() {
        let events = [Event::Password, DURESS, Event::OpenFailed];
        assert_eq!(last(true, &events).last(), Some(&Action::EraseAll));
    }

    #[test]
    fn panic_erases_only_when_the_profile_says_so_and_is_known() {
        let erases = |events: &[Event]| last(true, events).contains(&Action::EraseAll);
        // До першого входу — нічого.
        assert_eq!(last(true, &[PANIC]), []);
        assert!(!erases(&[Event::Password, PANIC, FAIL]));
        assert!(!erases(&[
            Event::Password,
            PANIC,
            PASS,
            Event::Opened(ONLINE)
        ]));
        for (settings, expected) in [(ONLINE, false), (ERASING, true)] {
            let start = [Event::Password, PASS, Event::Opened(settings)];
            let open = [&start[..], &[PANIC, Event::Closed]].concat();
            assert_eq!(erases(&open), expected);
            let online = [&start[..], &[LOCK, Event::Closed, PANIC]].concat();
            assert_eq!(erases(&online), expected);
            let checking = [
                &start[..],
                &[LOCK, Event::Closed, Event::Password, PANIC, FAIL],
            ]
            .concat();
            assert_eq!(erases(&checking), expected);
            let locking = [&start[..], &[LOCK, PANIC, Event::Closed]].concat();
            assert_eq!(erases(&locking), expected);
        }
    }

    #[test]
    fn too_many_failures_and_duress_without_a_reserve() {
        let erase = [Event::Password, Event::CheckFailed { erase: true }];
        assert_eq!(last(true, &erase).last(), Some(&Action::EraseAll));
        let twice = [&erase[..], &[Event::EraseFailed]].concat();
        assert_eq!(last(true, &twice), [Action::EraseAll]);
        let given_up = [&twice[..], &[Event::EraseFailed]].concat();
        assert_eq!(
            last(true, &given_up),
            [Action::Tell(Leftover::Store), Action::Restart]
        );
        let gone = [
            Event::Password,
            DURESS,
            Event::Gone {
                erase_failed: false,
            },
        ];
        assert_eq!(last(true, &gone).last(), Some(&Action::Restart));
    }

    /// Про невдале стирання людина дізнається (`AUDIT.md` D62), але примус себе не видає.
    #[test]
    fn leftovers_are_told_unless_it_was_duress() {
        let left = Event::Erased { header_left: true };
        let told = [Action::Tell(Leftover::Header), Action::Restart];
        let limit = [Event::Password, Event::CheckFailed { erase: true }];
        assert_eq!(last(true, &[&limit[..], &[left]].concat()), told);
        assert_eq!(last(true, &[Event::StartOver, left]), told);
        for duress in [
            [Event::Password, DURESS, Event::OpenFailed],
            [Event::Password, DURESS, Event::Gone { erase_failed: true }],
        ] {
            let erased = [&duress[..], &[left]].concat();
            assert_eq!(last(true, &erased), [Action::Restart]);
            let failed = [&duress[..], &[Event::EraseFailed, Event::EraseFailed]].concat();
            assert_eq!(last(true, &failed), [Action::Restart]);
        }
    }

    #[test]
    fn store_that_does_not_close_ends_in_a_restart() {
        let start = [Event::Password, PASS, Event::Opened(ONLINE), LOCK];
        let once = [&start[..], &[Event::StillOpen]].concat();
        assert_eq!(last(true, &once), [Action::CloseStore]);
        let twice = [&once[..], &[Event::StillOpen]].concat();
        let actions = last(true, &twice);
        assert!(actions.contains(&Action::DropStore) && actions.contains(&Action::StopNetwork));
        assert_eq!(actions.last(), Some(&Action::Restart));
    }

    #[test]
    fn settings_round_trip_and_doubt_is_strict() {
        for bits in 0..8 {
            for idle_minutes in LockSettings::IDLE {
                let s = LockSettings {
                    mode: if bits & 1 == 0 {
                        LockMode::Online
                    } else {
                        LockMode::Strict
                    },
                    panic_erases: bits & 2 != 0,
                    on_blur: bits & 4 != 0,
                    idle_minutes,
                };
                assert_eq!(LockSettings::decode(&s.encode()), s);
            }
        }
        let bad: [&[u8]; 7] = [
            &[],
            &[1, 0, 0],
            &[3, 0, 0, 0, 5],
            &[2, 0, 2, 0, 5],
            &[2, 0, 0, 0, 0],
            &[2, 0, 0, 0, 61],
            &[2, 0, 0, 0, 5, 0],
        ];
        for bad in bad {
            assert_eq!(LockSettings::decode(bad), LockSettings::DOUBT);
        }
    }

    /// Усі послідовності до дванадцяти подій. Хоч що станеться, після сигналу блокування даних на
    /// екрані немає, а відкритий профіль закривають раніше, ніж стирають чи перезапускають.
    #[test]
    fn no_sequence_leaves_data_open() {
        const EVENTS: [Event; 15] = [
            Event::Password,
            FAIL,
            Event::CheckFailed { erase: true },
            PASS,
            DURESS,
            HIDDEN,
            Event::Opened(ERASING),
            Event::OpenFailed,
            Event::Gone { erase_failed: true },
            LOCK,
            PANIC,
            Event::Closed,
            Event::StillOpen,
            Event::EraseFailed,
            Event::StartOver,
        ];
        // (машина, UI з даними живе, профіль у ядрі відкритий, номери подій)
        let mut layer = vec![(Machine::new(true).0, false, false, Vec::new())];
        for _ in 0..12 {
            let mut next = Vec::new();
            for (machine, shown, store, path) in &layer {
                for (n, event) in EVENTS.into_iter().enumerate() {
                    let (mut machine, mut shown, mut store) = (*machine, *shown, *store);
                    let path = [&path[..], &[n]].concat();
                    // Ядро повідомляє лише те, що могло статись.
                    let before = machine.0;
                    let possible = match event {
                        Event::Opened(_) => matches!(before, State::Opening { .. }) && !store,
                        Event::Closed | Event::StillOpen => store,
                        _ => true,
                    };
                    if !possible {
                        continue;
                    }
                    match event {
                        Event::Opened(_) => store = true,
                        Event::Closed if matches!(before, State::Locking { .. }) => store = false,
                        _ => {}
                    }
                    for action in machine.on(event) {
                        match action {
                            Action::StartUi => shown = true,
                            Action::KillUi => shown = false,
                            Action::DropStore => store = false,
                            Action::EraseAll | Action::Restart | Action::StartLockScreen => {
                                assert!(!store && !shown, "{path:?}");
                            }
                            _ => {}
                        }
                    }
                    if matches!(event, Event::Lock(_)) {
                        assert!(!shown, "{path:?}");
                    }
                    assert_eq!(machine.is_unlocked(), shown, "{path:?}");
                    if !next
                        .iter()
                        .any(|(m, s, st, _)| (*m, *s, *st) == (machine, shown, store))
                    {
                        next.push((machine, shown, store, path));
                    }
                }
            }
            layer = next;
        }
        assert!(layer.len() > 10);
    }
}
