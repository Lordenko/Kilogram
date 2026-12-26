//! Панель емодзі, стікерів і GIF, власні емодзі, перетягнуте й вставлене (`ARCHITECTURE.md` §1.19).
//!
//! Стікер із панелі не належить жодному повідомленню, тож його файл UI просить так само, як і файл
//! повідомлення, але з чату [`LIBRARY`]: номер у ньому — номер документа. Де документ лежить на
//! сервері, UI не знає (інваріант 17).
//!
//! Перетягнуте й вставлене йде повз UI: він лише чує, що над вікном щось тримають, і просить узяти
//! скопійовану картинку. Шляху до файла людини він не називає ніколи (`AUDIT.md` S240).

use crate::actions::ReplyTo;
use crate::chats::{ChatRefusal, LINE_MAX, MESSAGE_MAX, TINY_MAX, many, put_count};
use crate::files::PICKS_MAX;
use crate::frame::MAX_BODY;
use crate::marks::{MARKS_BYTES_MAX, unpack};
use crate::play::MediaKind;
use crate::schema::marked;
use crate::search::QUERY_MAX;
use crate::talk::Numbers;
use crate::wire::{Reader, WireError, by_code, code, put_bytes, put_text};

/// Чат, якого немає: його «повідомлення» — документи з наборів, збережених GIF і власних емодзі.
/// Справжній чат такого номера мати не може: у Telegram вони на порядки менші.
pub const LIBRARY: i64 = i64::MIN;
/// Документів за раз.
pub const DOCS_MAX: usize = 200;
/// Наборів за раз.
pub const SETS_MAX: usize = 400;
/// Останніх емодзі: стільки вміщає кілька рядків панелі.
pub const USED_MAX: usize = 60;
/// Емодзі документа: набори деяким дають кілька, досить першого.
pub const EMOJI_LEN: usize = 64;

const SHOW: u16 = 0xc0;
const SET: u16 = 0xc1;
const FIND: u16 = 0xc2;
const KEEP: u16 = 0xc3;
const POST: u16 = 0xc4;
const EMOJI: u16 = 0xc5;
const PASTE: u16 = 0xc6;
const USE: u16 = 0xc7;
const LABEL: u16 = 0xc8;
const SET_OF: u16 = 0xc9;

const SETS: u16 = 0x1c0;
const DOCS: u16 = 0x1c1;
const FAILED: u16 = 0x1c2;
const DRAG: u16 = 0x1c3;
const USED: u16 = 0x1c4;
const SET_IS: u16 = 0x1c5;

/// Сторінка панелі.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    /// Емодзі: звичайні й власні.
    Emoji,
    /// Стікери.
    Stickers,
    /// GIF.
    Gifs,
}

const TABS: [Tab; 3] = [Tab::Emoji, Tab::Stickers, Tab::Gifs];

/// Звідки документи.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Нещодавні стікери.
    Recent,
    /// Улюблені стікери.
    Faved,
    /// Збережені GIF.
    Gifs,
    /// Знайдене в пошуку на цій сторінці.
    Found(Tab),
    /// Набір.
    Set(i64),
    /// Власні емодзі, про які спитав [`PanelAsk::Emoji`].
    Emoji,
}

/// Що лишити собі.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    /// Стікер — в улюблені.
    Sticker,
    /// Анімацію — у збережені GIF.
    Gif,
    /// Набір — у свої.
    Set,
}

const KEEPS: [Keep; 3] = [Keep::Sticker, Keep::Gif, Keep::Set];

/// Емодзі, яким людина користувалась.
#[derive(Clone, PartialEq, Eq)]
pub enum Glyph {
    /// Звичайне.
    Text(String),
    /// Власне: номер документа.
    Custom(i64),
}

/// Перелік [`Glyph`] байтами: позичає тіло повідомлення.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Glyphs<'a>(&'a [u8]);

impl<'a> Glyphs<'a> {
    /// Байти для [`Self::new`].
    ///
    /// # Errors
    /// [`WireError`] — їх забагато, або котресь порожнє чи задовге.
    pub fn pack(all: &[Glyph]) -> Result<Vec<u8>, WireError> {
        let mut bytes = Vec::new();
        Glyph::write_all(all, &mut bytes)?;
        Ok(bytes)
    }

