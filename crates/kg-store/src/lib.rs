//! Сховище ядра Kilogram (ARCHITECTURE.md §3, §5): база SQLCipher, її міграції й простори імен.
//!
//! - [`Container`] — рушій контейнера (`ARCHITECTURE.md` §5): бази, журнали й медіа всіх профілів
//!   в одному файлі фіксованого розміру.
//! - [`Session`] — розблокована смуга: [`Session::open_database`] відкриває базу тома ключем
//!   `K_db` з арени через `kg-vfs`; [`Database::close_for_lock`] зливає журнал і закриває її
//!   (інваріанти 1, 3).
//! - [`check_build`] звіряє, з чим зібрано SQLCipher: прапорці `LIBSQLITE3_FLAGS` діють лише зі
//!   збіркою через `.cargo/config.toml`, тож без них база не відкривається зовсім, а не
//!   працює тихо з прапорцями за замовчуванням (`AUDIT.md` S21).
//!
//! - [`Database::namespace`] — простір імен (налаштування, дизайни, плагін) ключем із keyring:
//!   рядок на ім'я, ім'я — лише тегом, значення — блобом `kg-crypto` (`AUDIT.md` S28).
//! - [`Database::chats`] — чати акаунта Telegram: список, історія, черга надсилання, `pts`.
//! - [`Ring`] — ключі, які вміють забутись: ними запечатано вміст секретних чатів (інваріант 16).
//! - [`Database::create_media`], [`Database::media`] — медіа: рядок бази й блоки контейнера.
//! - [`Slit`] — вхідна скринька: сюди заблоковане ядро кладе листи секретних чатів.
//!
//! Помилки не несуть рядків: текст SQL і повідомлення SQLite не виходять за крейт (інваріант 8).
#![forbid(unsafe_code)]
#![deny(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

mod build;
pub mod chats;
mod container;
mod db;
mod error;
mod inbox;
mod media;
mod migrate;
mod ns;
mod ring;
mod session;

pub use build::{CIPHER_VERSION, OPENSSL_VERSION, check_build};
pub use container::{Container, Device, DeviceError, DeviceOp, FileDevice, Object, VolumeId};
pub use db::{CloseError, Database, Opening};
pub use error::{BuildCheck, ContainerError, StoreError};
pub use inbox::{INBOX_BLOCKS, Letter, Slit};
pub use media::{Lock, MediaFile, MediaId, MediaUpload};
pub use ns::{NsStore, NsUsage, NsValue};
pub use ring::{Ring, RingKey, RingOpened, RingState};
pub use session::Session;

// Тести — з тим самим алокатором, що й ядро: звільнене стирається, і канарка в пам'яті
// (`db::tests::memory_canary`) бачить те, що лишилось би в ядрі.
#[cfg(test)]
#[global_allocator]
static ALLOC: kg_secmem::ZeroizingAlloc = kg_secmem::ZeroizingAlloc::system();
