//! Наскрізне шифрування Telegram: те, чого сервер знати не повинен
//! (<https://core.telegram.org/api/end-to-end>).
//!
//! - [`dh`] — спільний ключ двох людей: його беруть і дзвінки, і секретні чати;
//! - [`call`] — ключ одного дзвінка й чотири емодзі, якими його звіряють голосом.
//!
//! Сервер тут — суперник: кожне його число перевіряється, а помилка означає «далі не йти», а не
//! «спробувати інакше». Ні мережі, ні сховища крейт не знає. Секрети — в арені `kg-secmem`
//! (інваріант 3).
#![forbid(unsafe_code)]
#![deny(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

pub mod call;
pub mod dh;

pub use dh::{E2eError, Group, Secret, SharedKey};
