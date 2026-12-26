//! Теми груп, папки, закріплення, пересилання, чернетки й «набирає» — те, що між списком чатів і
//! самим повідомленням.

use crate::actions::ReplyTo;
use crate::chats::{
    ChatView, Content, Delivery, LINE_MAX, MESSAGE_MAX, Message, SHOWN_MESSAGE_MAX, many,
    put_count, read_content, read_delivery, read_messages, write_content, write_delivery,
    write_messages,
};
use crate::frame::MAX_BODY;
use crate::marks::{MARKS_BYTES_MAX, Mark, put_marks, read_marks, unpack};
use crate::reach::{DeedInfo, maybe, put_maybe};
use crate::search::{ChatPrefs, Found, SearchAsk};
use crate::wire::{Reader, WireError, by_code, code, put_bytes, put_text};

/// Найдовша назва теми чи папки, байтів. Символи рахує сервер.
pub const TITLE_MAX: usize = 512;
/// Скільки повідомлень переслати за раз.
pub const FORWARD_MAX: usize = 100;
/// Скільки чатів можна назвати в папці прямо й скільки закріплених — у списку.
pub const PLACES_MAX: usize = 1000;
/// Скільки тем в одному вікні їхнього списку.
pub const TOPIC_ROWS_MAX: u16 = 200;

const TOPICS: u16 = 0x50;
const OPEN_TOPIC: u16 = 0x51;
const TOPIC: u16 = 0x52;
const FOLDERS: u16 = 0x53;
const ARRANGE: u16 = 0x54;
const PIN: u16 = 0x55;
const FORWARD: u16 = 0x56;
const DRAFT: u16 = 0x57;
const SEARCH: u16 = 0x58;
const PREFS: u16 = 0x59;

/// Замість налаштувань: лише назвати їх.
const ASKED: u8 = 0xff;

const TOPIC_LIST: u16 = 0x150;
const FOLDER_LIST: u16 = 0x151;
const PINS: u16 = 0x152;
const DRAFTED: u16 = 0x153;
const TYPES: u16 = 0x154;
const NOTICE: u16 = 0x155;
const FOLDER: u16 = 0x156;
const FOUND: u16 = 0x157;
const PREFS_NOW: u16 = 0x158;

/// Однакові записи фіксованої довжини, один за одним. Позичає байти кадру, тож прохання лишається
/// без купи.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Many<'a, const N: usize>(&'a [u8]);

/// Номери повідомлень, чатів чи папок.
pub type Numbers<'a> = Many<'a, 8>;
/// Чати папки й що з ними.
pub type Places<'a> = Many<'a, 12>;

impl<'a, const N: usize> Many<'a, N> {
    pub(crate) fn read(r: &mut Reader<'a>, max: usize) -> Result<Self, WireError> {
        Self::of(r.rest(), max)
    }

    /// Не останні в тілі: спершу `u16`, скільки їх.
    pub(crate) fn part(r: &mut Reader<'a>, max: usize) -> Result<Self, WireError> {
        let count = usize::from(r.u16()?);
        if count > max {
            return Err(WireError::Length);
        }
        Self::of(r.some(count.saturating_mul(N))?, max)
    }

    pub(crate) const fn bytes(self) -> &'a [u8] {
        self.0
    }

    /// Скільки їх.
    pub(crate) const fn count(self) -> usize {
        self.0.as_chunks::<N>().0.len()
    }

    fn of(bytes: &'a [u8], max: usize) -> Result<Self, WireError> {
        let whole = bytes.len().is_multiple_of(N) && bytes.len() <= max.saturating_mul(N);
        if whole {
            Ok(Self(bytes))
        } else {
            Err(WireError::Length)
        }
    }

    fn items(self) -> impl Iterator<Item = &'a [u8; N]> {
        self.0.as_chunks().0.iter()
    }
}

impl<'a> Numbers<'a> {
    /// Байти для [`Self::new`].
    #[must_use]
    pub fn pack(numbers: &[i64]) -> Vec<u8> {
        numbers.iter().flat_map(|n| n.to_le_bytes()).collect()
    }

    /// З байтів [`Self::pack`].
    ///
    /// # Errors
    /// [`WireError::Length`] — їх забагато.
    pub fn new(bytes: &'a [u8]) -> Result<Self, WireError> {
        Self::of(bytes, PLACES_MAX)
    }

    /// Самі номери.
    pub fn all(self) -> impl Iterator<Item = i64> + 'a {
        self.items().map(|item| i64::from_le_bytes(*item))
    }
}

impl<'a> Places<'a> {
    /// Байти для [`Self::new`].
    #[must_use]
    pub fn pack(places: &[(i64, i32)]) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(places.len().saturating_mul(12));
        for (chat, how) in places {
            bytes.extend(chat.to_le_bytes());
            bytes.extend(how.to_le_bytes());
        }
        bytes
    }

    /// З байтів [`Self::pack`].
    ///
    /// # Errors
    /// [`WireError::Length`] — їх забагато.
    pub fn new(bytes: &'a [u8]) -> Result<Self, WireError> {
        Self::of(bytes, PLACES_MAX)
    }

    /// Чат і що з ним: −1 — вилучено, 0 — додано, більше — закріплено, більше — вище.
    pub fn all(self) -> impl Iterator<Item = (i64, i32)> + 'a {
        self.items().filter_map(|item| {
            let (chat, how) = item.split_first_chunk()?;
            Some((
                i64::from_le_bytes(*chat),
                i32::from_le_bytes(*how.first_chunk()?),
            ))
        })
    }
}

