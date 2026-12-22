//! Ядро наживо: справжній бінарник, справжні процеси, контейнер 1 ГіБ на диску. Замість UI —
//! заглушка `kilogram-ui-stub`, якій тест каже, що робити.
//!
//! `cargo test -p kg-core --features dev --test live`. Мітка й пароль після блокування не мусять
//! знайтись ні в пам'яті ядра, ні у файлах (`PIPELINE.md`, «Перевірка безпеки»). Пам'ять читає
//! предок через `/proc/<pid>/mem`, тож sudo не треба. `KG_CYCLES=100` — ще й стільки циклів
//! «вхід, нотатка, блокування» (спайк S8).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout
)]

#[cfg(target_os = "linux")]
#[path = "live/linux.rs"]
mod linux;

#[cfg(target_os = "linux")]
fn main() {
    linux::main();
}

#[cfg(not(target_os = "linux"))]
fn main() {}
