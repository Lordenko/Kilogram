//! Сховище ключів Kilogram (ARCHITECTURE.md §3, §4, §4.1): що стоїть між паролем і відкритою
//! базою профілю.
//!
//! - [`Password`], [`NewPassword`] — пароль у заблокованій пам'яті, нормалізований до NFC.
//! - [`Vault::create`] — нове сховище; [`Vault::check`] — перевірка пароля: той самий шлях і
//!   та сама ціна для будь-якого; [`Vault::open`] — профіль, який він відкрив.
//! - [`Unlocked`] — відкритий профіль: база, ключі, [`Unlocked::lock`].
//! - [`Vault::create_reserve`], [`Vault::add_duress`], [`Vault::create_hidden`] — решта профілів;
//!   [`Vault::erase_all`] — повне стирання.
//! - [`Machine`] — коли й у якому порядку блокувати, стирати й перезапускатись.
//! - Лічильник спроб: зростаюча затримка й, за вибором, стирання ([`Vault::set_erase_after`]).
//! - [`Host`] — файли, годинник і апаратний ключ платформи; на Linux — `LinuxHost`.
//!
//! Крейт не знає ні мережі, ні tokio, а виклики блокують потік: розблокування — секунди
//! Argon2id. Арену ядро створює **до** першого відкриття бази: SQLCipher бере `mlock` з того
//! самого бюджету (`AUDIT.md` S23).
#![forbid(unsafe_code)]
#![deny(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

mod error;
mod host;
#[cfg(target_os = "linux")]
mod linux;
mod machine;
mod password;
#[cfg(test)]
#[cfg(unix)]
mod testhost;
mod throttle;
mod unlocked;
mod vault;

pub use error::{HostError, PasswordError, VaultError};
pub use host::{Host, SmallFile};
#[cfg(target_os = "linux")]
pub use linux::LinuxHost;
pub use machine::{Action, Event, Found, Leftover, LockMode, LockSettings, Machine};
pub use password::{MIN_CHARS, MIN_CHARS_WITHOUT_PEPPER, NewPassword, Password, min_chars};
pub use throttle::{ERASE_AFTER_MAX, ERASE_AFTER_MIN};
pub use unlocked::{Accounts, LockError, Unlocked};
pub use vault::{
    Checked, Erased, GIB_LEVELS, Halt, Opened, PasswordChanged, SecretKeys, ServerActions, Vault,
    offered_gib, suggested_gib,
};

/// Місткість арени, якої вистачає всім операціям крейта.
/// 48 КіБ із них — кільцю секретних чатів: під час заміни їх у пам'яті два по 16 КіБ.
pub const ARENA_CAPACITY: usize = (256 + 48) * 1024;

#[cfg(test)]
#[global_allocator]
static ALLOC: kg_secmem::ZeroizingAlloc = kg_secmem::ZeroizingAlloc::system();