/// Що зробити з темою.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TopicAct<'a> {
    /// Створити; номер теми в проханні — 0.
    Create {
        /// Назва.
        title: &'a str,
        /// Колір значка: один із шести, які дозволяє сервер.
        color: i32,
        /// Емодзі замість значка; 0 — без нього.
        icon: i64,
    },
    /// Змінити назву й емодзі.
    Rename {
        /// Назва.
        title: &'a str,
        /// Емодзі замість значка; 0 — без нього.
        icon: i64,
    },
    /// Закрити чи відкрити знову.
    Close(bool),
    /// Закріпити чи відкріпити.
    Pin(bool),
    /// Сховати чи показати «General».
    Hide(bool),
    /// Видалити разом з усіма повідомленнями — в усіх.
    Delete,
}

/// Що зробити з папками.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FolderAsk<'a> {
    /// Показувати папки й далі казати про зміни. Відповідь — [`TalkNews::Folders`].
    Watch,
    /// Одна папка з чатами, щоб її правити. Відповідь — [`TalkNews::Folder`].
    Show(i32),
    /// Створити чи змінити.
    Save {
        /// Номер; 0 — нова.
        id: i32,
        /// Лише на цьому пристрої: сервер про неї не дізнається. Діє для нової.
        local: bool,
        /// Прапорці [`FolderBody::flags`].
        flags: u32,
        /// Назва.
        title: &'a str,
        /// Емодзі-значок; порожній — немає.
        emoticon: &'a str,
        /// Чати, названі прямо.
        chats: Places<'a>,
    },
    /// Видалити папку; чати лишаються.
    Delete(i32),
    /// Новий порядок папок; 0 — «усі чати».
    Order(Numbers<'a>),
}

/// Що зробити з чатом у списку.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ChatAct<'a> {
    /// В архів чи з нього.
    Archive {
        /// Чат.
        chat: i64,
        /// Чи в архів.
        on: bool,
    },
    /// Закріпити чи відкріпити. У папці закріплення своє.
    Pin {
        /// Де.
        view: ChatView,
        /// Чат.
        chat: i64,
        /// Чи закріпити.
        on: bool,
    },
    /// Усі закріплені, від верхнього.
    Order {
        /// Де.
        view: ChatView,
        /// Чати.
        chats: Numbers<'a>,
    },
    /// Приєднатись до каналу чи групи або вийти.
    Join {
        /// Який.
        chat: i64,
        /// Приєднатись чи вийти.
        on: bool,
    },
}

/// Що зробити із закріпленим повідомленням.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinAct {
    /// Закріпити.
    Pin {
        /// Сповістити всіх.
        loud: bool,
        /// У чаті удвох — в обох, а не лише в себе.
        both: bool,
    },
    /// Відкріпити.
    Unpin,
    /// Відкріпити все; номер повідомлення — 0.
    UnpinAll,
}

/// Що прибрати з пересланого.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bare {
    /// Нічого: видно, від кого.
    Whole,
    /// Автора.
    Author,
    /// Автора й підписи.
    Caption,
}

const BARES: [Bare; 3] = [Bare::Whole, Bare::Author, Bare::Caption];

impl Bare {
    /// Код для бази.
    #[must_use]
    pub fn code(self) -> u8 {
        code(&BARES, &self).unwrap_or(0)
    }

    pub(crate) fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        by_code(&BARES, r.u8()?)
    }

    pub(crate) fn write(self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.push(code(&BARES, &self)?);
        Ok(())
    }
}

