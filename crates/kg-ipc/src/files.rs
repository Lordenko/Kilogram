//! Фото й файли: картинки для показу, збереження, вибір і надсилання.
//!
//! UI отримує стиснуті байти картинок, які сам і декодує (`AUDIT.md` D66), але ні шляхів, ні
//! номерів файлів: діалог показує ядро, а куди писати й що читати, UI не знає (інваріант 17).

use crate::actions::ReplyTo;
use crate::chats::{MESSAGE_MAX, MESSAGE_PLACE};
use crate::marks::{MARKS_BYTES_MAX, unpack};
use crate::play::MediaKind;
use crate::schema::marked;
use crate::wire::{Reader, WireError, by_code, code, put_bytes, put_text};

/// Найбільший шматок картинки чи фото в одному кадрі.
pub const PART_MAX: usize = 512 * 1024;
/// Найбільше фото чату чи автора, байтів: сервер віддає його у 160 пікселів.
pub const FACE_MAX: usize = 64 * 1024;
/// Найбільша картинка, яку ядро віддає в UI, байтів.
pub const PICTURE_MAX: u32 = 20 * 1024 * 1024;
/// Найдовша сторона картинки з повідомлення, яку UI ще декодує, і скільки в ній пікселів. Ядро
/// більшого картинкою не називає.
pub const SHOWN_SIDE_MAX: u32 = 4096;
/// Див. [`SHOWN_SIDE_MAX`].
pub const SHOWN_PIXELS_MAX: u64 = 10_000_000;
/// Найбільше фото, яке приймає Telegram, байтів.
pub const PHOTO_MAX: u32 = 10 * 1024 * 1024;
/// Найдовша сторона обкладинки відео, яку приймає Telegram.
pub const COVER_SIDE: u32 = 320;
/// І найбільше байтів у ній.
pub const COVER_MAX: usize = 200_000;
/// Скільки файлів вибирають і надсилають за раз: стільки вміщає альбом.
pub const PICKS_MAX: usize = 10;
/// Найдовше ім'я файла. Довші обрізає ядро.
const NAME_MAX: usize = crate::chats::LINE_MAX;

const SHOW: u16 = 0x30;
const OPEN_ONCE: u16 = 0x31;
const CLOSE_ONCE: u16 = 0x32;
const SAVE_FILE: u16 = 0x33;
const STOP_FILE: u16 = 0x34;
const PICK: u16 = 0x35;
const UNPICK: u16 = 0x36;
const PHOTO_PART: u16 = 0x38;
const PHOTO: u16 = 0x60;
const SEND_PICKED: u16 = 0x61;
const SET_CACHE: u16 = 0x62;
const CLEAR_CACHE: u16 = 0x63;
const ASK_CACHE: u16 = 0x64;
const FACE: u16 = 0xd0;

const PICTURE: u16 = 0x130;
const NO_PICTURE: u16 = 0x131;
const ONCE: u16 = 0x132;
const MOVING: u16 = 0x133;
const MOVED: u16 = 0x134;
const PICKED: u16 = 0x135;
const NOT_PICKED: u16 = 0x136;
const CACHE: u16 = 0x160;
const FACE_HERE: u16 = 0x1d1;
const NO_FACE: u16 = 0x1d2;

