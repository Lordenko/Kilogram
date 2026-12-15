//! Сховище ядра Kilogram (ARCHITECTURE.md §3, §5): база SQLCipher, її міграції й простори імен.
//!
//! - [`Database::create`] і [`Database::open`] створюють і відкривають базу ключем `K_db` з арени `kg-secmem`: сирий ключ без KDF,
//!   прагми з `ARCHITECTURE.md` §5, без `-shm` і тимчасових файлів; [`Database::close_for_lock`]
//!   зливає й прибирає `-wal` і закриває базу (інваріанти 1, 3).
//! - [`check_build`] звіряє, з чим зібрано SQLCipher: прапорці `LIBSQLITE3_FLAGS` діють лише зі
//!   збіркою через `.cargo/config.toml`, тож без них база не відкривається зовсім, а не
//!   працює тихо з прапорцями за замовчуванням (`AUDIT.md` S21).
//!
//! - [`Database::namespace`] — простір імен (налаштування, дизайни, плагін) ключем із keyring:
//!   рядок на ім'я, ім'я — лише тегом, значення — блобом `kg-crypto` (`AUDIT.md` S28).
//! - [`Container`] — рушій контейнера (`ARCHITECTURE.md` §5): бази, журнали й медіа всіх профілів
//!   в одному файлі фіксованого розміру. База перейде на нього в PR 6c.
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
mod container;
mod db;
mod error;
mod migrate;
mod ns;

pub use build::{CIPHER_VERSION, OPENSSL_VERSION, check_build};
pub use container::{Container, Device, DeviceError, DeviceOp, Object, VolumeId};
pub use db::{CloseError, Database};
pub use error::{BuildCheck, ContainerError, StoreError};
pub use migrate::Migration;
pub use ns::{NsStore, NsUsage, NsValue};

// Тести — з тим самим алокатором, що й ядро: звільнене стирається, і канарка в пам'яті
// (`db::tests::memory_canary`) бачить те, що лишилось би в ядрі.
#[cfg(test)]
#[global_allocator]
static ALLOC: kg_secmem::ZeroizingAlloc = kg_secmem::ZeroizingAlloc::system();
