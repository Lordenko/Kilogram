//! Що перетинає межу ядро ↔ UI: лише показуване й дії користувача (інваріант 17). Ні виду
//! профілю, ні ознаки примусу тут немає й бути не може (інваріант 6, `AUDIT.md` S20).

use std::fmt;

use crate::actions::{ActAsk, ActNews, ReplyTo};
use crate::calls::{CallAsk, CallNews};
use crate::chats::{
    self, ChatInfo, ChatList, ChatRefusal, ChatView, History, MESSAGE_MAX, Message,
};
use crate::duty::{DutyAsk, DutyNews};
use crate::files::{FileAsk, FileNews};
use crate::frame::{HEADER_LEN, MAX_BODY};
use crate::guard::{GuardAsk, GuardNews, TWO_PASSWORDS_MAX};
use crate::look::{LookAsk, LookNews};
use crate::marks::{MARKS_BYTES_MAX, unpack};
use crate::panel::{PanelAsk, PanelNews};
use crate::play::{PlayAsk, PlayNews};
use crate::reach::{ReachAsk, ReachNews};
use crate::scene::{SceneAsk, SceneNews};
use crate::studio::{StudioAsk, StudioNews};
use crate::system::{SystemAsk, SystemNews};
use crate::talk::{TalkAsk, TalkNews};
use crate::warm::{WarmAsk, WarmNews};
use crate::wire::{Reader, WireError, by_code, code, put_bytes};

/// Пароль, як його ввели: до нормалізації символ може займати більше, ніж після.
pub const PASSWORD_MAX: usize = 4096;