/// Чого UI хоче від файлів.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FileAsk<'a> {
    /// Картинка повідомлення. Відповідь — [`FileNews::Picture`] частинами чи
    /// [`FileNews::NoPicture`].
    Show {
        /// Чат.
        chat: i64,
        /// Повідомлення.
        id: i64,
        /// На весь екран: найбільша, яка є. Інакше досить меншої.
        full: bool,
        /// Навіщо.
        need: Need,
    },
    /// Фото чату чи автора. Відповідь — [`FileNews::Face`] чи [`FileNews::NoFace`].
    Face {
        /// Чиє.
        chat: i64,
        /// Навіщо.
        need: Need,
    },
    /// Відкрити одноразове фото. Відповідь — [`FileNews::Once`], тоді картинка.
    OpenOnce {
        /// Чат.
        chat: i64,
        /// Повідомлення.
        id: i64,
    },
    /// Одноразове фото закрито: забути його.
    CloseOnce,
    /// Зберегти файл повідомлення: ядро показує діалог.
    SaveFile {
        /// Чат.
        chat: i64,
        /// Повідомлення.
        id: i64,
    },
    /// Кинути збереження файла цього повідомлення.
    StopFile {
        /// Чат.
        chat: i64,
        /// Повідомлення.
        id: i64,
    },
    /// Вибрати, що надіслати: ядро показує діалог. Відповідь — [`FileNews::Picked`] про кожен файл
    /// чи одна [`FileNews::NotPicked`].
    Pick {
        /// Чи можна кілька, до [`PICKS_MAX`].
        many: bool,
    },
    /// Вибраного не треба: ні файлів, ні надісланих частин фото.
    Unpick,
    /// Наступний шматок фото: вибрану картинку UI сам стиснув і прибрав із неї координати.
    PhotoPart(&'a [u8]),
    /// Отримані шматки — фото замість вибраного файла, а для відео — його обкладинка, не більша за
    /// [`COVER_SIDE`] і [`COVER_MAX`].
    Photo {
        /// Якого саме, від нуля.
        place: u8,
        /// Ширина.
        width: u32,
        /// Висота.
        height: u32,
    },
    /// Надіслати вибране: де прийшло [`FileAsk::Photo`] — фото чи відео, решта — файлами, якими вони
    /// є. Фото й відео разом стають альбомом, файли — іншим.
    SendPicked {
        /// Чат.
        chat: i64,
        /// На що відповідь.
        reply: ReplyTo,
        /// Одноразове й скільки його показувати: лише для одного фото чи відео.
        once: Option<OnceFor>,
        /// Без звуку в тих, хто одержить.
        quiet: bool,
        /// Коли надіслати, Unix; 0 — одразу, [`crate::WHEN_ONLINE`] — щойно людина буде в мережі.
        later: i32,
        /// Оформлення підпису: [`crate::pack`].
        marks: &'a [u8],
        /// Підпис.
        text: &'a str,
    },
    /// Скільки місця можуть займати забрані файли. Відповідь — [`FileNews::Cache`].
    SetCache(CacheLimit),
    /// Забути забрані файли, усі чи одного виду: сервер віддасть їх знову. Відповідь —
    /// [`FileNews::Cache`].
    ClearCache(Option<CacheKind>),
    /// Скільки місця займають забрані файли. Відповідь — [`FileNews::Cache`].
    AskCache,
}

/// Навіщо потрібен файл повідомлення: від цього залежить, чи питати про нього сервер
/// ([`SystemAsk::Autoload`](crate::SystemAsk::Autoload)) і хто чекає першим.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Need {
    /// Ось-ось буде на екрані: після всіх, а не вийде — нічого.
    Ahead,
    /// На екрані.
    Seen,
    /// Людина натиснула.
    Tapped,
}

const NEEDS: [Need; 3] = [Need::Ahead, Need::Seen, Need::Tapped];

/// Скільки показувати одноразове. Перелік закритий, як у решти клієнтів: з довільним числом
/// зламаний UI мітив би ним повідомлення людини.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnceFor {
    /// Доки не закриють.
    View,
    /// Три секунди.
    Three,
    /// Десять.
    Ten,
    /// Тридцять.
    Thirty,
}

const ONCES_FOR: [Option<OnceFor>; 5] = [
    None,
    Some(OnceFor::View),
    Some(OnceFor::Three),
    Some(OnceFor::Ten),
    Some(OnceFor::Thirty),
];

impl OnceFor {
    /// Те саме число, що в Telegram API: «доки не закриють» — найбільше.
    #[must_use]
    pub const fn seconds(self) -> u32 {
        match self {
            Self::View => 0x7fff_ffff,
            Self::Three => 3,
            Self::Ten => 10,
            Self::Thirty => 30,
        }
    }
}

/// Вид забраних файлів, яким його бачить людина.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CacheKind {
    /// Фото.
    Photos,
    /// Відео, кружечки й GIF.
    Films,
    /// Стікери.
    Stickers,
    /// Аватари.
    Faces,
    /// Голосові, файли й усе з секретних чатів: що саме в них, відкрито не пишеться.
    Other,
}

/// Усі види; код — місце в переліку.
pub const CACHE_KINDS: [CacheKind; 5] = [
    CacheKind::Photos,
    CacheKind::Films,
    CacheKind::Stickers,
    CacheKind::Faces,
    CacheKind::Other,
];

/// Скільки займають забрані файли кожного виду, байтів.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CacheUse([u64; CACHE_KINDS.len()]);

