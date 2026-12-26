//! Медіа понад перегляд: автозавантаження за видом чату, обрізання відео, запис кружечка й музика
//! (`ARCHITECTURE.md` §1.19).

use crate::wire::{Reader, WireError, by_code, code};

const LOADS: u16 = 0xca;

const LOADS_ARE: u16 = 0x1c6;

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

/// Чого UI хоче.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum StudioAsk {
    /// Що забирати без натиску. Відповідь — [`StudioNews::Loads`].
    Loads(LoadRules),
}

/// Що ядро каже.
#[derive(Clone, PartialEq, Eq)]
pub enum StudioNews {
    /// Що забирається без натиску.
    Loads(LoadRules),
}

impl StudioAsk {
    pub(crate) const fn kind(self) -> u16 {
        match self {
            Self::Loads(_) => LOADS,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            LOADS => Some(LoadRules::LEN),
            _ => None,
        }
    }

    pub(crate) fn read(kind: u16, r: &mut Reader<'_>) -> Result<Self, WireError> {
        match kind {
            LOADS => Ok(Self::Loads(LoadRules::read(r)?)),
            _ => Err(WireError::Kind),
        }
    }

    pub(crate) fn write(self, body: &mut Vec<u8>) {
        match self {
            Self::Loads(rules) => body.extend(rules.encode()),
        }
    }
}

impl StudioNews {
    pub(crate) const fn kind(&self) -> u16 {
        match self {
            Self::Loads(_) => LOADS_ARE,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            LOADS_ARE => Some(LoadRules::LEN),
            _ => None,
        }
    }

    pub(crate) fn read(kind: u16, r: &mut Reader<'_>) -> Result<Self, WireError> {
        match kind {
            LOADS_ARE => Ok(Self::Loads(LoadRules::read(r)?)),
            _ => Err(WireError::Kind),
        }
    }

    pub(crate) fn write(&self, body: &mut Vec<u8>) {
        match self {
            Self::Loads(rules) => body.extend(rules.encode()),
        }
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
        rules().into_iter().map(StudioAsk::Loads).collect()
    }

    pub(crate) fn news() -> Vec<StudioNews> {
        rules().into_iter().map(StudioNews::Loads).collect()
    }
}
