//! Що перетинає межу ядро ↔ UI: лише показуване й дії користувача (інваріант 17). Ні виду
//! профілю, ні ознаки примусу тут немає й бути не може (інваріант 6, `AUDIT.md` S20).

use std::fmt;

use crate::frame::HEADER_LEN;
use crate::wire::{Reader, WireError};

/// Пароль, як його ввели: до нормалізації символ може займати більше, ніж після.
pub const PASSWORD_MAX: usize = 4096;

/// Найбільше тіло з паролем: на стільки ядро має заблоковану пам'ять.
pub const SECRET_BODY_MAX: usize = PASSWORD_MAX + 4;

/// Довга нотатка перевірки: стільки, скільки влазить у значення простору імен.
#[cfg(feature = "dev")]
const NOTE_MAX: usize = 60 * 1024;

/// Скільки розмірів контейнера можна запропонувати.
const SIZES_MAX: usize = 16;

const HELLO: u16 = 1;
const CREATE: u16 = 2;
const UNLOCK: u16 = 3;
const LOCK: u16 = 4;
const BYE: u16 = 5;
const SET_LOCK: u16 = 6;
const SEEN: u16 = 7;
const ACTIVE: u16 = 8;
const BLURRED: u16 = 9;
#[cfg(feature = "dev")]
const PUT_NOTE: u16 = 0x7f;

// Види двох напрямків не перетинаються: відлуння свого ж кадру — помилка, а не команда.
const SETUP: u16 = 0x101;
const LOCKED: u16 = 0x102;
const SESSION: u16 = 0x103;
const PROGRESS: u16 = 0x104;
const REFUSED: u16 = 0x105;
const LOCK_SETTINGS: u16 = 0x106;
const STATUS: u16 = 0x107;
#[cfg(feature = "dev")]
const NOTE: u16 = 0x17f;

/// Від UI до ядра.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ToCore<'a> {
    /// Перше повідомлення; [`crate::BUILD`] свого боку.
    Hello {
        /// Збірка протоколу UI.
        build: u64,
    },
    /// Створити сховище.
    Create {
        /// Розмір контейнера з запропонованих.
        gib: u32,
        /// Новий пароль.
        password: &'a str,
    },
    /// Перевірити пароль.
    Unlock {
        /// Пароль.
        password: &'a str,
    },
    /// Заблокувати зараз.
    Lock,
    /// Вікно закрито.
    Bye,
    /// Налаштування блокування. Відповідь — [`ToUi::LockSettings`].
    SetLock(LockPrefs),
    /// Власникові показано, скільки спроб не вдалося ([`ToUi::Session`]).
    Seen,
    /// Користувач щось робить у вікні. Тиша — і таймер ядра блокує профіль: завислий UI його не
    /// спинить.
    Active,
    /// Вікно втратило фокус чи згорнуте. Чи блокувати — вирішує ядро.
    Blurred,
    /// Записати нотатку перевірки.
    #[cfg(feature = "dev")]
    PutNote(&'a str),
}

/// Чому ядро не виконало того, що просив UI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Пароль нічого не відкрив.
    WrongPassword,
    /// Наступна спроба — пізніше.
    TooEarly,
    /// Новий пароль закороткий.
    TooShort,
    /// Пароль задовгий.
    TooLong,
    /// Символ, якого не ввести на іншій клавіатурі.
    Forbidden,
    /// Сховище пошкоджене.
    Damaged,
    /// Сховище записала новіша версія.
    Newer,
    /// Файли сховища замінено старішими.
    RolledBack,
    /// На диску немає місця.
    NoSpace,
    /// Інше: подробиці — лише в коді помилки ядра.
    Failed,
}

const REFUSALS: [Refusal; 10] = [
    Refusal::WrongPassword,
    Refusal::TooEarly,
    Refusal::TooShort,
    Refusal::TooLong,
    Refusal::Forbidden,
    Refusal::Damaged,
    Refusal::Newer,
    Refusal::RolledBack,
    Refusal::NoSpace,
    Refusal::Failed,
];

/// Налаштування блокування профілю.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LockPrefs {
    /// Суворий режим замість онлайн.
    pub strict: bool,
    /// Паніка стирає все.
    pub panic_erases: bool,
    /// Блокувати, щойно вікно втратило фокус.
    pub on_blur: bool,
    /// Хвилин без дій до блокування. Межі звіряє ядро.
    pub idle_minutes: u8,
}

