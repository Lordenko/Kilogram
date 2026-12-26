//! Боти, картки посилань, місця, контакти, коментарі, запрошення (`ARCHITECTURE.md` §1.18).
//!
//! Кнопку, картку чи знайдене UI називає номером: ні даних кнопки, ні адреси, ні чужого телефону
//! для відповіді боту він не каже — їх бере ядро зі свого запису (інваріанти 10 і 17).

use crate::actions::ReplyTo;
use crate::chats::{ChatKind, LINE_MAX, MESSAGE_MAX, TINY_MAX, many, put_count};
use crate::duty::{Reacting, Trust, read_trust, write_trust};
use crate::marks::URL_MAX;
use crate::play::MediaKind;
use crate::search::{QUERY_MAX, SearchFilter};
use crate::talk::Numbers;
use crate::wire::{Reader, WireError, by_code, code, put_bytes, put_text};

/// Кнопок під одним повідомленням чи в одній клавіатурі: більше Telegram не приймає й від бота.
pub const KEYS_MAX: usize = 100;
/// Найдовший опис на картці посилання, байтів.
pub const CARD_TEXT_MAX: usize = 2048;
/// Найдовше спливне повідомлення бота, байтів.
pub const TOAST_MAX: usize = 1024;
/// Найдовше, що кнопка вставляє чи копіює, байтів.
pub const FILL_MAX: usize = 4096;
/// Команд у меню одного чату.
pub const COMMANDS_MAX: usize = 500;
/// Імен у службовому повідомленні.
pub const DEED_NAMES_MAX: usize = 10;
/// Знайденого ботом за раз.
pub const INLINE_MAX: usize = 50;
/// Підказок за раз.
pub const HINTS_MAX: usize = 50;
/// Імен на картці запрошення.
pub const FACES_MAX: usize = 5;
/// Закріплених тем: більше сервер не дає.
pub const TOPIC_PINS_MAX: usize = 100;
/// Розмов у «Збереженому» за раз.
pub const SAVED_MAX: usize = 200;
/// Тегів у «Збереженому».
pub const TAGS_MAX: usize = 200;

const PRESS: u16 = 0xb0;
const OPEN: u16 = 0xb1;
const GIVE: u16 = 0xb2;
const INLINE: u16 = 0xb3;
const INLINE_ACT: u16 = 0xb4;
const PICK: u16 = 0xb5;
const HINT: u16 = 0xb6;
const SAY: u16 = 0xb7;
const FORUM: u16 = 0xb8;
const SAVED: u16 = 0xb9;
const JOIN: u16 = 0xba;
const FIND: u16 = 0xbb;

const BOARD: u16 = 0x1b0;
const COMMANDS: u16 = 0x1b1;
const PRESSED: u16 = 0x1b2;
const INLINE_LIST: u16 = 0x1b3;
const HINTS: u16 = 0x1b4;
const INVITE: u16 = 0x1b5;
const SAVED_LIST: u16 = 0x1b6;

/// Що робить кнопка: за цим екран малює значок і знає, чи чекати на бота.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyKind {
    /// Надсилає свій напис.
    Text,
    /// Відповідає бот.
    Data,
    /// Відкриває адресу.
    Url,
    /// Входить на сайт від імені людини.
    Login,
    /// Вставляє запит до бота.
    Inline,
    /// Просить телефон.
    Phone,
    /// Просить місце.
    Place,
    /// Просить опитування.
    Poll,
    /// Просить вибрати людину чи чат.
    Peer,
    /// Копіює.
    Copy,
    /// Відкриває людину.
    Person,
    /// Міні-застосунок.
    App,
    /// Оплата.
    Pay,
    /// Гра.
    Game,
    /// Вимкнена ботом або така, якої ми не знаємо.
    Off,
}

const KEY_KINDS: [KeyKind; 15] = [
    KeyKind::Text,
    KeyKind::Data,
    KeyKind::Url,
    KeyKind::Login,
    KeyKind::Inline,
    KeyKind::Phone,
    KeyKind::Place,
    KeyKind::Poll,
    KeyKind::Peer,
    KeyKind::Copy,
    KeyKind::Person,
    KeyKind::App,
    KeyKind::Pay,
    KeyKind::Game,
    KeyKind::Off,
];

/// Якого кольору кнопку просить бот.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeyLook {
    /// Звичайна.
    #[default]
    Plain,
    /// Головна.
    Primary,
    /// Небезпечна.
    Danger,
    /// Згода.
    Success,
}

const KEY_LOOKS: [KeyLook; 4] = [
    KeyLook::Plain,
    KeyLook::Primary,
    KeyLook::Danger,
    KeyLook::Success,
];

/// Кнопка бота.
#[derive(Clone, PartialEq, Eq)]
pub struct KeyInfo {
    /// Напис.
    pub text: String,
    /// Що вона робить.
    pub kind: KeyKind,
    /// Якого вона кольору.
    pub look: KeyLook,
}

/// Кнопки рядами.
pub type Keys = Vec<Vec<KeyInfo>>;

/// Картка посилання: усе, що на ній, прийшло в самому повідомленні.
#[derive(Clone, PartialEq, Eq)]
pub struct WebCard {
    /// Назва сайту.
    pub site: String,
    /// Заголовок.
    pub title: String,
    /// Опис.
    pub text: String,
    /// Адреса, як її показує сервер.
    pub url: String,
    /// Картинка — на всю ширину, а не збоку.
    pub large: bool,
    /// Скільки триває відео за посиланням, секунд; 0 — не відео.
    pub seconds: u32,
}

/// Місце на карті. Координати — у мільйонних частках градуса.
#[derive(Clone, PartialEq, Eq)]
pub struct PlaceInfo {
    /// Широта.
    pub lat: i32,
    /// Довгота.
    pub long: i32,
    /// Назва; порожня — просто точка.
    pub title: String,
    /// Адреса.
    pub address: String,
    /// До якого часу місце рухається, Unix; 0 — стоїть.
    pub until: i32,
}

/// Чужий чи свій контакт у повідомленні.
#[derive(Clone, PartialEq, Eq)]
pub struct ContactInfo {
    /// Ім'я.
    pub name: String,
    /// Телефон, як його прислали.
    pub phone: String,
    /// Людина в Telegram; 0 — такої немає.
    pub user: i64,
    /// Вона вже в контактах.
    pub known: bool,
}

/// Коментарі до допису.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct CommentsInfo {
    /// Скільки їх.
    pub count: u32,
    /// Є новіші за прочитані.
    pub fresh: bool,
}

/// Що сталось у службовому повідомленні: те, чого вид вмісту сам не каже.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeedKind {
    /// Додали названих.
    Added,
    /// Прибрали названого.
    Removed,
    /// Прийшов за посиланням.
    ByLink,
    /// Прийшов, бо заявку схвалили.
    ByRequest,
    /// Група стала супергрупою.
    Grown,
    /// Прибрали фото.
    PhotoGone,
    /// Історію очищено.
    Cleared,
    /// Набрав у грі стільки очок.
    Score,
    /// Оплата; текст — сума.
    Paid,
    /// Оплату повернуто; текст — сума.
    Refunded,
    /// Дозволив боту писати; текст — сайт чи застосунок.
    BotAllowed,
    /// Людина тепер у Telegram.
    SignedUp,
    /// Двоє зблизились; число — метри.
    Near,
    /// Почався дзвінок у групі.
    TalkBegan,
    /// Скінчився; число — секунди.
    TalkEnded,
    /// Покликали до нього.
    TalkInvite,
    /// Заплановано; число — коли, Unix.
    TalkPlanned,
    /// Тема чату; текст — емодзі.
    Theme,
    /// Тему прибрано.
    ThemeGone,
    /// Шпалери.
    Wall,
    /// Боту передано дані; текст — кнопка.
    AppData,
    /// Подарунок: Premium; число — днів.
    Premium,
    /// Тему групи створено.
    TopicMade,
    /// Перейменовано.
    TopicNamed,
    /// Значок теми змінено.
    TopicIcon,
    /// Тему закрито.
    TopicClosed,
    /// Відкрито знову.
    TopicOpened,
    /// Схована.
    TopicHidden,
    /// Показана знову.
    TopicShown,
    /// Пропонує фото профілю.
    PhotoOffer,
    /// Поділився з ботом людьми чи чатами; число — скількома.
    Shared,
    /// Розіграш почався.
    Giveaway,
    /// Розіграш скінчився; число — переможців.
    Winners,
    /// Підсилив групу; число — скільки разів.
    Boost,
    /// Подарунок: зірки; число — скільки.
    Stars,
    /// Подарунок.
    Gift,
    /// Скільки коштує написати; число — зірок, 0 — нічого.
    Price,
    /// Виконано пунктів; число — скільки.
    TodoDone,
    /// Пункт знову не виконано.
    TodoUndone,
    /// Додано пунктів; число — скільки.
    TodoMore,
    /// Запропонований допис прийнято.
    PostTaken,
    /// Відхилено; текст — чому.
    PostRefused,
    /// Нагадує вписати день народження.
    Birthday,
    /// Група матиме нового власника.
    OwnerSoon,
    /// Має.
    Owner,
    /// До опитування додано відповідь; текст — яку.
    AnswerMore,
    /// Прибрано.
    AnswerGone,
    /// Створено бота.
    BotMade,
    /// Бота додано.
    BotAdded,
    /// Дзвінок удвох; число — секунди.
    Call,
    /// Не відповіли.
    CallMissed,
    /// Відхилили.
    CallRefused,
    /// Таймер; число — секунди, 0 — вимкнено.
    Timer,
    /// Сказане ботом чи Telegram, як воно є.
    Said,
    /// Зробив знімок екрана.
    Screenshot,
    /// Передав боту документи з Telegram Passport.
    Documents,
    /// Операція з гаманцем.
    Wallet,
    /// Пропозиція щодо подарунка.
    GiftOffer,
    /// Група перейшла до іншої спільноти.
    Community,
    /// Прийшов через спільноту.
    ViaCommunity,
    /// Написав без плати, хоч вона тут є.
    Free,
}

