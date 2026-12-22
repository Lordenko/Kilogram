//! Регіон заблокованої пам'яті: сторінки й системні виклики під кожну ОС.

#[cfg(any(target_os = "linux", target_os = "android"))]
mod unix;
#[cfg(any(target_os = "linux", target_os = "android"))]
pub(crate) use unix::{Region, lock_pages, page_size, unlock_pages};

#[cfg(not(any(target_os = "linux", target_os = "android")))]
mod unsupported;
#[cfg(not(any(target_os = "linux", target_os = "android")))]
pub(crate) use unsupported::{Region, lock_pages, page_size, unlock_pages};