    /// З байтів [`Self::pack`].
    ///
    /// # Errors
    /// [`WireError`] — це не вони.
    pub fn new(bytes: &'a [u8]) -> Result<Self, WireError> {
        let mut r = Reader::new(bytes);
        Glyph::read_all(&mut r)?;
        r.end()?;
        Ok(Self(bytes))
    }

    /// Ті самі байти.
    #[must_use]
    pub const fn bytes(self) -> &'a [u8] {
        self.0
    }

    /// Самі вони.
    #[must_use]
    pub fn all(self) -> Vec<Glyph> {
        Glyph::read_all(&mut Reader::new(self.0)).unwrap_or_default()
    }
}

/// Набір.
#[derive(Clone, PartialEq, Eq)]
pub struct SetInfo {
    /// Номер.
    pub id: i64,
    /// Назва.
    pub title: String,
    /// Скільки в ньому.
    pub count: u32,
    /// Чи він уже серед своїх.
    pub added: bool,
    /// Набір власних емодзі.
    pub emoji: bool,
    /// Документ, яким його позначити; 0 — ще невідомо.
    pub cover: i64,
}

/// Стікер, GIF чи власне емодзі.
#[derive(Clone, PartialEq, Eq)]
pub struct DocInfo {
    /// Номер: з ним файл просять у [`LIBRARY`].
    pub id: i64,
    /// Ширина; 0 — невідома.
    pub width: u32,
    /// Висота; 0 — невідома.
    pub height: u32,
    /// Довжина, байтів.
    pub size: u64,
    /// Чим він є для екрана.
    pub kind: MediaKind,
    /// Емодзі, якому відповідає.
    pub emoji: String,
    /// Одноколірне: його фарбують у колір тексту.
    pub tint: bool,
    /// Надіслати його може лише Premium.
    pub premium: bool,
    /// Серед улюблених чи збережених.
    pub kept: bool,
    /// Мініатюра; порожня — немає.
    pub tiny: Vec<u8>,
}

/// Чого UI хоче від панелі.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PanelAsk<'a> {
    /// Відкрито сторінку панелі. Відповідь — [`PanelNews::Sets`] і [`PanelNews::Docs`]: спершу з
    /// бази, а новіше — коли відповість сервер.
    Show(Tab),
    /// Показати набір. Відповідь — [`PanelNews::Docs`].
    Set(i64),
    /// Набір, із якого стікер цього повідомлення. Відповідь — [`PanelNews::SetIs`].
    SetOf {
        /// Чат; 0 разом із повідомленням 0 — значки, які можна дати темі групи.
        chat: i64,
        /// Повідомлення.
        id: i64,
    },
    /// Шукати; порожнє — більше не шукати. Відповідь — [`Place::Found`].
    Find {
        /// Де.
        tab: Tab,
        /// Наступну частину знайденого.
        more: bool,
        /// Що.
        text: &'a str,
    },
    /// Лишити собі чи забрати.
    Keep {
        /// Що це.
        what: Keep,
        /// Чат повідомлення зі стікером чи GIF; [`LIBRARY`] — це документ панелі, а для набору — завжди.
        chat: i64,
        /// Номер повідомлення, документа чи набору.
        id: i64,
        /// Лишити.
        on: bool,
    },
    /// Надіслати документ.
    Post {
        /// Чат.
        chat: i64,
        /// Тема; 0 — без теми.
        topic: i32,
        /// На що відповідь.
        reply: ReplyTo,
        /// Номер документа.
        doc: i64,
        /// Без звуку в тих, хто одержить.
        quiet: bool,
    },
    /// Дізнатись про власні емодзі. Відповідь — [`Place::Emoji`].
    Emoji(Numbers<'a>),
    /// Узяти картинку з буфера обміну. Відповідь — як на [`FileAsk::Pick`](crate::FileAsk::Pick).
    Paste,
    /// Панель закрито; емодзі, які людина взяла за цей раз, від останнього. Попередні ядро пам'ятає
    /// саме.
    Used(Glyphs<'a>),
    /// Підпис і вигляд одного з вибраних файлів. Лише перед
    /// [`FileAsk::SendPicked`](crate::FileAsk::SendPicked).
    Label {
        /// Якого саме, від нуля.
        place: u8,
        /// Сховати під спойлером.
        spoiler: bool,
        /// Оформлення: [`crate::pack`].
        marks: &'a [u8],
        /// Підпис; порожній — спільний.
        text: &'a str,
    },
}

/// Що тримають над вікном.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragStep {
    /// Файли: їх можна кинути сюди.
    Over,
    /// Уже нічого.
    Away,
    /// Кинули: далі — як після вибору в діалозі.
    Dropped,
}

