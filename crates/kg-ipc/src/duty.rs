//! Реакції, опитування, відкладене, реклама, картка чату й посилання.
//!
//! Чого UI не називає сам: адреси посилань, рекламу й варіанти відповідей. Він каже лише «друга
//! мітка цього повідомлення» чи «третя відповідь», а решту ядро бере з бази: UI-процес мережі не
//! має, і довільна адреса в браузері була б їй заміною (інваріант 17). Попросити відкрити котресь
//! із надісланих людині посилань зламаний UI може й сам: цього звідси не видно.

use crate::actions::ReplyTo;
use crate::chats::{
    ChatKind, ChatRefusal, LINE_MAX, MESSAGE_MAX, Message, SHOWN_MESSAGE_MAX, many, put_count,
    read_messages, write_messages,
};
use crate::extra::{ANSWERS_MAX, POLL_TEXT_MAX, ReactionMark, SOLUTION_MAX, poll_bits};
use crate::frame::MAX_BODY;
use crate::marks::{MARKS_BYTES_MAX, Mark, URL_MAX, marks_len, put_marks, read_marks, unpack};
use crate::talk::Numbers;
use crate::wire::{Reader, WireError, by_code, code, put_bytes, put_text};

/// Реакцій, з яких можна вибрати.
pub const CHOICE_MAX: usize = 200;
/// Скільки людей назвати боту прямо — і дозволених, і вилучених.
pub const BOT_CHATS_MAX: usize = 100;
/// Що реклама каже про рекламодавця, байтів.
pub const SPONSOR_MAX: usize = 2048;
/// Дата «коли людина буде в мережі»: так її називає сервер.
pub const WHEN_ONLINE: i32 = 0x7fff_fffe;

/// Реклам за раз.
const ADS_MAX: usize = 50;
/// Замість номера варіанта: скарга лише починається.
const BEGIN: u8 = 0xff;
/// Стільки займає нове опитування: питання, відповіді й переноси між ними.
const POLL_MAX: usize = (ANSWERS_MAX + 1) * (POLL_TEXT_MAX + 1);

const REACT: u16 = 0x5a;
const POLL: u16 = 0x5b;
const LATER: u16 = 0x5c;
const AD: u16 = 0x5d;
const ABOUT: u16 = 0x5e;
const LINK: u16 = 0x5f;

const CHOICE: u16 = 0x159;
const LATER_LIST: u16 = 0x15a;
const ADS: u16 = 0x15b;
const CARD: u16 = 0x15c;
const FACTS: u16 = 0x15d;
const BOTS: u16 = 0x15e;
const LINKED: u16 = 0x15f;

/// Права бізнес-бота: [`BotInfo::rights`]. Екран підключення показує їх усі.
pub mod bot_rights {
    /// Відповідати від нашого імені.
    pub const REPLY: u32 = 1;
    /// Позначати прочитаним.
    pub const READ: u32 = 1 << 1;
    /// Видаляти надіслане.
    pub const DELETE_SENT: u32 = 1 << 2;
    /// Видаляти одержане.
    pub const DELETE_RECEIVED: u32 = 1 << 3;
    /// Міняти ім'я.
    pub const NAME: u32 = 1 << 4;
    /// Міняти «про себе».
    pub const BIO: u32 = 1 << 5;
    /// Міняти фото.
    pub const PHOTO: u32 = 1 << 6;
    /// Міняти @ім'я.
    pub const USERNAME: u32 = 1 << 7;
    /// Бачити подарунки й зірки.
    pub const GIFTS: u32 = 1 << 8;
    /// Продавати подарунки.
    pub const SELL_GIFTS: u32 = 1 << 9;
    /// Міняти налаштування подарунків.
    pub const GIFT_SETTINGS: u32 = 1 << 10;
    /// Передавати й покращувати подарунки.
    pub const MOVE_GIFTS: u32 = 1 << 11;
    /// Передавати зірки.
    pub const STARS: u32 = 1 << 12;
    /// Керувати історіями.
    pub const STORIES: u32 = 1 << 13;

    pub(crate) const ALL: u32 = (1 << 14) - 1;
}

/// З ким працює бізнес-бот: [`BotInfo::who`].
pub mod bot_chats {
    /// Наявні чати.
    pub const EXISTING: u32 = 1;
    /// Нові чати.
    pub const NEW: u32 = 1 << 1;
    /// Контакти.
    pub const CONTACTS: u32 = 1 << 2;
    /// Не контакти.
    pub const STRANGERS: u32 = 1 << 3;
    /// Навпаки: з усіма, крім названих.
    pub const EXCEPT: u32 = 1 << 4;

    pub(crate) const ALL: u32 = (1 << 5) - 1;
}

/// Чим реагуємо. Зірок не шлемо: це гроші.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Reacting<'a> {
    /// Звичайним емодзі.
    Emoji(&'a str),
    /// Своїм емодзі: номер документа.
    Custom(i64),
}

/// Що зробити з реакціями повідомлення.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ReactAct<'a> {
    /// Чим тут можна реагувати. Відповідь — [`DutyNews::Choice`].
    Choice,
    /// Поставити чи забрати.
    Set(bool, Reacting<'a>),
}

/// Нове опитування.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct NewPoll<'a> {
    /// Номер, який вигадав UI: з ним прийде [`DutyNews::Posted`].
    pub number: u32,
    /// Куди.
    pub chat: i64,
    /// Тема; 0 — без теми.
    pub topic: i32,
    /// [`poll_bits::PUBLIC`], [`poll_bits::MULTIPLE`], [`poll_bits::QUIZ`].
    pub flags: u32,
    /// Правильна відповідь вікторини.
    pub correct: u8,
    /// Її пояснення.
    pub solution: &'a str,
    /// Питання, а далі кожна відповідь — із нового рядка.
    pub text: &'a str,
}

/// Дія з опитуванням.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PollAsk<'a> {
    /// Проголосувати: номери відповідей по порядку. Порожньо — забрати голос.
    Vote {
        /// Чат.
        chat: i64,
        /// Повідомлення.
        id: i64,
        /// Номери відповідей.
        answers: &'a [u8],
    },
    /// Закрити своє.
    Close {
        /// Чат.
        chat: i64,
        /// Повідомлення.
        id: i64,
    },
    /// Створити.
    New(NewPoll<'a>),
}

/// Відкладені повідомлення чату.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LaterAsk<'a> {
    /// Показати їх; 0 — вже не показуємо.
    Watch(i64),
    /// Відкласти нове.
    Send {
        /// Номер, який вигадав UI: з ним прийде [`DutyNews::Posted`].
        number: u32,
        /// Куди.
        chat: i64,
        /// Тема; 0 — без теми.
        topic: i32,
        /// На що відповідь.
        reply: ReplyTo,
        /// Коли, Unix; [`WHEN_ONLINE`] — щойно людина буде в мережі.
        date: i32,
        /// Оформлення.
        marks: &'a [u8],
        /// Текст.
        text: &'a str,
    },
    /// Перенести на інший час.
    Move {
        /// Чат.
        chat: i64,
        /// Номер серед відкладених.
        id: i32,
        /// Коли.
        date: i32,
    },
    /// Надіслати вже.
    Now {
        /// Чат.
        chat: i64,
        /// Номер серед відкладених.
        id: i32,
    },
    /// Викинути.
    Delete {
        /// Чат.
        chat: i64,
        /// Номер серед відкладених.
        id: i32,
    },
}

