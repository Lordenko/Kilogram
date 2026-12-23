//! Те, що триває: голосові й відеостікери. Декодує їх окремий процес, якого запускає ядро
//! (інваріант 10; `ARCHITECTURE.md` §1.13): UI дістає кадри стікера через канал, а звуку й запису з
//! мікрофона не бачить зовсім.

use crate::files::{FileTrouble, trouble_code, trouble_from};
use crate::wire::{Reader, WireError, by_code, code};

/// Стовпчиків у хвилі голосового.
pub const WAVE_COLUMNS: usize = 100;
/// Хвиля в байтах: по 5 біт на стовпчик.
pub const WAVE_MAX: usize = (WAVE_COLUMNS * 5).div_ceil(8);
/// Найбільша сторона кадру відеостікера.
pub const CLIP_SIDE_MAX: u16 = 512;
/// Кадрів за секунду. Скільки їх у файлі, байдуже: декодер зводить до цього.
pub const CLIP_RATE: u32 = 30;
/// Кадрів у стікері: у Telegram він триває до 3 секунд.
pub const CLIP_FRAMES_MAX: u32 = CLIP_RATE * 6;

const SHOW_CLIP: u16 = 0x65;
const VOICE: u16 = 0x68;
const STOP: u16 = 0x69;
const RECORD: u16 = 0x6a;
const SEND_RECORD: u16 = 0x6b;
const DROP_RECORD: u16 = 0x6c;

const CLIP: u16 = 0x161;
const NO_CLIP: u16 = 0x162;
const PLAYING: u16 = 0x168;
const SILENT: u16 = 0x169;
const RECORDING: u16 = 0x16a;
const NOT_RECORDING: u16 = 0x16b;
const RECORDED: u16 = 0x16c;

/// Чим файл повідомлення є для екрана.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKind {
    /// Лише файл: показати нічого.
    File,
    /// Фото чи картинка.
    Picture,
    /// Нерухомий стікер.
    Sticker,
    /// Анімований стікер (TGS): приходить так само, як картинка, а малює його UI.
    Vector,
    /// Відеостікер: кадри дає ядро ([`PlayAsk::ShowClip`]).
    Clip,
    /// Голосове.
    Voice,
}

const KINDS: [MediaKind; 6] = [
    MediaKind::File,
    MediaKind::Picture,
    MediaKind::Sticker,
    MediaKind::Vector,
    MediaKind::Clip,
    MediaKind::Voice,
];

impl MediaKind {
    /// Код для бази: порядок у переліку не змінюється, нове — в кінець.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::File => 0,
            Self::Picture => 1,
            Self::Sticker => 2,
            Self::Vector => 3,
            Self::Clip => 4,
            Self::Voice => 5,
        }
    }

    /// `None` — невідомий код.
    #[must_use]
    pub fn from_code(code: u8) -> Option<Self> {
        by_code(&KINDS, code).ok()
    }

    /// Чи приходить байтами у [`FileNews::Picture`](crate::FileNews::Picture).
    #[must_use]
    pub const fn is_picture(self) -> bool {
        matches!(self, Self::Picture | Self::Sticker | Self::Vector)
    }
}

/// Як швидко грати.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Speed {
    /// Як записано.
    Usual,
    /// У півтора раза швидше.
    Fast,
    /// Удвічі.
    Double,
}

const SPEEDS: [Speed; 3] = [Speed::Usual, Speed::Fast, Speed::Double];

/// Чого UI хоче від того, що триває.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayAsk {
    /// Кадри відеостікера. Відповідь — [`PlayNews::Clip`] чи [`PlayNews::NoClip`].
    ShowClip {
        /// Чат.
        chat: i64,
        /// Повідомлення.
        id: i64,
    },
    /// Грати голосове. Те, що грало, замовкає. Відповідь — [`PlayNews::Playing`], а потім
    /// [`PlayNews::Silent`].
    Voice {
        /// Чат.
        chat: i64,
        /// Повідомлення.
        id: i64,
        /// Звідки, мілісекунд від початку.
        from: u32,
        /// Як швидко.
        speed: Speed,
    },
    /// Замовкнути. Пауза — це теж воно: далі грають від того місця, яке назве
    /// [`PlayNews::Silent`].
    Stop,
    /// Слухати мікрофон. Відповідь — [`PlayNews::Recording`] раз на частку секунди чи
    /// [`PlayNews::NotRecording`].
    Record,
    /// Досить: надіслати записане.
    SendRecord {
        /// Чат.
        chat: i64,
        /// На яке повідомлення відповідь; 0 — ні на яке.
        reply: i64,
    },
    /// Досить: забути записане.
    DropRecord,
}