impl CacheUse {
    /// Додає `bytes` до виду `kind`.
    pub fn add(&mut self, kind: CacheKind, bytes: u64) {
        for (own, used) in CACHE_KINDS.iter().zip(&mut self.0) {
            if *own == kind {
                *used = used.saturating_add(bytes);
            }
        }
    }

    /// Скільки займає кожен вид.
    pub fn kinds(&self) -> impl Iterator<Item = (CacheKind, u64)> {
        CACHE_KINDS.into_iter().zip(self.0)
    }

    /// Скільки разом.
    #[must_use]
    pub fn total(&self) -> u64 {
        self.0.iter().fold(0, |sum, used| sum.saturating_add(*used))
    }
}

/// Межа забраних файлів.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CacheLimit {
    /// 256 МіБ.
    Mib256,
    /// 1 ГіБ.
    Gib1,
    /// 4 ГіБ.
    Gib4,
    /// Скільки влізе у сховище.
    Whole,
}

const CACHE_LIMITS: [CacheLimit; 4] = [
    CacheLimit::Mib256,
    CacheLimit::Gib1,
    CacheLimit::Gib4,
    CacheLimit::Whole,
];

impl CacheLimit {
    /// Байтів.
    #[must_use]
    pub const fn bytes(self) -> u64 {
        match self {
            Self::Mib256 => 256 << 20,
            Self::Gib1 => 1 << 30,
            Self::Gib4 => 4 << 30,
            Self::Whole => u64::MAX,
        }
    }

    /// Код, яким межа лежить у сховищі. Перелік лише дописується.
    #[must_use]
    pub fn code(self) -> u8 {
        code(&CACHE_LIMITS, &self).unwrap_or(0)
    }

    /// Межа за кодом.
    #[must_use]
    pub fn from_code(code: u8) -> Option<Self> {
        by_code(&CACHE_LIMITS, code).ok()
    }
}

/// Чия це картинка.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureOf {
    /// Повідомлення, для чату.
    Message,
    /// Повідомлення, на весь екран.
    Full,
    /// Одноразового повідомлення: ні в Dart, ні в збережене (інваріант 15).
    Once,
    /// Вибраного файла. Чату в неї ще немає: 0, а замість повідомлення — місце серед вибраних.
    Picked,
}

const PICTURES_OF: [PictureOf; 4] = [
    PictureOf::Message,
    PictureOf::Full,
    PictureOf::Once,
    PictureOf::Picked,
];

/// Чому з файлом не вийшло.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileTrouble {
    /// Людина передумала.
    Cancelled,
    /// Повідомлення, файла чи його вмісту вже немає.
    Gone,
    /// Не можна: чат захищено від копіювання.
    Forbidden,
    /// Немає місця.
    NoSpace,
    /// Файл завеликий.
    TooLarge,
    /// Файл порожній.
    Empty,
    /// Це не файл, який можна прочитати.
    Unreadable,
    /// Файл змінився, поки його читали.
    Changed,
    /// Зараз зайнято іншим файлом.
    Busy,
    /// Системного діалогу файлів немає.
    NoDialog,
    /// Інше.
    Failed,
    /// Вибрано більше файлів, ніж можна надіслати за раз.
    TooMany,
    /// Його тут ще немає, а самі файли не завантажуються: людина це вимкнула.
    Off,
}

pub(crate) const TROUBLES: [FileTrouble; 13] = [
    FileTrouble::Cancelled,
    FileTrouble::Gone,
    FileTrouble::Forbidden,
    FileTrouble::NoSpace,
    FileTrouble::TooLarge,
    FileTrouble::Empty,
    FileTrouble::Unreadable,
    FileTrouble::Changed,
    FileTrouble::Busy,
    FileTrouble::NoDialog,
    FileTrouble::Failed,
    FileTrouble::TooMany,
    FileTrouble::Off,
];

pub(crate) fn trouble_code(why: FileTrouble) -> Result<u8, WireError> {
    code(&TROUBLES, &why)
}

pub(crate) fn trouble_from(byte: u8) -> Result<FileTrouble, WireError> {
    by_code(&TROUBLES, byte)
}