/// Дія з рекламою.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AdAct {
    /// Її текст показано цілим.
    Seen,
    /// Натиснули.
    Click {
        /// На фото чи відео, а не на кнопку.
        media: bool,
        /// Відео було на весь екран.
        full: bool,
    },
    /// Людина погодилась відкрити адресу.
    Go,
    /// Поскаржитись: `None` — спитати варіанти, далі — номер вибраного.
    Report(Option<u8>),
}

/// Картка чату, подробиці повідомлення, захист вмісту й бізнес-боти.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AboutAsk<'a> {
    /// Картка чату; оновлюється, доки він відкритий.
    Card(i64),
    /// Подробиці повідомлення (F56).
    Facts {
        /// Чат.
        chat: i64,
        /// Повідомлення.
        id: i64,
    },
    /// Заборонити чи дозволити копіювати й пересилати (F301).
    Protect {
        /// Чат.
        chat: i64,
        /// Заборонити.
        on: bool,
    },
    /// Відповісти на прохання зняти заборону.
    Unprotect {
        /// Чат.
        chat: i64,
        /// Повідомлення з проханням.
        id: i64,
        /// Зняти.
        yes: bool,
    },
    /// Спинити бізнес-бота в чаті чи пустити далі (F315).
    Pause {
        /// Чат.
        chat: i64,
        /// Спинити.
        on: bool,
    },
    /// Прибрати бізнес-бота з чату назовсім.
    Unmanage(i64),
    /// Відкрити керування ботом: адресу знає ядро.
    Manage {
        /// Чат.
        chat: i64,
        /// Адресу людина вже бачила.
        sure: bool,
    },
    /// Підключені боти.
    Bots,
    /// Знайти бота за @ім'ям.
    FindBot(&'a str),
    /// Підключити або змінити підключення.
    Connect {
        /// Бот.
        bot: i64,
        /// [`bot_rights`].
        rights: u32,
        /// [`bot_chats`].
        who: u32,
        /// Скільки перших із `chats` дозволено; решту вилучено.
        chosen: u16,
        /// Люди.
        chats: Numbers<'a>,
    },
    /// Відключити.
    Disconnect(i64),
}

/// Посилання.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LinkAsk {
    /// Відкрити мітку повідомлення.
    Mark {
        /// Чат.
        chat: i64,
        /// Повідомлення.
        id: i64,
        /// Котра з його міток.
        at: u16,
        /// Адресу людина вже бачила.
        sure: bool,
    },
    /// Почати розмову з ботом, на якого привело посилання.
    Start(i64),
}

/// Прохання до ядра.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DutyAsk<'a> {
    /// Реакції.
    React {
        /// Чат.
        chat: i64,
        /// Повідомлення.
        id: i64,
        /// Що зробити.
        act: ReactAct<'a>,
    },
    /// Опитування.
    Poll(PollAsk<'a>),
    /// Відкладене.
    Later(LaterAsk<'a>),
    /// Реклама.
    Ad {
        /// Її номер у цьому сеансі.
        ad: u32,
        /// Що сталось.
        act: AdAct,
    },
    /// Картка, подробиці, захист, боти.
    About(AboutAsk<'a>),
    /// Посилання.
    Link(LinkAsk),
}

/// Чим можна відреагувати.
#[derive(Clone, PartialEq, Eq)]
pub struct ReactionChoice {
    /// Чат.
    pub chat: i64,
    /// Повідомлення.
    pub id: i64,
    /// Скільки різних можна поставити.
    pub limit: u16,
    /// Чим. Порожньо — тут не можна.
    pub marks: Vec<ReactionMark>,
}

/// Відкладені повідомлення чату. Номери в них свої, а дата — коли підуть.
#[derive(Clone, PartialEq, Eq)]
pub struct LaterList {
    /// Чат.
    pub chat: i64,
    /// Сервер ще не відповів.
    pub loading: bool,
    /// Повідомлення.
    pub messages: Vec<Message>,
}

/// Що сервер сказав про відкладене чи опитування: набране досі в UI, і вернути його в поле може лише
/// він.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Posted {
    /// Номер із прохання.
    pub number: u32,
    /// Чому не взяв; `None` — узяв.
    pub why: Option<ChatRefusal>,
}

/// Де показувати рекламу.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdPlace {
    /// Під останнім дописом каналу.
    Post,
    /// Панеллю над чатом із ботом.
    Bar,
    /// Серед знайдених чатів.
    Search,
}

const AD_PLACES: [AdPlace; 3] = [AdPlace::Post, AdPlace::Bar, AdPlace::Search];

/// Одна реклама. Показувати всю: так вимагають умови API.
#[derive(Clone, PartialEq, Eq)]
pub struct AdInfo {
    /// Номер у цьому сеансі.
    pub ad: u32,
    /// Позначка «Рекомендоване» замість «Реклама».
    pub recommended: bool,
    /// Можна поскаржитись.
    pub can_report: bool,
    /// Заголовок.
    pub title: String,
    /// Текст.
    pub text: String,
    /// Його оформлення.
    pub marks: Vec<Mark>,
    /// Напис на кнопці.
    pub button: String,
    /// Хто рекламодавець; порожнє — не сказано.
    pub sponsor: String,
    /// Що ще про нього сказано.
    pub more: String,
    /// Колір акценту; -1 — звичайний.
    pub color: i32,
    /// Знайдений чат; 0 — це не пошук.
    pub chat: i64,
    /// Що про нього каже Telegram.
    pub trust: Trust,
}

/// Реклама чату чи пошуку.
#[derive(Clone, PartialEq, Eq)]
pub struct AdList {
    /// Чат; 0 — пошук.
    pub chat: i64,
    /// Де показувати.
    pub place: AdPlace,
    /// Скільки дописів мусить бути між двома; 0 — реклама лише одна.
    pub between: u32,
    /// Сама реклама.
    pub ads: Vec<AdInfo>,
}

/// Хід скарги на рекламу.
#[derive(Clone, PartialEq, Eq)]
pub struct AdReport {
    /// На яку.
    pub ad: u32,
    /// Що далі.
    pub step: AdStep,
    /// Заголовок вибору.
    pub title: String,
    /// Варіанти, як їх назвав сервер.
    pub options: Vec<String>,
}

/// Крок скарги.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdStep {
    /// Вибрати варіант.
    Choose,
    /// Прийнято.
    Done,
    /// Реклами більше не буде: Premium.
    Hidden,
    /// Для цього потрібен Premium.
    Premium,
    /// Реклама вже недійсна.
    Expired,
    /// Не вийшло.
    Failed,
}