/// Чого UI хоче.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TalkAsk<'a> {
    /// Яке вікно списку тем видно. Відповідь — [`TalkNews::Topics`], і далі щоразу, як воно
    /// зміниться. Рядків 0 — уже не видно.
    Topics {
        /// Група.
        chat: i64,
        /// Номер першого рядка.
        first: u32,
        /// Скільки рядків.
        count: u16,
    },
    /// Відкрити тему. Далі все як із чатом: `Page`, `Read` і `Typing` — про неї.
    OpenTopic {
        /// Група.
        chat: i64,
        /// Тема.
        topic: i32,
        /// Біля якого повідомлення; 0 — з кінця.
        at: i64,
    },
    /// Змінити тему.
    Topic {
        /// Група.
        chat: i64,
        /// Тема.
        topic: i32,
        /// Що зробити.
        act: TopicAct<'a>,
    },
    /// Про папки.
    Folders(FolderAsk<'a>),
    /// Про місце чату у списку.
    Arrange(ChatAct<'a>),
    /// Про закріплене повідомлення.
    Pin {
        /// Чат.
        chat: i64,
        /// Повідомлення.
        id: i64,
        /// Що зробити.
        act: PinAct,
    },
    /// Переслати повідомлення одного чату.
    Forward {
        /// Звідки.
        from: i64,
        /// Куди; 0 — у «Збережене».
        to: i64,
        /// У яку тему; 0 — без теми.
        topic: i32,
        /// Що прибрати.
        bare: Bare,
        /// Які саме.
        ids: Numbers<'a>,
    },
    /// Людина набрала й не надіслала; порожній текст — стерла.
    Draft {
        /// Чат.
        chat: i64,
        /// Тема; 0 — без теми.
        topic: i32,
        /// На що відповідь.
        reply: ReplyTo,
        /// Оформлення: байти [`pack`](crate::pack).
        marks: &'a [u8],
        /// Текст.
        text: &'a str,
    },
    /// Пошук.
    Search(SearchAsk<'a>),
    /// Про що перепитувати; `None` — лише назвати.
    Prefs(Option<ChatPrefs>),
}

/// Тема.
#[derive(Clone, PartialEq, Eq)]
pub struct TopicInfo {
    /// Номер; 1 — «General».
    pub topic: i32,
    /// Назва.
    pub title: String,
    /// Колір значка, RGB.
    pub color: i32,
    /// Емодзі замість значка; 0 — немає.
    pub icon: i64,
    /// Закрита: писати можуть лише адміністратори.
    pub closed: bool,
    /// Схована.
    pub hidden: bool,
    /// Закріплена.
    pub pinned: bool,
    /// Мовчить.
    pub muted: bool,
    /// Можна перейменувати, закрити й відкрити.
    pub can_edit: bool,
}

/// Рядок списку тем.
#[derive(Clone, PartialEq, Eq)]
pub struct TopicRow {
    /// Сама тема.
    pub info: TopicInfo,
    /// Хто написав останнє; порожнє — своє.
    pub author: String,
    /// Чи своє останнє.
    pub out: bool,
    /// Чи прочитали його.
    pub read: bool,
    /// Чи дійшло.
    pub delivery: Delivery,
    /// Що в ньому.
    pub content: Content,
    /// Уривок.
    pub text: String,
    /// Час, Unix; 0 — повідомлень немає.
    pub date: i32,
    /// Скільки непрочитаних.
    pub unread: u32,
    /// Скільки згадок нас ще не бачили.
    pub mentions: u32,
    /// Скільки реакцій на своє ще не бачили.
    pub reactions: u32,
    /// Уривок чернетки; порожній — її немає.
    pub draft: String,
    /// Що сталось, якщо останнє — подія.
    pub deed: Option<DeedInfo>,
}

/// Вікно списку тем.
#[derive(Clone, PartialEq, Eq)]
pub struct TopicList {
    /// Група.
    pub chat: i64,
    /// Номер першого рядка.
    pub first: u32,
    /// Усього тем.
    pub total: u32,
    /// Ще завантажується.
    pub loading: bool,
    /// Можна створювати нові.
    pub can_create: bool,
    /// Можна закріплювати, ховати й видаляти.
    pub can_manage: bool,
    /// Рядки.
    pub rows: Vec<TopicRow>,
}

/// Папка у смузі папок.
#[derive(Clone, PartialEq, Eq)]
pub struct FolderInfo {
    /// Номер; 0 — «усі чати», від'ємний — лише на цьому пристрої.
    pub id: i32,
    /// Назва; в «усіх чатів» порожня.
    pub title: String,
    /// Емодзі-значок; порожній — немає.
    pub emoticon: String,
    /// Скільки в ній чатів із непрочитаним.
    pub unread: u32,
}

/// Усі папки за порядком.
#[derive(Clone, PartialEq, Eq)]
pub struct FolderList {
    /// Папки.
    pub folders: Vec<FolderInfo>,
    /// Скільки чатів в архіві; 0 — рядок архіву не показувати.
    pub archived: u32,
    /// Скільки з них непрочитаних.
    pub archived_unread: u32,
}

/// Чат, названий у папці прямо.
#[derive(Clone, PartialEq, Eq)]
pub struct FolderChat {
    /// Чат.
    pub chat: i64,
    /// −1 — вилучено, 0 — додано, більше — закріплено.
    pub how: i32,
    /// Назва чату.
    pub title: String,
}

/// Папка, щоб її правити.
#[derive(Clone, PartialEq, Eq)]
pub struct FolderBody {
    /// Номер.
    pub id: i32,
    /// Назва.
    pub title: String,
    /// Емодзі-значок.
    pub emoticon: String,
    /// Прапорці: які чати беруться самі й які ні ([`folder_bits`](crate::folder_bits)).
    pub flags: u32,
    /// Чати, названі прямо.
    pub chats: Vec<FolderChat>,
}

/// Закріплені повідомлення відкритої розмови.
#[derive(Clone, PartialEq, Eq)]
pub struct PinList {
    /// Чат.
    pub chat: i64,
    /// Тема; 0 — без теми.
    pub topic: i32,
    /// Скільки їх усього.
    pub total: u32,
    /// Найновіші з них, від новішого.
    pub messages: Vec<Message>,
}

/// Чернетка відкритої розмови.
#[derive(Clone, PartialEq, Eq)]
pub struct DraftInfo {
    /// Чат.
    pub chat: i64,
    /// Тема; 0 — без теми.
    pub topic: i32,
    /// На що відповідь.
    pub reply: ReplyTo,
    /// Текст; порожній — чернетки немає.
    pub text: String,
    /// Його оформлення.
    pub marks: Vec<Mark>,
}

/// Що робить співрозмовник.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypingAct {
    /// Уже нічого.
    Nothing,
    /// Набирає.
    Text,
    /// Записує голосове.
    Voice,
    /// Записує відео.
    Video,
    /// Записує кружечок.
    Round,
    /// Надсилає фото.
    Photo,
    /// Надсилає файл.
    File,
    /// Вибирає стікер.
    Sticker,
    /// Грає.
    Game,
}

const TYPING_ACTS: [TypingAct; 9] = [
    TypingAct::Nothing,
    TypingAct::Text,
    TypingAct::Voice,
    TypingAct::Video,
    TypingAct::Round,
    TypingAct::Photo,
    TypingAct::File,
    TypingAct::Sticker,
    TypingAct::Game,
];

/// Співрозмовник щось робить. Діє 6 секунд: далі сервер мусить повторити.
#[derive(Clone, PartialEq, Eq)]
pub struct TypingInfo {
    /// Чат.
    pub chat: i64,
    /// Тема; 0 — без теми.
    pub topic: i32,
    /// Хто: число автора, як у повідомленні.
    pub who: i64,
    /// Його ім'я.
    pub name: String,
    /// Що робить.
    pub act: TypingAct,
}

/// Слово самого Telegram.
#[derive(Clone, PartialEq, Eq)]
pub struct Notice {
    /// Показати одразу поверх усього.
    pub popup: bool,
    /// Текст.
    pub text: String,
    /// Його оформлення.
    pub marks: Vec<Mark>,
}

/// Що ядро каже.
#[derive(Clone, PartialEq, Eq)]
pub enum TalkNews {
    /// Вікно списку тем.
    Topics(TopicList),
    /// Папки.
    Folders(FolderList),
    /// Закріплені повідомлення.
    Pins(PinList),
    /// Чернетка: одразу після відкриття й коли її змінив інший пристрій.
    Draft(DraftInfo),
    /// Хтось набирає.
    Typing(TypingInfo),
    /// Слово Telegram.
    Notice(Notice),
    /// Папка, щоб її правити.
    Folder(FolderBody),
    /// Знайдене.
    Found(Found),
    /// Про що перепитувати.
    Prefs(ChatPrefs),
}

/// Текст із довжиною попереду, позичений із кадру.
fn borrowed<'a>(r: &mut Reader<'a>, limit: usize) -> Result<&'a str, WireError> {
    std::str::from_utf8(r.part(limit)?).map_err(|_| WireError::Text)
}

