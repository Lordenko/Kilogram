//! Дії над чатами й повідомленнями: кілька чатів одразу, видалення й пересилання пачкою, переходи,
//! хто прочитав, скарга, посилання на повідомлення, запрошення в папку й теги папок.
//!
//! Чого UI не називає сам: тексту цитати (лише межі в повідомленні, яке ядро має в себе), варіанта
//! скарги (лише котрий із показаних) і запрошення в папку (лише котре з показаних) — інваріант 17.

use crate::chats::{ChatRefusal, ChatView, LINE_MAX, MESSAGE_MAX, many, put_count};
use crate::extra::ReactionMark;
use crate::frame::MAX_BODY;
use crate::marks::{MARKS_BYTES_MAX, URL_MAX, unpack};
use crate::schema::marked;
use crate::talk::{Bare, FORWARD_MAX, Many, Numbers, PLACES_MAX, Places, TITLE_MAX};
use crate::wire::{Reader, WireError, by_code, code, put_bytes, put_text};

/// Чатів в одній дії.
pub const PICKED_MAX: usize = 100;
/// Найбільше повідомлень видалити чи назвати у скарзі за раз.
pub const MESSAGES_MAX: usize = 100;
/// Найдовший коментар до скарги, байтів: 512 символів.
pub const COMMENT_MAX: usize = 2048;
/// Замість номера варіанта: скарга лише починається.
const BEGIN: u8 = 0xff;
/// Кольорів у тегів папок; сервер інших не бере.
pub const TAG_COLORS: u8 = 7;

const CHATS: u16 = 0xa0;
const READ_ALL: u16 = 0xa1;
const LIVES: u16 = 0xa2;
const DELETE: u16 = 0xa3;
const SPREAD: u16 = 0xa4;
const SEEK: u16 = 0xa5;
const WHO: u16 = 0xa6;
const REPORT: u16 = 0xa7;
const LINK: u16 = 0xa8;
const PEEK: u16 = 0xa9;
const INVITES: u16 = 0xaa;
const TAGS: u16 = 0xab;
const REPLACE: u16 = 0xac;
const SEEN: u16 = 0xad;

const FOUND_PLACE: u16 = 0x1a0;
const WHO_LIST: u16 = 0x1a1;
const REPORTED: u16 = 0x1a2;
const LINKED: u16 = 0x1a3;
const INVITE_LIST: u16 = 0x1a4;
const INVITED: u16 = 0x1a5;
const TAG_LIST: u16 = 0x1a6;

/// Що можна зробити з чатом: [`ChatRow::acts`](crate::ChatRow::acts),
/// [`ChatInfo::acts`](crate::ChatInfo::acts).
pub mod chat_acts {
    /// Очистити історію в себе.
    pub const CLEAR: u16 = 1;
    /// І в співрозмовника теж.
    pub const CLEAR_BOTH: u16 = 1 << 1;
    /// Прибрати чат: людину, бота чи звичайну групу — разом з історією, канал — вийти з нього.
    pub const DELETE: u16 = 1 << 2;
    /// І в співрозмовника теж.
    pub const DELETE_BOTH: u16 = 1 << 3;
    /// Прибрати чат — це вийти з нього.
    pub const LEAVE: u16 = 1 << 4;
    /// Видалити групу чи канал в усіх: ми — власник.
    pub const DESTROY: u16 = 1 << 5;
    /// Змінити автовидалення.
    pub const LIVES: u16 = 1 << 6;
    /// Вимкнути звук.
    pub const MUTE: u16 = 1 << 7;
    /// Поскаржитись.
    pub const REPORT: u16 = 1 << 8;
    /// На повідомлення є посилання.
    pub const LINK: u16 = 1 << 9;
    /// Позначити прочитаним чи непрочитаним.
    pub const MARK: u16 = 1 << 10;

    pub(crate) const ALL: u16 = (1 << 11) - 1;
}

/// На що відповідь: повідомлення й, може, фрагмент його тексту. Самого тексту тут немає: його ядро
/// бере зі своєї бази.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReplyTo {
    /// Повідомлення; 0 — ні на що.
    pub id: i64,
    /// Де починається фрагмент, одиниць UTF-16.
    pub start: u16,
    /// Скільки одиниць; 0 — відповідь на все повідомлення.
    pub len: u16,
}

impl From<i64> for ReplyTo {
    fn from(id: i64) -> Self {
        Self {
            id,
            ..Self::default()
        }
    }
}

impl ReplyTo {
    pub(crate) const LEN: usize = 12;

