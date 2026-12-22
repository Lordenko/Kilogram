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

/// Номер телефону чи код входу: код буває й словом або фразою.
const LOGIN_TEXT_MAX: usize = 256;
/// Підказка сервера чи ім'я. Довші обрізає ядро.
pub const SHOWN_TEXT_MAX: usize = 512;
/// Найбільша сторона QR-коду, модулів: версія 10.
pub const QR_SIDE_MAX: u8 = 57;
const QR_BYTES_MAX: usize = (QR_SIDE_MAX as usize * QR_SIDE_MAX as usize).div_ceil(8);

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
const START_OVER: u16 = 10;
const PHONE: u16 = 0x10;
const QR: u16 = 0x11;
const CODE: u16 = 0x12;
const CLOUD_PASSWORD: u16 = 0x13;
const RESEND: u16 = 0x14;
const BACK: u16 = 0x15;
const LOG_OUT: u16 = 0x16;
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
const LINK: u16 = 0x110;
const LOGIN: u16 = 0x111;
const LOGIN_REFUSED: u16 = 0x112;
const ACCOUNT: u16 = 0x113;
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
    /// Стерти сховище, заголовок якого не читається ([`ToUi::Locked`]), і почати спочатку.
    StartOver,
    /// Увійти в Telegram за номером телефону.
    Phone(&'a str),
    /// Увійти QR-кодом.
    Qr,
    /// Код, який надіслав Telegram.
    Code(&'a str),
    /// Хмарний пароль (2FA).
    CloudPassword(&'a str),
    /// Надіслати код іншим способом.
    Resend,
    /// Назад до номера телефону.
    Back,
    /// Вийти з акаунта Telegram.
    LogOut,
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
    /// Файлова система пише змінене в нове місце: стирання лишає старі копії (`AUDIT.md` D62).
    pub keeps_old: bool,
}

/// Стан зв'язку з Telegram.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Link {
    /// Немає й не пробуємо.
    #[default]
    Off,
    /// З'єднуємось.
    Connecting,
    /// Є.
    Online,
}

const LINKS: [Link; 3] = [Link::Off, Link::Connecting, Link::Online];

/// Звідки людині взяти код.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeVia {
    /// Повідомлення в Telegram на іншому пристрої.
    App,
    /// SMS.
    Sms,
    /// Телефонний дзвінок: код продиктують.
    Call,
    /// Пропущений дзвінок: код — останні цифри номера, що починається з підказки.
    MissedCall,
    /// Пошта; підказка — адреса із зірочками.
    Email,
    /// Анонімний номер Fragment.
    Fragment,
    /// SMS зі словом чи фразою; підказка — початок.
    Words,
}

const CODE_VIAS: [CodeVia; 7] = [
    CodeVia::App,
    CodeVia::Sms,
    CodeVia::Call,
    CodeVia::MissedCall,
    CodeVia::Email,
    CodeVia::Fragment,
    CodeVia::Words,
];

/// Що вхід у Telegram питає зараз.
#[derive(Clone, PartialEq, Eq)]
pub enum LoginStep {
    /// Номер телефону чи QR-код.
    Phone,
    /// QR-код для телефону з Telegram. Він — ключ до входу, тож у журнал не йде.
    Qr {
        /// Сторона в модулях, не більше за [`QR_SIDE_MAX`].
        side: u8,
        /// Модулі рядками, від старшого біта; 1 — темний.
        modules: Vec<u8>,
    },
    /// Код.
    Code {
        /// Де його шукати.
        via: CodeVia,
        /// Скільки в ньому знаків; 0 — невідомо.
        digits: u8,
        /// Через скільки секунд можна просити інший спосіб; `u32::MAX` — не можна.
        resend_after: u32,
        /// Підказка способу.
        hint: String,
    },
    /// Хмарний пароль.
    Password {
        /// Підказка, яку лишив власник акаунта.
        hint: String,
    },
}