/// Що ядро каже про файли.
#[derive(Clone, PartialEq, Eq)]
pub enum FileNews {
    /// Шматок картинки. Шматки однієї йдуть підряд, від початку; `offset` 0 — нова картинка.
    Picture {
        /// Чия.
        of: PictureOf,
        /// Чат.
        chat: i64,
        /// Повідомлення.
        id: i64,
        /// Звідки шматок.
        offset: u32,
        /// Скільки байтів у картинці.
        total: u32,
        /// Байти.
        data: Vec<u8>,
    },
    /// Картинки не буде.
    NoPicture {
        /// Чиєї.
        of: PictureOf,
        /// Чат.
        chat: i64,
        /// Повідомлення.
        id: i64,
        /// Чому.
        why: FileTrouble,
    },
    /// Одноразове відкрито. Фото зараз прийде, а відео й голосове просити, як звичайні, доки
    /// [`FileAsk::CloseOnce`].
    Once {
        /// Чат.
        chat: i64,
        /// Повідомлення.
        id: i64,
        /// Скільки секунд показувати; `u32::MAX` — доки не закриють.
        seconds: u32,
        /// Що це.
        kind: MediaKind,
        /// Скільки триває, секунд; 0 — не триває.
        length: u32,
    },
    /// Файл повідомлення в дорозі: зберігається чи надсилається. Повідомлення 0 — вибраний файл
    /// готується до надсилання.
    Moving {
        /// Чат.
        chat: i64,
        /// Повідомлення.
        id: i64,
        /// Скільки пройшло, байтів.
        done: u64,
        /// Скільки всього.
        total: u64,
    },
    /// Дорогу закінчено. Про надіслане каже саме повідомлення.
    Moved {
        /// Чат.
        chat: i64,
        /// Повідомлення.
        id: i64,
        /// `None` — вдалося.
        trouble: Option<FileTrouble>,
    },
    /// Файл вибрано. Про кожен — окремо, підряд, від першого до останнього. Про схоже на відео —
    /// двічі: спершу що воно є, а коли готовий перший кадр чи відомо, що його не буде, — чим піде.
    Picked {
        /// Котрий, від нуля.
        place: u8,
        /// Скільки всього, до [`PICKS_MAX`].
        count: u8,
        /// Ім'я.
        name: String,
        /// Довжина, байтів.
        size: u64,
        /// Картинка чи відео: услід прийде вона сама або перший кадр, і їх можна надіслати як фото
        /// чи відео.
        picture: bool,
        /// Скільки триває відео, секунд; 0 — не відео.
        length: u32,
        /// Відео чи фото, якого ядро не вміє зібрати заново: піде файлом, з усім, що дописала камера.
        raw: bool,
    },
    /// Файла не вибрано, або вибраного вже немає: жодного.
    NotPicked(FileTrouble),
    /// Скільки займають забрані файли.
    Cache {
        /// За видами.
        used: CacheUse,
        /// Скільки їм можна.
        limit: CacheLimit,
        /// У сховищі бракує місця: нове показуємо, але не лишаємо.
        full: bool,
    },
    /// Фото чату чи автора, увесь файл: до [`FACE_MAX`].
    Face {
        /// Чиє.
        chat: i64,
        /// Номер фото: інший — фото змінили.
        photo: i64,
        /// Байти.
        data: Vec<u8>,
    },
    /// Фото не буде.
    NoFace {
        /// Чийого.
        chat: i64,
        /// Чому.
        why: FileTrouble,
    },
}

/// Чат і повідомлення.
fn place(r: &mut Reader<'_>) -> Result<(i64, i64), WireError> {
    Ok((r.i64()?, r.i64()?))
}

fn put_place(body: &mut Vec<u8>, chat: i64, id: i64) {
    body.extend(chat.to_le_bytes());
    body.extend(id.to_le_bytes());
}

/// Місце серед вибраних.
fn pick(place: u8) -> Result<u8, WireError> {
    if usize::from(place) < PICKS_MAX {
        Ok(place)
    } else {
        Err(WireError::Value)
    }
}

/// Коди — як у [`ONCES_FOR`]: це звіряє тест.
const fn once_code(once: Option<OnceFor>) -> u8 {
    match once {
        None => 0,
        Some(OnceFor::View) => 1,
        Some(OnceFor::Three) => 2,
        Some(OnceFor::Ten) => 3,
        Some(OnceFor::Thirty) => 4,
    }
}