/// Чому не чути, не видно чи не записується.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayTrouble {
    /// Файла не дістати.
    File(FileTrouble),
    /// Декодера в системі немає: бракує пакета FFmpeg.
    NoDecoder,
    /// Немає пристрою звуку, або PipeWire мовчить.
    NoDevice,
    /// Записано замало, щоб надсилати.
    TooShort,
}

/// Коди причин, що не про файл, ідуть після них.
const OWN_TROUBLES: u8 = 0x80;
const OWN: [PlayTrouble; 3] = [
    PlayTrouble::NoDecoder,
    PlayTrouble::NoDevice,
    PlayTrouble::TooShort,
];

impl PlayTrouble {
    fn write(self) -> Result<u8, WireError> {
        match self {
            Self::File(why) => trouble_code(why),
            own => code(&OWN, &own)?
                .checked_add(OWN_TROUBLES)
                .ok_or(WireError::Value),
        }
    }

    fn read(byte: u8) -> Result<Self, WireError> {
        match byte.checked_sub(OWN_TROUBLES) {
            Some(own) => by_code(&OWN, own),
            None => trouble_from(byte).map(Self::File),
        }
    }
}

/// Що ядро каже про те, що триває.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayNews {
    /// Кадри відеостікера: разом із першим байтом кадру йде дескриптор каналу, а в ньому — пікселі
    /// RGBA, кадр за кадром, [`CLIP_RATE`] за секунду, до кінця стікера. Кольори **не** помножено
    /// на прозорість.
    Clip {
        /// Чат.
        chat: i64,
        /// Повідомлення.
        id: i64,
        /// Ширина кадру.
        width: u16,
        /// Висота кадру.
        height: u16,
    },
    /// Кадрів не буде.
    NoClip {
        /// Чат.
        chat: i64,
        /// Повідомлення.
        id: i64,
        /// Чому.
        why: PlayTrouble,
    },
    /// Голосове заграло.
    Playing {
        /// Чат.
        chat: i64,
        /// Повідомлення.
        id: i64,
        /// Від якого місця, мілісекунд.
        at: u32,
        /// Як швидко: далі UI рахує час сам.
        speed: Speed,
    },
    /// Голосове замовкло.
    Silent {
        /// Чат.
        chat: i64,
        /// Повідомлення.
        id: i64,
        /// На якому місці; 0 — дограло до кінця.
        at: u32,
        /// `None` — так і мало бути.
        trouble: Option<PlayTrouble>,
    },
    /// Мікрофон слухає.
    Recording {
        /// Скільки вже записано, мілісекунд.
        at: u32,
        /// Гучність щойно, 0–31: стовпчик хвилі.
        level: u8,
    },
    /// Мікрофон спинився сам: зник пристрій чи минула година. Записане ще тут, і його можна
    /// надіслати чи забути, але людину вже не чути.
    Recorded {
        /// Скільки записано, мілісекунд.
        at: u32,
    },
    /// Записаного більше немає: воно надсилається, забуте чи не вдалося.
    NotRecording(Option<PlayTrouble>),
}

/// Найбільша гучність у [`PlayNews::Recording`] і найвищий стовпчик хвилі.
pub const LEVEL_MAX: u8 = 31;

fn bits(byte: u8, width: u32) -> impl Iterator<Item = bool> {
    (0..width).map(move |n| byte & 1_u8.wrapping_shl(n) != 0)
}

fn join(bits: &[bool]) -> u8 {
    let next = |sum: u8, bit: &bool| sum.wrapping_shl(1) | u8::from(*bit);
    bits.iter().rev().fold(0, next)
}

/// Складає стовпчики (0–31) у хвилю, як її бере Telegram: по 5 біт, від молодшого.
#[must_use]
pub fn pack_wave(columns: &[u8; WAVE_COLUMNS]) -> Vec<u8> {
    let columns = columns.iter().map(|column| (*column).min(LEVEL_MAX));
    let all: Vec<bool> = columns.flat_map(|column| bits(column, 5)).collect();
    all.chunks(8).map(join).collect()
}

/// Розкладає хвилю на стовпчики. Байти — чужі, тож стовпчиків може бути й менше.
#[must_use]
pub fn unpack_wave(wave: &[u8]) -> Vec<u8> {
    let bytes = wave.iter().take(WAVE_MAX);
    let all: Vec<bool> = bytes.flat_map(|byte| bits(*byte, 8)).collect();
    // Хвіст останнього байта — не стовпчик.
    let columns = all.as_chunks::<5>().0.iter().take(WAVE_COLUMNS);
    columns.map(|column| join(column)).collect()
}

