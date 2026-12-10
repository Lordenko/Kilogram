//! Регіон заблокованої пам'яті: сторінки й системні виклики під кожну ОС.

#[cfg(any(target_os = "linux", target_os = "android"))]
mod unix;
#[cfg(any(target_os = "linux", target_os = "android"))]
pub(crate) use unix::{Region, page_size};

#[cfg(not(any(target_os = "linux", target_os = "android")))]
mod unsupported;
#[cfg(not(any(target_os = "linux", target_os = "android")))]
pub(crate) use unsupported::{Region, page_size};