const STEPS: [DragStep; 3] = [DragStep::Over, DragStep::Away, DragStep::Dropped];

/// Що ядро каже про панель.
#[derive(Clone, PartialEq, Eq)]
pub enum PanelNews {
    /// Набори сторінки: усі нараз.
    Sets {
        /// Чиї.
        tab: Tab,
        /// Це знайдене, а не свої.
        found: bool,
        /// Самі вони.
        sets: Vec<SetInfo>,
    },
    /// Документи.
    Docs {
        /// Звідки.
        place: Place,
        /// Перша частина: те, що було, забути. Для [`Place::Emoji`] — завжди додати.
        start: bool,
        /// Остання частина. Для пошуку — чи більше немає взагалі.
        end: bool,
        /// Самі вони.
        docs: Vec<DocInfo>,
    },
    /// Не вийшло.
    Failed {
        /// З чим.
        place: Place,
        /// Чому.
        why: ChatRefusal,
        /// Скільки секунд сервер просить зачекати; 0 — не сказав.
        wait: u32,
    },
    /// Над вікном щось тримають.
    Drag(DragStep),
    /// Емодзі, якими людина користувалась.
    Used {
        /// Чи є Premium: без нього чужі власні емодзі не надіслати.
        premium: bool,
        /// Від останнього.
        glyphs: Vec<Glyph>,
    },
    /// Набір, про який спитав [`PanelAsk::SetOf`].
    SetIs(SetInfo),
}

const fn found(tab: Tab) -> u8 {
    match tab {
        Tab::Emoji => 3,
        Tab::Stickers => 4,
        Tab::Gifs => 5,
    }
}

impl Place {
    const LEN: usize = 9;

    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        let (code, id) = (r.u8()?, r.i64()?);
        let place = match code {
            0 => Self::Recent,
            1 => Self::Faved,
            2 => Self::Gifs,
            3 => Self::Found(Tab::Emoji),
            4 => Self::Found(Tab::Stickers),
            5 => Self::Found(Tab::Gifs),
            6 => return Ok(Self::Set(id)),
            7 => Self::Emoji,
            _ => return Err(WireError::Value),
        };
        if id != 0 {
            return Err(WireError::Value);
        }
        Ok(place)
    }

    fn write(self, body: &mut Vec<u8>) {
        let (code, id) = match self {
            Self::Recent => (0, 0),
            Self::Faved => (1, 0),
            Self::Gifs => (2, 0),
            Self::Found(tab) => (found(tab), 0),
            Self::Set(id) => (6, id),
            Self::Emoji => (7, 0),
        };
        body.push(code);
        body.extend(id.to_le_bytes());
    }
}

impl Glyph {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        match r.u8()? {
            0 => match r.string(EMOJI_LEN)? {
                empty if empty.is_empty() => Err(WireError::Value),
                text => Ok(Self::Text(text)),
            },
            1 => Ok(Self::Custom(r.i64()?)),
            _ => Err(WireError::Value),
        }
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::Text(text) if text.is_empty() => Err(WireError::Value),
            Self::Text(text) => {
                body.push(0);
                put_text(body, text, EMOJI_LEN)
            }
            Self::Custom(id) => {
                body.push(1);
                body.extend(id.to_le_bytes());
                Ok(())
            }
        }
    }

    /// Найбільше, що займає перелік.
    const LIST: usize = 2 + USED_MAX * (1 + 2 + EMOJI_LEN);

    fn read_all(r: &mut Reader<'_>) -> Result<Vec<Self>, WireError> {
        bounded(many(r, Self::read)?, USED_MAX)
    }

    fn write_all(all: &[Self], body: &mut Vec<u8>) -> Result<(), WireError> {
        if all.len() > USED_MAX {
            return Err(WireError::Length);
        }
        put_count(body, all.len())?;
        all.iter().try_for_each(|glyph| glyph.write(body))
    }
}

fn bounded<T>(all: Vec<T>, most: usize) -> Result<Vec<T>, WireError> {
    if all.len() > most {
        return Err(WireError::Length);
    }
    Ok(all)
}