const DEEDS: [DeedKind; 61] = [
    DeedKind::Added,
    DeedKind::Removed,
    DeedKind::ByLink,
    DeedKind::ByRequest,
    DeedKind::Grown,
    DeedKind::PhotoGone,
    DeedKind::Cleared,
    DeedKind::Score,
    DeedKind::Paid,
    DeedKind::Refunded,
    DeedKind::BotAllowed,
    DeedKind::SignedUp,
    DeedKind::Near,
    DeedKind::TalkBegan,
    DeedKind::TalkEnded,
    DeedKind::TalkInvite,
    DeedKind::TalkPlanned,
    DeedKind::Theme,
    DeedKind::ThemeGone,
    DeedKind::Wall,
    DeedKind::AppData,
    DeedKind::Premium,
    DeedKind::TopicMade,
    DeedKind::TopicNamed,
    DeedKind::TopicIcon,
    DeedKind::TopicClosed,
    DeedKind::TopicOpened,
    DeedKind::TopicHidden,
    DeedKind::TopicShown,
    DeedKind::PhotoOffer,
    DeedKind::Shared,
    DeedKind::Giveaway,
    DeedKind::Winners,
    DeedKind::Boost,
    DeedKind::Stars,
    DeedKind::Gift,
    DeedKind::Price,
    DeedKind::TodoDone,
    DeedKind::TodoUndone,
    DeedKind::TodoMore,
    DeedKind::PostTaken,
    DeedKind::PostRefused,
    DeedKind::Birthday,
    DeedKind::OwnerSoon,
    DeedKind::Owner,
    DeedKind::AnswerMore,
    DeedKind::AnswerGone,
    DeedKind::BotMade,
    DeedKind::BotAdded,
    DeedKind::Call,
    DeedKind::CallMissed,
    DeedKind::CallRefused,
    DeedKind::Timer,
    DeedKind::Said,
    DeedKind::Screenshot,
    DeedKind::Documents,
    DeedKind::Wallet,
    DeedKind::GiftOffer,
    DeedKind::Community,
    DeedKind::ViaCommunity,
    DeedKind::Free,
];

impl DeedKind {
    /// Код у базі: порядок переліку сталий, нові — в кінець.
    #[must_use]
    pub fn code(self) -> u8 {
        code(&DEEDS, &self).unwrap_or(u8::MAX)
    }

    /// `None` — такого ще не вміємо.
    #[must_use]
    pub fn from_code(code: u8) -> Option<Self> {
        by_code(&DEEDS, code).ok()
    }
}

/// Подробиці службового повідомлення.
#[derive(Clone, PartialEq, Eq)]
pub struct DeedInfo {
    /// Що сталось.
    pub kind: DeedKind,
    /// Число: скільки чи коли.
    pub number: i64,
    /// Слова.
    pub text: String,
    /// Кого стосується, окрім автора.
    pub names: Vec<String>,
}

/// Те, що є лише в декотрих повідомлень: кнопки, картка, місце, контакт, коментарі.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct MessageReach {
    /// Кнопки під повідомленням.
    pub keys: Keys,
    /// Картка посилання.
    pub card: Option<WebCard>,
    /// Місце.
    pub place: Option<PlaceInfo>,
    /// Контакт.
    pub contact: Option<ContactInfo>,
    /// Коментарі до допису.
    pub comments: Option<CommentsInfo>,
    /// Що сталось.
    pub deed: Option<DeedInfo>,
    /// Бот, через якого це надіслано; порожнє — сам.
    pub via: String,
}

/// Згода на те, про що спитала кнопка: [`ReachAsk::Press`].
pub mod consent {
    /// Людина прочитала й погодилась.
    pub const SURE: u8 = 1;
    /// Дозволяє боту писати.
    pub const WRITE: u8 = 1 << 1;
    /// Дає сайту свій телефон.
    pub const PHONE: u8 = 1 << 2;
    /// Відкрити сайт, але не входити.
    pub const PLAIN: u8 = 1 << 3;

    pub(crate) const ALL: u8 = (1 << 4) - 1;
}

/// Що відкрити в повідомленні.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Thing {
    /// Посилання картки.
    Card,
    /// Місце — на карті в браузері.
    Place,
    /// Додати контакт до своїх.
    Contact,
    /// Коментарі до допису.
    Comments,
}

const THINGS: [Thing; 4] = [Thing::Card, Thing::Place, Thing::Contact, Thing::Comments];

/// Що людина дає боту. Телефон — лише свій, і бере його ядро.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Gift {
    /// Свій телефон.
    Phone,
    /// Місце, мільйонні частки градуса: широта й довгота, які назвала людина ([`crate::read_spot`]).
    Place(i32, i32),
    /// Людина чи чат.
    Peer(i64),
}

/// Що зробити зі знайденим ботом.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InlineAct {
    /// Наступна частина.
    More,
    /// Людина знає, що бот бачить набране: можна питати. Лише після [`InlineStep::Ask`].
    Trust,
    /// Натиснуто кнопку над знайденим: перейти до бота.
    Button,
}

const INLINE_ACTS: [InlineAct; 3] = [InlineAct::More, InlineAct::Trust, InlineAct::Button];

/// Що підказувати.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HintKind {
    /// Учасників чату.
    People,
    /// Хештеги, які людина писала сама.
    Tags,
    /// Ботів, якими вже користувались у полі.
    Bots,
}

const HINT_KINDS: [HintKind; 3] = [HintKind::People, HintKind::Tags, HintKind::Bots];

/// Що надіслати повідомленням.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Said {
    /// Місце: широта й довгота, які назвала людина ([`crate::read_spot`]).
    Place(i32, i32),
    /// Людину зі своїх контактів; 0 — себе.
    Contact(i64),
}

/// Що зробити з групою з темами.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ForumAct<'a> {
    /// Показувати одним чатом чи темами.
    Flat(bool),
    /// Закріплені теми в новому порядку.
    Order(Numbers<'a>),
}

/// Точний пошук: у чого є ще й межі, окрім слів ([`crate::SearchAsk`]).
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Quest<'a> {
    /// Номер пошуку: відповідь — [`crate::TalkNews::Found`].
    pub search: u32,
    /// Де; 0 — усюди.
    pub chat: i64,
    /// Тема; 0 — весь чат.
    pub topic: i32,
    /// Що.
    pub filter: SearchFilter,
    /// Чиї повідомлення; 0 — усіх.
    pub from: i64,
    /// Не раніше, Unix; 0 — без межі.
    pub since: i32,
    /// Раніше за це, Unix; 0 — без межі.
    pub until: i32,
    /// Серед відкритих дописів усього Telegram: запит — хештег.
    pub public: bool,
    /// З цим тегом у «Збереженому».
    pub tag: Option<Reacting<'a>>,
    /// Слова.
    pub query: &'a str,
}

