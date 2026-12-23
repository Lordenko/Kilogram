//! Вигляд: яку тему вибрала людина і чого просить система.

use crate::wire::{Reader, WireError, by_code, code};

const THEME: u16 = 0x80;

const THEME_IS: u16 = 0x180;
const SYSTEM_DARK: u16 = 0x181;

/// Вибір теми.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeChoice {
    /// Як у системі.
    #[default]
    System,
    /// Завжди світла.
    Light,
    /// Завжди темна.
    Dark,
}

const THEMES: [ThemeChoice; 3] = [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark];

impl ThemeChoice {
    /// Число, під яким вибір лежить у сховищі.
    #[must_use]
    pub const fn number(self) -> u8 {
        match self {
            Self::System => 0,
            Self::Light => 1,
            Self::Dark => 2,
        }
    }

    /// Зворотне до [`Self::number`].
    #[must_use]
    pub fn from_number(number: u8) -> Option<Self> {
        THEMES.into_iter().find(|theme| theme.number() == number)
    }
}

/// Чого UI хоче від вигляду.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LookAsk {
    /// Змінити тему. Відповідь — [`LookNews::Theme`].
    Theme(ThemeChoice),
}

/// Що ядро каже про вигляд.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LookNews {
    /// Вибір, що діє. Лише екрану відкритого профілю: він лежить у сховищі.
    Theme(ThemeChoice),
    /// Чи просить система темне. Будь-якому екрану.
    SystemDark(bool),
}

impl LookAsk {
    pub(crate) const fn kind(self) -> u16 {
        match self {
            Self::Theme(_) => THEME,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            THEME => Some(1),
            _ => None,
        }
    }

    pub(crate) fn read(kind: u16, r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(match kind {
            THEME => Self::Theme(by_code(&THEMES, r.u8()?)?),
            _ => return Err(WireError::Kind),
        })
    }

    pub(crate) fn write(self, body: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::Theme(theme) => body.push(code(&THEMES, &theme)?),
        }
        Ok(())
    }
}

impl LookNews {
    pub(crate) const fn kind(self) -> u16 {
        match self {
            Self::Theme(_) => THEME_IS,
            Self::SystemDark(_) => SYSTEM_DARK,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            THEME_IS | SYSTEM_DARK => Some(1),
            _ => None,
        }
    }

    pub(crate) fn read(kind: u16, r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(match kind {
            THEME_IS => Self::Theme(by_code(&THEMES, r.u8()?)?),
            SYSTEM_DARK => Self::SystemDark(r.bool()?),
            _ => return Err(WireError::Kind),
        })
    }

    pub(crate) fn write(self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.push(match self {
            Self::Theme(theme) => code(&THEMES, &theme)?,
            Self::SystemDark(dark) => dark.into(),
        });
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod samples {
    use super::*;

    pub(crate) fn asks() -> Vec<LookAsk> {
        THEMES.map(LookAsk::Theme).into()
    }

    pub(crate) fn news() -> Vec<LookNews> {
        let mut all: Vec<_> = THEMES.map(LookNews::Theme).into();
        all.extend([true, false].map(LookNews::SystemDark));
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_numbers_come_back_and_unknown_ones_do_not() {
        for theme in THEMES {
            assert_eq!(ThemeChoice::from_number(theme.number()), Some(theme));
        }
        assert_eq!(ThemeChoice::from_number(3), None);
    }
}