impl SetInfo {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            id: r.i64()?,
            title: r.string(LINE_MAX)?,
            count: r.u32()?,
            added: r.bool()?,
            emoji: r.bool()?,
            cover: r.i64()?,
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.extend(self.id.to_le_bytes());
        put_text(body, &self.title, LINE_MAX)?;
        body.extend(self.count.to_le_bytes());
        body.extend([self.added, self.emoji].map(u8::from));
        body.extend(self.cover.to_le_bytes());
        Ok(())
    }
}

impl DocInfo {
    /// Скільки займе в кадрі.
    #[must_use]
    pub fn wire_len(&self) -> usize {
        let texts = self.emoji.len().saturating_add(self.tiny.len());
        texts.saturating_add(8 + 4 + 4 + 8 + 1 + 2 + 3 + 2)
    }

    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            id: r.i64()?,
            width: r.u32()?,
            height: r.u32()?,
            size: r.u64()?,
            kind: MediaKind::from_code(r.u8()?).ok_or(WireError::Value)?,
            emoji: r.string(EMOJI_LEN)?,
            tint: r.bool()?,
            premium: r.bool()?,
            kept: r.bool()?,
            tiny: r.bytes(TINY_MAX)?,
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.extend(self.id.to_le_bytes());
        body.extend(self.width.to_le_bytes());
        body.extend(self.height.to_le_bytes());
        body.extend(self.size.to_le_bytes());
        body.push(self.kind.code());
        put_text(body, &self.emoji, EMOJI_LEN)?;
        body.extend([self.tint, self.premium, self.kept].map(u8::from));
        put_bytes(body, &self.tiny, TINY_MAX)
    }
}

impl<'a> PanelAsk<'a> {
    pub(crate) const fn kind(self) -> u16 {
        match self {
            Self::Show(_) => SHOW,
            Self::Set(_) => SET,
            Self::SetOf { .. } => SET_OF,
            Self::Find { .. } => FIND,
            Self::Keep { .. } => KEEP,
            Self::Post { .. } => POST,
            Self::Emoji(_) => EMOJI,
            Self::Paste => PASTE,
            Self::Used(_) => USE,
            Self::Label { .. } => LABEL,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            SHOW => Some(1),
            SET => Some(8),
            SET_OF => Some(16),
            FIND => Some(2 + QUERY_MAX),
            KEEP => Some(18),
            POST => Some(21 + ReplyTo::LEN),
            EMOJI => Some(8 * DOCS_MAX),
            PASTE => Some(0),
            USE => Some(Glyph::LIST),
            LABEL => Some(2 + 2 + MARKS_BYTES_MAX + MESSAGE_MAX),
            _ => None,
        }
    }

    pub(crate) fn read(kind: u16, r: &mut Reader<'a>) -> Result<Self, WireError> {
        Ok(match kind {
            SHOW => Self::Show(by_code(&TABS, r.u8()?)?),
            SET => Self::Set(r.i64()?),
            SET_OF => Self::SetOf {
                chat: r.i64()?,
                id: r.i64()?,
            },
            FIND => Self::Find {
                tab: by_code(&TABS, r.u8()?)?,
                more: r.bool()?,
                text: r.text()?,
            },
            KEEP => Self::Keep {
                what: by_code(&KEEPS, r.u8()?)?,
                chat: r.i64()?,
                id: r.i64()?,
                on: r.bool()?,
            },
            POST => Self::Post {
                chat: r.i64()?,
                topic: r.i32()?,
                reply: ReplyTo::read(r)?,
                doc: r.i64()?,
                quiet: r.bool()?,
            },
            EMOJI => Self::Emoji(Numbers::new(r.rest())?),
            PASTE => Self::Paste,
            USE => Self::Used(Glyphs::new(r.rest())?),
            LABEL => {
                let place = r.u8()?;
                if usize::from(place) >= PICKS_MAX {
                    return Err(WireError::Value);
                }
                let spoiler = r.bool()?;
                let (marks, text) = marked(r)?;
                Self::Label {
                    place,
                    spoiler,
                    marks,
                    text,
                }
            }
            _ => return Err(WireError::Kind),
        })
    }