impl<'a> FileAsk<'a> {
    pub(crate) const fn kind(&self) -> u16 {
        match self {
            Self::Show { .. } => SHOW,
            Self::OpenOnce { .. } => OPEN_ONCE,
            Self::CloseOnce => CLOSE_ONCE,
            Self::SaveFile { .. } => SAVE_FILE,
            Self::StopFile { .. } => STOP_FILE,
            Self::Pick { .. } => PICK,
            Self::Unpick => UNPICK,
            Self::PhotoPart(_) => PHOTO_PART,
            Self::Photo { .. } => PHOTO,
            Self::SendPicked { .. } => SEND_PICKED,
            Self::SetCache(_) => SET_CACHE,
            Self::ClearCache(_) => CLEAR_CACHE,
            Self::Face { .. } => FACE,
            Self::AskCache => ASK_CACHE,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            SHOW => Some(MESSAGE_PLACE + 2),
            OPEN_ONCE | SAVE_FILE | STOP_FILE => Some(MESSAGE_PLACE),
            CLOSE_ONCE | UNPICK | ASK_CACHE => Some(0),
            PICK | SET_CACHE | CLEAR_CACHE => Some(1),
            FACE => Some(9),
            PHOTO_PART => Some(PART_MAX),
            PHOTO => Some(9),
            SEND_PICKED => Some(8 + ReplyTo::LEN + 2 + 4 + 2 + MARKS_BYTES_MAX + MESSAGE_MAX),
            _ => None,
        }
    }

    pub(crate) fn read(kind: u16, r: &mut Reader<'a>) -> Result<Self, WireError> {
        Ok(match kind {
            SHOW | OPEN_ONCE | SAVE_FILE | STOP_FILE => {
                let (chat, id) = place(r)?;
                match kind {
                    SHOW => Self::Show {
                        chat,
                        id,
                        full: r.bool()?,
                        need: by_code(&NEEDS, r.u8()?)?,
                    },
                    OPEN_ONCE => Self::OpenOnce { chat, id },
                    SAVE_FILE => Self::SaveFile { chat, id },
                    _ => Self::StopFile { chat, id },
                }
            }
            CLOSE_ONCE => Self::CloseOnce,
            PICK => Self::Pick { many: r.bool()? },
            UNPICK => Self::Unpick,
            PHOTO_PART => Self::PhotoPart(r.rest()),
            PHOTO => Self::Photo {
                place: pick(r.u8()?)?,
                width: r.u32()?,
                height: r.u32()?,
            },
            SEND_PICKED => {
                let (chat, reply) = (r.i64()?, ReplyTo::read(r)?);
                let once = by_code(&ONCES_FOR, r.u8()?)?;
                let quiet = r.bool()?;
                let later = r.i32()?;
                let (marks, text) = marked(r)?;
                Self::SendPicked {
                    chat,
                    reply,
                    once,
                    quiet,
                    later,
                    marks,
                    text,
                }
            }
            SET_CACHE => Self::SetCache(by_code(&CACHE_LIMITS, r.u8()?)?),
            CLEAR_CACHE => Self::ClearCache(match r.u8()? {
                0 => None,
                kind => Some(by_code(&CACHE_KINDS, kind.saturating_sub(1))?),
            }),
            FACE => Self::Face {
                chat: r.i64()?,
                need: by_code(&NEEDS, r.u8()?)?,
            },
            ASK_CACHE => Self::AskCache,
            _ => return Err(WireError::Kind),
        })
    }

    /// Початок тіла й байти, що йдуть за ним.
    pub(crate) fn write(&self) -> Result<(Vec<u8>, &'a [u8]), WireError> {
        let mut head = Vec::new();
        let tail: &[u8] = match *self {
            Self::Show {
                chat,
                id,
                full,
                need,
            } => {
                put_place(&mut head, chat, id);
                head.extend([full.into(), code(&NEEDS, &need)?]);
                &[]
            }
            Self::OpenOnce { chat, id }
            | Self::SaveFile { chat, id }
            | Self::StopFile { chat, id } => {
                put_place(&mut head, chat, id);
                &[]
            }
            Self::CloseOnce | Self::Unpick | Self::AskCache => &[],
            Self::ClearCache(kind) => {
                head.push(match kind {
                    None => 0,
                    Some(kind) => code(&CACHE_KINDS, &kind)?.saturating_add(1),
                });
                &[]
            }
            Self::Face { chat, need } => {
                head.extend(chat.to_le_bytes());
                head.push(code(&NEEDS, &need)?);
                &[]
            }
            Self::Pick { many } => {
                head.push(many.into());
                &[]
            }
            Self::PhotoPart(bytes) => bytes,
            Self::Photo {
                place,
                width,
                height,
            } => {
                head.push(place);
                head.extend(width.to_le_bytes());
                head.extend(height.to_le_bytes());
                &[]
            }
            Self::SendPicked {
                chat,
                reply,
                once,
                quiet,
                later,
                marks,
                text,
            } => {
                unpack(text, marks)?;
                head.extend(chat.to_le_bytes());
                reply.write(&mut head)?;
                head.push(once_code(once));
                head.push(quiet.into());
                head.extend(later.to_le_bytes());
                put_bytes(&mut head, marks, MARKS_BYTES_MAX)?;
                text.as_bytes()
            }
            Self::SetCache(limit) => {
                head.push(limit.code());
                &[]
            }
        };
        Ok((head, tail))
    }
}

