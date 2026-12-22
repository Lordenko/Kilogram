//! Процес ядра (`ARCHITECTURE.md` §2, §3; інваріанти 3, 4 і 17).
//!
//! - `process` — старт: загартування, чисте середовище, арена, каталог даних; кінець: вихід або
//!   свіжий образ.
//! - `daemon` — головний потік: чекає на сигнали, UI і сховище, виконує дії
//!   [`kg_vault::Machine`]. Ніколи не блокується надовго.
//! - `account` — акаунт Telegram у базі профілю.
//! - `chats` — чати очима UI: що показати з бази і що спитати в сервера.
//! - `dialog` — вибір файла людиною: окремий процес без ключів, що просить портал.
//! - `keeper` — потік сховища: Argon2id, контейнер, база.
//! - `net` — потік мережі: вхід у Telegram і з'єднання, зокрема заблокованого ядра.
//! - `outside` — потік файлів людини: читає вибране, пише збережене.
//! - `phone` — процеси дзвінка: рушій, звук, камера.
//! - `ui` — UI-процес і канал до нього.
#![forbid(unsafe_code)]
#![deny(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

#[cfg(target_os = "linux")]
mod account;
#[cfg(target_os = "linux")]
mod call;
#[cfg(target_os = "linux")]
mod chats;
#[cfg(target_os = "linux")]
mod daemon;
#[cfg(target_os = "linux")]
mod dialog;
#[cfg(target_os = "linux")]
mod files;
#[cfg(target_os = "linux")]
mod keeper;
#[cfg(target_os = "linux")]
mod mailbox;
#[cfg(target_os = "linux")]
mod net;
#[cfg(target_os = "linux")]
mod outside;
#[cfg(target_os = "linux")]
mod pace;
#[cfg(target_os = "linux")]
mod phone;
#[cfg(target_os = "linux")]
mod process;
#[cfg(target_os = "linux")]
mod shelf;
#[cfg(target_os = "linux")]
mod ui;
#[cfg(target_os = "linux")]
mod watch;

#[cfg(all(target_os = "linux", feature = "dev"))]
pub use dialog::Trial;
#[cfg(all(target_os = "linux", feature = "dev"))]
pub use phone::{CallTrial, TrialHeard};
#[cfg(target_os = "linux")]
pub use process::run;

/// На цій платформі процесу ядра ще немає: Android — фаза 4, Windows — фаза 5.
#[cfg(not(target_os = "linux"))]
pub fn run() -> std::process::ExitCode {
    std::process::ExitCode::FAILURE
}