    pub(crate) fn write(self, head: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::Show(tab) => head.push(code(&TABS, &tab)?),
            Self::Set(id) => head.extend(id.to_le_bytes()),
            Self::SetOf { chat, id } => {
                head.extend(chat.to_le_bytes());
                head.extend(id.to_le_bytes());
            }
            Self::Find { tab, more, text } => {
                head.push(code(&TABS, &tab)?);
                head.push(more.into());
                head.extend_from_slice(text.as_bytes());
            }
            Self::Keep { what, chat, id, on } => {
                head.push(code(&KEEPS, &what)?);
                head.extend(chat.to_le_bytes());
                head.extend(id.to_le_bytes());
                head.push(on.into());
            }
            Self::Post {
                chat,
                topic,
                reply,
                doc,
                quiet,
            } => {
                head.extend(chat.to_le_bytes());
                head.extend(topic.to_le_bytes());
                reply.write(head)?;
                head.extend(doc.to_le_bytes());
                head.push(quiet.into());
            }
            Self::Emoji(ids) => head.extend(ids.all().flat_map(i64::to_le_bytes)),
            Self::Paste => {}
            Self::Used(Glyphs(bytes)) => head.extend_from_slice(bytes),
            Self::Label {
                place,
                spoiler,
                marks,
                text,
            } => {
                if usize::from(place) >= PICKS_MAX {
                    return Err(WireError::Value);
                }
                unpack(text, marks)?;
                head.push(place);
                head.push(spoiler.into());
                put_bytes(head, marks, MARKS_BYTES_MAX)?;
                head.extend_from_slice(text.as_bytes());
            }
        }
        Ok(())
    }
}

impl PanelNews {
    pub(crate) const fn kind(&self) -> u16 {
        match self {
            Self::Sets { .. } => SETS,
            Self::Docs { .. } => DOCS,
            Self::Failed { .. } => FAILED,
            Self::Drag(_) => DRAG,
            Self::Used { .. } => USED,
            Self::SetIs(_) => SET_IS,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            SETS | DOCS => Some(MAX_BODY),
            FAILED => Some(Place::LEN + 5),
            DRAG => Some(1),
            USED => Some(1 + Glyph::LIST),
            SET_IS => Some(8 + 2 + LINE_MAX + 4 + 2 + 8),
            _ => None,
        }
    }

    pub(crate) fn read(kind: u16, r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(match kind {
            SETS => Self::Sets {
                tab: by_code(&TABS, r.u8()?)?,
                found: r.bool()?,
                sets: bounded(many(r, SetInfo::read)?, SETS_MAX)?,
            },
            DOCS => Self::Docs {
                place: Place::read(r)?,
                start: r.bool()?,
                end: r.bool()?,
                docs: bounded(many(r, DocInfo::read)?, DOCS_MAX)?,
            },
            FAILED => Self::Failed {
                place: Place::read(r)?,
                why: ChatRefusal::read(r)?,
                wait: r.u32()?,
            },
            DRAG => Self::Drag(by_code(&STEPS, r.u8()?)?),
            USED => Self::Used {
                premium: r.bool()?,
                glyphs: Glyph::read_all(r)?,
            },
            SET_IS => Self::SetIs(SetInfo::read(r)?),
            _ => return Err(WireError::Kind),
        })
    }

    pub(crate) fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::Sets { tab, found, sets } => {
                if sets.len() > SETS_MAX {
                    return Err(WireError::Length);
                }
                body.push(code(&TABS, tab)?);
                body.push((*found).into());
                put_count(body, sets.len())?;
                sets.iter().try_for_each(|set| set.write(body))
            }
            Self::Docs {
                place,
                start,
                end,
                docs,
            } => {
                if docs.len() > DOCS_MAX {
                    return Err(WireError::Length);
                }
                place.write(body);
                body.extend([*start, *end].map(u8::from));
                put_count(body, docs.len())?;
                docs.iter().try_for_each(|doc| doc.write(body))
            }
            Self::Failed { place, why, wait } => {
                place.write(body);
                why.write(body)?;
                body.extend(wait.to_le_bytes());
                Ok(())
            }
            Self::Drag(step) => {
                body.push(code(&STEPS, step)?);
                Ok(())
            }
            Self::Used { premium, glyphs } => {
                body.push((*premium).into());
                Glyph::write_all(glyphs, body)
            }
            Self::SetIs(set) => set.write(body),
        }
    }
}

#[cfg(test)]
pub(crate) mod samples {
    use super::*;

