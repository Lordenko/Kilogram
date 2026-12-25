//! Платформи без реалізації. Windows (`VirtualLock`, guard-сторінки,
//! `WerRegisterExcludedMemoryBlock`) — фаза 11 (`AUDIT.md` D23).

use std::convert::Infallible;

use crate::{Backing, SecMemError};

pub(crate) fn page_size() -> usize {
    4096
}

pub(crate) fn lock_pages(_bytes: &[u8]) -> bool {
    false
}

pub(crate) fn unlock_pages(_bytes: &[u8]) {}

/// Регіон, якого на цій платформі не буває: створення завжди повертає помилку.
pub(crate) struct Region {
    never: Infallible,
}

impl Region {
    pub(crate) fn new(_len: usize, _backing: Backing) -> Result<Self, SecMemError> {
        Err(SecMemError::Unsupported)
    }

    pub(crate) fn data(&self) -> *mut u8 {
        match self.never {}
    }

    pub(crate) fn len(&self) -> usize {
        match self.never {}
    }

    pub(crate) fn backing(&self) -> Backing {
        match self.never {}
    }
}
