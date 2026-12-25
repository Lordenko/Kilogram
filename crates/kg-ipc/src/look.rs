//! Вигляд: яку тему й дизайн вибрала людина і чого просить система.
//!
//! Дизайн тут — лише байти: ядро його не розбирає (інваріанти 10 і 17), а тримає вибраний, дає
//! новому час на пробу й вертає попередній (`ARCHITECTURE.md` §9.2).

use crate::files::{FileTrouble, TROUBLES};
use crate::wire::{Reader, WireError, by_code, code};

/// Найдовший файл дизайну: `kg_theme::FILE_MAX`. Влазить в один кадр.
pub const DESIGN_MAX: usize = 1000 << 10;
const _: () = assert!(DESIGN_MAX + 5 <= crate::frame::MAX_BODY);

/// Запис кольорів екрана блокування: `kg_theme::LOCK_LEN`. Іншого ядро не бере й не читає.
pub const LOCK_LOOK_LEN: usize = 209;

/// Тло екрана блокування з такого запису: червоний, зелений, синій. Єдине, що ядру з нього треба, —
/// зафарбувати вікно, в якому ще нікого. `None` — запису немає, тобто діє стандартне.
#[must_use]
pub fn lock_ground(record: &[u8], dark: bool) -> Option<[u8; 3]> {
    if record.len() != LOCK_LOOK_LEN {
        return None;
    }
    // Байт версії, далі світла й темна теми порівну; у кожній першим — тло, а перед ним прозорість.
    let before = if dark { LOCK_LOOK_LEN / 2 } else { 0 };
    let [_, _, red, green, blue] = *record.get(before..)?.first_chunk()?;
    Some([red, green, blue])
}

const THEME: u16 = 0x80;
const TRY: u16 = 0x81;
const KEEP: u16 = 0x82;
const BACK: u16 = 0x83;
const RESET: u16 = 0x84;
const PICK: u16 = 0x85;
const USE: u16 = 0x86;
const LOCK: u16 = 0x87;

const THEME_IS: u16 = 0x180;
const SYSTEM_DARK: u16 = 0x181;
const DESIGN: u16 = 0x182;
const PICKED: u16 = 0x183;
const NOT_PICKED: u16 = 0x184;
const LOCK_IS: u16 = 0x185;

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
pub enum LookAsk<'a> {
    /// Змінити тему. Відповідь — [`LookNews::Theme`].
    Theme(ThemeChoice),
    /// Показати цей дизайн на пробу. Відповідь — [`LookNews::Design`]; без [`Self::Keep`] ядро
    /// само поверне попередній.
    Try(&'a str),
    /// Дизайн на пробі подобається: лишити.
    Keep,
    /// Не подобається: попередній — одразу.
    Back,
    /// Лишити одразу, без проби: вбудований дизайн, крім стандартного.
    Use(&'a str),
    /// Стандартний дизайн замість будь-якого.
    Reset,
    /// Вибрати файл дизайну: ядро показує діалог. Відповідь — [`LookNews::Picked`] чи
    /// [`LookNews::NotPicked`].
    Pick,
    /// Ці кольори — й на екран блокування; порожнє — стандартні. Відповідь — [`LookNews::Lock`].
    Lock(&'a [u8]),
}

/// Чому діє саме цей дизайн.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DesignState {
    /// Його лишила людина.
    Kept,
    /// Він на пробі.
    Trial,
    /// Його лишила людина, але з ним упало вікно: діє стандартний, доки вона не вирішить.
    Paused,
}

const STATES: [DesignState; 3] = [DesignState::Kept, DesignState::Trial, DesignState::Paused];

/// Що ядро каже про вигляд.
#[derive(Clone, PartialEq, Eq)]
pub enum LookNews {
    /// Вибір, що діє. Лише екрану відкритого профілю: він лежить у сховищі.
    Theme(ThemeChoice),
    /// Чи просить система темне. Будь-якому екрану.
    SystemDark(bool),
    /// Дизайн, що діє. Лише екрану відкритого профілю.
    Design {
        /// Чому саме він.
        state: DesignState,
        /// Скільки ще триває проба, мс; без проби — 0.
        left_ms: u32,
        /// Файл дизайну; порожній — стандартний.
        text: String,
    },
    /// Вміст вибраного файла. Чи це дизайн, видно лише з розбору.
    Picked(Vec<u8>),
    /// Файла не буде.
    NotPicked(FileTrouble),
    /// Кольори екрана блокування; порожнє — стандартні. Будь-якому екрану й раніше за нього: вони
    /// лежать відкритими, бо потрібні до пароля.
    Lock(Vec<u8>),
}

impl<'a> LookAsk<'a> {
    pub(crate) const fn kind(self) -> u16 {
        match self {
            Self::Theme(_) => THEME,
            Self::Try(_) => TRY,
            Self::Use(_) => USE,
            Self::Keep => KEEP,
            Self::Back => BACK,
            Self::Reset => RESET,
            Self::Pick => PICK,
            Self::Lock(_) => LOCK,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            THEME => Some(1),
            TRY | USE => Some(DESIGN_MAX),
            KEEP | BACK | RESET | PICK => Some(0),
            LOCK => Some(LOCK_LOOK_LEN),
            _ => None,
        }
    }

    pub(crate) fn read(kind: u16, r: &mut Reader<'a>) -> Result<Self, WireError> {
        Ok(match kind {
            THEME => Self::Theme(by_code(&THEMES, r.u8()?)?),
            TRY => Self::Try(r.text()?),
            USE => Self::Use(r.text()?),
            KEEP => Self::Keep,
            BACK => Self::Back,
            RESET => Self::Reset,
            PICK => Self::Pick,
            LOCK => Self::Lock(lock_record(r.rest())?),
            _ => return Err(WireError::Kind),
        })
    }

    pub(crate) fn write(self, body: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::Theme(theme) => body.push(code(&THEMES, &theme)?),
            Self::Try(text) | Self::Use(text) => put_design(body, text.as_bytes())?,
            Self::Lock(record) => body.extend_from_slice(lock_record(record)?),
            Self::Keep | Self::Back | Self::Reset | Self::Pick => {}
        }
        Ok(())
    }
}

