//! Числа, рядки й прапорці повідомлень. Одне значення — рівно один запис, тож розбір, що вдався,
//! дає назад ті самі байти (це перевіряє фазинг).

use std::fmt;

/// Тіло кадру не відповідає схемі.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum WireError {
    /// Байтів менше, ніж треба, чи лишились зайві.
    Length,
    /// Значення поза дозволеними: прапорець не 0 чи 1, невідомий код.
    Value,
    /// Рядок — не UTF-8.
    Text,
    /// Такого виду немає або він не для цього напрямку.
    Kind,
}

impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Length => "ipc message has the wrong length",
            Self::Value => "ipc message has an unknown value",
            Self::Text => "ipc message has invalid text",
            Self::Kind => "ipc message kind is not allowed here",
        })
    }
}

impl std::error::Error for WireError {}

pub(crate) struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    pub(crate) const fn new(bytes: &'a [u8]) -> Self {
        Self(bytes)
    }

    fn take<const N: usize>(&mut self) -> Result<[u8; N], WireError> {
        let (head, rest) = self.0.split_first_chunk().ok_or(WireError::Length)?;
        self.0 = rest;
        Ok(*head)
    }

    pub(crate) fn u8(&mut self) -> Result<u8, WireError> {
        self.take().map(u8::from_le_bytes)
    }

    pub(crate) fn u32(&mut self) -> Result<u32, WireError> {
        self.take().map(u32::from_le_bytes)
    }

    pub(crate) fn u64(&mut self) -> Result<u64, WireError> {
        self.take().map(u64::from_le_bytes)
    }

    pub(crate) fn bool(&mut self) -> Result<bool, WireError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(WireError::Value),
        }
    }

    /// Байти до кінця тіла.
    pub(crate) fn rest(&mut self) -> &'a [u8] {
        std::mem::take(&mut self.0)
    }

    /// Рядок до кінця тіла. Він у повідомленні один і останній, тож довжина не потрібна.
    pub(crate) fn text(&mut self) -> Result<&'a str, WireError> {
        std::str::from_utf8(std::mem::take(&mut self.0)).map_err(|_| WireError::Text)
    }

    /// Числа до кінця тіла.
    pub(crate) fn numbers(&mut self) -> Result<Vec<u32>, WireError> {
        let mut out = Vec::new();
        while !self.0.is_empty() {
            out.push(self.u32()?);
        }
        Ok(out)
    }

    pub(crate) const fn end(&self) -> Result<(), WireError> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(WireError::Length)
        }
    }
}