impl LockPrefs {
    const LEN: usize = 4;

    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            strict: r.bool()?,
            panic_erases: r.bool()?,
            on_blur: r.bool()?,
            idle_minutes: r.u8()?,
        })
    }

    const fn bytes(self) -> [u8; Self::LEN] {
        [
            self.strict as u8,
            self.panic_erases as u8,
            self.on_blur as u8,
            self.idle_minutes,
        ]
    }
}

/// Попередження для налаштувань: що на цьому пристрої слабше, ніж мало б бути.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// Файли застосунку може підмінити користувач без прав адміністратора (інваріант 12).
    pub replaceable: bool,
    /// Ключі — в `mlock`, а не в `memfd_secret`.
    pub weaker_memory: bool,
    /// У каталоги над даними може писати група.
    pub shared_parent: bool,
    /// Ядро ОС обмежує UI-процес менше, ніж мало б (`AUDIT.md` S50).
    pub weaker_sandbox: bool,
    /// Про блокування екрана ніхто не скаже: ні logind, ні композитор.
    pub lock_unseen: bool,
    /// Сон не чекає на блокування: ключі сплять разом із пам'яттю, а Kilogram помітить це, лише
    /// прокинувшись.
    pub sleep_unheld: bool,
}

impl Status {
    const LEN: usize = 6;

    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            replaceable: r.bool()?,
            weaker_memory: r.bool()?,
            shared_parent: r.bool()?,
            weaker_sandbox: r.bool()?,
            lock_unseen: r.bool()?,
            sleep_unheld: r.bool()?,
        })
    }

    fn bytes(self) -> [u8; Self::LEN] {
        [
            self.replaceable,
            self.weaker_memory,
            self.shared_parent,
            self.weaker_sandbox,
            self.lock_unseen,
            self.sleep_unheld,
        ]
        .map(u8::from)
    }
}

/// Від ядра до UI. Перше повідомлення каже, який екран показувати, і в цьому процесі він не
/// зміниться: наступний екран — новий процес.
#[derive(Clone, PartialEq, Eq)]
pub enum ToUi {
    /// Сховища немає: екран створення.
    Setup {
        /// Скільки символів треба новому паролю.
        min_chars: u32,
        /// Рекомендований розмір; 0 — на диску немає місця й під найменший.
        suggested: u32,
        /// Розміри на вибір, ГіБ.
        sizes: Vec<u32>,
    },
    /// Екран блокування.
    Locked {
        /// Скільки чекати до наступної спроби.
        wait_ms: u32,
    },
    /// Профіль відкрито.
    Session {
        /// Невдалих спроб до цього входу.
        failed_before: u32,
        /// Налаштування «стерти після N» могло зникнути.
        erase_after_lost: bool,
        /// Налаштування блокування.
        lock: LockPrefs,
        /// Попередження.
        status: Status,
    },
    /// Створення: готово `done` з `total`.
    Progress {
        /// Готово.
        done: u32,
        /// Усього.
        total: u32,
    },
    /// Відмова.
    Refused {
        /// Причина.
        why: Refusal,
        /// Скільки чекати до наступної спроби.
        wait_ms: u32,
    },
    /// Налаштування блокування, які діють насправді: відповідь на [`ToCore::SetLock`], вдалий чи
    /// ні. Без неї людина вірила б у суворий режим, якого немає.
    LockSettings(LockPrefs),
    /// Попередження змінились, поки профіль відкрито.
    Status(Status),
    /// Нотатка перевірки.
    #[cfg(feature = "dev")]
    Note(String),
}

// Пароль і текст у журнал не потраплять і випадково (інваріант 8).
impl fmt::Debug for ToCore<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ToCore({:#x})", self.kind())
    }
}

impl fmt::Debug for ToUi {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ToUi({:#x})", self.kind())
    }
}

impl<'a> ToCore<'a> {
    const fn kind(&self) -> u16 {
        match self {
            Self::Hello { .. } => HELLO,
            Self::Create { .. } => CREATE,
            Self::Unlock { .. } => UNLOCK,
            Self::Lock => LOCK,
            Self::Bye => BYE,
            Self::SetLock(_) => SET_LOCK,
            Self::Seen => SEEN,
            Self::Active => ACTIVE,
            Self::Blurred => BLURRED,
            #[cfg(feature = "dev")]
            Self::PutNote(_) => PUT_NOTE,
        }
    }