/// Що просить UI.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ReachAsk<'a> {
    /// Натиснуто кнопку бота: під повідомленням чи на клавіатурі, яку воно принесло.
    Press {
        /// Чат.
        chat: i64,
        /// Повідомлення з кнопками.
        id: i64,
        /// Котра з них: рахуючи підряд, рядами.
        key: u16,
        /// [`consent`].
        how: u8,
    },
    /// Відповідь на [`PressStep::AskPhone`], [`PressStep::AskPlace`] чи [`PressStep::AskPeer`]:
    /// людина погодилась.
    Give {
        /// Чат із ботом.
        chat: i64,
        /// Повідомлення з кнопкою.
        id: i64,
        /// Котра кнопка.
        key: u16,
        /// Що дати.
        what: Gift,
    },
    /// Відкрити те, що є в повідомленні.
    Open {
        /// Чат.
        chat: i64,
        /// Повідомлення.
        id: i64,
        /// Що саме.
        what: Thing,
        /// Людина бачила, куди це веде.
        sure: bool,
    },
    /// У полі набрано «@бот запит»; порожнє — вже ні. Відповідь — [`ReachNews::Inline`].
    Inline {
        /// Номер, який вигадав UI: запізнілу відповідь видно за ним.
        number: u32,
        /// Чат: бот дізнається його вид.
        chat: i64,
        /// Усе набране.
        text: &'a str,
    },
    /// Про показане знайдене.
    InlineAct {
        /// Номер запиту.
        number: u32,
        /// Що саме.
        act: InlineAct,
    },
    /// Надіслати знайдене.
    Pick {
        /// Номер запиту.
        number: u32,
        /// Котре, від нуля.
        item: u16,
        /// Чат.
        chat: i64,
        /// Тема; 0 — без теми.
        topic: i32,
        /// На яке повідомлення відповідь; 0 — ні на яке.
        reply: ReplyTo,
        /// Без звуку в тих, хто одержить.
        quiet: bool,
    },
    /// Підказати, що дописати. Відповідь — [`ReachNews::Hints`].
    Hint {
        /// Номер, який вигадав UI.
        number: u32,
        /// Чат.
        chat: i64,
        /// Тема; 0 — без теми.
        topic: i32,
        /// Що саме.
        what: HintKind,
        /// Початок слова без знаку перед ним.
        text: &'a str,
    },
    /// Надіслати те, що не текст і не файл. Відповідь — [`crate::DutyNews::Posted`].
    Say {
        /// Номер, який вигадав UI.
        number: u32,
        /// Чат.
        chat: i64,
        /// Тема; 0 — без теми.
        topic: i32,
        /// На яке повідомлення відповідь; 0 — ні на яке.
        reply: ReplyTo,
        /// Що саме.
        what: Said,
    },
    /// Група з темами.
    Forum {
        /// Група.
        chat: i64,
        /// Що зробити.
        act: ForumAct<'a>,
    },
    /// Чи видно розмови й теги «Збереженого». Відповідь — [`ReachNews::Saved`].
    Saved(bool),
    /// Відповідь на [`ReachNews::Invite`]: приєднатись чи ні.
    Join {
        /// Номер запрошення.
        number: u32,
        /// Так.
        yes: bool,
    },
    /// Точний пошук.
    Find(Quest<'a>),
}

/// Властивості клавіатури: [`BoardInfo::flags`].
pub mod board_bits {
    /// Ховається після першого натискання.
    pub const ONCE: u8 = 1;
    /// Завжди розгорнута.
    pub const FIXED: u8 = 1 << 1;
    /// Невисокі кнопки.
    pub const SMALL: u8 = 1 << 2;
    /// Бот чекає на відповідь саме на це повідомлення.
    pub const REPLY: u8 = 1 << 3;
    /// Нею вже скористались.
    pub const USED: u8 = 1 << 4;

    pub(crate) const ALL: u8 = (1 << 5) - 1;
}

/// Клавіатура бота замість звичайної.
#[derive(Clone, PartialEq, Eq)]
pub struct BoardInfo {
    /// Чат.
    pub chat: i64,
    /// Тема; 0 — чат увесь.
    pub topic: i32,
    /// Повідомлення, яке її принесло; 0 — клавіатури немає.
    pub id: i64,
    /// [`board_bits`].
    pub flags: u8,
    /// Що написати в порожньому полі.
    pub hint: String,
    /// Кнопки; порожньо — бот лише чекає на відповідь.
    pub keys: Keys,
}

/// Команда бота.
#[derive(Clone, PartialEq, Eq)]
pub struct CommandInfo {
    /// Без косої риски.
    pub command: String,
    /// Що вона робить.
    pub about: String,
    /// @ім'я бота без знаку: у групі ботів буває кілька.
    pub bot: String,
}

/// Що відкриває кнопка меню біля поля.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuKind {
    /// Меню немає.
    None,
    /// Перелік команд.
    Commands,
    /// Міні-застосунок.
    App,
}

const MENUS: [MenuKind; 3] = [MenuKind::None, MenuKind::Commands, MenuKind::App];

/// Команди ботів чату.
#[derive(Clone, PartialEq, Eq)]
pub struct CommandList {
    /// Чат.
    pub chat: i64,
    /// Кнопка меню.
    pub menu: MenuKind,
    /// Команди.
    pub commands: Vec<CommandInfo>,
}

/// Чим скінчилось натискання кнопки. Адреса йде тією ж дорогою, що й посилання
/// ([`crate::LinkInfo`]).
#[derive(Clone, PartialEq, Eq)]
pub enum PressStep {
    /// Бот відповів, казати нічого.
    Done,
    /// Коротке слово бота.
    Toast(String),
    /// Те саме, але треба, щоб людина прочитала.
    Alert(String),
    /// Цього ще не вміємо: оплата, гра, міні-застосунок.
    Later(KeyKind),
    /// Бот не відповів або сервер відмовив.
    Failed,
    /// Бот просить телефон: спитати людину.
    AskPhone {
        /// Хто його отримає.
        bot: String,
    },
    /// Бот просить місце.
    AskPlace {
        /// Хто його отримає.
        bot: String,
    },
    /// Сайт просить увійти.
    AskLogin {
        /// Чий він.
        bot: String,
        /// Куди саме.
        domain: String,
        /// Бот хоче писати.
        write: bool,
        /// Сайт хоче телефон.
        phone: bool,
    },
    /// Скопіювати це.
    Copy(String),
    /// Вставити в поле; `true` — спершу вибрати, у якому чаті.
    Fill(String, bool),
    /// Скласти опитування; `Some` — чи мусить воно бути вікториною.
    Poll(Option<bool>),
    /// Вибрати, ким поділитись із ботом.
    AskPeer {
        /// Хто дізнається.
        bot: String,
        /// Кого він просить.
        whom: PeerWanted,
    },
}

/// Кого просить бот.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeerWanted {
    /// Людину чи бота.
    Person,
    /// Групу.
    Group,
    /// Канал.
    Channel,
}

const WANTED: [PeerWanted; 3] = [PeerWanted::Person, PeerWanted::Group, PeerWanted::Channel];

/// Відповідь на натиснуте.
#[derive(Clone, PartialEq, Eq)]
pub struct Pressed {
    /// Чат.
    pub chat: i64,
    /// Повідомлення з кнопкою.
    pub id: i64,
    /// Котра кнопка.
    pub key: u16,
    /// Чим скінчилось.
    pub step: PressStep,
}

/// На чому стоїть запит до бота.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InlineStep {
    /// Такого бота немає або питати його нічого: місце для знайденого сховати.
    None,
    /// Перший запит до цього бота: спершу сказати людині, що він побачить набране.
    Ask,
    /// Питаємо.
    Loading,
    /// Відповів.
    Ready,
    /// Не відповів.
    Failed,
}

const INLINE_STEPS: [InlineStep; 5] = [
    InlineStep::None,
    InlineStep::Ask,
    InlineStep::Loading,
    InlineStep::Ready,
    InlineStep::Failed,
];

/// Одне зі знайденого ботом.
#[derive(Clone, PartialEq, Eq)]
pub struct InlineItem {
    /// Заголовок.
    pub title: String,
    /// Опис.
    pub about: String,
    /// Номер картинки в [`crate::LIBRARY`]; 0 — її немає.
    pub doc: i64,
    /// Чим вона є для екрана.
    pub kind: MediaKind,
    /// Ширина; 0 — невідома.
    pub width: u32,
    /// Висота; 0 — невідома.
    pub height: u32,
    /// Скільки триває, секунд; 0 — не триває.
    pub seconds: u32,
    /// Мініатюра; порожня — немає.
    pub tiny: Vec<u8>,
}

/// Відповідь бота на набране.
#[derive(Clone, PartialEq, Eq)]
pub struct InlineList {
    /// Номер запиту.
    pub number: u32,
    /// На чому він стоїть.
    pub step: InlineStep,
    /// Як звуть бота.
    pub bot: String,
    /// Що він підказує написати.
    pub hint: String,
    /// Показати сіткою, а не рядками.
    pub gallery: bool,
    /// Перша частина: попереднє забути.
    pub start: bool,
    /// Є ще.
    pub more: bool,
    /// Кнопка над знайденим; порожня — її немає.
    pub button: String,
    /// Саме воно.
    pub items: Vec<InlineItem>,
}