    pub(crate) fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        let read = Self {
            id: r.i64()?,
            start: r.u16()?,
            len: r.u16()?,
        };
        read.check()?;
        Ok(read)
    }

    /// Фрагмент — лише з повідомленням і не порожній.
    const fn check(self) -> Result<(), WireError> {
        if (self.len == 0 && self.start != 0) || (self.id == 0 && self.len != 0) {
            Err(WireError::Value)
        } else {
            Ok(())
        }
    }

    pub(crate) fn write(self, body: &mut Vec<u8>) -> Result<(), WireError> {
        self.check()?;
        body.extend(self.id.to_le_bytes());
        body.extend(self.start.to_le_bytes());
        body.extend(self.len.to_le_bytes());
        Ok(())
    }
}

/// Що зробити з вибраними чатами. Чого з котримось не можна, те ядро минає.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowAct {
    /// Вимкнути звук до цього часу, Unix; 0 — увімкнути, `i32::MAX` — назавжди.
    Mute(i32),
    /// Прочитано (`true`) чи непрочитано.
    Read(bool),
    /// В архів чи з нього.
    Archive(bool),
    /// Закріпити чи відкріпити; у папці закріплення своє.
    Pin(ChatView, bool),
    /// Очистити історію.
    Clear {
        /// І в співрозмовника теж.
        both: bool,
    },
    /// Прибрати чат: з групи й каналу — вийти.
    Delete {
        /// І в співрозмовника теж.
        both: bool,
    },
    /// Видалити свою групу чи канал в усіх.
    Destroy,
}

impl RowAct {
    const MAX: usize = 1 + ChatView::LEN + 1;

    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(match r.u8()? {
            0 => Self::Mute(match r.i32()? {
                until @ 0.. => until,
                _ => return Err(WireError::Value),
            }),
            1 => Self::Read(r.bool()?),
            2 => Self::Archive(r.bool()?),
            3 => Self::Pin(ChatView::read(r)?, r.bool()?),
            4 => Self::Clear { both: r.bool()? },
            5 => Self::Delete { both: r.bool()? },
            6 => Self::Destroy,
            _ => return Err(WireError::Value),
        })
    }

    fn write(self, body: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::Mute(until) => {
                if until < 0 {
                    return Err(WireError::Value);
                }
                body.push(0);
                body.extend(until.to_le_bytes());
            }
            Self::Read(on) => body.extend([1, on.into()]),
            Self::Archive(on) => body.extend([2, on.into()]),
            Self::Pin(view, on) => {
                body.push(3);
                view.write(body);
                body.push(on.into());
            }
            Self::Clear { both } => body.extend([4, both.into()]),
            Self::Delete { both } => body.extend([5, both.into()]),
            Self::Destroy => body.push(6),
        }
        Ok(())
    }
}

/// Куди перейти в розмові.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seek {
    /// До найстарішої згадки, якої ще не бачили.
    Mention,
    /// До найстарішої реакції, якої ще не бачили.
    Reaction,
    /// До першого повідомлення з цього часу, Unix.
    Date(i32),
    /// На початок.
    Start,
    /// Нікуди: усі згадки побачено.
    MentionsSeen,
    /// Так само — реакції.
    ReactionsSeen,
}

impl Seek {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(match (r.u8()?, r.i32()?) {
            (0, 0) => Self::Mention,
            (1, 0) => Self::Reaction,
            (2, date @ 1..) => Self::Date(date),
            (3, 0) => Self::Start,
            (4, 0) => Self::MentionsSeen,
            (5, 0) => Self::ReactionsSeen,
            _ => return Err(WireError::Value),
        })
    }

    fn write(self, body: &mut Vec<u8>) -> Result<(), WireError> {
        let (kind, date) = match self {
            Self::Mention => (0, 0),
            Self::Reaction => (1, 0),
            Self::Date(date @ 1..) => (2, date),
            Self::Date(_) => return Err(WireError::Value),
            Self::Start => (3, 0),
            Self::MentionsSeen => (4, 0),
            Self::ReactionsSeen => (5, 0),
        };
        body.push(kind);
        body.extend(date.to_le_bytes());
        Ok(())
    }
}

/// Запрошення в папку.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum InviteAsk<'a> {
    /// Показати посилання папки. Відповідь — [`ActNews::Invites`].
    Show(i32),
    /// Створити посилання на ці чати папки.
    New {
        /// Папка.
        folder: i32,
        /// Чати.
        chats: Numbers<'a>,
    },
    /// Відкликати посилання: котре з показаних.
    Drop {
        /// Папка.
        folder: i32,
        /// Номер у [`InviteList::invites`].
        at: u16,
    },
    /// Прийняти запрошення, показане останнім ([`ActNews::Invited`]): лише ці чати.
    Join(Numbers<'a>),
}