const AD_STEPS: [AdStep; 6] = [
    AdStep::Choose,
    AdStep::Done,
    AdStep::Hidden,
    AdStep::Premium,
    AdStep::Expired,
    AdStep::Failed,
];

/// Що про чат каже Telegram (F304).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Trust {
    /// Нічого.
    #[default]
    None,
    /// Підтверджений.
    Verified,
    /// Шахрайство.
    Scam,
    /// Видає себе за іншого.
    Fake,
}

const TRUSTS: [Trust; 4] = [Trust::None, Trust::Verified, Trust::Scam, Trust::Fake];

/// Хто заборонив копіювати й пересилати.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Guard {
    /// Ніхто.
    Off,
    /// Ми.
    Mine,
    /// Співрозмовник: зняти можна лише його згодою.
    Theirs,
    /// Власник групи чи каналу.
    Chat,
}

const GUARDS: [Guard; 4] = [Guard::Off, Guard::Mine, Guard::Theirs, Guard::Chat];

/// Панель «Чатом керує бот».
#[derive(Clone, PartialEq, Eq)]
pub struct BotBar {
    /// Бот.
    pub bot: i64,
    /// Його ім'я.
    pub name: String,
    /// Може відповідати від нашого імені.
    pub can_reply: bool,
    /// Спинений.
    pub paused: bool,
}

/// Картка чату.
#[derive(Clone, PartialEq, Eq)]
pub struct CardInfo {
    /// Чат (F57).
    pub chat: i64,
    /// З ким.
    pub kind: ChatKind,
    /// Подробиць сервер ще не прислав.
    pub loading: bool,
    /// @ім'я без @; порожнє — немає.
    pub name: String,
    /// Про себе.
    pub about: String,
    /// Скільки учасників; 0 — невідомо.
    pub members: u32,
    /// Дата-центр фото (F77); 0 — невідомо.
    pub dc: u8,
    /// Позначка Telegram.
    pub trust: Trust,
    /// Людина сидить із неофіційного застосунку, гіршого за умови безпеки Telegram.
    pub risk: bool,
    /// Хто захистив вміст.
    pub guard: Guard,
    /// Захист можна міняти.
    pub can_guard: bool,
    /// Є відкладені повідомлення.
    pub later: bool,
    /// Чатом керує бот.
    pub bot: Option<BotBar>,
}

/// Подробиці повідомлення (F56). Нуль і порожнє — такого в нього немає.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct FactsInfo {
    /// Чат.
    pub chat: i64,
    /// Номер.
    pub id: i64,
    /// Хто написав.
    pub from: i64,
    /// Коли.
    pub date: i32,
    /// Коли редаговано.
    pub edited: i32,
    /// Через якого бота.
    pub via: i64,
    /// Переглядів.
    pub views: u32,
    /// Пересилань.
    pub forwards: u32,
    /// Звідки переслано.
    pub origin: i64,
    /// Коли написано там.
    pub origin_date: i32,
    /// Альбом.
    pub album: i64,
    /// Дата-центр файла.
    pub dc: u8,
    /// Номер файла.
    pub file: i64,
    /// Довжина файла.
    pub size: u64,
    /// Його тип.
    pub mime: String,
}

/// Чат із назвою.
#[derive(Clone, PartialEq, Eq)]
pub struct Named {
    /// Чат.
    pub chat: i64,
    /// Назва.
    pub title: String,
}

/// Підключений бізнес-бот.
#[derive(Clone, PartialEq, Eq)]
pub struct BotInfo {
    /// Бот.
    pub bot: i64,
    /// Його ім'я.
    pub name: String,
    /// Що про нього каже Telegram.
    pub trust: Trust,
    /// [`bot_rights`].
    pub rights: u32,
    /// [`bot_chats`].
    pub who: u32,
    /// Названі прямо.
    pub chosen: Vec<Named>,
    /// Вилучені.
    pub except: Vec<Named>,
    /// Названо всіх. Урізаний перелік зберігати не можна: кого в ньому немає, того бот побачив би.
    pub whole: bool,
    /// Коли підключено; 0 — невідомо.
    pub date: i32,
    /// З якого пристрою.
    pub device: String,
    /// Звідки.
    pub location: String,
}

/// Бот, знайдений за @ім'ям.
#[derive(Clone, PartialEq, Eq)]
pub struct FoundBot {
    /// Бот; 0 — такого немає.
    pub bot: i64,
    /// Ім'я.
    pub name: String,
    /// Що про нього каже Telegram.
    pub trust: Trust,
    /// Його можна підключити.
    pub business: bool,
}

/// Бізнес-боти акаунта.
#[derive(Clone, PartialEq, Eq)]
pub struct BotList {
    /// Сервер ще не відповів.
    pub loading: bool,
    /// Підключені.
    pub bots: Vec<BotInfo>,
    /// Що знайшли.
    pub found: Option<FoundBot>,
}

/// Що сталось із посиланням.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkStep {
    /// Показати адресу й спитати.
    Confirm,
    /// Відкрито поза застосунком.
    Opened,
    /// Веде в чат: відкрити його.
    Chat,
    /// Веде в бота, якому є що передати: спершу кнопка «Почати».
    Start,
    /// Такого ще не вміємо.
    Unsupported,
    /// Нічого не знайшли або не відкрилось.
    Failed,
}

const LINK_STEPS: [LinkStep; 6] = [
    LinkStep::Confirm,
    LinkStep::Opened,
    LinkStep::Chat,
    LinkStep::Start,
    LinkStep::Unsupported,
    LinkStep::Failed,
];

/// Куди привело посилання.
#[derive(Clone, PartialEq, Eq)]
pub struct LinkInfo {
    /// Що далі.
    pub step: LinkStep,
    /// Реклама, з якої воно; 0 — з повідомлення.
    pub ad: u32,
    /// Адреса.
    pub url: String,
    /// Чат.
    pub chat: i64,
    /// Тема.
    pub topic: i32,
    /// Повідомлення; 0 — чат від місця, де спинились.
    pub at: i64,
}

/// Новини для UI.
#[derive(Clone, PartialEq, Eq)]
pub enum DutyNews {
    /// Чим можна відреагувати.
    Choice(ReactionChoice),
    /// Відкладене.
    Later(LaterList),
    /// Відповідь на нове відкладене чи опитування.
    Posted(Posted),
    /// Реклама.
    Ads(AdList),
    /// Хід скарги на неї.
    Report(AdReport),
    /// Картка чату.
    Card(Box<CardInfo>),
    /// Подробиці повідомлення.
    Facts(FactsInfo),
    /// Бізнес-боти.
    Bots(BotList),
    /// Посилання.
    Link(LinkInfo),
}

fn put_id(body: &mut Vec<u8>, chat: i64, id: i64) {
    body.extend(chat.to_le_bytes());
    body.extend(id.to_le_bytes());
}

