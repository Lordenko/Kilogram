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

/// Місце значення в переліку — його код на дроті.
pub(crate) fn code<T: PartialEq>(all: &[T], one: &T) -> Result<u8, WireError> {
    let place = all.iter().position(|x| x == one);
    place
        .and_then(|n| u8::try_from(n).ok())
        .ok_or(WireError::Value)
}

pub(crate) fn by_code<T: Copy>(all: &[T], code: u8) -> Result<T, WireError> {
    all.get(usize::from(code)).copied().ok_or(WireError::Value)
}

/// Рядок посеред повідомлення: довжина `u16`, байти.
pub(crate) fn put_text(body: &mut Vec<u8>, text: &str, limit: usize) -> Result<(), WireError> {
    put_bytes(body, text.as_bytes(), limit)
}

/// Байти посеред повідомлення: довжина `u16`, самі вони.
pub(crate) fn put_bytes(body: &mut Vec<u8>, bytes: &[u8], limit: usize) -> Result<(), WireError> {
    let len = u16::try_from(bytes.len()).map_err(|_| WireError::Length)?;
    if bytes.len() > limit {
        return Err(WireError::Length);
    }
    body.extend(len.to_le_bytes());
    body.extend_from_slice(bytes);
    Ok(())
}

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

    pub(crate) fn u16(&mut self) -> Result<u16, WireError> {
        self.take().map(u16::from_le_bytes)
    }

    pub(crate) fn i32(&mut self) -> Result<i32, WireError> {
        self.take().map(i32::from_le_bytes)
    }

    pub(crate) fn i64(&mut self) -> Result<i64, WireError> {
        self.take().map(i64::from_le_bytes)
    }

    /// Рядок із довжиною попереду, як пише [`put_text`].
    pub(crate) fn string(&mut self, limit: usize) -> Result<String, WireError> {
        self.borrowed(limit).map(str::to_owned)
    }

    /// Те саме без копії: пароль у купу не потрапляє.
    pub(crate) fn borrowed(&mut self, limit: usize) -> Result<&'a str, WireError> {
        std::str::from_utf8(self.part(limit)?).map_err(|_| WireError::Text)
    }

    /// Байти з довжиною попереду, як пише [`put_bytes`].
    pub(crate) fn bytes(&mut self, limit: usize) -> Result<Vec<u8>, WireError> {
        self.part(limit).map(<[u8]>::to_vec)
    }

    pub(crate) fn part(&mut self, limit: usize) -> Result<&'a [u8], WireError> {
        let len = usize::from(self.u16()?);
        if len > limit {
            return Err(WireError::Length);
        }
        self.some(len)
    }

    /// Рівно стільки байтів.
    pub(crate) fn some(&mut self, len: usize) -> Result<&'a [u8], WireError> {
        let (part, rest) = self.0.split_at_checked(len).ok_or(WireError::Length)?;
        self.0 = rest;
        Ok(part)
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
