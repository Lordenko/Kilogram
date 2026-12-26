//! Формат дизайну (`ARCHITECTURE.md` §9.2): JSON від нейронки чи людини стає перевіреним дизайном
//! або списком помилок із місцем кожної.
//!
//! **Дизайн — недовірені дані** (інваріанти 10 і 14). Розбирає їх UI-процес, де ключів немає; а
//! назвати дизайн може лише те, що є в `words`: ні адрес, ні своїх текстів, ні дій поза переліком.
//! Обов'язкове — позначку секретного чату, scam, попередження, поле вводу — він переставляє, але не
//! ховає: це доводить `check`, а не обіцяє набір для нейронки.
#![forbid(unsafe_code)]
#![deny(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

mod adapt;
mod base64;
mod check;
mod color;
mod dart;
mod design;
mod dress;
mod encode;
mod json;
mod kit;
mod lock;
mod near;
mod problem;
mod schema;
pub mod words;

pub use color::Color;
pub use dart::dart;
pub use design::{BUILT_IN, Design, Image, read, standard};
pub use dress::{Back, dress};
pub use encode::{NONE, encode};
pub use kit::{EXAMPLES, WISH_MAX, extract, kit, prompt, retry};
pub use lock::{LOCK_LEN, lock_colors, lock_design};
pub use problem::Problem;
pub use schema::schema;

/// Байтів у файлі без зображень.
pub const TEXT_MAX: usize = 256 << 10;
/// Байтів у файлі разом: зображення лежать у ньому як base64.
pub const FILE_MAX: usize = 1000 << 10;
