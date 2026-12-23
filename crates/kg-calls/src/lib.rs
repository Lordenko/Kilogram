//! Дзвінки один на один (<https://core.telegram.org/api/calls>).
//!
//! - [`machine`] — що робити з подіями сервера, людини й рушія: скінченний автомат без
//!   вводу-виводу. Запити шле `kg-core`, рушій запускає теж він;
//! - [`engine`] — кадри процесу рушія `kilogram-call` (`third_party/calls/host/main.cpp`).
//!
//! Ключ дзвінка знає лише рушій: автомат віддає його разом із проханням запустити й більше не має.
#![forbid(unsafe_code)]
#![deny(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

pub mod engine;
pub mod machine;

/// Версії протоколу рушія, від бажаної до найстарішої: з перетину списків обирає сервер. 11.0.0 —
/// та, якою дзвонять офіційні клієнти; звіряє з рушієм `third_party/calls/test`.
pub const VERSIONS: [&str; 7] = [
    "11.0.0", "13.0.0", "12.0.0", "10.0.0", "9.0.0", "8.0.0", "7.0.0",
];