impl PlayAsk {
    pub(crate) const fn kind(self) -> u16 {
        match self {
            Self::ShowClip { .. } => SHOW_CLIP,
            Self::Voice { .. } => VOICE,
            Self::Stop => STOP,
            Self::Record => RECORD,
            Self::SendRecord { .. } => SEND_RECORD,
            Self::DropRecord => DROP_RECORD,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            SHOW_CLIP => Some(16),
            VOICE => Some(21),
            SEND_RECORD => Some(16),
            STOP | RECORD | DROP_RECORD => Some(0),
            _ => None,
        }
    }

    pub(crate) fn read(kind: u16, r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(match kind {
            SHOW_CLIP => Self::ShowClip {
                chat: r.i64()?,
                id: r.i64()?,
            },
            VOICE => Self::Voice {
                chat: r.i64()?,
                id: r.i64()?,
                from: r.u32()?,
                speed: by_code(&SPEEDS, r.u8()?)?,
            },
            STOP => Self::Stop,
            RECORD => Self::Record,
            SEND_RECORD => Self::SendRecord {
                chat: r.i64()?,
                reply: r.i64()?,
            },
            DROP_RECORD => Self::DropRecord,
            _ => return Err(WireError::Kind),
        })
    }

    pub(crate) fn write(self, body: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::ShowClip { chat, id } => {
                body.extend([chat, id].map(i64::to_le_bytes).as_flattened());
            }
            Self::Voice {
                chat,
                id,
                from,
                speed,
            } => {
                body.extend([chat, id].map(i64::to_le_bytes).as_flattened());
                body.extend(from.to_le_bytes());
                body.push(code(&SPEEDS, &speed)?);
            }
            Self::SendRecord { chat, reply } => {
                body.extend([chat, reply].map(i64::to_le_bytes).as_flattened());
            }
            Self::Stop | Self::Record | Self::DropRecord => {}
        }
        Ok(())
    }
}

fn side(r: &mut Reader<'_>) -> Result<u16, WireError> {
    Some(r.u16()?)
        .filter(|side| (1..=CLIP_SIDE_MAX).contains(side))
        .ok_or(WireError::Value)
}

fn put_side(body: &mut Vec<u8>, side: u16) -> Result<(), WireError> {
    if !(1..=CLIP_SIDE_MAX).contains(&side) {
        return Err(WireError::Value);
    }
    body.extend(side.to_le_bytes());
    Ok(())
}

impl PlayNews {
    pub(crate) const fn kind(self) -> u16 {
        match self {
            Self::Clip { .. } => CLIP,
            Self::NoClip { .. } => NO_CLIP,
            Self::Playing { .. } => PLAYING,
            Self::Silent { .. } => SILENT,
            Self::Recording { .. } => RECORDING,
            Self::Recorded { .. } => RECORDED,
            Self::NotRecording(_) => NOT_RECORDING,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            CLIP => Some(20),
            NO_CLIP => Some(17),
            PLAYING => Some(21),
            SILENT => Some(22),
            RECORDING => Some(5),
            RECORDED => Some(4),
            NOT_RECORDING => Some(2),
            _ => None,
        }
    }

    pub(crate) fn read(kind: u16, r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(match kind {
            CLIP => Self::Clip {
                chat: r.i64()?,
                id: r.i64()?,
                width: side(r)?,
                height: side(r)?,
            },
            NO_CLIP => Self::NoClip {
                chat: r.i64()?,
                id: r.i64()?,
                why: PlayTrouble::read(r.u8()?)?,
            },
            PLAYING => Self::Playing {
                chat: r.i64()?,
                id: r.i64()?,
                at: r.u32()?,
                speed: by_code(&SPEEDS, r.u8()?)?,
            },
            SILENT => Self::Silent {
                chat: r.i64()?,
                id: r.i64()?,
                at: r.u32()?,
                trouble: maybe(r)?,
            },
            RECORDING => Self::Recording {
                at: r.u32()?,
                level: Some(r.u8()?)
                    .filter(|level| *level <= LEVEL_MAX)
                    .ok_or(WireError::Value)?,
            },
            RECORDED => Self::Recorded { at: r.u32()? },
            NOT_RECORDING => Self::NotRecording(maybe(r)?),
            _ => return Err(WireError::Kind),
        })
    }

