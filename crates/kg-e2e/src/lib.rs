//! Наскрізне шифрування Telegram: те, чого сервер знати не повинен
//! (<https://core.telegram.org/api/end-to-end>).
//!
//! - [`dh`] — спільний ключ двох людей: його беруть і дзвінки, і секретні чати;
//! - [`chat`] — секретний чат: шифр, номери повідомлень, зміна ключів;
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
pub mod chat;
pub mod dh;
mod tl;

// Згенерований код шукає їх у корені крейта.
pub(crate) use grammers_tl_types::{Deserializable, Identifiable, Serializable, deserialize};
pub(crate) use tl::{enums, types};

pub use dh::{E2eError, Group, Secret, SharedKey};