impl FileNews {
    pub(crate) const fn kind(&self) -> u16 {
        match self {
            Self::Picture { .. } => PICTURE,
            Self::NoPicture { .. } => NO_PICTURE,
            Self::Once { .. } => ONCE,
            Self::Moving { .. } => MOVING,
            Self::Moved { .. } => MOVED,
            Self::Picked { .. } => PICKED,
            Self::NotPicked(_) => NOT_PICKED,
            Self::Cache { .. } => CACHE,
            Self::Face { .. } => FACE_HERE,
            Self::NoFace { .. } => NO_FACE,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            PICTURE => Some(1 + MESSAGE_PLACE + 8 + PART_MAX),
            NO_PICTURE | MOVED => Some(2 + MESSAGE_PLACE),
            ONCE => Some(MESSAGE_PLACE + 9),
            MOVING => Some(MESSAGE_PLACE + 16),
            PICKED => Some(4 + NAME_MAX + 14),
            CACHE => Some(size_of::<CacheUse>().saturating_add(2)),
            FACE_HERE => Some(MESSAGE_PLACE + FACE_MAX),
            NO_FACE => Some(9),
            NOT_PICKED => Some(1),
            _ => None,
        }
    }

    pub(crate) fn read(kind: u16, r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(match kind {
            PICTURE => {
                let of = by_code(&PICTURES_OF, r.u8()?)?;
                let (chat, id) = place(r)?;
                let (offset, total) = (r.u32()?, r.u32()?);
                let data = r.rest();
                // Місце під картинку UI виділяє за цими числами.
                let end = u32::try_from(data.len())
                    .ok()
                    .and_then(|len| offset.checked_add(len));
                let fits = total <= PICTURE_MAX && end.is_some_and(|end| end <= total);
                if data.is_empty() || !fits {
                    return Err(WireError::Value);
                }
                Self::Picture {
                    of,
                    chat,
                    id,
                    offset,
                    total,
                    data: data.to_vec(),
                }
            }
            NO_PICTURE => {
                let of = by_code(&PICTURES_OF, r.u8()?)?;
                let (chat, id) = place(r)?;
                let why = by_code(&TROUBLES, r.u8()?)?;
                Self::NoPicture { of, chat, id, why }
            }
            ONCE => {
                let (chat, id) = place(r)?;
                Self::Once {
                    chat,
                    id,
                    seconds: r.u32()?,
                    kind: MediaKind::from_code(r.u8()?).ok_or(WireError::Value)?,
                    length: r.u32()?,
                }
            }
            MOVING => {
                let (chat, id) = place(r)?;
                Self::Moving {
                    chat,
                    id,
                    done: r.u64()?,
                    total: r.u64()?,
                }
            }
            MOVED => {
                let (chat, id) = place(r)?;
                let trouble = if r.bool()? {
                    Some(by_code(&TROUBLES, r.u8()?)?)
                } else {
                    None
                };
                Self::Moved { chat, id, trouble }
            }
            PICKED => {
                let (place, count) = (pick(r.u8()?)?, r.u8()?);
                if place >= count || usize::from(count) > PICKS_MAX {
                    return Err(WireError::Value);
                }
                Self::Picked {
                    place,
                    count,
                    name: r.string(NAME_MAX)?,
                    size: r.u64()?,
                    picture: r.bool()?,
                    length: r.u32()?,
                    raw: r.bool()?,
                }
            }
            CACHE => {
                let mut used = CacheUse::default();
                for kind in &mut used.0 {
                    *kind = r.u64()?;
                }
                Self::Cache {
                    used,
                    limit: by_code(&CACHE_LIMITS, r.u8()?)?,
                    full: r.bool()?,
                }
            }
            FACE_HERE => {
                let (chat, photo) = place(r)?;
                let data = r.rest().to_vec();
                if data.is_empty() {
                    return Err(WireError::Value);
                }
                Self::Face { chat, photo, data }
            }
            NO_FACE => Self::NoFace {
                chat: r.i64()?,
                why: by_code(&TROUBLES, r.u8()?)?,
            },
            NOT_PICKED => Self::NotPicked(by_code(&TROUBLES, r.u8()?)?),
            _ => return Err(WireError::Kind),
        })
    }