impl InlineList {
    /// Поки що нічого.
    #[must_use]
    pub const fn empty(number: u32, step: InlineStep) -> Self {
        Self {
            number,
            step,
            bot: String::new(),
            hint: String::new(),
            gallery: false,
            start: true,
            more: false,
            button: String::new(),
            items: Vec::new(),
        }
    }
}

/// Підказка.
#[derive(Clone, PartialEq, Eq)]
pub struct Hint {
    /// Людина чи бот; 0 — це слово.
    pub chat: i64,
    /// Ім'я чи хештег без знаку.
    pub title: String,
    /// @ім'я без знаку; порожнє — немає, тоді згадка несе номер.
    pub name: String,
    /// Номер фото; 0 — немає.
    pub photo: i64,
}

/// Підказки.
#[derive(Clone, PartialEq, Eq)]
pub struct HintList {
    /// Номер запиту.
    pub number: u32,
    /// Самі вони, від найдоречнішої.
    pub hints: Vec<Hint>,
}

/// На чому стоїть запрошення.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinStep {
    /// Ось що це за чат: спитати людину.
    Ask,
    /// Заявку надіслано: пускає адміністратор.
    Requested,
    /// Запрошення більше не діє.
    Expired,
    /// Забагато чатів чи учасників.
    Full,
    /// Сервер просить зачекати чи не відповів.
    Failed,
    /// Спершу бот чату хоче показати своє вікно, а цього ще не вміємо.
    Later,
    /// Туди пускають лише за оплату, а цього ще не вміємо.
    Paid,
}

const INVITE_STEPS: [JoinStep; 7] = [
    JoinStep::Ask,
    JoinStep::Requested,
    JoinStep::Expired,
    JoinStep::Full,
    JoinStep::Failed,
    JoinStep::Later,
    JoinStep::Paid,
];

/// Чат, куди кличе посилання.
#[derive(Clone, PartialEq, Eq)]
pub struct JoinInfo {
    /// Номер: з ним UI відповідає.
    pub number: u32,
    /// На чому воно стоїть.
    pub step: JoinStep,
    /// Назва.
    pub title: String,
    /// Опис.
    pub about: String,
    /// Це канал, а не група.
    pub channel: bool,
    /// Скільки в ньому людей.
    pub members: u32,
    /// Кого з них людина знає.
    pub names: Vec<String>,
    /// Приєднатись — це лише подати заявку.
    pub request: bool,
    /// Що про нього каже Telegram.
    pub trust: Trust,
}

/// Тег «Збереженого».
#[derive(Clone, PartialEq, Eq)]
pub struct SavedTag {
    /// Емодзі; порожнє — своє, за номером документа.
    pub emoji: String,
    /// Номер документа; 0 — звичайне емодзі.
    pub custom: i64,
    /// Як його назвала людина.
    pub title: String,
    /// Скільки повідомлень із ним.
    pub count: u32,
}

/// Розмова «Збереженого»: усе, що збережено з одного чату.
#[derive(Clone, PartialEq, Eq)]
pub struct SavedChat {
    /// Тема, якою її відкрити.
    pub topic: i32,
    /// Звідки збережено.
    pub from: i64,
    /// З ким той чат.
    pub kind: ChatKind,
    /// Його назва.
    pub title: String,
    /// Номер фото; 0 — немає.
    pub photo: i64,
    /// Закріплена.
    pub pinned: bool,
    /// Коли збережено останнє, Unix.
    pub date: i32,
    /// Уривок останнього.
    pub text: String,
}

/// Розмови й теги «Збереженого».
#[derive(Clone, PartialEq, Eq)]
pub struct SavedList {
    /// Сам чат «Збережене».
    pub chat: i64,
    /// Ще питаємо сервер.
    pub loading: bool,
    /// Чи вміє сервер шукати за тегом: без Premium — ні.
    pub premium: bool,
    /// Теги.
    pub tags: Vec<SavedTag>,
    /// Розмови, від закріплених і новіших.
    pub chats: Vec<SavedChat>,
}

/// Що каже ядро.
#[derive(Clone, PartialEq, Eq)]
pub enum ReachNews {
    /// Клавіатура бота змінилась.
    Board(BoardInfo),
    /// Команди ботів.
    Commands(CommandList),
    /// Кнопку натиснуто.
    Pressed(Pressed),
    /// Що знайшов бот.
    Inline(InlineList),
    /// Підказки.
    Hints(HintList),
    /// Запрошення.
    Invite(JoinInfo),
    /// Розмови й теги «Збереженого».
    Saved(SavedList),
}

fn put_ref(body: &mut Vec<u8>, chat: i64, id: i64) {
    body.extend(chat.to_le_bytes());
    body.extend(id.to_le_bytes());
}

/// Прапорці без зайвих бітів.
fn known(bits: u8, all: u8) -> Result<u8, WireError> {
    if bits & !all == 0 {
        Ok(bits)
    } else {
        Err(WireError::Value)
    }
}

impl KeyInfo {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            text: r.string(LINE_MAX)?,
            kind: by_code(&KEY_KINDS, r.u8()?)?,
            look: by_code(&KEY_LOOKS, r.u8()?)?,
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        put_text(body, &self.text, LINE_MAX)?;
        body.extend([code(&KEY_KINDS, &self.kind)?, code(&KEY_LOOKS, &self.look)?]);
        Ok(())
    }
}

/// Порожніх рядів не буває: номер кнопки рахують підряд.
fn check_keys(keys: &Keys) -> Result<(), WireError> {
    let count = keys.iter().map(Vec::len).fold(0, usize::saturating_add);
    if count > KEYS_MAX || keys.iter().any(Vec::is_empty) {
        return Err(WireError::Value);
    }
    Ok(())
}

fn read_keys(r: &mut Reader<'_>) -> Result<Keys, WireError> {
    let keys = many(r, |r| many(r, KeyInfo::read))?;
    check_keys(&keys)?;
    Ok(keys)
}

fn write_keys(keys: &Keys, body: &mut Vec<u8>) -> Result<(), WireError> {
    check_keys(keys)?;
    put_count(body, keys.len())?;
    for row in keys {
        put_count(body, row.len())?;
        row.iter().try_for_each(|key| key.write(body))?;
    }
    Ok(())
}

fn keys_len(keys: &Keys) -> usize {
    let row = |row: &Vec<KeyInfo>| {
        let keys = row.iter().map(|key| key.text.len().saturating_add(4));
        keys.fold(2, usize::saturating_add)
    };
    keys.iter().map(row).fold(2, usize::saturating_add)
}

impl WebCard {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            site: r.string(LINE_MAX)?,
            title: r.string(LINE_MAX)?,
            text: r.string(CARD_TEXT_MAX)?,
            url: r.string(URL_MAX)?,
            large: r.bool()?,
            seconds: r.u32()?,
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        put_text(body, &self.site, LINE_MAX)?;
        put_text(body, &self.title, LINE_MAX)?;
        put_text(body, &self.text, CARD_TEXT_MAX)?;
        put_text(body, &self.url, URL_MAX)?;
        body.push(self.large.into());
        body.extend(self.seconds.to_le_bytes());
        Ok(())
    }

    fn len(&self) -> usize {
        let texts = [&self.site, &self.title, &self.text, &self.url].map(String::len);
        texts.into_iter().fold(13, usize::saturating_add)
    }
}

impl PlaceInfo {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        let place = Self {
            lat: r.i32()?,
            long: r.i32()?,
            title: r.string(LINE_MAX)?,
            address: r.string(LINE_MAX)?,
            until: r.i32()?,
        };
        if is_on_earth(place.lat, place.long) {
            Ok(place)
        } else {
            Err(WireError::Value)
        }
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        if !is_on_earth(self.lat, self.long) {
            return Err(WireError::Value);
        }
        body.extend(self.lat.to_le_bytes());
        body.extend(self.long.to_le_bytes());
        put_text(body, &self.title, LINE_MAX)?;
        put_text(body, &self.address, LINE_MAX)?;
        body.extend(self.until.to_le_bytes());
        Ok(())
    }

    fn len(&self) -> usize {
        let texts = self.title.len().saturating_add(self.address.len());
        texts.saturating_add(16)
    }
}

/// Чи є така точка: широта й довгота в мільйонних частках градуса.
#[must_use]
pub const fn is_on_earth(lat: i32, long: i32) -> bool {
    lat.unsigned_abs() <= 90_000_000 && long.unsigned_abs() <= 180_000_000
}

fn read_place(r: &mut Reader<'_>) -> Result<(i32, i32), WireError> {
    let (lat, long) = (r.i32()?, r.i32()?);
    if is_on_earth(lat, long) {
        Ok((lat, long))
    } else {
        Err(WireError::Value)
    }
}

fn write_place(lat: i32, long: i32, body: &mut Vec<u8>) -> Result<(), WireError> {
    if !is_on_earth(lat, long) {
        return Err(WireError::Value);
    }
    body.extend(lat.to_le_bytes());
    body.extend(long.to_le_bytes());
    Ok(())
}