fn put_later(body: &mut Vec<u8>, chat: i64, id: i32) {
    body.extend(chat.to_le_bytes());
    body.extend(id.to_le_bytes());
}

const NEW_POLL_BITS: u32 = poll_bits::PUBLIC | poll_bits::MULTIPLE | poll_bits::QUIZ;

/// Питання й від двох відповідей, жодної порожньої.
fn is_poll(poll: &NewPoll<'_>) -> bool {
    let lines = || poll.text.split('\n');
    let answers = lines().count().saturating_sub(1);
    let quiz = poll.flags & poll_bits::QUIZ != 0;
    poll.flags & !NEW_POLL_BITS == 0
        && (2..=ANSWERS_MAX).contains(&answers)
        && lines().all(|line| !line.trim().is_empty() && line.len() <= POLL_TEXT_MAX)
        && if quiz {
            usize::from(poll.correct) < answers
        } else {
            poll.correct == 0 && poll.solution.is_empty()
        }
}

impl<'a> PollAsk<'a> {
    fn read(r: &mut Reader<'a>) -> Result<Self, WireError> {
        Ok(match r.u8()? {
            0 => {
                let (chat, id, answers) = (r.i64()?, r.i64()?, r.rest());
                if answers.len() > ANSWERS_MAX {
                    return Err(WireError::Length);
                }
                Self::Vote { chat, id, answers }
            }
            1 => Self::Close {
                chat: r.i64()?,
                id: r.i64()?,
            },
            2 => {
                let poll = NewPoll {
                    number: r.u32()?,
                    chat: r.i64()?,
                    topic: r.i32()?,
                    flags: r.u32()?,
                    correct: r.u8()?,
                    solution: str::from_utf8(r.part(SOLUTION_MAX)?)
                        .map_err(|_| WireError::Value)?,
                    text: r.text()?,
                };
                if !is_poll(&poll) {
                    return Err(WireError::Value);
                }
                Self::New(poll)
            }
            _ => return Err(WireError::Value),
        })
    }

    fn write(self, body: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::Vote { chat, id, answers } => {
                if answers.len() > ANSWERS_MAX {
                    return Err(WireError::Length);
                }
                body.push(0);
                put_id(body, chat, id);
                body.extend(answers);
            }
            Self::Close { chat, id } => {
                body.push(1);
                put_id(body, chat, id);
            }
            Self::New(poll) => {
                if !is_poll(&poll) {
                    return Err(WireError::Value);
                }
                body.push(2);
                body.extend(poll.number.to_le_bytes());
                put_later(body, poll.chat, poll.topic);
                body.extend(poll.flags.to_le_bytes());
                body.push(poll.correct);
                put_text(body, poll.solution, SOLUTION_MAX)?;
                body.extend(poll.text.as_bytes());
            }
        }
        Ok(())
    }
}

impl<'a> LaterAsk<'a> {
    fn read(r: &mut Reader<'a>) -> Result<Self, WireError> {
        Ok(match r.u8()? {
            0 => Self::Watch(r.i64()?),
            1 => {
                let (number, chat, topic) = (r.u32()?, r.i64()?, r.i32()?);
                let (reply, date) = (ReplyTo::read(r)?, r.i32()?);
                let marks = r.part(MARKS_BYTES_MAX)?;
                let text = r.text()?;
                unpack(text, marks)?;
                Self::Send {
                    number,
                    chat,
                    topic,
                    reply,
                    date,
                    marks,
                    text,
                }
            }
            2 => Self::Move {
                chat: r.i64()?,
                id: r.i32()?,
                date: r.i32()?,
            },
            3 => Self::Now {
                chat: r.i64()?,
                id: r.i32()?,
            },
            4 => Self::Delete {
                chat: r.i64()?,
                id: r.i32()?,
            },
            _ => return Err(WireError::Value),
        })
    }

    fn write(self, body: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::Watch(chat) => {
                body.push(0);
                body.extend(chat.to_le_bytes());
            }
            Self::Send {
                number,
                chat,
                topic,
                reply,
                date,
                marks,
                text,
            } => {
                unpack(text, marks)?;
                body.push(1);
                body.extend(number.to_le_bytes());
                put_later(body, chat, topic);
                reply.write(body)?;
                body.extend(date.to_le_bytes());
                put_bytes(body, marks, MARKS_BYTES_MAX)?;
                body.extend(text.as_bytes());
            }
            Self::Move { chat, id, date } => {
                body.push(2);
                put_later(body, chat, id);
                body.extend(date.to_le_bytes());
            }
            Self::Now { chat, id } => {
                body.push(3);
                put_later(body, chat, id);
            }
            Self::Delete { chat, id } => {
                body.push(4);
                put_later(body, chat, id);
            }
        }
        Ok(())
    }
}

impl AdAct {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(match r.u8()? {
            0 => Self::Seen,
            1 => Self::Click {
                media: r.bool()?,
                full: r.bool()?,
            },
            2 => Self::Go,
            3 => Self::Report(match r.u8()? {
                BEGIN => None,
                option => Some(option),
            }),
            _ => return Err(WireError::Value),
        })
    }

    fn write(self, body: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::Seen => body.push(0),
            Self::Click { media, full } => body.extend([1, media.into(), full.into()]),
            Self::Go => body.push(2),
            Self::Report(Some(BEGIN)) => return Err(WireError::Value),
            Self::Report(option) => body.extend([3, option.unwrap_or(BEGIN)]),
        }
        Ok(())
    }
}

impl<'a> AboutAsk<'a> {
    fn read(r: &mut Reader<'a>) -> Result<Self, WireError> {
        Ok(match r.u8()? {
            0 => Self::Card(r.i64()?),
            1 => Self::Facts {
                chat: r.i64()?,
                id: r.i64()?,
            },
            2 => Self::Protect {
                chat: r.i64()?,
                on: r.bool()?,
            },
            3 => Self::Unprotect {
                chat: r.i64()?,
                id: r.i64()?,
                yes: r.bool()?,
            },
            4 => Self::Pause {
                chat: r.i64()?,
                on: r.bool()?,
            },
            5 => Self::Unmanage(r.i64()?),
            6 => Self::Manage {
                chat: r.i64()?,
                sure: r.bool()?,
            },
            7 => Self::Bots,
            8 => match r.text()? {
                // Межа виду — для найдовшого в ньому, а це перелік чатів бота.
                name if name.len() > LINE_MAX => return Err(WireError::Length),
                name => Self::FindBot(name),
            },
            9 => {
                let (bot, rights, who) = (r.i64()?, r.u32()?, r.u32()?);
                let chosen = r.u16()?;
                let chats = Numbers::read(r, BOT_CHATS_MAX)?;
                let known = rights & !bot_rights::ALL == 0 && who & !bot_chats::ALL == 0;
                if !known || usize::from(chosen) > chats.count() {
                    return Err(WireError::Value);
                }
                Self::Connect {
                    bot,
                    rights,
                    who,
                    chosen,
                    chats,
                }
            }
            10 => Self::Disconnect(r.i64()?),
            _ => return Err(WireError::Value),
        })
    }

