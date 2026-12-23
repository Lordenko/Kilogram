//! Фото й файли: картинки для показу, збереження, вибір і надсилання.
//!
//! UI отримує стиснуті байти картинок, які сам і декодує (`AUDIT.md` D66), але ні шляхів, ні
//! номерів файлів: діалог показує ядро, а куди писати й що читати, UI не знає (інваріант 17).

use crate::chats::{MESSAGE_MAX, MESSAGE_PLACE};
use crate::wire::{Reader, WireError, by_code, code, put_text};

/// Найбільший шматок картинки чи фото в одному кадрі.
pub const PART_MAX: usize = 512 * 1024;
/// Найбільша картинка, яку ядро віддає в UI, байтів.
pub const PICTURE_MAX: u32 = 20 * 1024 * 1024;
/// Найдовша сторона картинки з повідомлення, яку UI ще декодує, і скільки в ній пікселів. Ядро
/// більшого картинкою не називає.
pub const SHOWN_SIDE_MAX: u32 = 4096;
/// Див. [`SHOWN_SIDE_MAX`].
pub const SHOWN_PIXELS_MAX: u64 = 10_000_000;
/// Найбільше фото, яке приймає Telegram, байтів.
pub const PHOTO_MAX: u32 = 10 * 1024 * 1024;
/// Найдовше ім'я файла. Довші обрізає ядро.
const NAME_MAX: usize = crate::chats::LINE_MAX;

const SHOW: u16 = 0x30;
const OPEN_ONCE: u16 = 0x31;
const CLOSE_ONCE: u16 = 0x32;
const SAVE_FILE: u16 = 0x33;
const STOP_FILE: u16 = 0x34;
const PICK: u16 = 0x35;
const UNPICK: u16 = 0x36;
const SEND_FILE: u16 = 0x37;
const PHOTO_PART: u16 = 0x38;
const SEND_PHOTO: u16 = 0x39;

const PICTURE: u16 = 0x130;
const NO_PICTURE: u16 = 0x131;
const ONCE: u16 = 0x132;
const MOVING: u16 = 0x133;
const MOVED: u16 = 0x134;
const PICKED: u16 = 0x135;
const NOT_PICKED: u16 = 0x136;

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
    /// Вибрати файл для надсилання: ядро показує діалог. Відповідь — [`FileNews::Picked`] чи
    /// [`FileNews::NotPicked`].
    Pick,
    /// Вибраного файла не треба: ні його, ні надісланих частин фото.
    Unpick,
    /// Надіслати вибраний файл, яким він є.
    SendFile {
        /// Чат.
        chat: i64,
        /// На яке повідомлення відповідь; 0 — ні на яке.
        reply: i64,
        /// Підпис.
        text: &'a str,
    },
    /// Наступний шматок фото: вибрану картинку UI сам стиснув і прибрав із неї координати.
    PhotoPart(&'a [u8]),
    /// Надіслати фото з отриманих шматків.
    SendPhoto {
        /// Чат.
        chat: i64,
        /// На яке повідомлення відповідь; 0 — ні на яке.
        reply: i64,
        /// Ширина.
        width: u32,
        /// Висота.
        height: u32,
        /// Одноразове: зникне після перегляду.
        once: bool,
        /// Підпис.
        text: &'a str,
    },
}

/// Чия це картинка.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureOf {
    /// Повідомлення.
    Message,
    /// Одноразового повідомлення: ні в Dart, ні в збережене (інваріант 15).
    Once,
    /// Вибраного файла. Чату й повідомлення в неї ще немає: обидва 0.
    Picked,
}

const PICTURES_OF: [PictureOf; 3] = [PictureOf::Message, PictureOf::Once, PictureOf::Picked];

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
}

pub(crate) const TROUBLES: [FileTrouble; 11] = [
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
];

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
    /// Одноразове фото зараз прийде.
    Once {
        /// Чат.
        chat: i64,
        /// Повідомлення.
        id: i64,
        /// Скільки секунд показувати; `u32::MAX` — доки не закриють.
        seconds: u32,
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
    /// Файл вибрано.
    Picked {
        /// Ім'я.
        name: String,
        /// Довжина, байтів.
        size: u64,
        /// Картинка: услід прийде вона сама, і її можна надіслати як фото.
        picture: bool,
    },
    /// Файла не вибрано, або вибраного вже немає.
    NotPicked(FileTrouble),
}

/// Чат і повідомлення.
fn place(r: &mut Reader<'_>) -> Result<(i64, i64), WireError> {
    Ok((r.i64()?, r.i64()?))
}

fn put_place(body: &mut Vec<u8>, chat: i64, id: i64) {
    body.extend(chat.to_le_bytes());
    body.extend(id.to_le_bytes());
}