    const IDS: [u8; 16] = [1, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0];

    fn glyphs() -> Vec<Glyph> {
        vec![Glyph::Text("👍".into()), Glyph::Custom(-5)]
    }

    pub(crate) fn asks() -> Vec<PanelAsk<'static>> {
        let mut all = vec![
            PanelAsk::Set(-7),
            PanelAsk::SetOf { chat: 5, id: 6 },
            PanelAsk::Post {
                chat: 1,
                topic: 2,
                reply: ReplyTo {
                    id: 3,
                    start: 4,
                    len: 5,
                },
                doc: 4,
                quiet: true,
            },
            PanelAsk::Emoji(Numbers::new(&IDS).unwrap()),
            PanelAsk::Paste,
            // «👍» і власне −5.
            PanelAsk::Used(
                Glyphs::new(&[
                    2, 0, 0, 4, 0, 0xf0, 0x9f, 0x91, 0x8d, 1, 0xfb, 0xff, 0xff, 0xff, 0xff, 0xff,
                    0xff, 0xff,
                ])
                .unwrap(),
            ),
            PanelAsk::Label {
                place: 9,
                spoiler: true,
                marks: &[1, 0, 0, 2, 0],
                text: "підпис",
            },
        ];
        all.extend(TABS.map(PanelAsk::Show));
        all.extend(TABS.map(|tab| PanelAsk::Find {
            tab,
            more: tab == Tab::Gifs,
            text: "кіт",
        }));
        all.extend(KEEPS.map(|what| PanelAsk::Keep {
            what,
            chat: LIBRARY,
            id: 8,
            on: what == Keep::Gif,
        }));
        all
    }

    fn set() -> SetInfo {
        SetInfo {
            id: 11,
            title: "Коти".into(),
            count: 120,
            added: true,
            emoji: false,
            cover: 12,
        }
    }

    pub(crate) fn news() -> Vec<PanelNews> {
        let places = [
            Place::Recent,
            Place::Faved,
            Place::Gifs,
            Place::Set(-3),
            Place::Emoji,
        ];
        let places = places.into_iter().chain(TABS.map(Place::Found));
        let mut all: Vec<_> = places
            .clone()
            .map(|place| PanelNews::Docs {
                place,
                start: true,
                end: false,
                docs: vec![DocInfo {
                    id: 21,
                    width: 512,
                    height: 500,
                    size: 30_000,
                    kind: MediaKind::Clip,
                    emoji: "🐈".into(),
                    tint: false,
                    premium: true,
                    kept: false,
                    tiny: vec![1, 2, 3],
                }],
            })
            .collect();
        all.extend(places.map(|place| PanelNews::Failed {
            place,
            why: ChatRefusal::TooMany,
            wait: 9,
        }));
        all.extend(TABS.map(|tab| PanelNews::Sets {
            tab,
            found: tab == Tab::Emoji,
            sets: vec![set()],
        }));
        all.extend(STEPS.map(PanelNews::Drag));
        all.push(PanelNews::Used {
            premium: true,
            glyphs: glyphs(),
        });
        all.push(PanelNews::SetIs(set()));
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_has_one_spelling() {
        let mut body = Vec::new();
        Place::Recent.write(&mut body);
        assert_eq!(Place::read(&mut Reader::new(&body)), Ok(Place::Recent));
        // Номер має лише набір: інакше ті самі слова писались би по-різному.
        *body.get_mut(1).unwrap() = 1;
        assert_eq!(Place::read(&mut Reader::new(&body)), Err(WireError::Value));
    }

    #[test]
    fn lists_and_places_have_their_bounds() {
        let one = Glyph::Custom(1);
        let mut body = Vec::new();
        assert!(Glyph::write_all(&vec![one.clone(); USED_MAX], &mut body).is_ok());
        assert!(body.len() <= Glyph::LIST);
        let more = vec![one; USED_MAX + 1];
        assert_eq!(Glyph::write_all(&more, &mut body), Err(WireError::Length));
        let label = PanelAsk::Label {
            place: 10,
            spoiler: false,
            marks: &[],
            text: "",
        };
        assert_eq!(label.write(&mut Vec::new()), Err(WireError::Value));
        assert!(Glyph::Text(String::new()).write(&mut Vec::new()).is_err());
        assert!(Glyphs::new(&[1, 0, 1, 0]).is_err());
    }
}
