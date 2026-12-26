//! Медіа понад перегляд: автозавантаження за видом чату, обрізання відео, запис кружечка й музика
//! (`ARCHITECTURE.md` §1.19).

use crate::play::{PlayTrouble, maybe, put_maybe};
use crate::wire::{Reader, WireError, by_code, code, put_text};

const LOADS: u16 = 0xca;
const TRIM: u16 = 0xcb;
const ROUND: u16 = 0xcc;
const MUSIC: u16 = 0xcd;

const LOADS_ARE: u16 = 0x1c6;
const TRIMMED: u16 = 0x1c7;
const LENS: u16 = 0x1c8;
const MUSIC_IS: u16 = 0x1c9;
const SONGS: u16 = 0x1ca;

/// Вибраний файл, який програвач показує перед надсиланням, має адресу `(PICKED, котрий із них)`:
/// справжнього чату з таким номером бути не може.
pub const PICKED: i64 = i64::MIN + 1;

/// Який файл забирати, доки людина на нього не натиснула.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LoadLimit {
    /// Жодного.
    Nothing,
    /// До 1 МіБ.
    Mib1,
    /// До 5 МіБ.
    Mib5,
    /// До 20 МіБ.
    Mib20,
    /// Будь-який.
    #[default]
    Any,
}

impl LoadLimit {
    /// Чи можна забрати файл із `size` байтів. `Nothing` не бере й порожнього: нулем відправник міг
    /// назвати розмір, якого не каже.
    #[must_use]
    pub const fn takes(self, size: u64) -> bool {
        match self {
            Self::Nothing => false,
            Self::Mib1 => size <= 1 << 20,
            Self::Mib5 => size <= 5 << 20,
            Self::Mib20 => size <= 20 << 20,
            Self::Any => true,
        }
    }
}

const LIMITS: [LoadLimit; 5] = [
    LoadLimit::Nothing,
    LoadLimit::Mib1,
    LoadLimit::Mib5,
    LoadLimit::Mib20,
    LoadLimit::Any,
];

/// Що забирати без натиску в чатах кожного виду. Загальний вимикач
/// ([`SystemAsk::Autoload`](crate::SystemAsk::Autoload)) сильніший.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LoadRules {
    /// Люди, боти, секретні чати й «Збережене».
    pub people: LoadLimit,
    /// Групи.
    pub groups: LoadLimit,
    /// Канали.
    pub channels: LoadLimit,
}

impl LoadRules {
    /// Скільки це байтів.
    pub const LEN: usize = 3;
    /// Нічого й ніде: так, коли правил не прочитати.
    pub const NOTHING: Self = Self {
        people: LoadLimit::Nothing,
        groups: LoadLimit::Nothing,
        channels: LoadLimit::Nothing,
    };

    /// Байтами: і в повідомленні, і в сховищі.
    #[must_use]
    pub fn encode(self) -> [u8; Self::LEN] {
        // Усі обмеження — у таблиці, тож відмовити `code` не може; якби й відмовив, вийшло б менше.
        [self.people, self.groups, self.channels].map(|limit| code(&LIMITS, &limit).unwrap_or(0))
    }

    /// `None` — це не вони.
    #[must_use]
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let [people, groups, channels] = *<&[u8; Self::LEN]>::try_from(bytes).ok()?;
        let limit = |code| by_code(&LIMITS, code).ok();
        Some(Self {
            people: limit(people)?,
            groups: limit(groups)?,
            channels: limit(channels)?,
        })
    }

    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        let bytes = [r.u8()?, r.u8()?, r.u8()?];
        Self::decode(&bytes).ok_or(WireError::Value)
    }
}

/// Те, що від вибраного відео піде співрозмовникові.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Trimmed {
    /// Від якої мілісекунди: завжди з кадру, який розкодовується сам, тож раніше, ніж просили.
    pub from: u32,
    /// До якої.
    pub to: u32,
    /// Скільки це байтів.
    pub size: u64,
    /// Це все відео: відрізаного немає.
    pub whole: bool,
}