impl<'a> TopicAct<'a> {
    fn read(r: &mut Reader<'a>) -> Result<Self, WireError> {
        Ok(match r.u8()? {
            0 => Self::Create {
                color: r.i32()?,
                icon: r.i64()?,
                title: borrowed(r, TITLE_MAX)?,
            },
            1 => Self::Rename {
                icon: r.i64()?,
                title: borrowed(r, TITLE_MAX)?,
            },
            2 => Self::Close(r.bool()?),
            3 => Self::Pin(r.bool()?),
            4 => Self::Hide(r.bool()?),
            5 => Self::Delete,
            _ => return Err(WireError::Value),
        })
    }

    fn write(self, body: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::Create { title, color, icon } => {
                body.push(0);
                body.extend(color.to_le_bytes());
                body.extend(icon.to_le_bytes());
                put_text(body, title, TITLE_MAX)?;
            }
            Self::Rename { title, icon } => {
                body.push(1);
                body.extend(icon.to_le_bytes());
                put_text(body, title, TITLE_MAX)?;
            }
            Self::Close(on) => body.extend([2, on.into()]),
            Self::Pin(on) => body.extend([3, on.into()]),
            Self::Hide(on) => body.extend([4, on.into()]),
            Self::Delete => body.push(5),
        }
        Ok(())
    }
}

impl<'a> FolderAsk<'a> {
    fn read(r: &mut Reader<'a>) -> Result<Self, WireError> {
        Ok(match r.u8()? {
            0 => Self::Watch,
            1 => Self::Show(r.i32()?),
            2 => Self::Save {
                id: r.i32()?,
                local: r.bool()?,
                flags: r.u32()?,
                title: borrowed(r, TITLE_MAX)?,
                emoticon: borrowed(r, LINE_MAX)?,
                chats: Many::read(r, PLACES_MAX)?,
            },
            3 => Self::Delete(r.i32()?),
            4 => Self::Order(Many::read(r, PLACES_MAX)?),
            _ => return Err(WireError::Value),
        })
    }

    fn write(self, body: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::Watch => body.push(0),
            Self::Show(id) => {
                body.push(1);
                body.extend(id.to_le_bytes());
            }
            Self::Save {
                id,
                local,
                flags,
                title,
                emoticon,
                chats,
            } => {
                body.push(2);
                body.extend(id.to_le_bytes());
                body.push(local.into());
                body.extend(flags.to_le_bytes());
                put_text(body, title, TITLE_MAX)?;
                put_text(body, emoticon, LINE_MAX)?;
                body.extend(chats.0);
            }
            Self::Delete(id) => {
                body.push(3);
                body.extend(id.to_le_bytes());
            }
            Self::Order(ids) => {
                body.push(4);
                body.extend(ids.0);
            }
        }
        Ok(())
    }
}