impl<'a> InviteAsk<'a> {
    fn read(r: &mut Reader<'a>) -> Result<Self, WireError> {
        Ok(match r.u8()? {
            0 => Self::Show(r.i32()?),
            1 => Self::New {
                folder: r.i32()?,
                chats: Many::read(r, PICKED_MAX)?,
            },
            2 => Self::Drop {
                folder: r.i32()?,
                at: r.u16()?,
            },
            3 => Self::Join(Many::read(r, PICKED_MAX)?),
            _ => return Err(WireError::Value),
        })
    }

    fn write(self, body: &mut Vec<u8>) {
        match self {
            Self::Show(folder) => {
                body.push(0);
                body.extend(folder.to_le_bytes());
            }
            Self::New { folder, chats } => {
                body.push(1);
                body.extend(folder.to_le_bytes());
                body.extend(chats.bytes());
            }
            Self::Drop { folder, at } => {
                body.push(2);
                body.extend(folder.to_le_bytes());
                body.extend(at.to_le_bytes());
            }
            Self::Join(chats) => {
                body.push(3);
                body.extend(chats.bytes());
            }
        }
    }
}

/// Теги папок у списку чатів.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TagAsk {
    /// Показувати їх чи ні.
    Show(bool),
    /// Колір тегу папки; `None` — без тегу.
    Color {
        /// Папка.
        folder: i32,
        /// Менший за [`TAG_COLORS`].
        color: Option<u8>,
    },
}

/// Прохання до ядра.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ActAsk<'a> {
    /// Зробити одне й те саме з кількома чатами.
    Chats {
        /// Що.
        act: RowAct,
        /// З якими: до [`PICKED_MAX`].
        chats: Numbers<'a>,
    },
    /// Прочитати все в цьому списку чатів, зокрема те, чого на екрані немає.
    ReadAll(ChatView),
    /// Скільки живуть нові повідомлення чату, секунд; 0 — завжди.
    Lives {
        /// Чат.
        chat: i64,
        /// Секунд, цілими добами.
        seconds: u32,
    },
    /// Видалити кілька повідомлень чи прибрати ненадіслані.
    Delete {
        /// Чат.
        chat: i64,
        /// В усіх, а не лише в себе.
        for_all: bool,
        /// Повідомлення.
        ids: Numbers<'a>,
    },
    /// Переслати кілька повідомлень у кілька чатів.
    Spread {
        /// Звідки.
        from: i64,
        /// Що прибрати.
        bare: Bare,
        /// Куди: чат (0 — «Збережене») і тема.
        to: Places<'a>,
        /// Повідомлення.
        ids: Numbers<'a>,
    },
    /// Перейти в розмові. Відповідь — [`ActNews::Place`].
    Seek {
        /// Чат.
        chat: i64,
        /// Тема; 0 — без теми.
        topic: i32,
        /// Куди.
        to: Seek,
    },
    /// Хто прочитав і хто відреагував. Відповідь — [`ActNews::Who`].
    Who {
        /// Чат.
        chat: i64,
        /// Повідомлення.
        id: i64,
    },
    /// Поскаржитись. Відповідь — [`ActNews::Reported`].
    Report {
        /// На чат.
        chat: i64,
        /// Котрий із показаних варіантів; `None` — спитати їх спочатку.
        option: Option<u8>,
        /// Пояснення; порожнє — без нього.
        comment: &'a str,
        /// На які його повідомлення. Діє для першого кроку, далі ядро пам'ятає їх само.
        ids: Numbers<'a>,
    },
    /// Посилання на повідомлення. Відповідь — [`ActNews::Link`].
    Link {
        /// Чат.
        chat: i64,
        /// Повідомлення.
        id: i64,
    },
    /// Переглянути розмову, не позначаючи прочитаною: далі все як з відкритою, доки в неї не
    /// напишуть.
    Peek {
        /// Чат.
        chat: i64,
        /// Тема; 0 — без теми.
        topic: i32,
        /// Біля якого повідомлення; 0 — як завжди.
        at: i64,
    },
    /// Запрошення в папку.
    Invites(InviteAsk<'a>),
    /// Теги папок.
    Tags(TagAsk),
    /// Замінити файл надісланого повідомлення першим із вибраних
    /// ([`FileAsk::Pick`](crate::FileAsk::Pick)).
    Replace {
        /// Чат.
        chat: i64,
        /// Повідомлення.
        id: i64,
        /// Оформлення підпису: [`crate::pack`].
        marks: &'a [u8],
        /// Підпис.
        text: &'a str,
    },
    /// Людина побачила згадки чи реакції цих повідомлень
    /// ([`Message::fresh`](crate::Message::fresh)).
    Seen {
        /// Чат.
        chat: i64,
        /// Повідомлення.
        ids: Numbers<'a>,
    },
}