/// Чому крок входу не вдався.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoginRefusal {
    /// Номер телефону з помилкою.
    Phone,
    /// Номер заблоковано в Telegram.
    Banned,
    /// Код не той.
    Code,
    /// Код застарів: починати з номера.
    CodeExpired,
    /// Хмарний пароль не той.
    Password,
    /// Забагато спроб: чекати.
    TooMany,
    /// Акаунта з таким номером немає: створюють його в офіційному застосунку.
    NoAccount,
    /// Telegram вимагає кроку, який є лише в офіційному застосунку.
    OfficialOnly,
    /// Сервер не відповідає.
    Offline,
    /// Сесію завершено: з іншого пристрою чи самим Telegram.
    SignedOut,
    /// Збірка без `api_id`.
    NoApiId,
    /// Інше.
    Failed,
}

const LOGIN_REFUSALS: [LoginRefusal; 12] = [
    LoginRefusal::Phone,
    LoginRefusal::Banned,
    LoginRefusal::Code,
    LoginRefusal::CodeExpired,
    LoginRefusal::Password,
    LoginRefusal::TooMany,
    LoginRefusal::NoAccount,
    LoginRefusal::OfficialOnly,
    LoginRefusal::Offline,
    LoginRefusal::SignedOut,
    LoginRefusal::NoApiId,
    LoginRefusal::Failed,
];

/// Місце значення в переліку — його код на дроті.
fn code<T: PartialEq>(all: &[T], one: &T) -> Result<u8, WireError> {
    let place = all.iter().position(|x| x == one);
    place
        .and_then(|n| u8::try_from(n).ok())
        .ok_or(WireError::Value)
}

fn by_code<T: Copy>(all: &[T], code: u8) -> Result<T, WireError> {
    all.get(usize::from(code)).copied().ok_or(WireError::Value)
}

impl LoginStep {
    const MAX: usize = 8 + if SHOWN_TEXT_MAX > QR_BYTES_MAX {
        SHOWN_TEXT_MAX
    } else {
        QR_BYTES_MAX
    };

    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(match r.u8()? {
            0 => Self::Phone,
            1 => {
                let side = r.u8()?;
                let modules = r.rest();
                let fits = (1..=QR_SIDE_MAX).contains(&side)
                    && modules.len() == usize::from(side).pow(2).div_ceil(8);
                if !fits {
                    return Err(WireError::Value);
                }
                Self::Qr {
                    side,
                    modules: modules.to_vec(),
                }
            }
            2 => Self::Code {
                via: by_code(&CODE_VIAS, r.u8()?)?,
                digits: r.u8()?,
                resend_after: r.u32()?,
                hint: r.text()?.to_owned(),
            },
            3 => Self::Password {
                hint: r.text()?.to_owned(),
            },
            _ => return Err(WireError::Value),
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::Phone => body.push(0),
            Self::Qr { side, modules } => {
                body.extend([1, *side]);
                body.extend(modules);
            }
            Self::Code {
                via,
                digits,
                resend_after,
                hint,
            } => {
                body.extend([2, code(&CODE_VIAS, via)?, *digits]);
                body.extend(resend_after.to_le_bytes());
                body.extend(hint.as_bytes());
            }
            Self::Password { hint } => {
                body.push(3);
                body.extend(hint.as_bytes());
            }
        }
        Ok(())
    }
}