impl<'a> ChatAct<'a> {
    fn read(r: &mut Reader<'a>) -> Result<Self, WireError> {
        Ok(match r.u8()? {
            0 => Self::Archive {
                chat: r.i64()?,
                on: r.bool()?,
            },
            1 => Self::Pin {
                view: ChatView::read(r)?,
                chat: r.i64()?,
                on: r.bool()?,
            },
            2 => Self::Order {
                view: ChatView::read(r)?,
                chats: Many::read(r, PLACES_MAX)?,
            },
            3 => Self::Join {
                chat: r.i64()?,
                on: r.bool()?,
            },
            _ => return Err(WireError::Value),
        })
    }

    fn write(self, body: &mut Vec<u8>) {
        match self {
            Self::Archive { chat, on } => {
                body.push(0);
                body.extend(chat.to_le_bytes());
                body.push(on.into());
            }
            Self::Pin { view, chat, on } => {
                body.push(1);
                view.write(body);
                body.extend(chat.to_le_bytes());
                body.push(on.into());
            }
            Self::Order { view, chats } => {
                body.push(2);
                view.write(body);
                body.extend(chats.0);
            }
            Self::Join { chat, on } => {
                body.push(3);
                body.extend(chat.to_le_bytes());
                body.push(on.into());
            }
        }
    }
}

impl PinAct {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(match r.u8()? {
            0 => Self::Pin {
                loud: r.bool()?,
                both: r.bool()?,
            },
            1 => Self::Unpin,
            2 => Self::UnpinAll,
            _ => return Err(WireError::Value),
        })
    }

    fn write(self, body: &mut Vec<u8>) {
        match self {
            Self::Pin { loud, both } => body.extend([0, loud.into(), both.into()]),
            Self::Unpin => body.push(1),
            Self::UnpinAll => body.push(2),
        }
    }
}

impl<'a> TalkAsk<'a> {
    pub(crate) const fn kind(self) -> u16 {
        match self {
            Self::Topics { .. } => TOPICS,
            Self::OpenTopic { .. } => OPEN_TOPIC,
            Self::Topic { .. } => TOPIC,
            Self::Folders(_) => FOLDERS,
            Self::Arrange(_) => ARRANGE,
            Self::Pin { .. } => PIN,
            Self::Forward { .. } => FORWARD,
            Self::Draft { .. } => DRAFT,
            Self::Search(_) => SEARCH,
            Self::Prefs(_) => PREFS,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            TOPICS => Some(14),
            OPEN_TOPIC => Some(20),
            TOPIC => Some(12 + 1 + 12 + 2 + TITLE_MAX),
            FOLDERS => Some(1 + 9 + 2 + TITLE_MAX + 2 + LINE_MAX + 12 * PLACES_MAX),
            ARRANGE => Some(1 + 5 + 8 * PLACES_MAX),
            PIN => Some(19),
            FORWARD => Some(21 + 8 * FORWARD_MAX),
            DRAFT => Some(12 + ReplyTo::LEN + 2 + MARKS_BYTES_MAX + MESSAGE_MAX),
            SEARCH => Some(SearchAsk::MAX),
            PREFS => Some(1),
            _ => None,
        }
    }

    pub(crate) fn read(kind: u16, r: &mut Reader<'a>) -> Result<Self, WireError> {
        Ok(match kind {
            TOPICS => Self::Topics {
                chat: r.i64()?,
                first: r.u32()?,
                count: r.u16()?,
            },
            OPEN_TOPIC => Self::OpenTopic {
                chat: r.i64()?,
                topic: r.i32()?,
                at: r.i64()?,
            },
            TOPIC => Self::Topic {
                chat: r.i64()?,
                topic: r.i32()?,
                act: TopicAct::read(r)?,
            },
            FOLDERS => Self::Folders(FolderAsk::read(r)?),
            ARRANGE => Self::Arrange(ChatAct::read(r)?),
            PIN => Self::Pin {
                chat: r.i64()?,
                id: r.i64()?,
                act: PinAct::read(r)?,
            },
            FORWARD => Self::Forward {
                from: r.i64()?,
                to: r.i64()?,
                topic: r.i32()?,
                bare: Bare::read(r)?,
                ids: Many::read(r, FORWARD_MAX)?,
            },
            DRAFT => {
                let (chat, topic, reply) = (r.i64()?, r.i32()?, ReplyTo::read(r)?);
                let marks = r.part(MARKS_BYTES_MAX)?;
                let text = r.text()?;
                unpack(text, marks)?;
                Self::Draft {
                    chat,
                    topic,
                    reply,
                    marks,
                    text,
                }
            }
            SEARCH => Self::Search(SearchAsk::read(r)?),
            PREFS => Self::Prefs(match r.u8()? {
                ASKED => None,
                bits => Some(ChatPrefs::from_bits(bits).ok_or(WireError::Value)?),
            }),
            _ => return Err(WireError::Kind),
        })
    }