/// Людина в переліку тих, хто прочитав чи відреагував.
#[derive(Clone, PartialEq, Eq)]
pub struct Someone {
    /// Число людини чи каналу.
    pub peer: i64,
    /// Ім'я.
    pub name: String,
    /// Номер фото; 0 — немає.
    pub photo: i64,
    /// Коли, Unix; 0 — невідомо.
    pub date: i32,
    /// Чим відреагувала; `None` — лише прочитала.
    pub mark: Option<ReactionMark>,
}

/// Хто прочитав повідомлення і хто на нього відреагував.
#[derive(Clone, PartialEq, Eq)]
pub struct WhoList {
    /// Чат.
    pub chat: i64,
    /// Повідомлення.
    pub id: i64,
    /// Сервер ще відповідає.
    pub loading: bool,
    /// Хто прочитав, сервер скаже: повідомлення свіже, а чат малий.
    pub known: bool,
    /// Люди: спершу ті, хто відреагував.
    pub all: Vec<Someone>,
}

/// Крок скарги.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReportStep {
    /// Вибрати варіант.
    Choose,
    /// Пояснити; можна й не пояснювати.
    Explain,
    /// Пояснити: без цього скарги не візьмуть.
    MustExplain,
    /// Прийнято.
    Done,
    /// Не вийшло.
    Failed,
}

const REPORT_STEPS: [ReportStep; 5] = [
    ReportStep::Choose,
    ReportStep::Explain,
    ReportStep::MustExplain,
    ReportStep::Done,
    ReportStep::Failed,
];

/// Хід скарги.
#[derive(Clone, PartialEq, Eq)]
pub struct ReportInfo {
    /// На який чат.
    pub chat: i64,
    /// Що далі.
    pub step: ReportStep,
    /// Заголовок вибору.
    pub title: String,
    /// Варіанти, як їх назвав сервер.
    pub options: Vec<String>,
}

/// Чат у запрошенні чи папці, якою можна поділитись.
#[derive(Clone, PartialEq, Eq)]
pub struct InviteChat {
    /// Чат.
    pub chat: i64,
    /// Назва.
    pub title: String,
    /// Сюди можна запросити, або ми тут уже є.
    pub on: bool,
}

/// Посилання папки.
#[derive(Clone, PartialEq, Eq)]
pub struct InviteInfo {
    /// Номер, яким його відкликають: місце в переліку могло змінитись, доки людина натискала.
    pub at: u16,
    /// Адреса.
    pub url: String,
    /// Скільки чатів воно відкриває.
    pub chats: u16,
}

/// Посилання однієї папки й чати, які в них можна покласти.
#[derive(Clone, PartialEq, Eq)]
pub struct InviteList {
    /// Папка.
    pub folder: i32,
    /// Сервер ще відповідає.
    pub loading: bool,
    /// Чому не вийшло.
    pub why: Option<ChatRefusal>,
    /// Самі посилання.
    pub invites: Vec<InviteInfo>,
    /// Чати папки; [`InviteChat::on`] — ним можна поділитись.
    pub chats: Vec<InviteChat>,
}

/// Запрошення в папку, на яке привело посилання.
#[derive(Clone, PartialEq, Eq)]
pub struct Invited {
    /// Назва папки.
    pub title: String,
    /// Папка вже є: можна лише додати чати.
    pub joined: bool,
    /// Чати; [`InviteChat::on`] — ми там уже є.
    pub chats: Vec<InviteChat>,
}

/// Теги папок.
#[derive(Clone, PartialEq, Eq)]
pub struct TagList {
    /// Показувати їх.
    pub on: bool,
    /// Можна вмикати: це функція Premium.
    pub allowed: bool,
    /// Папка й колір її тегу.
    pub colors: Vec<(i32, u8)>,
}

/// Новини для UI.
#[derive(Clone, PartialEq, Eq)]
pub enum ActNews {
    /// Де те, до чого переходимо; номер 0 — такого немає.
    Place {
        /// Чат.
        chat: i64,
        /// Тема; 0 — без теми.
        topic: i32,
        /// Повідомлення.
        id: i64,
    },
    /// Хто прочитав і відреагував.
    Who(WhoList),
    /// Хід скарги.
    Reported(ReportInfo),
    /// Посилання на повідомлення; порожнє — його немає.
    Link {
        /// Чат.
        chat: i64,
        /// Повідомлення.
        id: i64,
        /// Адреса.
        url: String,
    },
    /// Посилання папки.
    Invites(InviteList),
    /// Запрошення в папку; `None` — посилання недійсне.
    Invited(Option<Invited>),
    /// Теги папок.
    Tags(TagList),
}