    /// Ліміт тіла виду.
    #[must_use]
    pub const fn limit(kind: u16) -> Option<usize> {
        match kind {
            HELLO => Some(8),
            CREATE => Some(SECRET_BODY_MAX),
            UNLOCK => Some(PASSWORD_MAX),
            LOCK | BYE | SEEN | ACTIVE | BLURRED => Some(0),
            SET_LOCK => Some(LockPrefs::LEN),
            #[cfg(feature = "dev")]
            PUT_NOTE => Some(NOTE_MAX),
            _ => None,
        }
    }

    /// Чи є в тілі цього виду пароль: таке тіло — лише в заблоковану пам'ять.
    #[must_use]
    pub const fn is_secret(kind: u16) -> bool {
        matches!(kind, CREATE | UNLOCK)
    }

    /// Розбирає тіло; текст позичає з нього, без копій.
    ///
    /// # Errors
    /// [`WireError`].
    pub fn decode(kind: u16, body: &'a [u8]) -> Result<Self, WireError> {
        if Self::limit(kind).ok_or(WireError::Kind)? < body.len() {
            return Err(WireError::Length);
        }
        let mut r = Reader::new(body);
        let message = match kind {
            HELLO => Self::Hello { build: r.u64()? },
            CREATE => Self::Create {
                gib: r.u32()?,
                password: r.text()?,
            },
            UNLOCK => Self::Unlock {
                password: r.text()?,
            },
            LOCK => Self::Lock,
            BYE => Self::Bye,
            SET_LOCK => Self::SetLock(LockPrefs::read(&mut r)?),
            SEEN => Self::Seen,
            ACTIVE => Self::Active,
            BLURRED => Self::Blurred,
            #[cfg(feature = "dev")]
            PUT_NOTE => Self::PutNote(r.text()?),
            _ => return Err(WireError::Kind),
        };
        r.end()?;
        Ok(message)
    }

    /// Цілий кадр. Місце виділено одразу, тож пароль не лишає копій від росту буфера; сам буфер
    /// стирає викликач.
    ///
    /// # Errors
    /// [`WireError::Length`] — текст задовгий.
    pub fn frame(&self) -> Result<Vec<u8>, WireError> {
        let (number, text): ([u8; 8], &str) = match *self {
            Self::Hello { build } => (build.to_le_bytes(), ""),
            Self::Create { gib, password } => (u64::from(gib).to_le_bytes(), password),
            Self::Unlock { password } => ([0; 8], password),
            Self::SetLock(prefs) => {
                let [a, b, c, d] = prefs.bytes();
                ([a, b, c, d, 0, 0, 0, 0], "")
            }
            Self::Lock | Self::Bye | Self::Seen | Self::Active | Self::Blurred => ([0; 8], ""),
            #[cfg(feature = "dev")]
            Self::PutNote(text) => ([0; 8], text),
        };
        let fixed = match self {
            Self::Hello { .. } => 8,
            Self::Create { .. } => 4,
            Self::SetLock(_) => LockPrefs::LEN,
            _ => 0,
        };
        let numbers = number.get(..fixed).unwrap_or_default();
        build(
            self.kind(),
            Self::limit(self.kind()),
            &[numbers, text.as_bytes()],
        )
    }
}

impl ToUi {
    const fn kind(&self) -> u16 {
        match self {
            Self::Setup { .. } => SETUP,
            Self::Locked { .. } => LOCKED,
            Self::Session { .. } => SESSION,
            Self::Progress { .. } => PROGRESS,
            Self::Refused { .. } => REFUSED,
            Self::LockSettings(_) => LOCK_SETTINGS,
            Self::Status(_) => STATUS,
            #[cfg(feature = "dev")]
            Self::Note(_) => NOTE,
        }
    }