    pub(crate) fn write(self, body: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::Topics { chat, first, count } => {
                body.extend(chat.to_le_bytes());
                body.extend(first.to_le_bytes());
                body.extend(count.to_le_bytes());
            }
            Self::OpenTopic { chat, topic, at } => {
                body.extend(chat.to_le_bytes());
                body.extend(topic.to_le_bytes());
                body.extend(at.to_le_bytes());
            }
            Self::Topic { chat, topic, act } => {
                body.extend(chat.to_le_bytes());
                body.extend(topic.to_le_bytes());
                act.write(body)?;
            }
            Self::Folders(ask) => ask.write(body)?,
            Self::Arrange(act) => act.write(body),
            Self::Search(ask) => ask.write(body)?,
            Self::Prefs(prefs) => body.push(prefs.map_or(ASKED, ChatPrefs::bits)),
            Self::Pin { chat, id, act } => {
                body.extend(chat.to_le_bytes());
                body.extend(id.to_le_bytes());
                act.write(body);
            }
            Self::Forward {
                from,
                to,
                topic,
                bare,
                ids,
            } => {
                body.extend(from.to_le_bytes());
                body.extend(to.to_le_bytes());
                body.extend(topic.to_le_bytes());
                bare.write(body)?;
                body.extend(ids.0);
            }
            Self::Draft {
                chat,
                topic,
                reply,
                marks,
                text,
            } => {
                unpack(text, marks)?;
                body.extend(chat.to_le_bytes());
                body.extend(topic.to_le_bytes());
                reply.write(body)?;
                put_bytes(body, marks, MARKS_BYTES_MAX)?;
                body.extend(text.as_bytes());
            }
        }
        Ok(())
    }
}

impl TopicInfo {
    pub(crate) const MAX: usize = 4 + 2 + LINE_MAX + 4 + 8 + 5;

    pub(crate) fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            topic: r.i32()?,
            title: r.string(LINE_MAX)?,
            color: r.i32()?,
            icon: r.i64()?,
            closed: r.bool()?,
            hidden: r.bool()?,
            pinned: r.bool()?,
            muted: r.bool()?,
            can_edit: r.bool()?,
        })
    }

    pub(crate) fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.extend(self.topic.to_le_bytes());
        put_text(body, &self.title, LINE_MAX)?;
        body.extend(self.color.to_le_bytes());
        body.extend(self.icon.to_le_bytes());
        let flags = [
            self.closed,
            self.hidden,
            self.pinned,
            self.muted,
            self.can_edit,
        ];
        body.extend(flags.map(u8::from));
        Ok(())
    }
}

impl TopicRow {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            info: TopicInfo::read(r)?,
            author: r.string(LINE_MAX)?,
            out: r.bool()?,
            read: r.bool()?,
            delivery: read_delivery(r)?,
            content: read_content(r)?,
            text: r.string(LINE_MAX)?,
            date: r.i32()?,
            unread: r.u32()?,
            mentions: r.u32()?,
            reactions: r.u32()?,
            draft: r.string(LINE_MAX)?,
            deed: maybe(r, DeedInfo::read)?,
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        self.info.write(body)?;
        put_text(body, &self.author, LINE_MAX)?;
        body.extend([self.out, self.read].map(u8::from));
        write_delivery(body, self.delivery)?;
        write_content(body, self.content)?;
        put_text(body, &self.text, LINE_MAX)?;
        body.extend(self.date.to_le_bytes());
        for count in [self.unread, self.mentions, self.reactions] {
            body.extend(count.to_le_bytes());
        }
        put_text(body, &self.draft, LINE_MAX)?;
        put_maybe(body, self.deed.as_ref(), DeedInfo::write)
    }
}

impl TopicList {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            chat: r.i64()?,
            first: r.u32()?,
            total: r.u32()?,
            loading: r.bool()?,
            can_create: r.bool()?,
            can_manage: r.bool()?,
            rows: many(r, TopicRow::read)?,
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.extend(self.chat.to_le_bytes());
        body.extend(self.first.to_le_bytes());
        body.extend(self.total.to_le_bytes());
        body.extend([self.loading, self.can_create, self.can_manage].map(u8::from));
        put_count(body, self.rows.len())?;
        self.rows.iter().try_for_each(|row| row.write(body))
    }
}

impl FolderInfo {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            id: r.i32()?,
            title: r.string(LINE_MAX)?,
            emoticon: r.string(LINE_MAX)?,
            unread: r.u32()?,
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.extend(self.id.to_le_bytes());
        put_text(body, &self.title, LINE_MAX)?;
        put_text(body, &self.emoticon, LINE_MAX)?;
        body.extend(self.unread.to_le_bytes());
        Ok(())
    }
}

impl FolderList {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            archived: r.u32()?,
            archived_unread: r.u32()?,
            folders: many(r, FolderInfo::read)?,
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.extend(self.archived.to_le_bytes());
        body.extend(self.archived_unread.to_le_bytes());
        put_count(body, self.folders.len())?;
        self.folders.iter().try_for_each(|one| one.write(body))
    }
}

impl FolderBody {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            id: r.i32()?,
            title: r.string(LINE_MAX)?,
            emoticon: r.string(LINE_MAX)?,
            flags: r.u32()?,
            chats: many(r, |r| {
                Ok(FolderChat {
                    chat: r.i64()?,
                    how: r.i32()?,
                    title: r.string(LINE_MAX)?,
                })
            })?,
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.extend(self.id.to_le_bytes());
        put_text(body, &self.title, LINE_MAX)?;
        put_text(body, &self.emoticon, LINE_MAX)?;
        body.extend(self.flags.to_le_bytes());
        put_count(body, self.chats.len())?;
        self.chats.iter().try_for_each(|one| {
            body.extend(one.chat.to_le_bytes());
            body.extend(one.how.to_le_bytes());
            put_text(body, &one.title, LINE_MAX)
        })
    }
}