impl ContactInfo {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            name: r.string(LINE_MAX)?,
            phone: r.string(LINE_MAX)?,
            user: r.i64()?,
            known: r.bool()?,
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        put_text(body, &self.name, LINE_MAX)?;
        put_text(body, &self.phone, LINE_MAX)?;
        body.extend(self.user.to_le_bytes());
        body.push(self.known.into());
        Ok(())
    }

    fn len(&self) -> usize {
        let texts = self.name.len().saturating_add(self.phone.len());
        texts.saturating_add(13)
    }
}

impl DeedInfo {
    pub(crate) fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        let deed = Self {
            kind: by_code(&DEEDS, r.u8()?)?,
            number: r.i64()?,
            text: r.string(LINE_MAX)?,
            names: many(r, |r| r.string(LINE_MAX))?,
        };
        if deed.names.len() > DEED_NAMES_MAX {
            return Err(WireError::Value);
        }
        Ok(deed)
    }

    pub(crate) fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        if self.names.len() > DEED_NAMES_MAX {
            return Err(WireError::Value);
        }
        body.push(code(&DEEDS, &self.kind)?);
        body.extend(self.number.to_le_bytes());
        put_text(body, &self.text, LINE_MAX)?;
        put_count(body, self.names.len())?;
        let mut names = self.names.iter();
        names.try_for_each(|name| put_text(body, name, LINE_MAX))
    }

    fn len(&self) -> usize {
        let names = self.names.iter().map(|name| name.len().saturating_add(2));
        names.fold(self.text.len().saturating_add(13), usize::saturating_add)
    }
}

/// Необов'язкове: чи є, а далі саме воно.
pub(crate) fn maybe<T>(
    r: &mut Reader<'_>,
    one: impl Fn(&mut Reader<'_>) -> Result<T, WireError>,
) -> Result<Option<T>, WireError> {
    if r.bool()? {
        one(r).map(Some)
    } else {
        Ok(None)
    }
}

pub(crate) fn put_maybe<T>(
    body: &mut Vec<u8>,
    one: Option<&T>,
    write: impl Fn(&T, &mut Vec<u8>) -> Result<(), WireError>,
) -> Result<(), WireError> {
    body.push(one.is_some().into());
    one.map_or(Ok(()), |one| write(one, body))
}

impl MessageReach {
    pub(crate) fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            keys: read_keys(r)?,
            card: maybe(r, WebCard::read)?,
            place: maybe(r, PlaceInfo::read)?,
            contact: maybe(r, ContactInfo::read)?,
            comments: maybe(r, |r| {
                Ok(CommentsInfo {
                    count: r.u32()?,
                    fresh: r.bool()?,
                })
            })?,
            deed: maybe(r, DeedInfo::read)?,
            via: r.string(LINE_MAX)?,
        })
    }

    pub(crate) fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        write_keys(&self.keys, body)?;
        put_maybe(body, self.card.as_ref(), WebCard::write)?;
        put_maybe(body, self.place.as_ref(), PlaceInfo::write)?;
        put_maybe(body, self.contact.as_ref(), ContactInfo::write)?;
        put_maybe(body, self.comments.as_ref(), |comments, body| {
            body.extend(comments.count.to_le_bytes());
            body.push(comments.fresh.into());
            Ok(())
        })?;
        put_maybe(body, self.deed.as_ref(), DeedInfo::write)?;
        put_text(body, &self.via, LINE_MAX)
    }

    /// Скільки байтів займає в кадрі.
    pub(crate) fn wire_len(&self) -> usize {
        let parts = [
            keys_len(&self.keys),
            self.card.as_ref().map_or(0, WebCard::len),
            self.place.as_ref().map_or(0, PlaceInfo::len),
            self.contact.as_ref().map_or(0, ContactInfo::len),
            self.deed.as_ref().map_or(0, DeedInfo::len),
            self.via.len(),
        ];
        parts.into_iter().fold(12, usize::saturating_add)
    }
}

impl Gift {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(match r.u8()? {
            0 => Self::Phone,
            1 => {
                let (lat, long) = read_place(r)?;
                Self::Place(lat, long)
            }
            2 => Self::Peer(r.i64()?),
            _ => return Err(WireError::Value),
        })
    }

    fn write(self, body: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::Phone => body.push(0),
            Self::Place(lat, long) => {
                body.push(1);
                write_place(lat, long, body)?;
            }
            Self::Peer(peer) => {
                body.push(2);
                body.extend(peer.to_le_bytes());
            }
        }
        Ok(())
    }
}

impl Said {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(match r.u8()? {
            0 => {
                let (lat, long) = read_place(r)?;
                Self::Place(lat, long)
            }
            1 => Self::Contact(r.i64()?),
            _ => return Err(WireError::Value),
        })
    }

    fn write(self, body: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::Place(lat, long) => {
                body.push(0);
                write_place(lat, long, body)?;
            }
            Self::Contact(user) => {
                body.push(1);
                body.extend(user.to_le_bytes());
            }
        }
        Ok(())
    }
}

impl<'a> ForumAct<'a> {
    fn read(r: &mut Reader<'a>) -> Result<Self, WireError> {
        Ok(match r.u8()? {
            0 => Self::Flat(r.bool()?),
            1 => Self::Order(Numbers::read(r, TOPIC_PINS_MAX)?),
            _ => return Err(WireError::Value),
        })
    }

    fn write(self, body: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::Flat(on) => body.extend([0, on.into()]),
            Self::Order(topics) if topics.count() <= TOPIC_PINS_MAX => {
                body.push(1);
                body.extend(topics.bytes());
            }
            Self::Order(_) => return Err(WireError::Length),
        }
        Ok(())
    }
}

/// Тег: емодзі або номер документа. Порожнього емодзі не буває: це два записи одного.
fn read_tag<'a>(r: &mut Reader<'a>) -> Result<Reacting<'a>, WireError> {
    Ok(match r.u8()? {
        0 => match r.borrowed(LINE_MAX)? {
            "" => return Err(WireError::Value),
            emoji => Reacting::Emoji(emoji),
        },
        1 => Reacting::Custom(r.i64()?),
        _ => return Err(WireError::Value),
    })
}

fn write_tag(body: &mut Vec<u8>, tag: Reacting<'_>) -> Result<(), WireError> {
    match tag {
        Reacting::Emoji("") => return Err(WireError::Value),
        Reacting::Emoji(emoji) => {
            body.push(0);
            put_text(body, emoji, LINE_MAX)?;
        }
        Reacting::Custom(id) => {
            body.push(1);
            body.extend(id.to_le_bytes());
        }
    }
    Ok(())
}

impl<'a> Quest<'a> {
    fn read(r: &mut Reader<'a>) -> Result<Self, WireError> {
        Ok(Self {
            search: r.u32()?,
            chat: r.i64()?,
            topic: r.i32()?,
            filter: SearchFilter::read(r)?,
            from: r.i64()?,
            since: r.i32()?,
            until: r.i32()?,
            public: r.bool()?,
            tag: if r.bool()? { Some(read_tag(r)?) } else { None },
            query: r.borrowed(QUERY_MAX)?,
        })
    }

    fn write(self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.extend(self.search.to_le_bytes());
        body.extend(self.chat.to_le_bytes());
        body.extend(self.topic.to_le_bytes());
        self.filter.write(body)?;
        body.extend(self.from.to_le_bytes());
        body.extend(self.since.to_le_bytes());
        body.extend(self.until.to_le_bytes());
        body.extend([self.public, self.tag.is_some()].map(u8::from));
        if let Some(tag) = self.tag {
            write_tag(body, tag)?;
        }
        put_text(body, self.query, QUERY_MAX)
    }
}

