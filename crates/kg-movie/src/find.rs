//! Пошук індексу: він буває й на початку, й у кінці, тож читати файл цілком заради нього не треба.

use std::ops::Range;

use crate::boxes::{big, narrow};
use crate::{INDEX_MAX, MovieError};

/// Найбільше коробок верхнього рівня до індексу: у справжніх файлах їх менше десятка.
const BOXES: u8 = 64;
/// Стільки читаємо, щоб побачити заголовок коробки.
const HEADER: u64 = 16;

/// Що далі.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Next {
    /// Прочитати ці байти файла й дати їх [`Finder::take`].
    Read(Range<u64>),
    /// Ось індекс.
    Found(Vec<u8>),
}

/// Шукає `moov`, не читаючи решти.
#[derive(Debug)]
pub struct Finder {
    size: u64,
    at: u64,
    left: u8,
    /// Довжина знайденого індексу.
    found: Option<u64>,
}

impl Finder {
    /// Для файла такої довжини.
    #[must_use]
    pub const fn new(size: u64) -> Self {
        Self {
            size,
            at: 0,
            left: BOXES,
            found: None,
        }
    }

    /// Які байти прочитати спершу.
    ///
    /// # Errors
    /// [`MovieError::Damaged`] — файл закоротий.
    pub fn first(&self) -> Result<Range<u64>, MovieError> {
        self.header().ok_or(MovieError::Damaged)
    }

    fn header(&self) -> Option<Range<u64>> {
        let end = self.at.checked_add(HEADER)?.min(self.size);
        (end.checked_sub(self.at)? >= 8).then_some(self.at..end)
    }

    /// Прочитане — рівно той діапазон, який просили.
    ///
    /// # Errors
    /// [`MovieError`].
    pub fn take(&mut self, bytes: Vec<u8>) -> Result<Next, MovieError> {
        if let Some(len) = self.found {
            let whole = u64::try_from(bytes.len()) == Ok(len);
            return whole
                .then_some(Next::Found(bytes))
                .ok_or(MovieError::Damaged);
        }
        let (kind, len) = self.look(&bytes).ok_or(MovieError::Damaged)?;
        let end = self.at.checked_add(len).filter(|end| *end <= self.size);
        let end = end.ok_or(MovieError::Damaged)?;
        if kind == *b"moov" {
            if usize::try_from(len).map_or(true, |len| len > INDEX_MAX) {
                return Err(MovieError::TooLarge);
            }
            self.found = Some(len);
            return Ok(Next::Read(self.at..end));
        }
        // Файл без знайомого початку — не відео взагалі: далі по ньому ходити нічого.
        if self.at == 0 && kind != *b"ftyp" {
            return Err(MovieError::Damaged);
        }
        self.at = end;
        self.left = self.left.checked_sub(1).ok_or(MovieError::Damaged)?;
        self.header().map(Next::Read).ok_or(MovieError::Damaged)
    }

    fn look(&self, bytes: &[u8]) -> Option<([u8; 4], u64)> {
        let kind = *bytes.get(4..8)?.first_chunk::<4>()?;
        let len = match narrow(bytes, 0)? {
            // До кінця файла.
            0 => self.size.checked_sub(self.at)?,
            1 => big(bytes, 8).filter(|len| *len >= HEADER)?,
            len => u64::from(len),
        };
        (len >= 8).then_some((kind, len))
    }
}