    /// Ліміт тіла виду.
    #[must_use]
    pub const fn limit(kind: u16) -> Option<usize> {
        match kind {
            SETUP => Some(8 + 4 * SIZES_MAX),
            LOCKED => Some(4),
            SESSION => Some(5 + LockPrefs::LEN + Status::LEN),
            PROGRESS => Some(8),
            REFUSED => Some(5),
            LOCK_SETTINGS => Some(LockPrefs::LEN),
            STATUS => Some(Status::LEN),
            #[cfg(feature = "dev")]
            NOTE => Some(NOTE_MAX),
            _ => None,
        }
    }

    /// Розбирає тіло.
    ///
    /// # Errors
    /// [`WireError`].
    pub fn decode(kind: u16, body: &[u8]) -> Result<Self, WireError> {
        if Self::limit(kind).ok_or(WireError::Kind)? < body.len() {
            return Err(WireError::Length);
        }
        let mut r = Reader::new(body);
        let message = match kind {
            SETUP => Self::Setup {
                min_chars: r.u32()?,
                suggested: r.u32()?,
                sizes: r.numbers()?,
            },
            LOCKED => Self::Locked { wait_ms: r.u32()? },
            SESSION => Self::Session {
                failed_before: r.u32()?,
                erase_after_lost: r.bool()?,
                lock: LockPrefs::read(&mut r)?,
                status: Status::read(&mut r)?,
            },
            PROGRESS => Self::Progress {
                done: r.u32()?,
                total: r.u32()?,
            },
            REFUSED => Self::Refused {
                why: *REFUSALS.get(usize::from(r.u8()?)).ok_or(WireError::Value)?,
                wait_ms: r.u32()?,
            },
            LOCK_SETTINGS => Self::LockSettings(LockPrefs::read(&mut r)?),
            STATUS => Self::Status(Status::read(&mut r)?),
            #[cfg(feature = "dev")]
            NOTE => Self::Note(r.text()?.to_owned()),
            _ => return Err(WireError::Kind),
        };
        r.end()?;
        Ok(message)
    }