/// Пісень черги, про які чує UI, з кожного боку від тієї, що грає.
pub const SONGS_EACH: u16 = 50;
/// А всього — стільки.
pub const SONGS_MAX: usize = 2 * SONGS_EACH as usize + 1;
/// Найдовша назва пісні в байтах.
pub const SONG_TITLE_MAX: usize = 256;

/// Що зробити з музикою. Грає вона чергою: пісні того самого чату, а в групі з темами — тієї самої
/// теми. Звучить завжди щось одне, тож голосове, відео чи запис ставлять її на паузу.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MusicAsk {
    /// Грати музику повідомлення від місця `from` мілісекунд.
    Play {
        /// Чат.
        chat: i64,
        /// Номер повідомлення.
        id: i64,
        /// Від якого місця.
        from: u32,
    },
    /// Спинити на цьому місці.
    Pause,
    /// Грати далі.
    Resume,
    /// Наступна.
    Next,
    /// Попередня; далі за [`REPLAY`] — та сама спочатку.
    Previous,
    /// На місце, мілісекунд. На паузі вона й далі мовчить.
    Seek(u32),
    /// Музики більше не треба.
    Close,
}

/// Далі за стільки мілісекунд «попередня» починає ту саму пісню спочатку.
pub const REPLAY: u32 = 3000;

/// Що з музикою.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MusicStage {
    /// Файл ще в дорозі, або декодер шукає місце.
    Loading,
    /// Звучить.
    Playing,
    /// Мовчить.
    Paused,
}

const STAGES: [MusicStage; 3] = [MusicStage::Loading, MusicStage::Playing, MusicStage::Paused];

/// Музика, яка грає чи стоїть на паузі.
#[derive(Clone, PartialEq, Eq)]
pub struct Music {
    /// Чат.
    pub chat: i64,
    /// Номер повідомлення.
    pub id: i64,
    /// На якому місці, мілісекунд. Далі час рахує UI: звуку він не бачить.
    pub at: u32,
    /// Що з нею.
    pub stage: MusicStage,
    /// Чому замовкла, якщо не сама й не за проханням.
    pub trouble: Option<PlayTrouble>,
}

/// Пісня черги.
#[derive(Clone, PartialEq, Eq)]
pub struct Song {
    /// Номер повідомлення.
    pub id: i64,
    /// Скільки триває, секунд; 0 — невідомо.
    pub seconds: u32,
    /// Виконавець і назва або ім'я файла.
    pub title: String,
}

/// Чого UI хоче.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum StudioAsk {
    /// Що забирати без натиску. Відповідь — [`StudioNews::Loads`].
    Loads(LoadRules),
    /// Від вибраного відео `place` лишити відрізок, мілісекунд; від 0 до кінця — усе. Відповідь —
    /// [`StudioNews::Trimmed`], а за нею нова обкладинка, як у щойно вибраного.
    Trim {
        /// Котрий із вибраних.
        place: u8,
        /// Від.
        from: u32,
        /// До.
        to: u32,
    },
    /// Писати кружечок: камера й мікрофон. Далі — те саме, що й про голосове:
    /// [`PlayNews::Recording`](crate::PlayNews::Recording), а досить —
    /// [`PlayAsk::SendRecord`](crate::PlayAsk::SendRecord) чи
    /// [`PlayAsk::DropRecord`](crate::PlayAsk::DropRecord).
    Round,
    /// Музика. Відповіді — [`StudioNews::Music`] і [`StudioNews::Songs`].
    Music(MusicAsk),
}

/// Що ядро каже.
#[derive(Clone, PartialEq, Eq)]
pub enum StudioNews {
    /// Що забирається без натиску.
    Loads(LoadRules),
    /// Відповідь на [`StudioAsk::Trim`]; `None` — не вийшло, і відео лишилось попереднім.
    Trimmed {
        /// Котрий із вибраних.
        place: u8,
        /// Що від нього лишилось.
        part: Option<Trimmed>,
    },
    /// Камера кружечка, який почали писати: разом із першим байтом іде дескриптор кільця її кадрів.
    /// Кадри в ньому — доки камера знімає.
    Lens,
    /// Що з музикою; `None` — її більше немає.
    Music(Option<Music>),
    /// Черга чату `chat`, від давнішої; не більше за [`SONGS_MAX`].
    Songs {
        /// Чат.
        chat: i64,
        /// Самі пісні.
        songs: Vec<Song>,
    },
}