impl<'a> ActAsk<'a> {
    pub(crate) const fn kind(self) -> u16 {
        match self {
            Self::Chats { .. } => CHATS,
            Self::ReadAll(_) => READ_ALL,
            Self::Lives { .. } => LIVES,
            Self::Delete { .. } => DELETE,
            Self::Spread { .. } => SPREAD,
            Self::Seek { .. } => SEEK,
            Self::Who { .. } => WHO,
            Self::Report { .. } => REPORT,
            Self::Link { .. } => LINK,
            Self::Peek { .. } => PEEK,
            Self::Invites(_) => INVITES,
            Self::Tags(_) => TAGS,
            Self::Replace { .. } => REPLACE,
            Self::Seen { .. } => SEEN,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            CHATS => Some(RowAct::MAX + 8 * PICKED_MAX),
            READ_ALL => Some(ChatView::LEN),
            LIVES => Some(12),
            DELETE => Some(9 + 8 * MESSAGES_MAX),
            SPREAD => Some(8 + 1 + 2 + 12 * PICKED_MAX + 8 * FORWARD_MAX),
            SEEK => Some(17),
            WHO | LINK => Some(16),
            REPORT => Some(9 + 2 + COMMENT_MAX + 8 * MESSAGES_MAX),
            PEEK => Some(20),
            INVITES => Some(5 + 8 * PICKED_MAX),
            TAGS => Some(6),
            REPLACE => Some(16 + 2 + MARKS_BYTES_MAX + MESSAGE_MAX),
            SEEN => Some(8 + 8 * MESSAGES_MAX),
            _ => None,
        }
    }

    pub(crate) fn read(kind: u16, r: &mut Reader<'a>) -> Result<Self, WireError> {
        Ok(match kind {
            CHATS => Self::Chats {
                act: RowAct::read(r)?,
                chats: Many::read(r, PICKED_MAX)?,
            },
            READ_ALL => Self::ReadAll(ChatView::read(r)?),
            LIVES => Self::Lives {
                chat: r.i64()?,
                seconds: r.u32()?,
            },
            DELETE => Self::Delete {
                chat: r.i64()?,
                for_all: r.bool()?,
                ids: Many::read(r, MESSAGES_MAX)?,
            },
            SPREAD => Self::Spread {
                from: r.i64()?,
                bare: Bare::read(r)?,
                to: Many::part(r, PICKED_MAX)?,
                ids: Many::read(r, FORWARD_MAX)?,
            },
            SEEK => Self::Seek {
                chat: r.i64()?,
                topic: r.i32()?,
                to: Seek::read(r)?,
            },
            WHO => Self::Who {
                chat: r.i64()?,
                id: r.i64()?,
            },
            REPORT => Self::Report {
                chat: r.i64()?,
                option: Some(r.u8()?).filter(|option| *option != BEGIN),
                comment: r.borrowed(COMMENT_MAX)?,
                ids: Many::read(r, MESSAGES_MAX)?,
            },
            LINK => Self::Link {
                chat: r.i64()?,
                id: r.i64()?,
            },
            PEEK => Self::Peek {
                chat: r.i64()?,
                topic: r.i32()?,
                at: r.i64()?,
            },
            INVITES => Self::Invites(InviteAsk::read(r)?),
            TAGS => Self::Tags(match r.u8()? {
                0 => TagAsk::Show(r.bool()?),
                1 => TagAsk::Color {
                    folder: r.i32()?,
                    color: match r.u8()? {
                        BEGIN => None,
                        color if color < TAG_COLORS => Some(color),
                        _ => return Err(WireError::Value),
                    },
                },
                _ => return Err(WireError::Value),
            }),
            REPLACE => {
                let (chat, id) = (r.i64()?, r.i64()?);
                let (marks, text) = marked(r)?;
                Self::Replace {
                    chat,
                    id,
                    marks,
                    text,
                }
            }
            SEEN => Self::Seen {
                chat: r.i64()?,
                ids: Many::read(r, MESSAGES_MAX)?,
            },
            _ => return Err(WireError::Kind),
        })
    }

