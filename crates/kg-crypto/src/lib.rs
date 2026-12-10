//! Криптографія Kilogram (ARCHITECTURE.md §4–5): Argon2id, HKDF-SHA256, ChaCha20-Poly1305,
//! доповнення Padmé і формат медіафайла v1. Заголовок зі слотами й `keyring.bin` — PR 3b.
//!
//! Крейт не зберігає секретів. Ключі приходять і йдуть буферами викликача (`&[u8; 32]`,
//! `&mut [u8; 32]`), а той тримає їх в арені `kg-secmem` (інваріант 3). Тимчасові копії тут
//! стираються: робоча пам'ять Argon2id — у `Drop`; стан шифрів і хешів — фічею `zeroize`
//! залежностей; PRK, T(i) і блоки ключа HMAC — власним HKDF (`hkdf.rs`), бо крейти `hmac` і
//! `hkdf` їх не стирають. Кадри бібліотек на стеку накриває стирання стека після кожного
//! виклику — оцінка, а не гарантія (`AUDIT.md` S8).
//!
//! Крейт розбирає недовірені байти: медіафайли, у PR 3b — заголовок і keyring. Тому індексація,
//! арифметика без перевірки й звужувальні `as` тут заборонені лінтом (`AUDIT.md` D21,
//! інваріант 10): розбір іде через `get`, `split_*_checked` і `checked_*`.
#![forbid(unsafe_code)]
#![deny(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

mod entropy;
mod error;
mod hkdf;
mod kdf;
mod media;
mod padme;
mod stack;
#[cfg(test)]
mod testutil;

pub use entropy::{Entropy, OsEntropy};
pub use error::CryptoError;
pub use kdf::{
    ANDROID_TARGET, Argon2Params, CalibrationTarget, DESKTOP_TARGET, MAX_M_KIB, MAX_P,
    MAX_PASSWORD_LEN, MAX_T, MAX_WORK, MIN_M_KIB, MIN_M_KIB_ONE_PASS, SALT_LEN, calibrate,
    calibrate_with, derive_password_hash,
};
pub use media::{
    CHUNK_LEN, MAX_MEDIA_LEN, MEDIA_SALT_LEN, MediaLayout, MediaReader, MediaWriter,
    SEALED_CHUNK_LEN, TAG_LEN, first_sealed_len, open_media,
};
pub use padme::padme;

/// Довжина симетричних ключів і хешу пароля.
pub const KEY_LEN: usize = 32;

/// Мітки `info` HKDF. Мітка — частина формату: її зміна робить нечитними всі дані, тому значення
/// заморожені тестом, а нова версія формату — нова мітка, а не правка старої.
pub mod label {
    /// Ключ чанків медіафайла v1 (ARCHITECTURE.md §5).
    pub const MEDIA: &[u8] = b"kg/media/v1";
}