impl<'a> ReachAsk<'a> {
    pub(crate) const fn kind(self) -> u16 {
        match self {
            Self::Press { .. } => PRESS,
            Self::Open { .. } => OPEN,
            Self::Give { .. } => GIVE,
            Self::Inline { .. } => INLINE,
            Self::InlineAct { .. } => INLINE_ACT,
            Self::Pick { .. } => PICK,
            Self::Hint { .. } => HINT,
            Self::Say { .. } => SAY,
            Self::Forum { .. } => FORUM,
            Self::Saved(_) => SAVED,
            Self::Join { .. } => JOIN,
            Self::Find(_) => FIND,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        Some(match kind {
            PRESS => 19,
            OPEN => 18,
            GIVE => 18 + 1 + 8,
            INLINE => 4 + 8 + 2 + MESSAGE_MAX,
            INLINE_ACT => 5,
            PICK => 4 + 2 + 8 + 4 + ReplyTo::LEN + 1,
            HINT => 4 + 8 + 4 + 1 + 2 + LINE_MAX,
            SAY => 4 + 8 + 4 + ReplyTo::LEN + 1 + 8,
            FORUM => 8 + 1 + 8 * TOPIC_PINS_MAX,
            SAVED => 1,
            JOIN => 5,
            FIND => 4 + 8 + 4 + 1 + 8 + 4 + 4 + 2 + 1 + 2 + LINE_MAX + 2 + QUERY_MAX,
            _ => return None,
        })
    }

    pub(crate) fn read(kind: u16, r: &mut Reader<'a>) -> Result<Self, WireError> {
        Ok(match kind {
            PRESS => Self::Press {
                chat: r.i64()?,
                id: r.i64()?,
                key: r.u16()?,
                how: known(r.u8()?, consent::ALL)?,
            },
            OPEN => Self::Open {
                chat: r.i64()?,
                id: r.i64()?,
                what: by_code(&THINGS, r.u8()?)?,
                sure: r.bool()?,
            },
            GIVE => Self::Give {
                chat: r.i64()?,
                id: r.i64()?,
                key: r.u16()?,
                what: Gift::read(r)?,
            },
            INLINE => Self::Inline {
                number: r.u32()?,
                chat: r.i64()?,
                text: r.borrowed(MESSAGE_MAX)?,
            },
            INLINE_ACT => Self::InlineAct {
                number: r.u32()?,
                act: by_code(&INLINE_ACTS, r.u8()?)?,
            },
            PICK => Self::Pick {
                number: r.u32()?,
                item: r.u16()?,
                chat: r.i64()?,
                topic: r.i32()?,
                reply: ReplyTo::read(r)?,
                quiet: r.bool()?,
            },
            HINT => Self::Hint {
                number: r.u32()?,
                chat: r.i64()?,
                topic: r.i32()?,
                what: by_code(&HINT_KINDS, r.u8()?)?,
                text: r.borrowed(LINE_MAX)?,
            },
            SAY => Self::Say {
                number: r.u32()?,
                chat: r.i64()?,
                topic: r.i32()?,
                reply: ReplyTo::read(r)?,
                what: Said::read(r)?,
            },
            FORUM => Self::Forum {
                chat: r.i64()?,
                act: ForumAct::read(r)?,
            },
            SAVED => Self::Saved(r.bool()?),
            JOIN => Self::Join {
                number: r.u32()?,
                yes: r.bool()?,
            },
            FIND => Self::Find(Quest::read(r)?),
            _ => return Err(WireError::Kind),
        })
    }

    pub(crate) fn write(self, body: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::Press { chat, id, key, how } => {
                put_ref(body, chat, id);
                body.extend(key.to_le_bytes());
                body.push(known(how, consent::ALL)?);
            }
            Self::Open {
                chat,
                id,
                what,
                sure,
            } => {
                put_ref(body, chat, id);
                body.extend([code(&THINGS, &what)?, sure.into()]);
            }
            Self::Give {
                chat,
                id,
                key,
                what,
            } => {
                put_ref(body, chat, id);
                body.extend(key.to_le_bytes());
                what.write(body)?;
            }
            Self::Inline { number, chat, text } => {
                body.extend(number.to_le_bytes());
                body.extend(chat.to_le_bytes());
                put_text(body, text, MESSAGE_MAX)?;
            }
            Self::InlineAct { number, act } => {
                body.extend(number.to_le_bytes());
                body.push(code(&INLINE_ACTS, &act)?);
            }
            Self::Pick {
                number,
                item,
                chat,
                topic,
                reply,
                quiet,
            } => {
                body.extend(number.to_le_bytes());
                body.extend(item.to_le_bytes());
                body.extend(chat.to_le_bytes());
                body.extend(topic.to_le_bytes());
                reply.write(body)?;
                body.push(quiet.into());
            }
            Self::Hint {
                number,
                chat,
                topic,
                what,
                text,
            } => {
                body.extend(number.to_le_bytes());
                body.extend(chat.to_le_bytes());
                body.extend(topic.to_le_bytes());
                body.push(code(&HINT_KINDS, &what)?);
                put_text(body, text, LINE_MAX)?;
            }
            Self::Say {
                number,
                chat,
                topic,
                reply,
                what,
            } => {
                body.extend(number.to_le_bytes());
                body.extend(chat.to_le_bytes());
                body.extend(topic.to_le_bytes());
                reply.write(body)?;
                what.write(body)?;
            }
            Self::Forum { chat, act } => {
                body.extend(chat.to_le_bytes());
                act.write(body)?;
            }
            Self::Saved(on) => body.push(on.into()),
            Self::Join { number, yes } => {
                body.extend(number.to_le_bytes());
                body.push(yes.into());
            }
            Self::Find(quest) => quest.write(body)?,
        }
        Ok(())
    }
}

impl BoardInfo {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            chat: r.i64()?,
            topic: r.i32()?,
            id: r.i64()?,
            flags: known(r.u8()?, board_bits::ALL)?,
            hint: r.string(LINE_MAX)?,
            keys: read_keys(r)?,
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.extend(self.chat.to_le_bytes());
        body.extend(self.topic.to_le_bytes());
        body.extend(self.id.to_le_bytes());
        body.push(known(self.flags, board_bits::ALL)?);
        put_text(body, &self.hint, LINE_MAX)?;
        write_keys(&self.keys, body)
    }
}

impl CommandList {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        let list = Self {
            chat: r.i64()?,
            menu: by_code(&MENUS, r.u8()?)?,
            commands: many(r, |r| {
                Ok(CommandInfo {
                    command: r.string(LINE_MAX)?,
                    about: r.string(LINE_MAX)?,
                    bot: r.string(LINE_MAX)?,
                })
            })?,
        };
        if list.commands.len() > COMMANDS_MAX {
            return Err(WireError::Value);
        }
        Ok(list)
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        if self.commands.len() > COMMANDS_MAX {
            return Err(WireError::Value);
        }
        body.extend(self.chat.to_le_bytes());
        body.push(code(&MENUS, &self.menu)?);
        put_count(body, self.commands.len())?;
        for one in &self.commands {
            for text in [&one.command, &one.about, &one.bot] {
                put_text(body, text, LINE_MAX)?;
            }
        }
        Ok(())
    }
}

impl PressStep {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(match r.u8()? {
            0 => Self::Done,
            1 => Self::Toast(r.string(TOAST_MAX)?),
            2 => Self::Alert(r.string(TOAST_MAX)?),
            3 => Self::Later(by_code(&KEY_KINDS, r.u8()?)?),
            4 => Self::Failed,
            5 => Self::AskPhone {
                bot: r.string(LINE_MAX)?,
            },
            6 => Self::AskPlace {
                bot: r.string(LINE_MAX)?,
            },
            7 => Self::AskLogin {
                bot: r.string(LINE_MAX)?,
                domain: r.string(LINE_MAX)?,
                write: r.bool()?,
                phone: r.bool()?,
            },
            8 => Self::Copy(r.string(FILL_MAX)?),
            9 => Self::Fill(r.string(FILL_MAX)?, r.bool()?),
            10 => Self::Poll(maybe(r, |r| r.bool())?),
            11 => Self::AskPeer {
                bot: r.string(LINE_MAX)?,
                whom: by_code(&WANTED, r.u8()?)?,
            },
            _ => return Err(WireError::Value),
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::Done => body.push(0),
            Self::Toast(text) => {
                body.push(1);
                put_text(body, text, TOAST_MAX)?;
            }
            Self::Alert(text) => {
                body.push(2);
                put_text(body, text, TOAST_MAX)?;
            }
            Self::Later(kind) => body.extend([3, code(&KEY_KINDS, kind)?]),
            Self::Failed => body.push(4),
            Self::AskPhone { bot } => {
                body.push(5);
                put_text(body, bot, LINE_MAX)?;
            }
            Self::AskPlace { bot } => {
                body.push(6);
                put_text(body, bot, LINE_MAX)?;
            }
            Self::AskLogin {
                bot,
                domain,
                write,
                phone,
            } => {
                body.push(7);
                put_text(body, bot, LINE_MAX)?;
                put_text(body, domain, LINE_MAX)?;
                body.extend([*write, *phone].map(u8::from));
            }
            Self::Copy(text) => {
                body.push(8);
                put_text(body, text, FILL_MAX)?;
            }
            Self::Fill(text, elsewhere) => {
                body.push(9);
                put_text(body, text, FILL_MAX)?;
                body.push((*elsewhere).into());
            }
            Self::Poll(quiz) => {
                body.push(10);
                put_maybe(body, quiz.as_ref(), |quiz, body| {
                    body.push((*quiz).into());
                    Ok(())
                })?;
            }
            Self::AskPeer { bot, whom } => {
                body.push(11);
                put_text(body, bot, LINE_MAX)?;
                body.push(code(&WANTED, whom)?);
            }
        }
        Ok(())
    }
}