    /// Цілий кадр.
    ///
    /// # Errors
    /// [`WireError::Length`] — вміст більший за ліміт виду.
    pub fn frame(&self) -> Result<Vec<u8>, WireError> {
        let mut body = Vec::new();
        let mut number = |n: u32| body.extend_from_slice(&n.to_le_bytes());
        match self {
            Self::Setup {
                min_chars,
                suggested,
                sizes,
            } => {
                number(*min_chars);
                number(*suggested);
                sizes.iter().copied().for_each(number);
            }
            Self::Locked { wait_ms } => number(*wait_ms),
            Self::Session {
                failed_before,
                erase_after_lost,
                lock,
                status,
            } => {
                number(*failed_before);
                body.push(u8::from(*erase_after_lost));
                body.extend(lock.bytes());
                body.extend(status.bytes());
            }
            Self::Progress { done, total } => {
                number(*done);
                number(*total);
            }
            Self::Refused { why, wait_ms } => {
                let code = REFUSALS.iter().position(|r| r == why);
                let code = code.and_then(|c| u8::try_from(c).ok());
                body.push(code.ok_or(WireError::Value)?);
                body.extend_from_slice(&wait_ms.to_le_bytes());
            }
            Self::LockSettings(prefs) => body.extend(prefs.bytes()),
            Self::Status(status) => body.extend(status.bytes()),
            #[cfg(feature = "dev")]
            Self::Note(text) => body.extend_from_slice(text.as_bytes()),
        }
        build(self.kind(), Self::limit(self.kind()), &[&body])
    }
}

fn build(kind: u16, limit: Option<usize>, parts: &[&[u8]]) -> Result<Vec<u8>, WireError> {
    let len = parts.iter().map(|p| p.len()).sum::<usize>();
    if limit.is_none_or(|limit| len > limit) {
        return Err(WireError::Length);
    }
    let len32 = u32::try_from(len).map_err(|_| WireError::Length)?;
    let mut out = Vec::with_capacity(HEADER_LEN.saturating_add(len));
    out.extend_from_slice(&len32.to_le_bytes());
    out.extend_from_slice(&kind.to_le_bytes());
    for part in parts {
        out.extend_from_slice(part);
    }
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests {
    use super::*;

    // Сусідні поля різні: переставлені місцями, вони не зійшлися б.
    const PREFS: LockPrefs = LockPrefs {
        strict: true,
        panic_erases: false,
        on_blur: true,
        idle_minutes: 15,
    };
    const WARNINGS: Status = Status {
        replaceable: true,
        weaker_memory: false,
        shared_parent: true,
        weaker_sandbox: false,
        lock_unseen: true,
        sleep_unheld: false,
    };

    fn to_core() -> Vec<ToCore<'static>> {
        vec![
            ToCore::Hello {
                build: 0x0102_0304_0506_0708,
            },
            ToCore::Create {
                gib: 4,
                password: "довгий пароль",
            },
            ToCore::Unlock { password: "" },
            ToCore::Lock,
            ToCore::Bye,
            ToCore::SetLock(PREFS),
            ToCore::Seen,
            ToCore::Active,
            ToCore::Blurred,
            #[cfg(feature = "dev")]
            ToCore::PutNote("нотатка"),
        ]
    }

    fn to_ui() -> Vec<ToUi> {
        let mut all = vec![
            ToUi::Setup {
                min_chars: 12,
                suggested: 4,
                sizes: vec![2, 4, 8],
            },
            ToUi::Locked { wait_ms: 30_000 },
            ToUi::Session {
                failed_before: 3,
                erase_after_lost: true,
                lock: PREFS,
                status: WARNINGS,
            },
            ToUi::LockSettings(PREFS),
            ToUi::Status(WARNINGS),
            ToUi::Progress { done: 1, total: 4 },
            #[cfg(feature = "dev")]
            ToUi::Note("нотатка".into()),
        ];
        all.extend(REFUSALS.map(|why| ToUi::Refused { why, wait_ms: 5 }));
        all
    }

    fn split(frame: &[u8]) -> (u16, &[u8]) {
        let len = u32::from_le_bytes(frame[..4].try_into().unwrap());
        let body = &frame[HEADER_LEN..];
        assert_eq!(usize::try_from(len).unwrap(), body.len());
        (u16::from_le_bytes([frame[4], frame[5]]), body)
    }

    #[test]
    fn messages_round_trip_and_stay_in_their_direction() {
        for message in to_core() {
            let frame = message.frame().unwrap();
            let (kind, body) = split(&frame);
            assert_eq!(ToCore::decode(kind, body), Ok(message));
            assert_eq!(ToUi::decode(kind, body), Err(WireError::Kind));
        }
        for message in to_ui() {
            let frame = message.frame().unwrap();
            let (kind, body) = split(&frame);
            assert_eq!(ToUi::decode(kind, body), Ok(message));
            assert_eq!(ToCore::decode(kind, body), Err(WireError::Kind));
        }
    }

    #[test]
    fn extra_missing_and_unknown_bytes_are_refused() {
        assert_eq!(ToCore::decode(LOCK, &[0]), Err(WireError::Length));
        assert_eq!(ToCore::decode(HELLO, &[0; 7]), Err(WireError::Length));
        assert_eq!(
            ToCore::decode(SET_LOCK, &[2, 0, 0, 5]),
            Err(WireError::Value)
        );
        assert_eq!(ToCore::decode(SET_LOCK, &[1, 0]), Err(WireError::Length));
        assert_eq!(ToCore::decode(UNLOCK, &[0xff]), Err(WireError::Text));
        assert_eq!(ToUi::decode(REFUSED, &[10; 5]), Err(WireError::Value));
        assert_eq!(ToUi::decode(SETUP, &[0; 9]), Err(WireError::Length));
    }

    #[test]
    fn long_text_is_refused_on_both_sides() {
        let long = "x".repeat(PASSWORD_MAX + 1);
        let message = ToCore::Unlock { password: &long };
        assert_eq!(message.frame(), Err(WireError::Length));
        let refused = ToCore::decode(UNLOCK, long.as_bytes());
        assert_eq!(refused, Err(WireError::Length));
    }

    #[test]
    fn debug_never_shows_the_password() {
        let message = ToCore::Unlock { password: "secret" };
        assert_eq!(format!("{message:?}"), "ToCore(0x3)");
    }

    /// Лише ці два види ядро кладе в заблоковану пам'ять.
    #[test]
    fn passwords_are_marked_secret() {
        for message in to_core() {
            let carries = matches!(message, ToCore::Create { .. } | ToCore::Unlock { .. });
            assert_eq!(ToCore::is_secret(message.kind()), carries);
        }
    }
}