impl<'a> FileAsk<'a> {
    pub(crate) const fn kind(&self) -> u16 {
        match self {
            Self::Show { .. } => SHOW,
            Self::OpenOnce { .. } => OPEN_ONCE,
            Self::CloseOnce => CLOSE_ONCE,
            Self::SaveFile { .. } => SAVE_FILE,
            Self::StopFile { .. } => STOP_FILE,
            Self::Pick => PICK,
            Self::Unpick => UNPICK,
            Self::SendFile { .. } => SEND_FILE,
            Self::PhotoPart(_) => PHOTO_PART,
            Self::SendPhoto { .. } => SEND_PHOTO,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            SHOW | OPEN_ONCE | SAVE_FILE | STOP_FILE => Some(MESSAGE_PLACE),
            CLOSE_ONCE | PICK | UNPICK => Some(0),
            SEND_FILE => Some(MESSAGE_PLACE + MESSAGE_MAX),
            PHOTO_PART => Some(PART_MAX),
            SEND_PHOTO => Some(MESSAGE_PLACE + 9 + MESSAGE_MAX),
            _ => None,
        }
    }

    pub(crate) fn read(kind: u16, r: &mut Reader<'a>) -> Result<Self, WireError> {
        Ok(match kind {
            SHOW | OPEN_ONCE | SAVE_FILE | STOP_FILE => {
                let (chat, id) = place(r)?;
                match kind {
                    SHOW => Self::Show { chat, id },
                    OPEN_ONCE => Self::OpenOnce { chat, id },
                    SAVE_FILE => Self::SaveFile { chat, id },
                    _ => Self::StopFile { chat, id },
                }
            }
            CLOSE_ONCE => Self::CloseOnce,
            PICK => Self::Pick,
            UNPICK => Self::Unpick,
            SEND_FILE => {
                let (chat, reply) = place(r)?;
                let text = r.text()?;
                Self::SendFile { chat, reply, text }
            }
            PHOTO_PART => Self::PhotoPart(r.rest()),
            SEND_PHOTO => {
                let (chat, reply) = place(r)?;
                Self::SendPhoto {
                    chat,
                    reply,
                    width: r.u32()?,
                    height: r.u32()?,
                    once: r.bool()?,
                    text: r.text()?,
                }
            }
            _ => return Err(WireError::Kind),
        })
    }

    /// Початок тіла й байти, що йдуть за ним.
    pub(crate) fn write(&self) -> (Vec<u8>, &'a [u8]) {
        let mut head = Vec::new();
        let tail: &[u8] = match *self {
            Self::Show { chat, id }
            | Self::OpenOnce { chat, id }
            | Self::SaveFile { chat, id }
            | Self::StopFile { chat, id } => {
                put_place(&mut head, chat, id);
                &[]
            }
            Self::CloseOnce | Self::Pick | Self::Unpick => &[],
            Self::SendFile { chat, reply, text } => {
                put_place(&mut head, chat, reply);
                text.as_bytes()
            }
            Self::PhotoPart(bytes) => bytes,
            Self::SendPhoto {
                chat,
                reply,
                width,
                height,
                once,
                text,
            } => {
                put_place(&mut head, chat, reply);
                head.extend(width.to_le_bytes());
                head.extend(height.to_le_bytes());
                head.push(once.into());
                text.as_bytes()
            }
        };
        (head, tail)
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
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            PICTURE => Some(1 + MESSAGE_PLACE + 8 + PART_MAX),
            NO_PICTURE | MOVED => Some(2 + MESSAGE_PLACE),
            ONCE => Some(MESSAGE_PLACE + 4),
            MOVING => Some(MESSAGE_PLACE + 16),
            PICKED => Some(2 + NAME_MAX + 9),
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
                let seconds = r.u32()?;
                Self::Once { chat, id, seconds }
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
            PICKED => Self::Picked {
                name: r.string(NAME_MAX)?,
                size: r.u64()?,
                picture: r.bool()?,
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
            Self::Once { chat, id, seconds } => {
                put_place(body, *chat, *id);
                body.extend(seconds.to_le_bytes());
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
                name,
                size,
                picture,
            } => {
                put_text(body, name, NAME_MAX)?;
                body.extend(size.to_le_bytes());
                body.push((*picture).into());
            }
            Self::NotPicked(why) => body.push(code(&TROUBLES, why)?),
        }
        Ok(())
    }
}

/// Приклади для тестів схеми: сусідні поля різні.
#[cfg(test)]
pub(crate) mod samples {
    use super::*;

    pub(crate) fn asks() -> Vec<FileAsk<'static>> {
        vec![
            FileAsk::Show { chat: 5, id: -6 },
            FileAsk::OpenOnce { chat: 5, id: 6 },
            FileAsk::CloseOnce,
            FileAsk::SaveFile { chat: 5, id: 6 },
            FileAsk::StopFile { chat: 5, id: 6 },
            FileAsk::Pick,
            FileAsk::Unpick,
            FileAsk::SendFile {
                chat: 5,
                reply: 6,
                text: "підпис",
            },
            FileAsk::PhotoPart(&[0xff, 0xd8, 0]),
            FileAsk::SendPhoto {
                chat: 5,
                reply: 6,
                width: 7,
                height: 8,
                once: true,
                text: "",
            },
        ]
    }

    pub(crate) fn news() -> Vec<FileNews> {
        let (chat, id) = (5, 6);
        let mut all = vec![
            FileNews::Once {
                chat,
                id,
                seconds: 30,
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
                name: "звіт.pdf".into(),
                size: 9,
                picture: true,
            },
        ];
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
}