/// Найбільше тіло з паролем: на стільки ядро має заблоковану пам'ять.
pub const SECRET_BODY_MAX: usize = TWO_PASSWORDS_MAX;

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
const FOCUSED: u16 = 11;
const FILMING: u16 = 12;
const PHONE: u16 = 0x10;
const QR: u16 = 0x11;
const CODE: u16 = 0x12;
const CLOUD_PASSWORD: u16 = 0x13;
const RESEND: u16 = 0x14;
const BACK: u16 = 0x15;
const LOG_OUT: u16 = 0x16;
const CHATS: u16 = 0x20;
const OPEN_CHAT: u16 = 0x21;
const CLOSE_CHAT: u16 = 0x22;
const PAGE: u16 = 0x23;
const SEND: u16 = 0x24;
const EDIT: u16 = 0x25;
const DELETE: u16 = 0x26;
const RETRY: u16 = 0x27;
const READ: u16 = 0x28;
const TYPING: u16 = 0x29;
const START_SECRET: u16 = 0x2a;
const ACCEPT_SECRET: u16 = 0x2b;
const CLOSE_SECRET: u16 = 0x2c;
const SECRET_TIMER: u16 = 0x2d;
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
const CHAT_LIST: u16 = 0x120;
const CHAT: u16 = 0x121;
const HISTORY: u16 = 0x122;
const MESSAGES: u16 = 0x123;
const GONE: u16 = 0x124;
const CHAT_REFUSED: u16 = 0x125;
const SECRET_READY: u16 = 0x126;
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
        /// Прив'язати до чипа цього пристрою.
        bind: bool,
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
    /// Вікно живе, і людина в ньому є, хоч клавіш і не чіпає: показує розмову зі своєю камерою чи
    /// грає відео або голосове. Чи це справді так, ядро знає саме.
    Filming,
    /// До вікна повернувся фокус. Рух миші над чужим вікном — теж [`Active`](Self::Active), а це —
    /// ні.
    Focused,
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
    /// Яке вікно списку чатів видно. Відповідь — [`ToUi::Chats`], і далі щоразу, як воно
    /// зміниться.
    Chats {
        /// Котра частина списку.
        view: ChatView,
        /// Номер першого рядка.
        first: u32,
        /// Скільки рядків.
        count: u16,
    },
    /// Відкрити чат. Відповідь — [`ToUi::Chat`] і [`ToUi::History`].
    OpenChat {
        /// Чат.
        chat: i64,
        /// Біля якого повідомлення; 0 — з кінця.
        at: i64,
    },
    /// Чат закрито: нових повідомлень більше не слати.
    CloseChat,
    /// Наступна частина історії відкритого чату. Відповідь — [`ToUi::History`].
    Page {
        /// Чат.
        chat: i64,
        /// Крайнє повідомлення вікна.
        from: i64,
        /// Новіші за нього, а не старіші.
        newer: bool,
    },
    /// Надіслати текст. Відповідь — [`ToUi::Messages`] з новим повідомленням.
    Send {
        /// Чат.
        chat: i64,
        /// Тема; 0 — без теми.
        topic: i32,
        /// На що відповідь.
        reply: ReplyTo,
        /// Без звуку в тих, хто одержить.
        quiet: bool,
        /// Оформлення: байти [`pack`](crate::pack).
        marks: &'a [u8],
        /// Текст.
        text: &'a str,
    },
    /// Замінити текст свого повідомлення.
    Edit {
        /// Чат.
        chat: i64,
        /// Повідомлення.
        id: i64,
        /// Його оформлення: байти [`pack`](crate::pack).
        marks: &'a [u8],
        /// Новий текст.
        text: &'a str,
    },
    /// Видалити повідомлення чи прибрати ненадіслане.
    Delete {
        /// Чат.
        chat: i64,
        /// Повідомлення.
        id: i64,
        /// В усіх, а не лише в себе.
        for_all: bool,
    },
    /// Надіслати ще раз те, у чому сервер відмовив.
    Retry {
        /// Чат.
        chat: i64,
        /// Повідомлення.
        id: i64,
    },
    /// Повідомлення до цього показано.
    Read {
        /// Чат.
        chat: i64,
        /// Повідомлення.
        id: i64,
    },
    /// Людина набирає текст.
    Typing {
        /// Чат.
        chat: i64,
    },
    /// Почати секретний чат. Відповідь — [`ToUi::SecretReady`].
    StartSecret {
        /// З ким: номер звичайного чату з людиною.
        chat: i64,
    },
    /// Прийняти запрошення в секретний чат.
    AcceptSecret {
        /// Секретний чат.
        chat: i64,
    },
    /// Закрити секретний чат назавжди чи відхилити запрошення.
    CloseSecret {
        /// Секретний чат.
        chat: i64,
        /// Прибрати й історію.
        forget: bool,
        /// І в співрозмовника теж.
        for_all: bool,
    },
    /// Скільки живуть нові повідомлення секретного чату.
    SecretTimer {
        /// Секретний чат.
        chat: i64,
        /// Секунд після прочитання; 0 — завжди.
        seconds: u32,
    },
    /// Про фото й файли.
    File(FileAsk<'a>),
    /// Про дзвінок.
    Call(CallAsk),
    /// Про теми, папки, закріплення, пересилання й чернетки.
    Talk(TalkAsk<'a>),
    /// Про реакції, опитування, відкладене, рекламу, картку чату й посилання.
    Duty(DutyAsk<'a>),
    /// Про паролі, інші профілі й пристрої.
    Guard(GuardAsk<'a>),
    /// Про проксі й сповіщення.
    System(SystemAsk<'a>),
    /// Голосові й відеостікери.
    Play(PlayAsk),
    /// Вигляд.
    Look(LookAsk<'a>),
    /// Повернення в чат.
    Warm(WarmAsk),
    /// Про дії над чатами й повідомленнями.
    Act(ActAsk<'a>),
    /// Панель стікерів, перетягнуте й вставлене.
    Panel(PanelAsk<'a>),
    /// Автозавантаження за видом чату, обрізання відео, кружечок і музика.
    Studio(StudioAsk),
    /// Вигляд чату й рух.
    Scene(SceneAsk<'a>),
    /// Кнопки ботів, картки посилань, місця, контакти, коментарі.
    Reach(ReachAsk<'a>),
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
    /// Чип, до якого прив'язане сховище, не відповідає.
    Chip,
    /// Чип є, а ключа цього сховища в ньому немає: далі — лише почати спочатку.
    ChipGone,
    /// У чипі немає місця.
    ChipFull,
    /// Інше: подробиці — лише в коді помилки ядра.
    Failed,
}

const REFUSALS: [Refusal; 13] = [
    Refusal::WrongPassword,
    Refusal::TooEarly,
    Refusal::TooShort,
    Refusal::TooLong,
    Refusal::Forbidden,
    Refusal::Damaged,
    Refusal::Newer,
    Refusal::RolledBack,
    Refusal::NoSpace,
    Refusal::Chip,
    Refusal::ChipGone,
    Refusal::ChipFull,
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
    /// Стерте в секретних чатах може відкрити той, хто знає пароль і має стару копію диска: чипа,
    /// який забув би ключ, немає або він мовчить (інваріант 16, `AUDIT.md` D12).
    pub soft_erase: bool,
    /// Секретні чати втрачено: чип забув їхній ключ — його очистили чи замінили.
    pub secrets_lost: bool,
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
    const LEN: usize = 9;

    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            replaceable: r.bool()?,
            weaker_memory: r.bool()?,
            shared_parent: r.bool()?,
            weaker_sandbox: r.bool()?,
            lock_unseen: r.bool()?,
            sleep_unheld: r.bool()?,
            keeps_old: r.bool()?,
            soft_erase: r.bool()?,
            secrets_lost: r.bool()?,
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
            self.soft_erase,
            self.secrets_lost,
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
        /// Найменша довжина нового пароля.
        min_chars: u32,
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
    /// Вікно списку чатів.
    Chats(ChatList),
    /// Шапка відкритого чату: одразу після відкриття й коли змінилась.
    Chat(ChatInfo),
    /// Частина історії відкритого чату.
    History(History),
    /// Нові чи змінені повідомлення відкритого чату.
    Messages {
        /// Чат.
        chat: i64,
        /// Тема; 0 — без теми.
        topic: i32,
        /// Повідомлення.
        messages: Vec<Message>,
    },
    /// Повідомлень більше немає.
    Gone {
        /// Чат.
        chat: i64,
        /// Які саме.
        ids: Vec<i64>,
    },
    /// Дія в чаті не вдалась.
    ChatRefused {
        /// Чат.
        chat: i64,
        /// Причина.
        why: ChatRefusal,
        /// Скільки секунд чекати; 0 — не треба.
        wait: u32,
        /// Повідомлення, якого не вдалось змінити: набране ще є в UI. 0 — відмова про інше.
        edit: i64,
    },
    /// Секретний чат створено, тепер черга співрозмовника.
    SecretReady {
        /// З ким: чат, з якого його почали.
        with: i64,
        /// Секретний чат.
        chat: i64,
    },
    /// Про фото й файли.
    File(FileNews),
    /// Про дзвінок.
    Call(CallNews),
    /// Про теми, папки, закріплення, чернетки й «набирає».
    Talk(TalkNews),
    /// Про реакції, опитування, відкладене, рекламу, картку чату й посилання.
    Duty(DutyNews),
    /// Про паролі, інші профілі й пристрої.
    Guard(GuardNews),
    /// Про проксі й сповіщення.
    System(SystemNews),
    /// Голосові й відеостікери.
    Play(PlayNews),
    /// Вигляд.
    Look(LookNews),
    /// Повернення в чат.
    Warm(WarmNews),
    /// Про дії над чатами й повідомленнями.
    Act(ActNews),
    /// Панель стікерів, перетягнуте й вставлене.
    Panel(PanelNews),
    /// Автозавантаження за видом чату, обрізання відео, кружечок і музика.
    Studio(StudioNews),
    /// Вигляд чату й рух.
    Scene(SceneNews),
    /// Клавіатура й команди ботів, відповіді на кнопки.
    Reach(ReachNews),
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
            Self::Filming => FILMING,
            Self::Blurred => BLURRED,
            Self::Focused => FOCUSED,
            Self::StartOver => START_OVER,
            Self::Phone(_) => PHONE,
            Self::Qr => QR,
            Self::Code(_) => CODE,
            Self::CloudPassword(_) => CLOUD_PASSWORD,
            Self::Resend => RESEND,
            Self::Back => BACK,
            Self::LogOut => LOG_OUT,
            Self::Chats { .. } => CHATS,
            Self::OpenChat { .. } => OPEN_CHAT,
            Self::CloseChat => CLOSE_CHAT,
            Self::Page { .. } => PAGE,
            Self::Send { .. } => SEND,
            Self::Edit { .. } => EDIT,
            Self::Delete { .. } => DELETE,
            Self::Retry { .. } => RETRY,
            Self::Read { .. } => READ,
            Self::Typing { .. } => TYPING,
            Self::StartSecret { .. } => START_SECRET,
            Self::AcceptSecret { .. } => ACCEPT_SECRET,
            Self::CloseSecret { .. } => CLOSE_SECRET,
            Self::SecretTimer { .. } => SECRET_TIMER,
            Self::File(ask) => ask.kind(),
            Self::Call(ask) => ask.kind(),
            Self::Talk(ask) => ask.kind(),
            Self::Duty(ask) => ask.kind(),
            Self::Guard(ask) => ask.kind(),
            Self::System(ask) => ask.kind(),
            Self::Play(ask) => ask.kind(),
            Self::Look(ask) => ask.kind(),
            Self::Warm(ask) => ask.kind(),
            Self::Act(ask) => ask.kind(),
            Self::Panel(ask) => ask.kind(),
            Self::Studio(ask) => ask.kind(),
            Self::Scene(ask) => ask.kind(),
            Self::Reach(ask) => ask.kind(),
            #[cfg(feature = "dev")]
            Self::PutNote(_) => PUT_NOTE,
        }
    }

    /// Ліміт тіла виду.
    #[must_use]
    pub const fn limit(kind: u16) -> Option<usize> {
        match kind {
            HELLO => Some(8),
            CREATE => Some(4 + PASSWORD_MAX),
            UNLOCK | CLOUD_PASSWORD => Some(PASSWORD_MAX),
            PHONE | CODE => Some(LOGIN_TEXT_MAX),
            LOCK | BYE | SEEN | ACTIVE | FILMING | BLURRED | FOCUSED | START_OVER | QR | RESEND
            | BACK | LOG_OUT | CLOSE_CHAT => Some(0),
            CHATS => Some(6 + ChatView::LEN),
            TYPING | START_SECRET | ACCEPT_SECRET => Some(8),
            CLOSE_SECRET => Some(10),
            SECRET_TIMER => Some(12),
            OPEN_CHAT | RETRY | READ => Some(16),
            PAGE | DELETE => Some(17),
            SEND => Some(12 + ReplyTo::LEN + 1 + 2 + MARKS_BYTES_MAX + MESSAGE_MAX),
            EDIT => Some(16 + 2 + MARKS_BYTES_MAX + MESSAGE_MAX),
            SET_LOCK => Some(LockPrefs::LEN),
            #[cfg(feature = "dev")]
            PUT_NOTE => Some(NOTE_MAX),
            0x40..=0x4f => CallAsk::limit(kind),
            0x50..=0x59 => TalkAsk::limit(kind),
            0x5a..=0x5f => DutyAsk::limit(kind),
            0x77 | 0x79 | 0x7c => SystemAsk::limit(kind),
            0x70..=0x7e => GuardAsk::limit(kind),
            0x65..=0x6f => PlayAsk::limit(kind),
            0x80..=0x8f => LookAsk::limit(kind),
            0xc0..=0xc9 => PanelAsk::limit(kind),
            0xca..=0xcf => StudioAsk::limit(kind),
            0x90..=0x9f => SceneAsk::limit(kind),
            0xb0..=0xbf => ReachAsk::limit(kind),
            0xe0..=0xef => WarmAsk::limit(kind),
            0xa0..=0xaf => ActAsk::limit(kind),
            _ => FileAsk::limit(kind),
        }
    }

    /// Чи є в тілі цього виду пароль: таке тіло — лише в заблоковану пам'ять.
    #[must_use]
    pub const fn is_secret(kind: u16) -> bool {
        matches!(kind, CREATE | UNLOCK | CLOUD_PASSWORD) || GuardAsk::is_secret(kind)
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
                bind: r.bool()?,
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
            FILMING => Self::Filming,
            BLURRED => Self::Blurred,
            FOCUSED => Self::Focused,
            START_OVER => Self::StartOver,
            PHONE => Self::Phone(r.text()?),
            QR => Self::Qr,
            CODE => Self::Code(r.text()?),
            CLOUD_PASSWORD => Self::CloudPassword(r.text()?),
            RESEND => Self::Resend,
            BACK => Self::Back,
            LOG_OUT => Self::LogOut,
            CHATS => Self::Chats {
                view: ChatView::read(&mut r)?,
                first: r.u32()?,
                count: r.u16()?,
            },
            OPEN_CHAT => Self::OpenChat {
                chat: r.i64()?,
                at: r.i64()?,
            },
            CLOSE_CHAT => Self::CloseChat,
            PAGE => Self::Page {
                chat: r.i64()?,
                from: r.i64()?,
                newer: r.bool()?,
            },
            SEND => {
                let (chat, topic, reply) = (r.i64()?, r.i32()?, ReplyTo::read(&mut r)?);
                let quiet = r.bool()?;
                let (marks, text) = marked(&mut r)?;
                Self::Send {
                    chat,
                    topic,
                    reply,
                    quiet,
                    marks,
                    text,
                }
            }
            EDIT => {
                let (chat, id) = (r.i64()?, r.i64()?);
                let (marks, text) = marked(&mut r)?;
                Self::Edit {
                    chat,
                    id,
                    marks,
                    text,
                }
            }
            DELETE => Self::Delete {
                chat: r.i64()?,
                id: r.i64()?,
                for_all: r.bool()?,
            },
            RETRY => Self::Retry {
                chat: r.i64()?,
                id: r.i64()?,
            },
            READ => Self::Read {
                chat: r.i64()?,
                id: r.i64()?,
            },
            TYPING => Self::Typing { chat: r.i64()? },
            START_SECRET => Self::StartSecret { chat: r.i64()? },
            ACCEPT_SECRET => Self::AcceptSecret { chat: r.i64()? },
            CLOSE_SECRET => Self::CloseSecret {
                chat: r.i64()?,
                forget: r.bool()?,
                for_all: r.bool()?,
            },
            SECRET_TIMER => Self::SecretTimer {
                chat: r.i64()?,
                seconds: r.u32()?,
            },
            #[cfg(feature = "dev")]
            PUT_NOTE => Self::PutNote(r.text()?),
            0x40..=0x4f => Self::Call(CallAsk::read(kind, &mut r)?),
            0x50..=0x59 => Self::Talk(TalkAsk::read(kind, &mut r)?),
            0x5a..=0x5f => Self::Duty(DutyAsk::read(kind, &mut r)?),
            0x77 | 0x79 | 0x7c => Self::System(SystemAsk::read(kind, &mut r)?),
            0x70..=0x7e => Self::Guard(GuardAsk::read(kind, &mut r)?),
            0x65..=0x6f => Self::Play(PlayAsk::read(kind, &mut r)?),
            0x80..=0x8f => Self::Look(LookAsk::read(kind, &mut r)?),
            0xc0..=0xc9 => Self::Panel(PanelAsk::read(kind, &mut r)?),
            0xca..=0xcf => Self::Studio(StudioAsk::read(kind, &mut r)?),
            0x90..=0x9f => Self::Scene(SceneAsk::read(kind, &mut r)?),
            0xb0..=0xbf => Self::Reach(ReachAsk::read(kind, &mut r)?),
            0xe0..=0xef => Self::Warm(WarmAsk::read(kind, &mut r)?),
            0xa0..=0xaf => Self::Act(ActAsk::read(kind, &mut r)?),
            _ => Self::File(FileAsk::read(kind, &mut r)?),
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
        // Пароль — лише в `text`: він іде в кадр один раз, просто з рядка викликача.
        let mut head = Vec::new();
        let mut number = |n: i64| head.extend(n.to_le_bytes());
        let text = match *self {
            Self::Hello { build } => {
                head.extend(build.to_le_bytes());
                ""
            }
            Self::Create {
                gib,
                bind,
                password,
            } => {
                head.extend(gib.to_le_bytes());
                head.push(bind.into());
                password
            }
            Self::Unlock { password: text }
            | Self::Phone(text)
            | Self::Code(text)
            | Self::CloudPassword(text) => text,
            Self::SetLock(prefs) => {
                head.extend(prefs.bytes());
                ""
            }
            Self::Lock
            | Self::Bye
            | Self::Seen
            | Self::Active
            | Self::Filming
            | Self::Blurred
            | Self::Focused
            | Self::StartOver
            | Self::Qr
            | Self::Resend
            | Self::Back
            | Self::LogOut
            | Self::CloseChat => "",
            Self::Chats { view, first, count } => {
                view.write(&mut head);
                head.extend(first.to_le_bytes());
                head.extend(count.to_le_bytes());
                ""
            }
            Self::OpenChat { chat, at: id }
            | Self::Retry { chat, id }
            | Self::Read { chat, id } => {
                number(chat);
                number(id);
                ""
            }
            Self::Page {
                chat,
                from: id,
                newer: flag,
            }
            | Self::Delete {
                chat,
                id,
                for_all: flag,
            } => {
                number(chat);
                number(id);
                head.push(flag.into());
                ""
            }
            Self::Send {
                chat,
                topic,
                reply,
                quiet,
                marks,
                text,
            } => {
                unpack(text, marks)?;
                head.extend(chat.to_le_bytes());
                head.extend(topic.to_le_bytes());
                reply.write(&mut head)?;
                head.push(quiet.into());
                put_bytes(&mut head, marks, MARKS_BYTES_MAX)?;
                text
            }
            Self::Edit {
                chat,
                id,
                marks,
                text,
            } => {
                unpack(text, marks)?;
                number(chat);
                number(id);
                put_bytes(&mut head, marks, MARKS_BYTES_MAX)?;
                text
            }
            Self::Typing { chat } | Self::StartSecret { chat } | Self::AcceptSecret { chat } => {
                number(chat);
                ""
            }
            Self::CloseSecret {
                chat,
                forget,
                for_all,
            } => {
                number(chat);
                head.extend([forget, for_all].map(u8::from));
                ""
            }
            Self::SecretTimer { chat, seconds } => {
                number(chat);
                head.extend(seconds.to_le_bytes());
                ""
            }
            Self::File(ask) => {
                let (head, tail) = ask.write()?;
                return build(ask.kind(), Self::limit(ask.kind()), &[&head, tail]);
            }
            Self::Play(ask) => {
                ask.write(&mut head)?;
                ""
            }
            Self::Call(ask) => {
                ask.write(&mut head);
                ""
            }
            Self::Talk(ask) => {
                ask.write(&mut head)?;
                ""
            }
            Self::Duty(ask) => {
                ask.write(&mut head)?;
                ""
            }
            Self::Guard(ask) => {
                let (head, [first, second]) = ask.write()?;
                let parts = [&head, first.as_bytes(), second.as_bytes()];
                return build(ask.kind(), Self::limit(ask.kind()), &parts);
            }
            Self::System(ask) => ask.write(&mut head)?,
            Self::Warm(ask) => {
                ask.write(&mut head)?;
                ""
            }
            Self::Act(ask) => {
                ask.write(&mut head)?;
                ""
            }
            Self::Panel(ask) => {
                ask.write(&mut head)?;
                ""
            }
            Self::Studio(ask) => {
                ask.write(&mut head);
                ""
            }
            Self::Scene(ask) => {
                ask.write(&mut head)?;
                ""
            }
            Self::Reach(ask) => {
                ask.write(&mut head)?;
                ""
            }
            Self::Look(ask) => {
                ask.write(&mut head)?;
                ""
            }
            #[cfg(feature = "dev")]
            Self::PutNote(text) => text,
        };
        build(
            self.kind(),
            Self::limit(self.kind()),
            &[&head, text.as_bytes()],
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
            Self::Chats(_) => CHAT_LIST,
            Self::Chat(_) => CHAT,
            Self::History(_) => HISTORY,
            Self::Messages { .. } => MESSAGES,
            Self::Gone { .. } => GONE,
            Self::ChatRefused { .. } => CHAT_REFUSED,
            Self::SecretReady { .. } => SECRET_READY,
            Self::File(news) => news.kind(),
            Self::Call(news) => news.kind(),
            Self::Talk(news) => news.kind(),
            Self::Duty(news) => news.kind(),
            Self::Guard(news) => news.kind(),
            Self::System(news) => news.kind(),
            Self::Play(news) => news.kind(),
            Self::Look(news) => news.kind(),
            Self::Warm(news) => news.kind(),
            Self::Act(news) => news.kind(),
            Self::Panel(news) => news.kind(),
            Self::Studio(news) => news.kind(),
            Self::Scene(news) => news.kind(),
            Self::Reach(news) => news.kind(),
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
            SESSION => Some(9 + LockPrefs::LEN + Status::LEN),
            PROGRESS => Some(8),
            REFUSED => Some(5),
            LOCK_SETTINGS => Some(LockPrefs::LEN),
            STATUS => Some(Status::LEN),
            LINK => Some(1),
            LOGIN => Some(LoginStep::MAX),
            LOGIN_REFUSED => Some(5),
            ACCOUNT => Some(SHOWN_TEXT_MAX),
            CHAT_LIST | HISTORY | MESSAGES | GONE => Some(MAX_BODY),
            CHAT => Some(ChatInfo::MAX),
            CHAT_REFUSED => Some(21),
            SECRET_READY => Some(16),
            #[cfg(feature = "dev")]
            NOTE => Some(NOTE_MAX),
            0x140..=0x14f => CallNews::limit(kind),
            0x150..=0x158 => TalkNews::limit(kind),
            0x159..=0x15f => DutyNews::limit(kind),
            0x17a..=0x17e | 0x1d0 => SystemNews::limit(kind),
            0x170..=0x179 => GuardNews::limit(kind),
            0x161..=0x16f => PlayNews::limit(kind),
            0x180..=0x18f => LookNews::limit(kind),
            0x1c0..=0x1c5 => PanelNews::limit(kind),
            0x1c6..=0x1cf => StudioNews::limit(kind),
            0x190..=0x19f => SceneNews::limit(kind),
            0x1b0..=0x1bf => ReachNews::limit(kind),
            0x1e0..=0x1ef => WarmNews::limit(kind),
            0x1a0..=0x1af => ActNews::limit(kind),
            _ => FileNews::limit(kind),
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
                min_chars: r.u32()?,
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
            CHAT_LIST => Self::Chats(ChatList::read(&mut r)?),
            CHAT => Self::Chat(ChatInfo::read(&mut r)?),
            HISTORY => Self::History(History::read(&mut r)?),
            MESSAGES => Self::Messages {
                chat: r.i64()?,
                topic: r.i32()?,
                messages: chats::read_messages(&mut r)?,
            },
            GONE => Self::Gone {
                chat: r.i64()?,
                ids: chats::read_numbers(&mut r)?,
            },
            CHAT_REFUSED => Self::ChatRefused {
                chat: r.i64()?,
                why: ChatRefusal::read(&mut r)?,
                wait: r.u32()?,
                edit: r.i64()?,
            },
            SECRET_READY => Self::SecretReady {
                with: r.i64()?,
                chat: r.i64()?,
            },
            #[cfg(feature = "dev")]
            NOTE => Self::Note(r.text()?.to_owned()),
            0x140..=0x14f => Self::Call(CallNews::read(kind, &mut r)?),
            0x150..=0x158 => Self::Talk(TalkNews::read(kind, &mut r)?),
            0x159..=0x15f => Self::Duty(DutyNews::read(kind, &mut r)?),
            0x17a..=0x17e | 0x1d0 => Self::System(SystemNews::read(kind, &mut r)?),
            0x170..=0x179 => Self::Guard(GuardNews::read(kind, &mut r)?),
            0x161..=0x16f => Self::Play(PlayNews::read(kind, &mut r)?),
            0x180..=0x18f => Self::Look(LookNews::read(kind, &mut r)?),
            0x1c0..=0x1c5 => Self::Panel(PanelNews::read(kind, &mut r)?),
            0x1c6..=0x1cf => Self::Studio(StudioNews::read(kind, &mut r)?),
            0x190..=0x19f => Self::Scene(SceneNews::read(kind, &mut r)?),
            0x1b0..=0x1bf => Self::Reach(ReachNews::read(kind, &mut r)?),
            0x1e0..=0x1ef => Self::Warm(WarmNews::read(kind, &mut r)?),
            0x1a0..=0x1af => Self::Act(ActNews::read(kind, &mut r)?),
            _ => Self::File(FileNews::read(kind, &mut r)?),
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
                min_chars,
                lock,
                status,
            } => {
                number(*failed_before);
                body.push(u8::from(*erase_after_lost));
                body.extend(min_chars.to_le_bytes());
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
            Self::Chats(list) => list.write(&mut body)?,
            Self::Chat(info) => info.write(&mut body)?,
            Self::History(history) => history.write(&mut body)?,
            Self::Messages {
                chat,
                topic,
                messages,
            } => {
                body.extend(chat.to_le_bytes());
                body.extend(topic.to_le_bytes());
                chats::write_messages(&mut body, messages)?;
            }
            Self::Gone { chat, ids } => {
                body.extend(chat.to_le_bytes());
                chats::write_numbers(&mut body, ids)?;
            }
            Self::ChatRefused {
                chat,
                why,
                wait,
                edit,
            } => {
                body.extend(chat.to_le_bytes());
                why.write(&mut body)?;
                body.extend(wait.to_le_bytes());
                body.extend(edit.to_le_bytes());
            }
            Self::SecretReady { with, chat } => {
                body.extend(with.to_le_bytes());
                body.extend(chat.to_le_bytes());
            }
            Self::File(news) => news.write(&mut body)?,
            Self::Call(news) => news.write(&mut body)?,
            Self::Talk(news) => news.write(&mut body)?,
            Self::Duty(news) => news.write(&mut body)?,
            Self::Guard(news) => news.write(&mut body)?,
            Self::System(news) => news.write(&mut body)?,
            Self::Play(news) => news.write(&mut body)?,
            Self::Look(news) => news.write(&mut body)?,
            Self::Warm(news) => news.write(&mut body)?,
            Self::Act(news) => news.write(&mut body)?,
            Self::Panel(news) => news.write(&mut body)?,
            Self::Studio(news) => news.write(&mut body)?,
            Self::Scene(news) => news.write(&mut body)?,
            Self::Reach(news) => news.write(&mut body)?,
            #[cfg(feature = "dev")]
            Self::Note(text) => body.extend_from_slice(text.as_bytes()),
        }
        build(self.kind(), Self::limit(self.kind()), &[&body])
    }
}

/// Мітки й текст за ними, до кінця тіла. Чужі мітки далі не йдуть: меж там уже не перевіряють.
pub(crate) fn marked<'a>(r: &mut Reader<'a>) -> Result<(&'a [u8], &'a str), WireError> {
    let marks = r.part(MARKS_BYTES_MAX)?;
    let text = r.text()?;
    unpack(text, marks)?;
    Ok((marks, text))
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
    use crate::chats::samples;
    use crate::{
        actions, calls, duty, files, guard, look, panel, play, reach, scene, studio, system, talk,
        warm,
    };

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
        soft_erase: false,
        secrets_lost: true,
    };

    fn to_core() -> Vec<ToCore<'static>> {
        let mut all = vec![
            ToCore::Hello {
                build: 0x0102_0304_0506_0708,
            },
            ToCore::Create {
                gib: 4,
                bind: true,
                password: "довгий пароль",
            },
            ToCore::Unlock { password: "" },
            ToCore::Lock,
            ToCore::Bye,
            ToCore::SetLock(PREFS),
            ToCore::Seen,
            ToCore::Active,
            ToCore::Filming,
            ToCore::Blurred,
            ToCore::Focused,
            ToCore::StartOver,
            ToCore::Phone("+380000000000"),
            ToCore::Qr,
            ToCore::Code("12345"),
            ToCore::CloudPassword("хмарний"),
            ToCore::Resend,
            ToCore::Back,
            ToCore::LogOut,
            ToCore::Chats {
                view: ChatView::Folder(7),
                first: 100,
                count: 50,
            },
            ToCore::OpenChat {
                chat: -1_001_234_567_890,
                at: 9,
            },
            ToCore::CloseChat,
            ToCore::Page {
                chat: 5,
                from: 6,
                newer: true,
            },
            ToCore::Send {
                chat: 5,
                topic: 6,
                reply: ReplyTo {
                    id: 7,
                    start: 8,
                    len: 9,
                },
                quiet: true,
                // Курсив на перших двох.
                marks: &[1, 0, 0, 2, 0],
                text: "привіт",
            },
            ToCore::Edit {
                chat: 5,
                id: 8,
                marks: &[],
                text: "",
            },
            ToCore::Delete {
                chat: 5,
                id: -8,
                for_all: false,
            },
            ToCore::Retry { chat: 5, id: -9 },
            ToCore::Read { chat: 5, id: 10 },
            ToCore::Typing { chat: 5 },
            ToCore::StartSecret { chat: 5 },
            ToCore::AcceptSecret { chat: 6 },
            ToCore::CloseSecret {
                chat: 5,
                forget: true,
                for_all: false,
            },
            ToCore::SecretTimer {
                chat: 5,
                seconds: 60,
            },
            #[cfg(feature = "dev")]
            ToCore::PutNote("нотатка"),
        ];
        all.extend(files::samples::asks().into_iter().map(ToCore::File));
        all.extend(calls::samples::asks().into_iter().map(ToCore::Call));
        all.extend(talk::samples::asks().into_iter().map(ToCore::Talk));
        all.extend(duty::samples::asks().into_iter().map(ToCore::Duty));
        all.extend(guard::samples::asks().into_iter().map(ToCore::Guard));
        all.extend(system::samples::asks().into_iter().map(ToCore::System));
        all.extend(play::samples::asks().into_iter().map(ToCore::Play));
        all.extend(look::samples::asks().into_iter().map(ToCore::Look));
        all.extend(warm::samples::asks().into_iter().map(ToCore::Warm));
        all.extend(actions::samples::asks().into_iter().map(ToCore::Act));
        all.extend(panel::samples::asks().into_iter().map(ToCore::Panel));
        all.extend(studio::samples::asks().into_iter().map(ToCore::Studio));
        all.extend(scene::samples::asks().into_iter().map(ToCore::Scene));
        all.extend(reach::samples::asks().into_iter().map(ToCore::Reach));
        all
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
                min_chars: 12,
                lock: PREFS,
                status: WARNINGS,
            },
            ToUi::LockSettings(PREFS),
            ToUi::Status(WARNINGS),
            ToUi::Progress { done: 1, total: 4 },
            #[cfg(feature = "dev")]
            ToUi::Note("нотатка".into()),
        ];
        all.push(ToUi::Chat(samples::info()));
        all.extend(samples::secrets().map(ToUi::Chat));
        all.push(ToUi::SecretReady { with: 5, chat: 6 });
        all.extend(samples::lists().into_iter().map(ToUi::Chats));
        all.extend(samples::histories().into_iter().map(ToUi::History));
        all.push(ToUi::Messages {
            chat: 5,
            topic: 6,
            messages: samples::messages(),
        });
        all.push(ToUi::Gone {
            chat: 5,
            ids: vec![1, -2],
        });
        all.extend(samples::refusals().map(|why| ToUi::ChatRefused {
            chat: 5,
            why,
            wait: 6,
            edit: 7,
        }));
        all.extend(REFUSALS.map(|why| ToUi::Refused { why, wait_ms: 5 }));
        all.extend(files::samples::news().into_iter().map(ToUi::File));
        all.extend(calls::samples::news().into_iter().map(ToUi::Call));
        all.extend(talk::samples::news().into_iter().map(ToUi::Talk));
        all.extend(duty::samples::news().into_iter().map(ToUi::Duty));
        all.extend(guard::samples::news().into_iter().map(ToUi::Guard));
        all.extend(system::samples::news().into_iter().map(ToUi::System));
        all.extend(play::samples::news().into_iter().map(ToUi::Play));
        all.extend(look::samples::news().into_iter().map(ToUi::Look));
        all.extend(warm::samples::news().into_iter().map(ToUi::Warm));
        all.extend(actions::samples::news().into_iter().map(ToUi::Act));
        all.extend(panel::samples::news().into_iter().map(ToUi::Panel));
        all.extend(studio::samples::news().into_iter().map(ToUi::Studio));
        all.extend(scene::samples::news().into_iter().map(ToUi::Scene));
        all.extend(reach::samples::news().into_iter().map(ToUi::Reach));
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
        assert_eq!(ToUi::decode(REFUSED, &[99; 5]), Err(WireError::Value));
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
                ToCore::Create { .. }
                    | ToCore::Unlock { .. }
                    | ToCore::CloudPassword(_)
                    | ToCore::Guard(
                        GuardAsk::ChangePassword { .. }
                            | GuardAsk::AddDuress { .. }
                            | GuardAsk::RemoveDuress { .. }
                            | GuardAsk::CreateHidden { .. }
                            | GuardAsk::Reserve { .. }
                            | GuardAsk::EraseAfter { .. }
                    )
            );
            assert_eq!(ToCore::is_secret(message.kind()), carries);
        }
    }
}