impl TalkNews {
    pub(crate) const fn kind(&self) -> u16 {
        match self {
            Self::Topics(_) => TOPIC_LIST,
            Self::Folders(_) => FOLDER_LIST,
            Self::Pins(_) => PINS,
            Self::Draft(_) => DRAFTED,
            Self::Typing(_) => TYPES,
            Self::Notice(_) => NOTICE,
            Self::Folder(_) => FOLDER,
            Self::Found(_) => FOUND,
            Self::Prefs(_) => PREFS_NOW,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            TOPIC_LIST | FOLDER_LIST | PINS | FOLDER | FOUND => Some(MAX_BODY),
            PREFS_NOW => Some(1),
            DRAFTED => Some(12 + ReplyTo::LEN + 2 + SHOWN_MESSAGE_MAX + 2 + MARKS_BYTES_MAX),
            TYPES => Some(20 + 2 + LINE_MAX + 1),
            NOTICE => Some(1 + 2 + SHOWN_MESSAGE_MAX + 2 + MARKS_BYTES_MAX),
            _ => None,
        }
    }

    pub(crate) fn read(kind: u16, r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(match kind {
            TOPIC_LIST => Self::Topics(TopicList::read(r)?),
            FOLDER_LIST => Self::Folders(FolderList::read(r)?),
            PINS => Self::Pins(PinList {
                chat: r.i64()?,
                topic: r.i32()?,
                total: r.u32()?,
                messages: read_messages(r)?,
            }),
            DRAFTED => {
                let (chat, topic, reply) = (r.i64()?, r.i32()?, ReplyTo::read(r)?);
                let text = r.string(SHOWN_MESSAGE_MAX)?;
                let marks = read_marks(r, &text)?;
                Self::Draft(DraftInfo {
                    chat,
                    topic,
                    reply,
                    text,
                    marks,
                })
            }
            TYPES => Self::Typing(TypingInfo {
                chat: r.i64()?,
                topic: r.i32()?,
                who: r.i64()?,
                name: r.string(LINE_MAX)?,
                act: by_code(&TYPING_ACTS, r.u8()?)?,
            }),
            NOTICE => {
                let popup = r.bool()?;
                let text = r.string(SHOWN_MESSAGE_MAX)?;
                let marks = read_marks(r, &text)?;
                Self::Notice(Notice { popup, text, marks })
            }
            FOLDER => Self::Folder(FolderBody::read(r)?),
            FOUND => Self::Found(Found::read(r)?),
            PREFS_NOW => Self::Prefs(ChatPrefs::read(r)?),
            _ => return Err(WireError::Kind),
        })
    }

    pub(crate) fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::Topics(list) => list.write(body)?,
            Self::Folders(list) => list.write(body)?,
            Self::Found(found) => found.write(body)?,
            Self::Prefs(prefs) => body.push(prefs.bits()),
            Self::Pins(list) => {
                body.extend(list.chat.to_le_bytes());
                body.extend(list.topic.to_le_bytes());
                body.extend(list.total.to_le_bytes());
                write_messages(body, &list.messages)?;
            }
            Self::Draft(draft) => {
                body.extend(draft.chat.to_le_bytes());
                body.extend(draft.topic.to_le_bytes());
                draft.reply.write(body)?;
                put_text(body, &draft.text, SHOWN_MESSAGE_MAX)?;
                put_marks(body, &draft.text, &draft.marks)?;
            }
            Self::Typing(info) => {
                body.extend(info.chat.to_le_bytes());
                body.extend(info.topic.to_le_bytes());
                body.extend(info.who.to_le_bytes());
                put_text(body, &info.name, LINE_MAX)?;
                body.push(code(&TYPING_ACTS, &info.act)?);
            }
            Self::Notice(notice) => {
                body.push(notice.popup.into());
                put_text(body, &notice.text, SHOWN_MESSAGE_MAX)?;
                put_marks(body, &notice.text, &notice.marks)?;
            }
            Self::Folder(folder) => folder.write(body)?,
        }
        Ok(())
    }
}

/// Приклади для тестів схеми: сусідні поля різні, тож переставлені місцями вони не зійшлися б.
#[cfg(test)]
pub(crate) mod samples {
    use super::*;
    use crate::chats::samples::messages;
    use crate::marks::samples::every;
    use crate::search::samples as search;

    const TEXT: &str = "0123456789012345678901234567890123456789";