impl StudioAsk {
    pub(crate) const fn kind(self) -> u16 {
        match self {
            Self::Loads(_) => LOADS,
            Self::Trim { .. } => TRIM,
            Self::Round => ROUND,
            Self::Music(_) => MUSIC,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            LOADS => Some(LoadRules::LEN),
            TRIM => Some(9),
            ROUND => Some(0),
            MUSIC => Some(21),
            _ => None,
        }
    }

    pub(crate) fn read(kind: u16, r: &mut Reader<'_>) -> Result<Self, WireError> {
        match kind {
            LOADS => Ok(Self::Loads(LoadRules::read(r)?)),
            TRIM => Ok(Self::Trim {
                place: r.u8()?,
                from: r.u32()?,
                to: r.u32()?,
            }),
            ROUND => Ok(Self::Round),
            MUSIC => Ok(Self::Music(MusicAsk::read(r)?)),
            _ => Err(WireError::Kind),
        }
    }

    pub(crate) fn write(self, body: &mut Vec<u8>) {
        match self {
            Self::Loads(rules) => body.extend(rules.encode()),
            Self::Trim { place, from, to } => {
                body.push(place);
                body.extend(from.to_le_bytes());
                body.extend(to.to_le_bytes());
            }
            Self::Round => {}
            Self::Music(ask) => ask.write(body),
        }
    }
}

impl StudioNews {
    pub(crate) const fn kind(&self) -> u16 {
        match self {
            Self::Loads(_) => LOADS_ARE,
            Self::Trimmed { .. } => TRIMMED,
            Self::Lens => LENS,
            Self::Music(_) => MUSIC_IS,
            Self::Songs { .. } => SONGS,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            LOADS_ARE => Some(LoadRules::LEN),
            TRIMMED => Some(19),
            LENS => Some(0),
            MUSIC_IS => Some(24),
            SONGS => Some(10 + SONGS_MAX * (14 + SONG_TITLE_MAX)),
            _ => None,
        }
    }

    pub(crate) fn read(kind: u16, r: &mut Reader<'_>) -> Result<Self, WireError> {
        match kind {
            LOADS_ARE => Ok(Self::Loads(LoadRules::read(r)?)),
            TRIMMED => Ok(Self::Trimmed {
                place: r.u8()?,
                part: if r.bool()? {
                    Some(Trimmed::read(r)?)
                } else {
                    None
                },
            }),
            LENS => Ok(Self::Lens),
            MUSIC_IS => Ok(Self::Music(if r.bool()? {
                Some(Music::read(r)?)
            } else {
                None
            })),
            SONGS => {
                let (chat, count) = (r.i64()?, usize::from(r.u16()?));
                if count > SONGS_MAX {
                    return Err(WireError::Length);
                }
                let songs = std::iter::repeat_with(|| Song::read(r)).take(count);
                Ok(Self::Songs {
                    chat,
                    songs: songs.collect::<Result<_, _>>()?,
                })
            }
            _ => Err(WireError::Kind),
        }
    }

    pub(crate) fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::Loads(rules) => body.extend(rules.encode()),
            Self::Trimmed { place, part } => {
                body.push(*place);
                body.push(part.is_some().into());
                if let Some(part) = part {
                    part.write(body);
                }
            }
            Self::Lens => {}
            Self::Music(music) => {
                body.push(music.is_some().into());
                if let Some(music) = music {
                    music.write(body)?;
                }
            }
            Self::Songs { chat, songs } => {
                if songs.len() > SONGS_MAX {
                    return Err(WireError::Length);
                }
                let count = u16::try_from(songs.len()).map_err(|_| WireError::Length)?;
                body.extend(chat.to_le_bytes());
                body.extend(count.to_le_bytes());
                songs.iter().try_for_each(|song| song.write(body))?;
            }
        }
        Ok(())
    }
}