    pub(crate) fn write(self, body: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::Chats { act, chats } => {
                act.write(body)?;
                body.extend(chats.bytes());
            }
            Self::ReadAll(view) => view.write(body),
            Self::Lives { chat, seconds } => {
                body.extend(chat.to_le_bytes());
                body.extend(seconds.to_le_bytes());
            }
            Self::Delete { chat, for_all, ids } => {
                body.extend(chat.to_le_bytes());
                body.push(for_all.into());
                body.extend(ids.bytes());
            }
            Self::Spread {
                from,
                bare,
                to,
                ids,
            } => {
                body.extend(from.to_le_bytes());
                bare.write(body)?;
                put_count(body, to.count())?;
                body.extend(to.bytes());
                body.extend(ids.bytes());
            }
            Self::Seek { chat, topic, to } => {
                body.extend(chat.to_le_bytes());
                body.extend(topic.to_le_bytes());
                to.write(body)?;
            }
            Self::Who { chat, id } | Self::Link { chat, id } => {
                body.extend(chat.to_le_bytes());
                body.extend(id.to_le_bytes());
            }
            Self::Report {
                chat,
                option,
                comment,
                ids,
            } => {
                if option == Some(BEGIN) {
                    return Err(WireError::Value);
                }
                body.extend(chat.to_le_bytes());
                body.push(option.unwrap_or(BEGIN));
                put_text(body, comment, COMMENT_MAX)?;
                body.extend(ids.bytes());
            }
            Self::Peek { chat, topic, at } => {
                body.extend(chat.to_le_bytes());
                body.extend(topic.to_le_bytes());
                body.extend(at.to_le_bytes());
            }
            Self::Invites(ask) => ask.write(body),
            Self::Tags(TagAsk::Show(on)) => body.extend([0, on.into()]),
            Self::Tags(TagAsk::Color { folder, color }) => {
                if color.is_some_and(|color| color >= TAG_COLORS) {
                    return Err(WireError::Value);
                }
                body.push(1);
                body.extend(folder.to_le_bytes());
                body.push(color.unwrap_or(BEGIN));
            }
            Self::Replace {
                chat,
                id,
                marks,
                text,
            } => {
                unpack(text, marks)?;
                body.extend(chat.to_le_bytes());
                body.extend(id.to_le_bytes());
                put_bytes(body, marks, MARKS_BYTES_MAX)?;
                body.extend(text.as_bytes());
            }
            Self::Seen { chat, ids } => {
                body.extend(chat.to_le_bytes());
                body.extend(ids.bytes());
            }
        }
        Ok(())
    }
}

fn read_why(r: &mut Reader<'_>) -> Result<Option<ChatRefusal>, WireError> {
    Ok(if r.bool()? {
        Some(ChatRefusal::read(r)?)
    } else {
        None
    })
}

fn write_why(body: &mut Vec<u8>, why: Option<ChatRefusal>) -> Result<(), WireError> {
    body.push(why.is_some().into());
    why.map_or(Ok(()), |why| why.write(body))
}

impl InviteChat {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            chat: r.i64()?,
            title: r.string(LINE_MAX)?,
            on: r.bool()?,
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.extend(self.chat.to_le_bytes());
        put_text(body, &self.title, LINE_MAX)?;
        body.push(self.on.into());
        Ok(())
    }
}

fn write_chats(body: &mut Vec<u8>, chats: &[InviteChat]) -> Result<(), WireError> {
    put_count(body, chats.len())?;
    chats.iter().try_for_each(|chat| chat.write(body))
}

impl Someone {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            peer: r.i64()?,
            name: r.string(LINE_MAX)?,
            photo: r.i64()?,
            date: r.i32()?,
            mark: if r.bool()? {
                Some(ReactionMark::read(r)?)
            } else {
                None
            },
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.extend(self.peer.to_le_bytes());
        put_text(body, &self.name, LINE_MAX)?;
        body.extend(self.photo.to_le_bytes());
        body.extend(self.date.to_le_bytes());
        body.push(self.mark.is_some().into());
        self.mark.as_ref().map_or(Ok(()), |mark| mark.write(body))
    }
}

impl ActNews {
    pub(crate) const fn kind(&self) -> u16 {
        match self {
            Self::Place { .. } => FOUND_PLACE,
            Self::Who(_) => WHO_LIST,
            Self::Reported(_) => REPORTED,
            Self::Link { .. } => LINKED,
            Self::Invites(_) => INVITE_LIST,
            Self::Invited(_) => INVITED,
            Self::Tags(_) => TAG_LIST,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            FOUND_PLACE => Some(20),
            WHO_LIST | REPORTED | INVITE_LIST | INVITED => Some(MAX_BODY),
            LINKED => Some(16 + 2 + URL_MAX),
            TAG_LIST => Some(4 + 5 * PLACES_MAX),
            _ => None,
        }
    }