impl Status {
    const LEN: usize = 7;

    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            replaceable: r.bool()?,
            weaker_memory: r.bool()?,
            shared_parent: r.bool()?,
            weaker_sandbox: r.bool()?,
            lock_unseen: r.bool()?,
            sleep_unheld: r.bool()?,
            keeps_old: r.bool()?,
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
            self.keeps_old,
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
        /// Стирання перед цим не затерло старого заголовка (`AUDIT.md` D62).
        header_left: bool,
        /// Розміри на вибір, ГіБ.
        sizes: Vec<u32>,
    },
    /// Екран блокування.
    Locked {
        /// Скільки чекати до наступної спроби.
        wait_ms: u32,
        /// Заголовок не читається: пароля не перевірити вже ніколи, лише почати спочатку.
        dead: bool,
        /// Стерти все щойно не вдалося (`AUDIT.md` D62).
        not_erased: bool,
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
    /// Зв'язок із Telegram.
    Link(Link),
    /// Акаунта немає: що ввести. Новий крок скасовує попередню відмову.
    Login(LoginStep),
    /// Введене не підійшло; крок лишається тим самим.
    LoginRefused {
        /// Причина.
        why: LoginRefusal,
        /// Скільки секунд чекати; 0 — не треба.
        wait: u32,
    },
    /// Вхід є; ім'я власника акаунта.
    Account(String),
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
            Self::StartOver => START_OVER,
            Self::Phone(_) => PHONE,
            Self::Qr => QR,
            Self::Code(_) => CODE,
            Self::CloudPassword(_) => CLOUD_PASSWORD,
            Self::Resend => RESEND,
            Self::Back => BACK,
            Self::LogOut => LOG_OUT,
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
            UNLOCK | CLOUD_PASSWORD => Some(PASSWORD_MAX),
            PHONE | CODE => Some(LOGIN_TEXT_MAX),
            LOCK | BYE | SEEN | ACTIVE | BLURRED | START_OVER | QR | RESEND | BACK | LOG_OUT => {
                Some(0)
            }
            SET_LOCK => Some(LockPrefs::LEN),
            #[cfg(feature = "dev")]
            PUT_NOTE => Some(NOTE_MAX),
            _ => None,
        }
    }

    /// Чи є в тілі цього виду пароль: таке тіло — лише в заблоковану пам'ять.
    #[must_use]
    pub const fn is_secret(kind: u16) -> bool {
        matches!(kind, CREATE | UNLOCK | CLOUD_PASSWORD)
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
            START_OVER => Self::StartOver,
            PHONE => Self::Phone(r.text()?),
            QR => Self::Qr,
            CODE => Self::Code(r.text()?),
            CLOUD_PASSWORD => Self::CloudPassword(r.text()?),
            RESEND => Self::Resend,
            BACK => Self::Back,
            LOG_OUT => Self::LogOut,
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
            Self::Phone(text) | Self::Code(text) | Self::CloudPassword(text) => ([0; 8], text),
            Self::SetLock(prefs) => {
                let [a, b, c, d] = prefs.bytes();
                ([a, b, c, d, 0, 0, 0, 0], "")
            }
            Self::Lock
            | Self::Bye
            | Self::Seen
            | Self::Active
            | Self::Blurred
            | Self::StartOver
            | Self::Qr
            | Self::Resend
            | Self::Back
            | Self::LogOut => ([0; 8], ""),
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
            Self::Link(_) => LINK,
            Self::Login(_) => LOGIN,
            Self::LoginRefused { .. } => LOGIN_REFUSED,
            Self::Account(_) => ACCOUNT,
            #[cfg(feature = "dev")]
            Self::Note(_) => NOTE,
        }
    }

    /// Ліміт тіла виду.
    #[must_use]
    pub const fn limit(kind: u16) -> Option<usize> {
        match kind {
            SETUP => Some(9 + 4 * SIZES_MAX),
            LOCKED => Some(6),
            SESSION => Some(5 + LockPrefs::LEN + Status::LEN),
            PROGRESS => Some(8),
            REFUSED => Some(5),
            LOCK_SETTINGS => Some(LockPrefs::LEN),
            STATUS => Some(Status::LEN),
            LINK => Some(1),
            LOGIN => Some(LoginStep::MAX),
            LOGIN_REFUSED => Some(5),
            ACCOUNT => Some(SHOWN_TEXT_MAX),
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
                header_left: r.bool()?,
                sizes: r.numbers()?,
            },
            LOCKED => Self::Locked {
                wait_ms: r.u32()?,
                dead: r.bool()?,
                not_erased: r.bool()?,
            },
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
                why: by_code(&REFUSALS, r.u8()?)?,
                wait_ms: r.u32()?,
            },
            LOCK_SETTINGS => Self::LockSettings(LockPrefs::read(&mut r)?),
            STATUS => Self::Status(Status::read(&mut r)?),
            LINK => Self::Link(by_code(&LINKS, r.u8()?)?),
            LOGIN => Self::Login(LoginStep::read(&mut r)?),
            LOGIN_REFUSED => Self::LoginRefused {
                why: by_code(&LOGIN_REFUSALS, r.u8()?)?,
                wait: r.u32()?,
            },
            ACCOUNT => Self::Account(r.text()?.to_owned()),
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
                header_left,
                sizes,
            } => {
                number(*min_chars);
                number(*suggested);
                body.push(u8::from(*header_left));
                body.extend(sizes.iter().flat_map(|n| n.to_le_bytes()));
            }
            Self::Locked {
                wait_ms,
                dead,
                not_erased,
            } => {
                number(*wait_ms);
                body.extend([*dead, *not_erased].map(u8::from));
            }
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
                body.push(code(&REFUSALS, why)?);
                body.extend_from_slice(&wait_ms.to_le_bytes());
            }
            Self::LockSettings(prefs) => body.extend(prefs.bytes()),
            Self::Status(status) => body.extend(status.bytes()),
            Self::Link(link) => body.push(code(&LINKS, link)?),
            Self::Login(step) => step.write(&mut body)?,
            Self::LoginRefused { why, wait } => {
                body.push(code(&LOGIN_REFUSALS, why)?);
                body.extend_from_slice(&wait.to_le_bytes());
            }
            Self::Account(name) => body.extend_from_slice(name.as_bytes()),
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
        keeps_old: true,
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
            ToCore::StartOver,
            ToCore::Phone("+380000000000"),
            ToCore::Qr,
            ToCore::Code("12345"),
            ToCore::CloudPassword("хмарний"),
            ToCore::Resend,
            ToCore::Back,
            ToCore::LogOut,
            #[cfg(feature = "dev")]
            ToCore::PutNote("нотатка"),
        ]
    }

    fn to_ui() -> Vec<ToUi> {
        let mut all = vec![
            ToUi::Setup {
                min_chars: 12,
                suggested: 4,
                header_left: true,
                sizes: vec![2, 4, 8],
            },
            ToUi::Locked {
                wait_ms: 30_000,
                dead: true,
                not_erased: false,
            },
            ToUi::Login(LoginStep::Phone),
            ToUi::Login(LoginStep::Qr {
                side: 21,
                modules: vec![0xa5; 56],
            }),
            ToUi::Login(LoginStep::Password {
                hint: "підказка".into(),
            }),
            ToUi::Account("Ім'я".into()),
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
        all.extend(LINKS.map(ToUi::Link));
        all.extend(LOGIN_REFUSALS.map(|why| ToUi::LoginRefused { why, wait: 7 }));
        all.extend(CODE_VIAS.map(|via| {
            ToUi::Login(LoginStep::Code {
                via,
                digits: 5,
                resend_after: 60,
                hint: "a***@b".into(),
            })
        }));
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
        assert_eq!(ToUi::decode(SETUP, &[0; 10]), Err(WireError::Length));
        // Сторона QR-коду й кількість модулів мусять збігатись: інакше їх малював би UI.
        assert_eq!(ToUi::decode(LOGIN, &[1, 21, 0]), Err(WireError::Value));
        assert_eq!(ToUi::decode(LOGIN, &[1, 0]), Err(WireError::Value));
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

    /// Лише ці види ядро кладе в заблоковану пам'ять.
    #[test]
    fn passwords_are_marked_secret() {
        for message in to_core() {
            let carries = matches!(
                message,
                ToCore::Create { .. } | ToCore::Unlock { .. } | ToCore::CloudPassword(_)
            );
            assert_eq!(ToCore::is_secret(message.kind()), carries);
        }
    }
}