impl MusicAsk {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(match r.u8()? {
            0 => Self::Play {
                chat: r.i64()?,
                id: r.i64()?,
                from: r.u32()?,
            },
            1 => Self::Pause,
            2 => Self::Resume,
            3 => Self::Next,
            4 => Self::Previous,
            5 => Self::Seek(r.u32()?),
            6 => Self::Close,
            _ => return Err(WireError::Value),
        })
    }

    fn write(self, body: &mut Vec<u8>) {
        match self {
            Self::Play { chat, id, from } => {
                body.push(0);
                body.extend(chat.to_le_bytes());
                body.extend(id.to_le_bytes());
                body.extend(from.to_le_bytes());
            }
            Self::Pause => body.push(1),
            Self::Resume => body.push(2),
            Self::Next => body.push(3),
            Self::Previous => body.push(4),
            Self::Seek(at) => {
                body.push(5);
                body.extend(at.to_le_bytes());
            }
            Self::Close => body.push(6),
        }
    }
}

impl Music {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            chat: r.i64()?,
            id: r.i64()?,
            at: r.u32()?,
            stage: by_code(&STAGES, r.u8()?)?,
            trouble: maybe(r)?,
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.extend(self.chat.to_le_bytes());
        body.extend(self.id.to_le_bytes());
        body.extend(self.at.to_le_bytes());
        body.push(code(&STAGES, &self.stage)?);
        put_maybe(body, self.trouble)
    }
}

impl Song {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            id: r.i64()?,
            seconds: r.u32()?,
            title: r.string(SONG_TITLE_MAX)?,
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.extend(self.id.to_le_bytes());
        body.extend(self.seconds.to_le_bytes());
        put_text(body, &self.title, SONG_TITLE_MAX)
    }
}

impl Trimmed {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            from: r.u32()?,
            to: r.u32()?,
            size: r.u64()?,
            whole: r.bool()?,
        })
    }

    fn write(self, body: &mut Vec<u8>) {
        body.extend(self.from.to_le_bytes());
        body.extend(self.to.to_le_bytes());
        body.extend(self.size.to_le_bytes());
        body.push(self.whole.into());
    }
}

#[cfg(test)]
pub(crate) mod samples {
    use super::*;

    fn rules() -> Vec<LoadRules> {
        let all = LIMITS.map(|people| LoadRules {
            people,
            ..LoadRules::NOTHING
        });
        let mut all = all.to_vec();
        all.push(LoadRules {
            groups: LoadLimit::Mib5,
            channels: LoadLimit::Mib1,
            ..LoadRules::default()
        });
        all
    }

    pub(crate) fn asks() -> Vec<StudioAsk> {
        let mut all: Vec<_> = rules().into_iter().map(StudioAsk::Loads).collect();
        all.push(StudioAsk::Trim {
            place: 3,
            from: 1500,
            to: u32::MAX,
        });
        all.push(StudioAsk::Round);
        let music = [
            MusicAsk::Play {
                chat: -7,
                id: i64::MAX,
                from: 1500,
            },
            MusicAsk::Pause,
            MusicAsk::Resume,
            MusicAsk::Next,
            MusicAsk::Previous,
            MusicAsk::Seek(u32::MAX),
            MusicAsk::Close,
        ];
        all.extend(music.map(StudioAsk::Music));
        all
    }

    pub(crate) fn news() -> Vec<StudioNews> {
        let mut all: Vec<_> = rules().into_iter().map(StudioNews::Loads).collect();
        let part = Trimmed {
            from: 1200,
            to: 61_000,
            size: u64::MAX,
            whole: true,
        };
        all.extend([Some(part), None].map(|part| StudioNews::Trimmed { place: 9, part }));
        all.push(StudioNews::Lens);
        all.push(StudioNews::Music(None));
        for (stage, trouble) in STAGES
            .into_iter()
            .zip([None, Some(PlayTrouble::NoDevice), None])
        {
            all.push(StudioNews::Music(Some(Music {
                chat: -7,
                id: 5,
                at: 61_000,
                stage,
                trouble,
            })));
        }
        let song = Song {
            id: 5,
            seconds: 180,
            title: "Скрябін — Клей".into(),
        };
        for count in [0, 1, SONGS_MAX] {
            let songs = vec![song.clone(); count];
            all.push(StudioNews::Songs { chat: 9, songs });
        }
        all
    }
}