    fn write(self, body: &mut Vec<u8>) -> Result<(), WireError> {
        let one = |body: &mut Vec<u8>, code, chat: i64| {
            body.push(code);
            body.extend(chat.to_le_bytes());
        };
        match self {
            Self::Card(chat) => one(body, 0, chat),
            Self::Facts { chat, id } => {
                body.push(1);
                put_id(body, chat, id);
            }
            Self::Protect { chat, on } => {
                one(body, 2, chat);
                body.push(on.into());
            }
            Self::Unprotect { chat, id, yes } => {
                body.push(3);
                put_id(body, chat, id);
                body.push(yes.into());
            }
            Self::Pause { chat, on } => {
                one(body, 4, chat);
                body.push(on.into());
            }
            Self::Unmanage(chat) => one(body, 5, chat),
            Self::Manage { chat, sure } => {
                one(body, 6, chat);
                body.push(sure.into());
            }
            Self::Bots => body.push(7),
            Self::FindBot(name) => {
                if name.len() > LINE_MAX {
                    return Err(WireError::Length);
                }
                body.push(8);
                body.extend(name.as_bytes());
            }
            Self::Connect {
                bot,
                rights,
                who,
                chosen,
                chats,
            } => {
                let known = rights & !bot_rights::ALL == 0 && who & !bot_chats::ALL == 0;
                if !known || usize::from(chosen) > chats.count() {
                    return Err(WireError::Value);
                }
                one(body, 9, bot);
                body.extend(rights.to_le_bytes());
                body.extend(who.to_le_bytes());
                body.extend(chosen.to_le_bytes());
                body.extend(chats.bytes());
            }
            Self::Disconnect(bot) => one(body, 10, bot),
        }
        Ok(())
    }
}

impl<'a> DutyAsk<'a> {
    pub(crate) const fn kind(self) -> u16 {
        match self {
            Self::React { .. } => REACT,
            Self::Poll(_) => POLL,
            Self::Later(_) => LATER,
            Self::Ad { .. } => AD,
            Self::About(_) => ABOUT,
            Self::Link(_) => LINK,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            REACT => Some(16 + 2 + 1 + LINE_MAX),
            POLL => Some(1 + 21 + 2 + SOLUTION_MAX + POLL_MAX),
            LATER => Some(1 + 20 + ReplyTo::LEN + 2 + MARKS_BYTES_MAX + MESSAGE_MAX),
            AD => Some(7),
            ABOUT => Some(1 + 18 + 8 * BOT_CHATS_MAX),
            LINK => Some(20),
            _ => None,
        }
    }

    pub(crate) fn read(kind: u16, r: &mut Reader<'a>) -> Result<Self, WireError> {
        Ok(match kind {
            REACT => {
                let (chat, id) = (r.i64()?, r.i64()?);
                let act = match r.u8()? {
                    0 => ReactAct::Choice,
                    1 => {
                        let on = r.bool()?;
                        ReactAct::Set(
                            on,
                            match r.u8()? {
                                0 => match r.text()? {
                                    "" => return Err(WireError::Value),
                                    emoji => Reacting::Emoji(emoji),
                                },
                                1 => Reacting::Custom(r.i64()?),
                                _ => return Err(WireError::Value),
                            },
                        )
                    }
                    _ => return Err(WireError::Value),
                };
                Self::React { chat, id, act }
            }
            POLL => Self::Poll(PollAsk::read(r)?),
            LATER => Self::Later(LaterAsk::read(r)?),
            AD => Self::Ad {
                ad: r.u32()?,
                act: AdAct::read(r)?,
            },
            ABOUT => Self::About(AboutAsk::read(r)?),
            LINK => Self::Link(match r.u8()? {
                0 => LinkAsk::Mark {
                    chat: r.i64()?,
                    id: r.i64()?,
                    at: r.u16()?,
                    sure: r.bool()?,
                },
                1 => LinkAsk::Start(r.i64()?),
                _ => return Err(WireError::Value),
            }),
            _ => return Err(WireError::Kind),
        })
    }

    pub(crate) fn write(self, body: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::React { chat, id, act } => {
                put_id(body, chat, id);
                match act {
                    ReactAct::Choice => body.push(0),
                    ReactAct::Set(on, what) => {
                        body.extend([1, on.into()]);
                        match what {
                            Reacting::Emoji(emoji) => {
                                if emoji.is_empty() || emoji.len() > LINE_MAX {
                                    return Err(WireError::Value);
                                }
                                body.push(0);
                                body.extend(emoji.as_bytes());
                            }
                            Reacting::Custom(id) => {
                                body.push(1);
                                body.extend(id.to_le_bytes());
                            }
                        }
                    }
                }
            }
            Self::Poll(ask) => ask.write(body)?,
            Self::Later(ask) => ask.write(body)?,
            Self::Ad { ad, act } => {
                body.extend(ad.to_le_bytes());
                act.write(body)?;
            }
            Self::About(ask) => ask.write(body)?,
            Self::Link(LinkAsk::Mark { chat, id, at, sure }) => {
                body.push(0);
                put_id(body, chat, id);
                body.extend(at.to_le_bytes());
                body.push(sure.into());
            }
            Self::Link(LinkAsk::Start(chat)) => {
                body.push(1);
                body.extend(chat.to_le_bytes());
            }
        }
        Ok(())
    }
}

pub(crate) fn read_trust(r: &mut Reader<'_>) -> Result<Trust, WireError> {
    by_code(&TRUSTS, r.u8()?)
}

pub(crate) fn write_trust(body: &mut Vec<u8>, trust: Trust) -> Result<(), WireError> {
    body.push(code(&TRUSTS, &trust)?);
    Ok(())
}