    pub(crate) fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::Picture {
                of,
                chat,
                id,
                offset,
                total,
                data,
            } => {
                body.push(code(&PICTURES_OF, of)?);
                put_place(body, *chat, *id);
                body.extend(offset.to_le_bytes());
                body.extend(total.to_le_bytes());
                body.extend_from_slice(data);
            }
            Self::NoPicture { of, chat, id, why } => {
                body.push(code(&PICTURES_OF, of)?);
                put_place(body, *chat, *id);
                body.push(code(&TROUBLES, why)?);
            }
            Self::Once {
                chat,
                id,
                seconds,
                kind,
                length,
            } => {
                put_place(body, *chat, *id);
                body.extend(seconds.to_le_bytes());
                body.push(kind.code());
                body.extend(length.to_le_bytes());
            }
            Self::Moving {
                chat,
                id,
                done,
                total,
            } => {
                put_place(body, *chat, *id);
                body.extend(done.to_le_bytes());
                body.extend(total.to_le_bytes());
            }
            Self::Moved { chat, id, trouble } => {
                put_place(body, *chat, *id);
                body.push(trouble.is_some().into());
                if let Some(trouble) = trouble {
                    body.push(code(&TROUBLES, trouble)?);
                }
            }
            Self::Picked {
                place,
                count,
                name,
                size,
                picture,
                length,
                raw,
            } => {
                body.extend([*place, *count]);
                put_text(body, name, NAME_MAX)?;
                body.extend(size.to_le_bytes());
                body.push((*picture).into());
                body.extend(length.to_le_bytes());
                body.push((*raw).into());
            }
            Self::NotPicked(why) => body.push(code(&TROUBLES, why)?),
            Self::Cache { used, limit, full } => {
                body.extend(used.0.iter().flat_map(|used| used.to_le_bytes()));
                body.extend([code(&CACHE_LIMITS, limit)?, (*full).into()]);
            }
            Self::Face { chat, photo, data } => {
                put_place(body, *chat, *photo);
                body.extend_from_slice(data);
            }
            Self::NoFace { chat, why } => {
                body.extend(chat.to_le_bytes());
                body.push(code(&TROUBLES, why)?);
            }
        }
        Ok(())
    }
}

/// Приклади для тестів схеми: сусідні поля різні.
#[cfg(test)]
pub(crate) mod samples {
    use super::*;