/// Або нічого, або рівно запис.
const fn lock_record(record: &[u8]) -> Result<&[u8], WireError> {
    if record.is_empty() || record.len() == LOCK_LOOK_LEN {
        Ok(record)
    } else {
        Err(WireError::Length)
    }
}

fn put_design(body: &mut Vec<u8>, bytes: &[u8]) -> Result<(), WireError> {
    if bytes.len() > DESIGN_MAX {
        return Err(WireError::Length);
    }
    body.extend_from_slice(bytes);
    Ok(())
}

impl LookNews {
    pub(crate) const fn kind(&self) -> u16 {
        match self {
            Self::Theme(_) => THEME_IS,
            Self::SystemDark(_) => SYSTEM_DARK,
            Self::Design { .. } => DESIGN,
            Self::Picked(_) => PICKED,
            Self::NotPicked(_) => NOT_PICKED,
            Self::Lock(_) => LOCK_IS,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            THEME_IS | SYSTEM_DARK | NOT_PICKED => Some(1),
            DESIGN => Some(1 + 4 + DESIGN_MAX),
            PICKED => Some(DESIGN_MAX),
            LOCK_IS => Some(LOCK_LOOK_LEN),
            _ => None,
        }
    }

    pub(crate) fn read(kind: u16, r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(match kind {
            THEME_IS => Self::Theme(by_code(&THEMES, r.u8()?)?),
            SYSTEM_DARK => Self::SystemDark(r.bool()?),
            DESIGN => Self::Design {
                state: by_code(&STATES, r.u8()?)?,
                left_ms: r.u32()?,
                text: r.text()?.to_owned(),
            },
            PICKED => Self::Picked(r.rest().to_vec()),
            NOT_PICKED => Self::NotPicked(by_code(&TROUBLES, r.u8()?)?),
            LOCK_IS => Self::Lock(lock_record(r.rest())?.to_vec()),
            _ => return Err(WireError::Kind),
        })
    }

    pub(crate) fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::Theme(theme) => body.push(code(&THEMES, theme)?),
            Self::SystemDark(dark) => body.push((*dark).into()),
            Self::Design {
                state,
                left_ms,
                text,
            } => {
                body.push(code(&STATES, state)?);
                body.extend_from_slice(&left_ms.to_le_bytes());
                put_design(body, text.as_bytes())?;
            }
            Self::Picked(bytes) => put_design(body, bytes)?,
            Self::NotPicked(why) => body.push(code(&TROUBLES, why)?),
            Self::Lock(record) => body.extend_from_slice(lock_record(record)?),
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod samples {
    use super::*;

    pub(crate) fn asks() -> Vec<LookAsk<'static>> {
        let mut all: Vec<_> = THEMES.map(LookAsk::Theme).into();
        all.extend([
            LookAsk::Try("{\"name\": \"Тиша\"}"),
            LookAsk::Use("{\"name\": \"Тиша\"}"),
            LookAsk::Keep,
            LookAsk::Back,
            LookAsk::Reset,
            LookAsk::Pick,
            LookAsk::Lock(&[]),
            LookAsk::Lock(&[7; LOCK_LOOK_LEN]),
        ]);
        all
    }

    pub(crate) fn news() -> Vec<LookNews> {
        let mut all: Vec<_> = THEMES.map(LookNews::Theme).into();
        all.extend([true, false].map(LookNews::SystemDark));
        all.extend(STATES.map(|state| LookNews::Design {
            state,
            left_ms: 15_000,
            text: "{\"name\": \"Тиша\"}".to_owned(),
        }));
        all.push(LookNews::Picked(vec![0xff, 0, 1]));
        all.push(LookNews::NotPicked(FileTrouble::Cancelled));
        all.extend([Vec::new(), vec![7; LOCK_LOOK_LEN]].map(LookNews::Lock));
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

    #[test]
    fn a_lock_record_is_whole_or_nothing() {
        for len in [1, LOCK_LOOK_LEN - 1, LOCK_LOOK_LEN + 1] {
            let mut body = Vec::new();
            assert!(LookAsk::Lock(&vec![0; len]).write(&mut body).is_err());
            assert!(LookNews::Lock(vec![0; len]).write(&mut body).is_err());
            let record = vec![0; len];
            assert!(LookAsk::read(LOCK, &mut Reader::new(&record)).is_err());
            assert!(LookNews::read(LOCK_IS, &mut Reader::new(&record)).is_err());
            assert_eq!(lock_ground(&record, false), None);
        }
        assert_eq!(lock_ground(&[], true), None);
    }
}
