//! Заглушка ядра для прототипу екрана чату: ні мережі, ні сховища, лише дані тієї форми й ваги, що
//! прийде з ядра. Заміри й висновок — `docs/research/ui.md` §8.
//!
//! - `api` — усе, що бачить Dart. Змінив — `flutter_rust_bridge_codegen generate` з `prototypes/chat/`.
//! - `history` — генератор.
//! - `frb_generated` — згенероване, руками не правиться.
// `cfg(frb_expand)` приходить із макроса `#[frb]`.
#![allow(unexpected_cfgs)]

pub mod api;
#[allow(
    unsafe_code,
    clippy::unwrap_used,
    clippy::unimplemented,
    clippy::undocumented_unsafe_blocks
)]
mod frb_generated;
mod history;