    pub(crate) fn asks() -> Vec<TalkAsk<'static>> {
        let topic = |act| TalkAsk::Topic {
            chat: -5,
            topic: 6,
            act,
        };
        let pin = |act| TalkAsk::Pin {
            chat: -5,
            id: 6,
            act,
        };
        let forward = |bare| TalkAsk::Forward {
            from: -5,
            to: 6,
            topic: 7,
            bare,
            ids: Many(&[9; 16]),
        };
        let views = [
            ChatView::All,
            ChatView::Main,
            ChatView::Archive,
            ChatView::Folder(-3),
        ];
        let mut all = vec![
            TalkAsk::Topics {
                chat: -5,
                first: 6,
                count: 7,
            },
            TalkAsk::OpenTopic {
                chat: -5,
                topic: 6,
                at: 7,
            },
            topic(TopicAct::Create {
                title: "тема",
                color: 1,
                icon: 2,
            }),
            topic(TopicAct::Rename {
                title: "",
                icon: -2,
            }),
            topic(TopicAct::Close(true)),
            topic(TopicAct::Pin(false)),
            topic(TopicAct::Hide(true)),
            topic(TopicAct::Delete),
            TalkAsk::Folders(FolderAsk::Watch),
            TalkAsk::Folders(FolderAsk::Show(-3)),
            TalkAsk::Folders(FolderAsk::Save {
                id: 2,
                local: true,
                flags: 0x1f_0007,
                title: "робота",
                emoticon: "💼",
                chats: Many(&[1; 24]),
            }),
            TalkAsk::Folders(FolderAsk::Delete(4)),
            TalkAsk::Folders(FolderAsk::Order(Many(&[2; 24]))),
            TalkAsk::Arrange(ChatAct::Archive { chat: 5, on: true }),
            TalkAsk::Arrange(ChatAct::Join { chat: 5, on: false }),
            TalkAsk::Prefs(None),
            pin(PinAct::Pin {
                loud: true,
                both: false,
            }),
            pin(PinAct::Unpin),
            pin(PinAct::UnpinAll),
            TalkAsk::Draft {
                chat: -5,
                topic: 6,
                reply: 7.into(),
                // Жирне на перших трьох.
                marks: &[0, 0, 0, 3, 0],
                text: "чернетка",
            },
        ];
        all.extend(BARES.map(forward));
        all.extend(search::asks().into_iter().map(TalkAsk::Search));
        all.extend(search::prefs().map(|prefs| TalkAsk::Prefs(Some(prefs))));
        all.extend(views.map(|view| {
            TalkAsk::Arrange(ChatAct::Pin {
                view,
                chat: 5,
                on: false,
            })
        }));
        all.extend(views.map(|view| {
            TalkAsk::Arrange(ChatAct::Order {
                view,
                chats: Many(&[3; 8]),
            })
        }));
        all
    }

    pub(crate) fn topic() -> TopicInfo {
        TopicInfo {
            topic: 6,
            title: "Тема".into(),
            color: 0x6f_b9f0,
            icon: -9,
            closed: true,
            hidden: false,
            pinned: true,
            muted: false,
            can_edit: true,
        }
    }

    pub(crate) fn news() -> Vec<TalkNews> {
        let row = TopicRow {
            info: topic(),
            author: "Хтось".into(),
            out: false,
            read: true,
            delivery: Delivery::Failed,
            content: Content::File,
            text: "звіт.pdf".into(),
            date: 1_766_400_000,
            unread: 7,
            mentions: 5,
            reactions: 6,
            draft: "недописане".into(),
            deed: Some(DeedInfo {
                kind: crate::reach::DeedKind::TopicMade,
                number: 0,
                text: "Книжки".into(),
                names: Vec::new(),
            }),
        };
        let mut all = vec![
            TalkNews::Topics(TopicList {
                chat: -5,
                first: 6,
                total: 7,
                loading: true,
                can_create: false,
                can_manage: true,
                rows: vec![row],
            }),
            TalkNews::Folders(FolderList {
                folders: vec![FolderInfo {
                    id: -1,
                    title: "Робота".into(),
                    emoticon: "💼".into(),
                    unread: 3,
                }],
                archived: 4,
                archived_unread: 5,
            }),
            TalkNews::Pins(PinList {
                chat: -5,
                topic: 6,
                total: 700,
                messages: messages(),
            }),
            TalkNews::Draft(DraftInfo {
                chat: -5,
                topic: 6,
                reply: 7.into(),
                text: TEXT.into(),
                marks: every(),
            }),
            TalkNews::Folder(FolderBody {
                id: 2,
                title: "Робота".into(),
                emoticon: String::new(),
                flags: 0x1f_0000,
                chats: vec![FolderChat {
                    chat: -5,
                    how: -1,
                    title: "Чат".into(),
                }],
            }),
            TalkNews::Notice(Notice {
                popup: true,
                text: TEXT.into(),
                marks: every(),
            }),
        ];
        all.extend(search::found().into_iter().map(TalkNews::Found));
        all.extend(search::prefs().map(TalkNews::Prefs));
        all.extend(TYPING_ACTS.map(|act| {
            TalkNews::Typing(TypingInfo {
                chat: -5,
                topic: 6,
                who: 7,
                name: "Оля".into(),
                act,
            })
        }));
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_have_whole_records_and_a_limit() {
        let bytes = Numbers::pack(&[1, -2]);
        assert_eq!(
            Numbers::new(&bytes).unwrap().all().collect::<Vec<_>>(),
            [1, -2]
        );
        assert!(Numbers::new(bytes.get(..15).unwrap()).is_err());
        let bytes = Places::pack(&[(5, -1), (-6, 7)]);
        let all: Vec<_> = Places::new(&bytes).unwrap().all().collect();
        assert_eq!(all, [(5, -1), (-6, 7)]);
        let long = vec![0; PLACES_MAX.saturating_add(1).saturating_mul(8)];
        assert!(Numbers::new(&long).is_err());
    }

    /// Мітки мусять бути від цього самого тексту: далі меж ніхто не перевіряє.
    #[test]
    fn a_draft_with_foreign_marks_is_refused() {
        let draft = TalkAsk::Draft {
            chat: 1,
            topic: 0,
            reply: ReplyTo::default(),
            marks: &[0, 0, 0, 9, 0],
            text: "коротка",
        };
        assert_eq!(draft.write(&mut Vec::new()), Err(WireError::Value));
    }
}
