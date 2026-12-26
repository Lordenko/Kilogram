//! Процес ядра (`ARCHITECTURE.md` §2, §3; інваріанти 3, 4 і 17).
//!
//! - `process` — старт: загартування, чисте середовище, арена, каталог даних; кінець: вихід або
//!   свіжий образ.
//! - `daemon` — головний потік: чекає на сигнали, UI і сховище, виконує дії
//!   [`kg_vault::Machine`]. Ніколи не блокується надовго.
//! - `account` — акаунт Telegram у базі профілю.
//! - `chats` — чати очима UI: що показати з бази і що спитати в сервера.
//! - `designs` — дизайн профілю: вибраний, проба й повернення.
//! - `dialog` — вибір файла людиною: окремий процес без ключів, що просить портал; `scheme` — такий
//!   самий, що питає в порталу тему системи.
//! - `keeper` — потік сховища: Argon2id, контейнер, база.
//! - `keys` — медіаклавіші: потік, який говорить із сесійною шиною.
//! - `net` — потік мережі: вхід у Telegram і з'єднання, зокрема заблокованого ядра.
//! - `outside` — потік файлів людини: читає вибране, пише збережене.
//! - `phone` — процеси дзвінка: рушій, звук, камера.
//! - `system` — налаштування профілю: проксі й сповіщення.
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
mod bell;
#[cfg(target_os = "linux")]
mod call;
#[cfg(target_os = "linux")]
mod chats;
#[cfg(target_os = "linux")]
mod daemon;
#[cfg(target_os = "linux")]
mod designs;
#[cfg(target_os = "linux")]
mod dialog;
#[cfg(target_os = "linux")]
mod files;
#[cfg(target_os = "linux")]
mod guard;
#[cfg(target_os = "linux")]
mod keeper;
#[cfg(target_os = "linux")]
mod keys;
#[cfg(target_os = "linux")]
mod mailbox;
#[cfg(target_os = "linux")]
mod net;
#[cfg(target_os = "linux")]
mod outside;
#[cfg(target_os = "linux")]
mod pace;
#[cfg(target_os = "linux")]
mod parcel;
#[cfg(target_os = "linux")]
mod phone;
#[cfg(target_os = "linux")]
mod player;
#[cfg(target_os = "linux")]
mod process;
#[cfg(target_os = "linux")]
mod raise;
#[cfg(target_os = "linux")]
mod scheme;
#[cfg(target_os = "linux")]
mod seat;
#[cfg(target_os = "linux")]
mod secret;
#[cfg(target_os = "linux")]
mod shelf;
#[cfg(target_os = "linux")]
mod system;
#[cfg(target_os = "linux")]
mod tongue;
#[cfg(target_os = "linux")]
mod ui;
#[cfg(target_os = "linux")]
mod watch;
#[cfg(target_os = "linux")]
mod window;

#[cfg(all(target_os = "linux", feature = "dev"))]
pub use dialog::Trial;
#[cfg(all(target_os = "linux", feature = "dev"))]
pub use phone::{CallTrial, TrialHeard};
#[cfg(target_os = "linux")]
pub use process::run;

/// Арена для тесту. Тести йдуть паралельно, а заблокованої пам'яті на процес — 8 МіБ: немає — інший
/// її ось-ось віддасть (`AUDIT.md` W22, W24).
#[cfg(test)]
#[cfg(target_os = "linux")]
pub(crate) fn test_arena(capacity: usize) -> kg_secmem::Arena {
    let mut tries = 0_u32;
    loop {
        match kg_secmem::Arena::new(capacity) {
            Ok(arena) => return arena,
            Err(error) if tries == 600 => panic!("{error}"),
            Err(_) => tries = tries.saturating_add(1),
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// На цій платформі процесу ядра ще немає: Android — фаза 10, Windows — фаза 11.
#[cfg(not(target_os = "linux"))]
pub fn run() -> std::process::ExitCode {
    std::process::ExitCode::FAILURE
}
