//! Медіа понад перегляд: автозавантаження за видом чату, обрізання відео, запис кружечка й музика
//! (`ARCHITECTURE.md` §1.19).

use crate::wire::{Reader, WireError, by_code, code};

const LOADS: u16 = 0xca;
const TRIM: u16 = 0xcb;

const LOADS_ARE: u16 = 0x1c6;
const TRIMMED: u16 = 0x1c7;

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
}

impl StudioAsk {
    pub(crate) const fn kind(self) -> u16 {
        match self {
            Self::Loads(_) => LOADS,
            Self::Trim { .. } => TRIM,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            LOADS => Some(LoadRules::LEN),
            TRIM => Some(9),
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
        }
    }
}

impl StudioNews {
    pub(crate) const fn kind(&self) -> u16 {
        match self {
            Self::Loads(_) => LOADS_ARE,
            Self::Trimmed { .. } => TRIMMED,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            LOADS_ARE => Some(LoadRules::LEN),
            TRIMMED => Some(19),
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
            _ => Err(WireError::Kind),
        }
    }

    pub(crate) fn write(&self, body: &mut Vec<u8>) {
        match self {
            Self::Loads(rules) => body.extend(rules.encode()),
            Self::Trimmed { place, part } => {
                body.push(*place);
                body.push(part.is_some().into());
                if let Some(part) = part {
                    part.write(body);
                }
            }
        }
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
        all
    }
}