impl Pressed {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            chat: r.i64()?,
            id: r.i64()?,
            key: r.u16()?,
            step: PressStep::read(r)?,
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        put_ref(body, self.chat, self.id);
        body.extend(self.key.to_le_bytes());
        self.step.write(body)
    }
}

impl InlineItem {
    const LEN: usize = 2 * (2 + LINE_MAX) + 8 + 1 + 3 * 4 + 2 + TINY_MAX;

    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            title: r.string(LINE_MAX)?,
            about: r.string(LINE_MAX)?,
            doc: r.i64()?,
            kind: MediaKind::from_code(r.u8()?).ok_or(WireError::Value)?,
            width: r.u32()?,
            height: r.u32()?,
            seconds: r.u32()?,
            tiny: r.bytes(TINY_MAX)?,
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        put_text(body, &self.title, LINE_MAX)?;
        put_text(body, &self.about, LINE_MAX)?;
        body.extend(self.doc.to_le_bytes());
        body.push(self.kind.code());
        for number in [self.width, self.height, self.seconds] {
            body.extend(number.to_le_bytes());
        }
        put_bytes(body, &self.tiny, TINY_MAX)
    }
}

/// Перелік, довший за межу, — порушення: ядро ріже його саме.
fn few<T>(all: &[T], max: usize) -> Result<(), WireError> {
    if all.len() > max {
        Err(WireError::Length)
    } else {
        Ok(())
    }
}

impl InlineList {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        let list = Self {
            number: r.u32()?,
            step: by_code(&INLINE_STEPS, r.u8()?)?,
            bot: r.string(LINE_MAX)?,
            hint: r.string(LINE_MAX)?,
            gallery: r.bool()?,
            start: r.bool()?,
            more: r.bool()?,
            button: r.string(LINE_MAX)?,
            items: many(r, InlineItem::read)?,
        };
        few(&list.items, INLINE_MAX)?;
        Ok(list)
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        few(&self.items, INLINE_MAX)?;
        body.extend(self.number.to_le_bytes());
        body.push(code(&INLINE_STEPS, &self.step)?);
        put_text(body, &self.bot, LINE_MAX)?;
        put_text(body, &self.hint, LINE_MAX)?;
        body.extend([self.gallery, self.start, self.more].map(u8::from));
        put_text(body, &self.button, LINE_MAX)?;
        put_count(body, self.items.len())?;
        self.items.iter().try_for_each(|item| item.write(body))
    }
}

impl HintList {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        let list = Self {
            number: r.u32()?,
            hints: many(r, |r| {
                Ok(Hint {
                    chat: r.i64()?,
                    title: r.string(LINE_MAX)?,
                    name: r.string(LINE_MAX)?,
                    photo: r.i64()?,
                })
            })?,
        };
        few(&list.hints, HINTS_MAX)?;
        Ok(list)
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        few(&self.hints, HINTS_MAX)?;
        body.extend(self.number.to_le_bytes());
        put_count(body, self.hints.len())?;
        for hint in &self.hints {
            body.extend(hint.chat.to_le_bytes());
            put_text(body, &hint.title, LINE_MAX)?;
            put_text(body, &hint.name, LINE_MAX)?;
            body.extend(hint.photo.to_le_bytes());
        }
        Ok(())
    }
}

impl JoinInfo {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        let info = Self {
            number: r.u32()?,
            step: by_code(&INVITE_STEPS, r.u8()?)?,
            title: r.string(LINE_MAX)?,
            about: r.string(CARD_TEXT_MAX)?,
            channel: r.bool()?,
            members: r.u32()?,
            names: many(r, |r| r.string(LINE_MAX))?,
            request: r.bool()?,
            trust: read_trust(r)?,
        };
        few(&info.names, FACES_MAX)?;
        Ok(info)
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        few(&self.names, FACES_MAX)?;
        body.extend(self.number.to_le_bytes());
        body.push(code(&INVITE_STEPS, &self.step)?);
        put_text(body, &self.title, LINE_MAX)?;
        put_text(body, &self.about, CARD_TEXT_MAX)?;
        body.push(self.channel.into());
        body.extend(self.members.to_le_bytes());
        put_count(body, self.names.len())?;
        for name in &self.names {
            put_text(body, name, LINE_MAX)?;
        }
        body.push(self.request.into());
        write_trust(body, self.trust)
    }
}

impl SavedList {
    const TAG: usize = 2 * (2 + LINE_MAX) + 8 + 4;
    const CHAT: usize = 4 + 8 + 1 + 2 * (2 + LINE_MAX) + 8 + 1 + 4;

    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        let list = Self {
            chat: r.i64()?,
            loading: r.bool()?,
            premium: r.bool()?,
            tags: many(r, |r| {
                Ok(SavedTag {
                    emoji: r.string(LINE_MAX)?,
                    custom: r.i64()?,
                    title: r.string(LINE_MAX)?,
                    count: r.u32()?,
                })
            })?,
            chats: many(r, |r| {
                Ok(SavedChat {
                    topic: r.i32()?,
                    from: r.i64()?,
                    kind: ChatKind::read(r)?,
                    title: r.string(LINE_MAX)?,
                    photo: r.i64()?,
                    pinned: r.bool()?,
                    date: r.i32()?,
                    text: r.string(LINE_MAX)?,
                })
            })?,
        };
        few(&list.tags, TAGS_MAX)?;
        few(&list.chats, SAVED_MAX)?;
        Ok(list)
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        few(&self.tags, TAGS_MAX)?;
        few(&self.chats, SAVED_MAX)?;
        body.extend(self.chat.to_le_bytes());
        body.extend([self.loading, self.premium].map(u8::from));
        put_count(body, self.tags.len())?;
        for tag in &self.tags {
            put_text(body, &tag.emoji, LINE_MAX)?;
            body.extend(tag.custom.to_le_bytes());
            put_text(body, &tag.title, LINE_MAX)?;
            body.extend(tag.count.to_le_bytes());
        }
        put_count(body, self.chats.len())?;
        for chat in &self.chats {
            body.extend(chat.topic.to_le_bytes());
            body.extend(chat.from.to_le_bytes());
            body.push(chat.kind.code());
            put_text(body, &chat.title, LINE_MAX)?;
            body.extend(chat.photo.to_le_bytes());
            body.push(chat.pinned.into());
            body.extend(chat.date.to_le_bytes());
            put_text(body, &chat.text, LINE_MAX)?;
        }
        Ok(())
    }
}

/// Усі кнопки з найдовшими написами.
const KEYS_BYTES_MAX: usize = 2 + KEYS_MAX * (2 + 4 + LINE_MAX);

impl ReachNews {
    pub(crate) const fn kind(&self) -> u16 {
        match self {
            Self::Board(_) => BOARD,
            Self::Commands(_) => COMMANDS,
            Self::Pressed(_) => PRESSED,
            Self::Inline(_) => INLINE_LIST,
            Self::Hints(_) => HINTS,
            Self::Invite(_) => INVITE,
            Self::Saved(_) => SAVED_LIST,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            BOARD => Some(23 + LINE_MAX + KEYS_BYTES_MAX),
            COMMANDS => Some(11 + COMMANDS_MAX * 3 * (2 + LINE_MAX)),
            PRESSED => Some(18 + 4 + FILL_MAX),
            INLINE_LIST => Some(10 + 3 * (2 + LINE_MAX) + INLINE_MAX * InlineItem::LEN),
            HINTS => Some(6 + HINTS_MAX * (16 + 2 * (2 + LINE_MAX))),
            INVITE => Some(64 + 2 + LINE_MAX + CARD_TEXT_MAX + FACES_MAX * (2 + LINE_MAX)),
            SAVED_LIST => Some(14 + TAGS_MAX * SavedList::TAG + SAVED_MAX * SavedList::CHAT),
            _ => None,
        }
    }

    pub(crate) fn read(kind: u16, r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(match kind {
            BOARD => Self::Board(BoardInfo::read(r)?),
            COMMANDS => Self::Commands(CommandList::read(r)?),
            PRESSED => Self::Pressed(Pressed::read(r)?),
            INLINE_LIST => Self::Inline(InlineList::read(r)?),
            HINTS => Self::Hints(HintList::read(r)?),
            INVITE => Self::Invite(JoinInfo::read(r)?),
            SAVED_LIST => Self::Saved(SavedList::read(r)?),
            _ => return Err(WireError::Kind),
        })
    }

    pub(crate) fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::Board(board) => board.write(body),
            Self::Commands(list) => list.write(body),
            Self::Pressed(pressed) => pressed.write(body),
            Self::Inline(list) => list.write(body),
            Self::Hints(list) => list.write(body),
            Self::Invite(info) => info.write(body),
            Self::Saved(list) => list.write(body),
        }
    }
}