impl AdInfo {
    /// Скільки байтів займе в кадрі: ядро складає список, доки влазить.
    #[must_use]
    pub fn wire_len(&self) -> usize {
        let texts = [
            &self.title,
            &self.text,
            &self.button,
            &self.sponsor,
            &self.more,
        ];
        let base = marks_len(&self.marks).saturating_add(64);
        texts
            .map(String::len)
            .into_iter()
            .fold(base, usize::saturating_add)
    }

    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        let (ad, recommended, can_report) = (r.u32()?, r.bool()?, r.bool()?);
        let title = r.string(LINE_MAX)?;
        let text = r.string(SHOWN_MESSAGE_MAX)?;
        let marks = read_marks(r, &text)?;
        Ok(Self {
            ad,
            recommended,
            can_report,
            title,
            text,
            marks,
            button: r.string(LINE_MAX)?,
            sponsor: r.string(SPONSOR_MAX)?,
            more: r.string(SPONSOR_MAX)?,
            color: r.i32()?,
            chat: r.i64()?,
            trust: read_trust(r)?,
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.extend(self.ad.to_le_bytes());
        body.extend([self.recommended, self.can_report].map(u8::from));
        put_text(body, &self.title, LINE_MAX)?;
        put_text(body, &self.text, SHOWN_MESSAGE_MAX)?;
        put_marks(body, &self.text, &self.marks)?;
        put_text(body, &self.button, LINE_MAX)?;
        put_text(body, &self.sponsor, SPONSOR_MAX)?;
        put_text(body, &self.more, SPONSOR_MAX)?;
        body.extend(self.color.to_le_bytes());
        body.extend(self.chat.to_le_bytes());
        write_trust(body, self.trust)
    }
}

impl AdList {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        let list = Self {
            chat: r.i64()?,
            place: by_code(&AD_PLACES, r.u8()?)?,
            between: r.u32()?,
            ads: many(r, AdInfo::read)?,
        };
        if list.ads.len() > ADS_MAX {
            return Err(WireError::Value);
        }
        Ok(list)
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        if self.ads.len() > ADS_MAX {
            return Err(WireError::Value);
        }
        body.extend(self.chat.to_le_bytes());
        body.push(code(&AD_PLACES, &self.place)?);
        body.extend(self.between.to_le_bytes());
        put_count(body, self.ads.len())?;
        self.ads.iter().try_for_each(|ad| ad.write(body))
    }
}

impl CardInfo {
    const MAX: usize =
        8 + 1 + 1 + 2 + LINE_MAX + 2 + SHOWN_MESSAGE_MAX + 4 + 1 + 6 + 8 + 2 + LINE_MAX + 2;

    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            chat: r.i64()?,
            kind: ChatKind::read(r)?,
            loading: r.bool()?,
            name: r.string(LINE_MAX)?,
            about: r.string(SHOWN_MESSAGE_MAX)?,
            members: r.u32()?,
            dc: r.u8()?,
            trust: read_trust(r)?,
            risk: r.bool()?,
            guard: by_code(&GUARDS, r.u8()?)?,
            can_guard: r.bool()?,
            later: r.bool()?,
            bot: if r.bool()? {
                Some(BotBar {
                    bot: r.i64()?,
                    name: r.string(LINE_MAX)?,
                    can_reply: r.bool()?,
                    paused: r.bool()?,
                })
            } else {
                None
            },
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.extend(self.chat.to_le_bytes());
        body.extend([self.kind.code(), self.loading.into()]);
        put_text(body, &self.name, LINE_MAX)?;
        put_text(body, &self.about, SHOWN_MESSAGE_MAX)?;
        body.extend(self.members.to_le_bytes());
        body.push(self.dc);
        write_trust(body, self.trust)?;
        body.extend([self.risk.into(), code(&GUARDS, &self.guard)?]);
        let flags = [self.can_guard, self.later, self.bot.is_some()];
        body.extend(flags.map(u8::from));
        if let Some(bot) = &self.bot {
            body.extend(bot.bot.to_le_bytes());
            put_text(body, &bot.name, LINE_MAX)?;
            body.extend([bot.can_reply, bot.paused].map(u8::from));
        }
        Ok(())
    }
}

impl FactsInfo {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            chat: r.i64()?,
            id: r.i64()?,
            from: r.i64()?,
            date: r.i32()?,
            edited: r.i32()?,
            via: r.i64()?,
            views: r.u32()?,
            forwards: r.u32()?,
            origin: r.i64()?,
            origin_date: r.i32()?,
            album: r.i64()?,
            dc: r.u8()?,
            file: r.i64()?,
            size: r.u64()?,
            mime: r.string(LINE_MAX)?,
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        put_id(body, self.chat, self.id);
        body.extend(self.from.to_le_bytes());
        body.extend(self.date.to_le_bytes());
        body.extend(self.edited.to_le_bytes());
        body.extend(self.via.to_le_bytes());
        body.extend(self.views.to_le_bytes());
        body.extend(self.forwards.to_le_bytes());
        body.extend(self.origin.to_le_bytes());
        body.extend(self.origin_date.to_le_bytes());
        body.extend(self.album.to_le_bytes());
        body.push(self.dc);
        body.extend(self.file.to_le_bytes());
        body.extend(self.size.to_le_bytes());
        put_text(body, &self.mime, LINE_MAX)
    }
}

fn read_named(r: &mut Reader<'_>) -> Result<Vec<Named>, WireError> {
    let named = many(r, |r| {
        Ok(Named {
            chat: r.i64()?,
            title: r.string(LINE_MAX)?,
        })
    })?;
    if named.len() > BOT_CHATS_MAX {
        return Err(WireError::Value);
    }
    Ok(named)
}

fn write_named(body: &mut Vec<u8>, all: &[Named]) -> Result<(), WireError> {
    if all.len() > BOT_CHATS_MAX {
        return Err(WireError::Value);
    }
    put_count(body, all.len())?;
    all.iter().try_for_each(|one| {
        body.extend(one.chat.to_le_bytes());
        put_text(body, &one.title, LINE_MAX)
    })
}

impl BotInfo {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        let bot = Self {
            bot: r.i64()?,
            name: r.string(LINE_MAX)?,
            trust: read_trust(r)?,
            rights: r.u32()?,
            who: r.u32()?,
            chosen: read_named(r)?,
            except: read_named(r)?,
            whole: r.bool()?,
            date: r.i32()?,
            device: r.string(LINE_MAX)?,
            location: r.string(LINE_MAX)?,
        };
        if bot.rights & !bot_rights::ALL != 0 || bot.who & !bot_chats::ALL != 0 {
            return Err(WireError::Value);
        }
        Ok(bot)
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        if self.rights & !bot_rights::ALL != 0 || self.who & !bot_chats::ALL != 0 {
            return Err(WireError::Value);
        }
        body.extend(self.bot.to_le_bytes());
        put_text(body, &self.name, LINE_MAX)?;
        write_trust(body, self.trust)?;
        body.extend(self.rights.to_le_bytes());
        body.extend(self.who.to_le_bytes());
        write_named(body, &self.chosen)?;
        write_named(body, &self.except)?;
        body.push(self.whole.into());
        body.extend(self.date.to_le_bytes());
        put_text(body, &self.device, LINE_MAX)?;
        put_text(body, &self.location, LINE_MAX)
    }
}

impl DutyNews {
    pub(crate) const fn kind(&self) -> u16 {
        match self {
            Self::Choice(_) => CHOICE,
            Self::Later(_) | Self::Posted(_) => LATER_LIST,
            Self::Ads(_) | Self::Report(_) => ADS,
            Self::Card(_) => CARD,
            Self::Facts(_) => FACTS,
            Self::Bots(_) => BOTS,
            Self::Link(_) => LINKED,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            CHOICE => Some(18 + 4 + CHOICE_MAX * (3 + LINE_MAX)),
            LATER_LIST | ADS | BOTS => Some(MAX_BODY),
            CARD => Some(CardInfo::MAX),
            FACTS => Some(8 * 7 + 4 * 5 + 1 + 2 + LINE_MAX),
            LINKED => Some(1 + 4 + 2 + URL_MAX + 20),
            _ => None,
        }
    }