    pub(crate) fn asks() -> Vec<FileAsk<'static>> {
        let mut all = vec![
            FileAsk::OpenOnce { chat: 5, id: 6 },
            FileAsk::CloseOnce,
            FileAsk::SaveFile { chat: 5, id: 6 },
            FileAsk::StopFile { chat: 5, id: 6 },
            FileAsk::Pick { many: true },
            FileAsk::Unpick,
            FileAsk::PhotoPart(&[0xff, 0xd8, 0]),
            FileAsk::Photo {
                place: 9,
                width: 7,
                height: 8,
            },
            FileAsk::ClearCache(None),
            FileAsk::AskCache,
        ];
        for full in [false, true] {
            all.extend(NEEDS.map(|need| FileAsk::Show {
                chat: 5,
                id: -6,
                full,
                need,
            }));
        }
        all.extend(ONCES_FOR.map(|once| FileAsk::SendPicked {
            chat: 5,
            reply: ReplyTo {
                id: 6,
                start: 7,
                len: 8,
            },
            once,
            quiet: once.is_none(),
            later: if once.is_none() { 1_800_000_000 } else { 0 },
            marks: &[],
            text: "підпис",
        }));
        all.extend(CACHE_LIMITS.map(FileAsk::SetCache));
        all.extend(CACHE_KINDS.map(|kind| FileAsk::ClearCache(Some(kind))));
        all.extend(NEEDS.map(|need| FileAsk::Face { chat: -5, need }));
        all
    }

    pub(crate) fn news() -> Vec<FileNews> {
        let (chat, id) = (5, 6);
        let mut all = vec![
            FileNews::Once {
                chat,
                id,
                seconds: 30,
                kind: MediaKind::Round,
                length: 59,
            },
            FileNews::Moving {
                chat,
                id,
                done: 7,
                total: 1 << 40,
            },
            FileNews::Moved {
                chat,
                id,
                trouble: None,
            },
            FileNews::Picked {
                place: 1,
                count: 10,
                name: "звіт.pdf".into(),
                size: 9,
                picture: true,
                length: 61,
                raw: true,
            },
        ];
        let mut used = CacheUse::default();
        for (kind, bytes) in CACHE_KINDS.into_iter().zip(7..) {
            used.add(kind, bytes);
        }
        let full = true;
        all.extend(CACHE_LIMITS.map(|limit| FileNews::Cache { used, limit, full }));
        all.push(FileNews::Face {
            chat: -5,
            photo: 6,
            data: vec![1, 2, 3],
        });
        all.extend(PICTURES_OF.map(|of| FileNews::Picture {
            of,
            chat,
            id,
            offset: 7,
            total: 10,
            data: vec![1, 2, 3],
        }));
        for why in TROUBLES {
            let of = PictureOf::Message;
            let trouble = Some(why);
            all.push(FileNews::NoPicture { of, chat, id, why });
            all.push(FileNews::Moved { chat, id, trouble });
            all.push(FileNews::NotPicked(why));
            all.push(FileNews::NoFace { chat, why });
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MAX_BODY, ToUi};

    /// За цими числами UI виділяє пам'ять і складає шматки докупи.
    #[test]
    fn a_picture_never_claims_more_than_it_may_be() {
        let picture = |offset, total, len| {
            let news = FileNews::Picture {
                of: PictureOf::Message,
                chat: 1,
                id: 2,
                offset,
                total,
                data: vec![0; len],
            };
            let mut body = Vec::new();
            news.write(&mut body).unwrap();
            ToUi::decode(PICTURE, &body).is_ok()
        };
        assert!(picture(0, 4, 4) && picture(3, 4, 1));
        assert!(!picture(0, 4, 0) && !picture(1, 4, 4) && !picture(u32::MAX, 4, 2));
        assert!(picture(0, PICTURE_MAX, 1) && !picture(0, PICTURE_MAX + 1, 1));
        assert!(picture(0, PICTURE_MAX, PART_MAX) && !picture(0, PICTURE_MAX, PART_MAX + 1));
        const { assert!(PART_MAX + 100 < MAX_BODY) }
    }

    #[test]
    fn once_codes_match_the_list() {
        for (code, once) in ONCES_FOR.iter().enumerate() {
            assert_eq!(usize::from(once_code(*once)), code);
        }
        let seconds = ONCES_FOR.iter().flatten().map(|once| once.seconds());
        assert_eq!(seconds.collect::<Vec<_>>(), [0x7fff_ffff, 3, 10, 30]);
    }

    /// Межа лежить у сховищі: переставити перелік — змінити чужий вибір.
    #[test]
    fn stored_limits_are_frozen() {
        let limits = [0, 1, 2, 3, 4].map(CacheLimit::from_code);
        let bytes = limits.map(|limit| limit.map(CacheLimit::bytes));
        let gib = 1 << 30;
        assert_eq!(
            bytes,
            [
                Some(gib / 4),
                Some(gib),
                Some(4 * gib),
                Some(u64::MAX),
                None
            ]
        );
    }

    #[test]
    fn places_stay_within_what_was_picked() {
        let picked = |place, count| {
            let mut body = Vec::new();
            let news = FileNews::Picked {
                place,
                count,
                name: String::new(),
                size: 1,
                picture: false,
                length: 0,
                raw: false,
            };
            news.write(&mut body).unwrap();
            ToUi::decode(PICKED, &body).is_ok()
        };
        assert!(picked(0, 1) && picked(9, 10));
        assert!(!picked(0, 0) && !picked(1, 1) && !picked(10, 11) && !picked(0, 11));
        let photo = |place| pick(place).is_ok();
        assert!(photo(0) && photo(9) && !photo(10));
    }
}