    pub(crate) fn read(kind: u16, r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(match kind {
            FOUND_PLACE => Self::Place {
                chat: r.i64()?,
                topic: r.i32()?,
                id: r.i64()?,
            },
            WHO_LIST => Self::Who(WhoList {
                chat: r.i64()?,
                id: r.i64()?,
                loading: r.bool()?,
                known: r.bool()?,
                all: many(r, Someone::read)?,
            }),
            REPORTED => Self::Reported(ReportInfo {
                chat: r.i64()?,
                step: by_code(&REPORT_STEPS, r.u8()?)?,
                title: r.string(LINE_MAX)?,
                options: many(r, |r| r.string(LINE_MAX))?,
            }),
            LINKED => Self::Link {
                chat: r.i64()?,
                id: r.i64()?,
                url: r.string(URL_MAX)?,
            },
            INVITE_LIST => Self::Invites(InviteList {
                folder: r.i32()?,
                loading: r.bool()?,
                why: read_why(r)?,
                invites: many(r, |r| {
                    Ok(InviteInfo {
                        at: r.u16()?,
                        url: r.string(URL_MAX)?,
                        chats: r.u16()?,
                    })
                })?,
                chats: many(r, InviteChat::read)?,
            }),
            INVITED => Self::Invited(if r.bool()? {
                Some(Invited {
                    title: r.string(TITLE_MAX)?,
                    joined: r.bool()?,
                    chats: many(r, InviteChat::read)?,
                })
            } else {
                None
            }),
            TAG_LIST => Self::Tags(TagList {
                on: r.bool()?,
                allowed: r.bool()?,
                colors: many(r, |r| match (r.i32()?, r.u8()?) {
                    (folder, color) if color < TAG_COLORS => Ok((folder, color)),
                    _ => Err(WireError::Value),
                })?,
            }),
            _ => return Err(WireError::Kind),
        })
    }

    pub(crate) fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::Place { chat, topic, id } => {
                body.extend(chat.to_le_bytes());
                body.extend(topic.to_le_bytes());
                body.extend(id.to_le_bytes());
            }
            Self::Who(list) => {
                body.extend(list.chat.to_le_bytes());
                body.extend(list.id.to_le_bytes());
                body.extend([list.loading, list.known].map(u8::from));
                put_count(body, list.all.len())?;
                list.all.iter().try_for_each(|one| one.write(body))?;
            }
            Self::Reported(info) => {
                body.extend(info.chat.to_le_bytes());
                body.push(code(&REPORT_STEPS, &info.step)?);
                put_text(body, &info.title, LINE_MAX)?;
                put_count(body, info.options.len())?;
                let mut options = info.options.iter();
                options.try_for_each(|one| put_text(body, one, LINE_MAX))?;
            }
            Self::Link { chat, id, url } => {
                body.extend(chat.to_le_bytes());
                body.extend(id.to_le_bytes());
                put_text(body, url, URL_MAX)?;
            }
            Self::Invites(list) => {
                body.extend(list.folder.to_le_bytes());
                body.push(list.loading.into());
                write_why(body, list.why)?;
                put_count(body, list.invites.len())?;
                for one in &list.invites {
                    body.extend(one.at.to_le_bytes());
                    put_text(body, &one.url, URL_MAX)?;
                    body.extend(one.chats.to_le_bytes());
                }
                write_chats(body, &list.chats)?;
            }
            Self::Invited(invited) => {
                body.push(invited.is_some().into());
                if let Some(invited) = invited {
                    put_text(body, &invited.title, TITLE_MAX)?;
                    body.push(invited.joined.into());
                    write_chats(body, &invited.chats)?;
                }
            }
            Self::Tags(list) => {
                body.extend([list.on, list.allowed].map(u8::from));
                put_count(body, list.colors.len())?;
                for (folder, color) in &list.colors {
                    if *color >= TAG_COLORS {
                        return Err(WireError::Value);
                    }
                    body.extend(folder.to_le_bytes());
                    body.push(*color);
                }
            }
        }
        Ok(())
    }
}

/// Приклади для тестів схеми: сусідні поля різні, тож переставлені місцями вони не зійшлися б.
#[cfg(test)]
pub(crate) mod samples {
    use super::*;