    pub(crate) fn read(kind: u16, r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(match kind {
            CHOICE => {
                let choice = ReactionChoice {
                    chat: r.i64()?,
                    id: r.i64()?,
                    limit: r.u16()?,
                    marks: many(r, ReactionMark::read)?,
                };
                if choice.marks.len() > CHOICE_MAX {
                    return Err(WireError::Value);
                }
                Self::Choice(choice)
            }
            LATER_LIST => match r.u8()? {
                0 => Self::Later(LaterList {
                    chat: r.i64()?,
                    loading: r.bool()?,
                    messages: read_messages(r)?,
                }),
                1 => Self::Posted(Posted {
                    number: r.u32()?,
                    why: if r.bool()? {
                        Some(ChatRefusal::read(r)?)
                    } else {
                        None
                    },
                }),
                _ => return Err(WireError::Value),
            },
            ADS => match r.u8()? {
                0 => Self::Ads(AdList::read(r)?),
                1 => Self::Report(AdReport {
                    ad: r.u32()?,
                    step: by_code(&AD_STEPS, r.u8()?)?,
                    title: r.string(LINE_MAX)?,
                    options: many(r, |r| r.string(LINE_MAX))?,
                }),
                _ => return Err(WireError::Value),
            },
            CARD => Self::Card(Box::new(CardInfo::read(r)?)),
            FACTS => Self::Facts(FactsInfo::read(r)?),
            BOTS => Self::Bots(BotList {
                loading: r.bool()?,
                bots: many(r, BotInfo::read)?,
                found: if r.bool()? {
                    Some(FoundBot {
                        bot: r.i64()?,
                        name: r.string(LINE_MAX)?,
                        trust: read_trust(r)?,
                        business: r.bool()?,
                    })
                } else {
                    None
                },
            }),
            LINKED => Self::Link(LinkInfo {
                step: by_code(&LINK_STEPS, r.u8()?)?,
                ad: r.u32()?,
                url: r.string(URL_MAX)?,
                chat: r.i64()?,
                topic: r.i32()?,
                at: r.i64()?,
            }),
            _ => return Err(WireError::Kind),
        })
    }

    pub(crate) fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::Choice(choice) => {
                if choice.marks.len() > CHOICE_MAX {
                    return Err(WireError::Value);
                }
                put_id(body, choice.chat, choice.id);
                body.extend(choice.limit.to_le_bytes());
                put_count(body, choice.marks.len())?;
                choice.marks.iter().try_for_each(|mark| mark.write(body))
            }
            Self::Later(list) => {
                body.push(0);
                body.extend(list.chat.to_le_bytes());
                body.push(list.loading.into());
                write_messages(body, &list.messages)
            }
            Self::Posted(posted) => {
                body.push(1);
                body.extend(posted.number.to_le_bytes());
                body.push(posted.why.is_some().into());
                posted.why.map_or(Ok(()), |why| why.write(body))
            }
            Self::Ads(list) => {
                body.push(0);
                list.write(body)
            }
            Self::Report(report) => {
                body.push(1);
                body.extend(report.ad.to_le_bytes());
                body.push(code(&AD_STEPS, &report.step)?);
                put_text(body, &report.title, LINE_MAX)?;
                put_count(body, report.options.len())?;
                let mut options = report.options.iter();
                options.try_for_each(|option| put_text(body, option, LINE_MAX))
            }
            Self::Card(card) => card.write(body),
            Self::Facts(facts) => facts.write(body),
            Self::Bots(list) => {
                body.push(list.loading.into());
                put_count(body, list.bots.len())?;
                list.bots.iter().try_for_each(|bot| bot.write(body))?;
                body.push(list.found.is_some().into());
                if let Some(found) = &list.found {
                    body.extend(found.bot.to_le_bytes());
                    put_text(body, &found.name, LINE_MAX)?;
                    write_trust(body, found.trust)?;
                    body.push(found.business.into());
                }
                Ok(())
            }
            Self::Link(link) => {
                body.push(code(&LINK_STEPS, &link.step)?);
                body.extend(link.ad.to_le_bytes());
                put_text(body, &link.url, URL_MAX)?;
                body.extend(link.chat.to_le_bytes());
                body.extend(link.topic.to_le_bytes());
                body.extend(link.at.to_le_bytes());
                Ok(())
            }
        }
    }
}

/// Приклади для тестів схеми: сусідні поля різні, тож переставлені місцями вони не зійшлися б.
#[cfg(test)]
pub(crate) mod samples {
    use super::*;
    use crate::chats::samples::messages;
    use crate::extra::samples as extra;
    use crate::marks::MarkKind;