#[cfg(test)]
pub(crate) mod samples {
    use super::*;

    fn keys() -> Keys {
        let key = |(place, kind)| KeyInfo {
            text: format!("Кнопка {place}"),
            kind,
            look: KEY_LOOKS.into_iter().cycle().nth(place).unwrap(),
        };
        let all: Vec<KeyInfo> = KEY_KINDS.into_iter().enumerate().map(key).collect();
        all.chunks(4).map(<[KeyInfo]>::to_vec).collect()
    }

    pub(crate) fn reach() -> MessageReach {
        MessageReach {
            keys: keys(),
            card: Some(WebCard {
                site: "Сайт".into(),
                title: "Заголовок".into(),
                text: "Опис\nу два рядки".into(),
                url: "example.org/a".into(),
                large: true,
                seconds: 7,
            }),
            place: Some(PlaceInfo {
                lat: 50_450_100,
                long: -30_523_400,
                title: "Кав'ярня".into(),
                address: "Вулиця, 1".into(),
                until: 9,
            }),
            contact: Some(ContactInfo {
                name: "Олена".into(),
                phone: "380441234567".into(),
                user: 42,
                known: true,
            }),
            comments: Some(CommentsInfo {
                count: 3,
                fresh: true,
            }),
            deed: Some(DeedInfo {
                kind: DeedKind::Added,
                number: -5,
                text: "слова".into(),
                names: vec!["Олена".into(), "Богдан".into()],
            }),
            via: "Бот".into(),
        }
    }

    pub(crate) fn asks() -> Vec<ReachAsk<'static>> {
        let (chat, id) = (-1_000_000_000_009, 7);
        let mut all: Vec<ReachAsk<'static>> = THINGS
            .into_iter()
            .map(|what| ReachAsk::Open {
                chat,
                id,
                what,
                sure: what == Thing::Card,
            })
            .collect();
        let gifts = [
            Gift::Phone,
            Gift::Place(50_450_000, 30_520_000),
            Gift::Peer(42),
        ];
        all.extend(gifts.map(|what| ReachAsk::Give {
            chat,
            id,
            key: 4,
            what,
        }));
        all.push(ReachAsk::Press {
            chat,
            id,
            key: 99,
            how: consent::SURE | consent::PHONE,
        });
        all.extend(INLINE_ACTS.map(|act| ReachAsk::InlineAct { number: 8, act }));
        all.extend(HINT_KINDS.map(|what| ReachAsk::Hint {
            number: 8,
            chat,
            topic: 2,
            what,
            text: "ол",
        }));
        let said = [Said::Place(50_450_000, 30_520_000), Said::Contact(42)];
        all.extend(said.map(|what| ReachAsk::Say {
            number: 8,
            chat,
            topic: 2,
            reply: 7.into(),
            what,
        }));
        // Два номери тем: 1 і 2.
        const TOPICS: &[u8] = &[1, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0];
        let topics = Numbers::new(TOPICS).unwrap();
        let acts = [ForumAct::Flat(true), ForumAct::Order(topics)];
        all.extend(acts.map(|act| ReachAsk::Forum { chat, act }));
        let tags = [
            None,
            Some(Reacting::Emoji("👍")),
            Some(Reacting::Custom(-9)),
        ];
        all.extend(tags.map(|tag| {
            ReachAsk::Find(Quest {
                search: 5,
                chat,
                topic: 2,
                filter: SearchFilter::Media,
                from: 42,
                since: 100,
                until: 200,
                public: tag.is_none(),
                tag,
                query: "#слово",
            })
        }));
        all.extend([
            ReachAsk::Inline {
                number: 8,
                chat,
                text: "@some_bot запит",
            },
            ReachAsk::Pick {
                number: 8,
                item: 3,
                chat,
                topic: 2,
                reply: ReplyTo {
                    id: 7,
                    start: 1,
                    len: 3,
                },
                quiet: true,
            },
            ReachAsk::Saved(true),
            ReachAsk::Join {
                number: 8,
                yes: true,
            },
        ]);
        all
    }

    pub(crate) fn news() -> Vec<ReachNews> {
        let bot = || "Бот".to_owned();
        let steps = [
            PressStep::Done,
            PressStep::Toast("слово".into()),
            PressStep::Alert("увага".into()),
            PressStep::Later(KeyKind::Pay),
            PressStep::Failed,
            PressStep::AskPhone { bot: bot() },
            PressStep::AskPlace { bot: bot() },
            PressStep::AskLogin {
                bot: bot(),
                domain: "example.org".into(),
                write: true,
                phone: false,
            },
            PressStep::Copy("скопійоване".into()),
            PressStep::Fill("@bot запит".into(), true),
            PressStep::Poll(None),
            PressStep::Poll(Some(true)),
            PressStep::AskPeer {
                bot: bot(),
                whom: PeerWanted::Channel,
            },
        ];
        let pressed = steps.map(|step| {
            ReachNews::Pressed(Pressed {
                chat: 5,
                id: 7,
                key: 3,
                step,
            })
        });
        let mut all: Vec<ReachNews> = pressed.into();
        all.push(ReachNews::Board(BoardInfo {
            chat: 5,
            topic: 2,
            id: 7,
            flags: board_bits::ALL,
            hint: "Відповідь".into(),
            keys: keys(),
        }));
        all.extend(INLINE_STEPS.map(|step| {
            ReachNews::Inline(InlineList {
                number: 8,
                step,
                bot: bot(),
                hint: "Що шукати?".into(),
                gallery: true,
                start: true,
                more: true,
                button: "Увійти".into(),
                items: vec![InlineItem {
                    title: "Кіт".into(),
                    about: "Рудий".into(),
                    doc: 9,
                    kind: MediaKind::Gif,
                    width: 4,
                    height: 3,
                    seconds: 2,
                    tiny: vec![1, 2],
                }],
            })
        }));
        all.push(ReachNews::Hints(HintList {
            number: 8,
            hints: vec![Hint {
                chat: 42,
                title: "Олена".into(),
                name: "olena".into(),
                photo: 6,
            }],
        }));
        all.extend(INVITE_STEPS.map(|step| {
            ReachNews::Invite(JoinInfo {
                number: 8,
                step,
                title: "Клуб".into(),
                about: "Опис\nу два рядки".into(),
                channel: true,
                members: 12,
                names: vec!["Олена".into()],
                request: true,
                trust: Trust::default(),
            })
        }));
        all.push(ReachNews::Saved(SavedList {
            chat: 1,
            loading: true,
            premium: true,
            tags: vec![SavedTag {
                emoji: "👍".into(),
                custom: 0,
                title: "Добре".into(),
                count: 3,
            }],
            chats: vec![SavedChat {
                topic: 2,
                from: 42,
                kind: ChatKind::Person,
                title: "Олена".into(),
                photo: 6,
                pinned: true,
                date: 7,
                text: "уривок".into(),
            }],
        }));
        all.extend(MENUS.map(|menu| {
            ReachNews::Commands(CommandList {
                chat: 5,
                menu,
                commands: vec![CommandInfo {
                    command: "start".into(),
                    about: "Почати".into(),
                    bot: "some_bot".into(),
                }],
            })
        }));
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_deeds_are_frozen() {
        // Коди лежать у базі: порядок переліку не міняється, нові — в кінець.
        assert_eq!(DeedKind::Added.code(), 0);
        assert_eq!(DeedKind::TopicMade.code(), 22);
        assert_eq!(DeedKind::Said.code(), 53);
        assert_eq!(DeedKind::Free.code(), 60);
        assert_eq!(DeedKind::from_code(61), None);
    }

    #[test]
    fn what_is_attached_fits_its_length() {
        let mut body = Vec::new();
        let reach = samples::reach();
        reach.write(&mut body).unwrap();
        assert!(body.len() <= reach.wire_len());
        let mut r = Reader::new(&body);
        assert!(MessageReach::read(&mut r).unwrap() == reach);
        assert!(r.end().is_ok());
        let mut empty = Vec::new();
        MessageReach::default().write(&mut empty).unwrap();
        assert!(empty.len() <= MessageReach::default().wire_len());
    }

    #[test]
    fn a_row_without_keys_is_refused() {
        // Номер кнопки рахують підряд: порожній ряд нічого не міняє, але дає два записи одного.
        assert!(write_keys(&vec![Vec::new()], &mut Vec::new()).is_err());
        let key = samples::reach().keys.concat().remove(0);
        assert!(write_keys(&vec![vec![key; KEYS_MAX + 1]], &mut Vec::new()).is_err());
    }

    #[test]
    fn a_place_is_on_earth() {
        assert!(is_on_earth(90_000_000, -180_000_000));
        assert!(!is_on_earth(90_000_001, 0));
        assert!(!is_on_earth(i32::MIN, 0));
    }
}