    pub(crate) fn asks() -> Vec<ActAsk<'static>> {
        let numbers = Numbers::new(&[9; 16]).unwrap();
        let acts = [
            RowAct::Mute(0),
            RowAct::Mute(i32::MAX),
            RowAct::Read(true),
            RowAct::Read(false),
            RowAct::Archive(true),
            RowAct::Pin(ChatView::Folder(-3), false),
            RowAct::Clear { both: true },
            RowAct::Delete { both: false },
            RowAct::Destroy,
        ];
        let seeks = [
            Seek::Mention,
            Seek::Reaction,
            Seek::Date(1_766_400_000),
            Seek::Start,
            Seek::MentionsSeen,
            Seek::ReactionsSeen,
        ];
        let mut all = vec![
            ActAsk::ReadAll(ChatView::Folder(4)),
            ActAsk::Lives {
                chat: -5,
                seconds: 86_400,
            },
            ActAsk::Delete {
                chat: -5,
                for_all: true,
                ids: numbers,
            },
            ActAsk::Spread {
                from: -5,
                bare: Bare::Author,
                to: Places::new(&[7; 24]).unwrap(),
                ids: numbers,
            },
            ActAsk::Who { chat: -5, id: 6 },
            ActAsk::Report {
                chat: -5,
                option: None,
                comment: "",
                ids: numbers,
            },
            ActAsk::Report {
                chat: -5,
                option: Some(2),
                comment: "спам",
                ids: Numbers::new(&[]).unwrap(),
            },
            ActAsk::Link { chat: -5, id: 6 },
            ActAsk::Peek {
                chat: -5,
                topic: 6,
                at: 7,
            },
            ActAsk::Invites(InviteAsk::Show(3)),
            ActAsk::Invites(InviteAsk::New {
                folder: 3,
                chats: numbers,
            }),
            ActAsk::Invites(InviteAsk::Drop { folder: 3, at: 4 }),
            ActAsk::Invites(InviteAsk::Join(numbers)),
            ActAsk::Tags(TagAsk::Show(true)),
            ActAsk::Replace {
                chat: -5,
                id: 6,
                marks: &[],
                text: "новий",
            },
            ActAsk::Seen {
                chat: -5,
                ids: numbers,
            },
            ActAsk::Tags(TagAsk::Color {
                folder: 3,
                color: Some(6),
            }),
            ActAsk::Tags(TagAsk::Color {
                folder: 3,
                color: None,
            }),
        ];
        all.extend(acts.map(|act| ActAsk::Chats {
            act,
            chats: numbers,
        }));
        all.extend(seeks.map(|to| ActAsk::Seek {
            chat: -5,
            topic: 6,
            to,
        }));
        all
    }

    pub(crate) fn news() -> Vec<ActNews> {
        let someone = |mark| Someone {
            peer: 5,
            name: "Оля".into(),
            photo: -6,
            date: 1_766_400_000,
            mark,
        };
        let chat = |on| InviteChat {
            chat: -5,
            title: "Група".into(),
            on,
        };
        let mut all = vec![
            ActNews::Place {
                chat: -5,
                topic: 6,
                id: 7,
            },
            ActNews::Who(WhoList {
                chat: -5,
                id: 6,
                loading: true,
                known: false,
                all: vec![
                    someone(None),
                    someone(Some(ReactionMark::Emoji("👍".into()))),
                ],
            }),
            ActNews::Link {
                chat: -5,
                id: 6,
                url: "https://t.me/c/5/6".into(),
            },
            ActNews::Invites(InviteList {
                folder: 3,
                loading: false,
                why: Some(ChatRefusal::Forbidden),
                invites: vec![InviteInfo {
                    at: 7,
                    url: "https://t.me/addlist/abc".into(),
                    chats: 4,
                }],
                chats: vec![chat(true), chat(false)],
            }),
            ActNews::Invited(None),
            ActNews::Invited(Some(Invited {
                title: "Робота".into(),
                joined: true,
                chats: vec![chat(false)],
            })),
            ActNews::Tags(TagList {
                on: true,
                allowed: false,
                colors: vec![(3, 6), (-2, 0)],
            }),
        ];
        all.extend(REPORT_STEPS.map(|step| {
            ActNews::Reported(ReportInfo {
                chat: -5,
                step,
                title: "Чому?".into(),
                options: vec!["Спам".into(), "Інше".into()],
            })
        }));
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Фрагмент без повідомлення чи порожній не з початку — не те, що міг записати свій бік.
    #[test]
    fn a_fragment_needs_a_message() {
        let bad = [(0, 0, 4), (0, 1, 0), (7, 1, 0)];
        for (id, start, len) in bad {
            let reply = ReplyTo { id, start, len };
            assert_eq!(reply.write(&mut Vec::new()), Err(WireError::Value));
            let mut body = i64::to_le_bytes(id).to_vec();
            body.extend(u16::to_le_bytes(start));
            body.extend(u16::to_le_bytes(len));
            assert_eq!(
                ReplyTo::read(&mut Reader::new(&body)),
                Err(WireError::Value)
            );
        }
        let mut body = Vec::new();
        ReplyTo::from(7).write(&mut body).unwrap();
        assert_eq!(body.len(), ReplyTo::LEN);
        assert_eq!(ReplyTo::read(&mut Reader::new(&body)), Ok(7.into()));
    }

    /// Куди пересилати, каже інший бік: більше за межу — помилка, а не довга черга.
    #[test]
    fn too_many_places_are_refused() {
        let places = vec![0; (PICKED_MAX + 1) * 12];
        let mut body = 5_i64.to_le_bytes().to_vec();
        body.push(0);
        put_count(&mut body, PICKED_MAX + 1).unwrap();
        body.extend(places);
        let read = ActAsk::read(SPREAD, &mut Reader::new(&body));
        assert!(matches!(read, Err(WireError::Length)));
        // Прапорців, яких немає, ядро не каже й UI не бере.
        assert_eq!(chat_acts::ALL & chat_acts::MARK, chat_acts::MARK);
    }
}