    pub(crate) fn asks() -> Vec<DutyAsk<'static>> {
        let react = |act| DutyAsk::React {
            chat: -5,
            id: 6,
            act,
        };
        let ad = |act| DutyAsk::Ad { ad: 7, act };
        let abouts = [
            AboutAsk::Card(-5),
            AboutAsk::Facts { chat: -5, id: 6 },
            AboutAsk::Protect { chat: 5, on: true },
            AboutAsk::Unprotect {
                chat: 5,
                id: 6,
                yes: false,
            },
            AboutAsk::Pause { chat: 5, on: true },
            AboutAsk::Unmanage(5),
            AboutAsk::Manage {
                chat: 5,
                sure: true,
            },
            AboutAsk::Bots,
            AboutAsk::FindBot("some_bot"),
            AboutAsk::Connect {
                bot: 5,
                rights: bot_rights::ALL,
                who: bot_chats::EXCEPT,
                chosen: 1,
                chats: Numbers::new(&[3; 24]).unwrap(),
            },
            AboutAsk::Disconnect(5),
        ];
        let polls = [
            PollAsk::Vote {
                chat: -5,
                id: 6,
                answers: &[0, 3],
            },
            PollAsk::Close { chat: -5, id: 6 },
            PollAsk::New(NewPoll {
                number: 4,
                chat: -5,
                topic: 6,
                flags: poll_bits::QUIZ,
                correct: 1,
                solution: "бо",
                text: "Коли?\nНині\nЗавтра",
            }),
        ];
        let later = [
            LaterAsk::Watch(-5),
            LaterAsk::Send {
                number: 4,
                chat: -5,
                topic: 6,
                reply: 7.into(),
                date: 8,
                marks: &[1, 0, 0, 2, 0],
                text: "потім",
            },
            LaterAsk::Move {
                chat: -5,
                id: 6,
                date: 7,
            },
            LaterAsk::Now { chat: -5, id: 6 },
            LaterAsk::Delete { chat: -5, id: 6 },
        ];
        let click = |media, full| AdAct::Click { media, full };
        let mut all = vec![
            react(ReactAct::Choice),
            react(ReactAct::Set(true, Reacting::Emoji("👍"))),
            react(ReactAct::Set(false, Reacting::Custom(-9))),
            ad(AdAct::Seen),
            ad(click(true, false)),
            ad(click(false, true)),
            ad(AdAct::Go),
            ad(AdAct::Report(None)),
            ad(AdAct::Report(Some(4))),
            DutyAsk::Link(LinkAsk::Mark {
                chat: -5,
                id: 6,
                at: 7,
                sure: true,
            }),
            DutyAsk::Link(LinkAsk::Start(5)),
        ];
        all.extend(abouts.map(DutyAsk::About));
        all.extend(polls.map(DutyAsk::Poll));
        all.extend(later.map(DutyAsk::Later));
        all
    }

    fn cards() -> Vec<DutyNews> {
        let card = |guard, trust, bot| CardInfo {
            chat: -5,
            kind: ChatKind::Channel,
            loading: true,
            name: "канал".into(),
            about: "про\nщо".into(),
            members: 6,
            dc: 4,
            trust,
            risk: false,
            guard,
            can_guard: true,
            later: false,
            bot,
        };
        let bar = BotBar {
            bot: 7,
            name: "Бот".into(),
            can_reply: true,
            paused: false,
        };
        let guards = GUARDS.map(|guard| card(guard, Trust::None, None));
        let trusts = TRUSTS.map(|trust| card(Guard::Off, trust, Some(bar.clone())));
        let cards = guards.into_iter().chain(trusts);
        cards.map(|card| DutyNews::Card(Box::new(card))).collect()
    }

    pub(crate) fn news() -> Vec<DutyNews> {
        let named = |chat| Named {
            chat,
            title: "Хтось".into(),
        };
        let ad = |place| {
            DutyNews::Ads(AdList {
                chat: -5,
                place,
                between: 6,
                ads: vec![AdInfo {
                    ad: 7,
                    recommended: true,
                    can_report: false,
                    title: "Назва".into(),
                    text: "Текст реклами".into(),
                    marks: vec![Mark::plain(MarkKind::Bold, 1, 4)],
                    button: "Відкрити".into(),
                    sponsor: "Хто".into(),
                    more: "І що".into(),
                    color: -1,
                    chat: 9,
                    trust: Trust::Fake,
                }],
            })
        };
        let step = |step| {
            DutyNews::Report(AdReport {
                ad: 7,
                step,
                title: "Чому?".into(),
                options: vec!["Спам".into(), "Інше".into()],
            })
        };
        let link = |step| {
            DutyNews::Link(LinkInfo {
                step,
                ad: 3,
                url: "https://example.org/?a=1".into(),
                chat: -5,
                topic: 6,
                at: 7,
            })
        };
        let mut all = vec![
            DutyNews::Choice(ReactionChoice {
                chat: -5,
                id: 6,
                limit: 3,
                marks: extra::marks().into(),
            }),
            DutyNews::Later(LaterList {
                chat: -5,
                loading: true,
                messages: messages(),
            }),
            DutyNews::Posted(Posted {
                number: 4,
                why: None,
            }),
            DutyNews::Posted(Posted {
                number: 5,
                why: Some(ChatRefusal::TooLong),
            }),
            DutyNews::Facts(FactsInfo {
                chat: -5,
                id: 6,
                from: 7,
                date: 8,
                edited: 9,
                via: 10,
                views: 11,
                forwards: 12,
                origin: 13,
                origin_date: 14,
                album: 15,
                dc: 2,
                file: 16,
                size: 17,
                mime: "text/plain".into(),
            }),
            DutyNews::Bots(BotList {
                loading: false,
                bots: vec![BotInfo {
                    bot: 5,
                    name: "Бот".into(),
                    trust: Trust::Verified,
                    rights: bot_rights::REPLY | bot_rights::STORIES,
                    who: bot_chats::NEW,
                    chosen: vec![named(6)],
                    except: vec![named(7), named(8)],
                    whole: false,
                    date: 9,
                    device: "Телефон".into(),
                    location: "Київ".into(),
                }],
                found: Some(FoundBot {
                    bot: 10,
                    name: "Інший".into(),
                    trust: Trust::Scam,
                    business: true,
                }),
            }),
        ];
        all.extend(cards());
        all.extend(AD_PLACES.map(ad));
        all.extend(AD_STEPS.map(step));
        all.extend(LINK_STEPS.map(link));
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn poll(flags: u32, correct: u8, solution: &'static str, text: &'static str) -> bool {
        is_poll(&NewPoll {
            number: 1,
            chat: 1,
            topic: 0,
            flags,
            correct,
            solution,
            text,
        })
    }

    #[test]
    fn a_new_poll_has_a_question_and_answers() {
        assert!(poll(0, 0, "", "Що?\nа\nб"));
        assert!(!poll(0, 0, "", "Що?\nа"));
        assert!(!poll(0, 0, "", "Що?\nа\n \nб"));
        // Правильна відповідь і пояснення — лише у вікторини.
        assert!(!poll(0, 1, "", "Що?\nа\nб"));
        assert!(!poll(0, 0, "бо", "Що?\nа\nб"));
        assert!(poll(poll_bits::QUIZ, 1, "бо", "Що?\nа\nб"));
        assert!(!poll(poll_bits::QUIZ, 2, "бо", "Що?\nа\nб"));
        // Решту властивостей каже лише сервер.
        assert!(!poll(poll_bits::CLOSED, 0, "", "Що?\nа\nб"));
    }

    #[test]
    fn an_ad_is_never_longer_than_it_says() {
        let ads = samples::news().into_iter().filter_map(|news| match news {
            DutyNews::Ads(list) => Some(list.ads),
            _ => None,
        });
        for ad in ads.flatten() {
            let mut body = Vec::new();
            ad.write(&mut body).unwrap();
            assert!(ad.wire_len() >= body.len());
        }
    }

    #[test]
    fn the_name_of_a_bot_has_its_own_limit() {
        let read = |len: usize| {
            let body = [&[8][..], &vec![b'a'; len]].concat();
            DutyAsk::read(ABOUT, &mut Reader::new(&body)).map(|_| ())
        };
        assert_eq!(read(LINE_MAX), Ok(()));
        assert_eq!(read(LINE_MAX + 1), Err(WireError::Length));
    }

    #[test]
    fn a_bot_gets_only_known_rights() {
        let ask = |rights, who, chosen| {
            let ask = AboutAsk::Connect {
                bot: 5,
                rights,
                who,
                chosen,
                chats: Numbers::new(&[1; 16]).unwrap(),
            };
            DutyAsk::About(ask).write(&mut Vec::new())
        };
        assert!(ask(bot_rights::ALL, bot_chats::ALL, 2).is_ok());
        assert!(ask(bot_rights::ALL + 1, 0, 0).is_err());
        assert!(ask(0, bot_chats::ALL + 1, 0).is_err());
        assert!(ask(0, 0, 3).is_err());
    }
}