    pub(crate) fn write(self, body: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::Clip {
                chat,
                id,
                width,
                height,
            } => {
                body.extend([chat, id].map(i64::to_le_bytes).as_flattened());
                put_side(body, width)?;
                put_side(body, height)?;
            }
            Self::NoClip { chat, id, why } => {
                body.extend([chat, id].map(i64::to_le_bytes).as_flattened());
                body.push(why.write()?);
            }
            Self::Playing {
                chat,
                id,
                at,
                speed,
            } => {
                body.extend([chat, id].map(i64::to_le_bytes).as_flattened());
                body.extend(at.to_le_bytes());
                body.push(code(&SPEEDS, &speed)?);
            }
            Self::Silent {
                chat,
                id,
                at,
                trouble,
            } => {
                body.extend([chat, id].map(i64::to_le_bytes).as_flattened());
                body.extend(at.to_le_bytes());
                put_maybe(body, trouble)?;
            }
            Self::Recording { at, level } => {
                if level > LEVEL_MAX {
                    return Err(WireError::Value);
                }
                body.extend(at.to_le_bytes());
                body.push(level);
            }
            Self::Recorded { at } => body.extend(at.to_le_bytes()),
            Self::NotRecording(trouble) => put_maybe(body, trouble)?,
        }
        Ok(())
    }
}

fn maybe(r: &mut Reader<'_>) -> Result<Option<PlayTrouble>, WireError> {
    r.bool()?.then(|| PlayTrouble::read(r.u8()?)).transpose()
}

fn put_maybe(body: &mut Vec<u8>, trouble: Option<PlayTrouble>) -> Result<(), WireError> {
    body.push(trouble.is_some().into());
    if let Some(why) = trouble {
        body.push(why.write()?);
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod samples {
    use super::*;

    pub(crate) fn asks() -> Vec<PlayAsk> {
        let mut all = vec![
            PlayAsk::ShowClip { chat: -5, id: 7 },
            PlayAsk::Stop,
            PlayAsk::Record,
            PlayAsk::SendRecord { chat: 5, reply: 0 },
            PlayAsk::DropRecord,
        ];
        all.extend(SPEEDS.map(|speed| PlayAsk::Voice {
            chat: 5,
            id: 7,
            from: 61_000,
            speed,
        }));
        all
    }

    pub(crate) fn news() -> Vec<PlayNews> {
        let mut all = vec![
            PlayNews::Clip {
                chat: 5,
                id: 7,
                width: 1,
                height: CLIP_SIDE_MAX,
            },
            PlayNews::Recording {
                at: 900,
                level: LEVEL_MAX,
            },
            PlayNews::Recorded { at: 3_600_000 },
            PlayNews::NotRecording(None),
        ];
        all.extend(SPEEDS.map(|speed| PlayNews::Playing {
            chat: 5,
            id: 7,
            at: 1,
            speed,
        }));
        let file = PlayTrouble::File(FileTrouble::Gone);
        for why in OWN.into_iter().chain([file]) {
            all.push(PlayNews::NoClip {
                chat: 5,
                id: 7,
                why,
            });
            all.push(PlayNews::NotRecording(Some(why)));
            all.push(PlayNews::Silent {
                chat: 5,
                id: 7,
                at: 0,
                trouble: Some(why),
            });
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wave_is_packed_as_telegram_does() {
        let mut columns = [0; WAVE_COLUMNS];
        for (n, column) in columns.iter_mut().enumerate() {
            *column = u8::try_from(n % 32).unwrap();
        }
        let packed = pack_wave(&columns);
        assert_eq!(packed.len(), WAVE_MAX);
        // 0, 1, 2, 3 → 00000 10000 01000 11000, від молодшого біта.
        assert_eq!(packed.get(..2).unwrap(), [0b0010_0000, 0b1000_1000]);
        assert_eq!(unpack_wave(&packed), columns);
        assert_eq!(unpack_wave(&[255]), [31]);
        assert!(unpack_wave(&[]).is_empty());
        assert_eq!(unpack_wave(&[7; 500]).len(), WAVE_COLUMNS);
        assert_eq!(
            pack_wave(&[200; WAVE_COLUMNS]),
            pack_wave(&[31; WAVE_COLUMNS])
        );
    }

    #[test]
    fn codes_in_the_database_do_not_move() {
        for (at, kind) in KINDS.iter().enumerate() {
            assert_eq!(usize::from(kind.code()), at);
            assert_eq!(MediaKind::from_code(kind.code()), Some(*kind));
        }
        assert_eq!(MediaKind::from_code(6), None);
    }

    #[test]
    fn frames_have_a_sane_size() {
        for side in [0, CLIP_SIDE_MAX + 1, u16::MAX] {
            let news = PlayNews::Clip {
                chat: 1,
                id: 1,
                width: 1,
                height: side,
            };
            assert_eq!(news.write(&mut Vec::new()), Err(WireError::Value));
            let mut body = [1_i64, 1].map(i64::to_le_bytes).concat();
            body.extend([side, 1].map(u16::to_le_bytes).concat());
            let read = PlayNews::read(CLIP, &mut Reader::new(&body));
            assert_eq!(read.err(), Some(WireError::Value));
        }
        let loud = PlayNews::Recording { at: 0, level: 32 };
        assert_eq!(loud.write(&mut Vec::new()), Err(WireError::Value));
    }
}
