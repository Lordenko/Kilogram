//! Міст між ядром і Flutter (`ARCHITECTURE.md` §2; інваріанти 10 і 17). Живе в UI-процесі, тож
//! ключів і сховища тут немає: лише канал до ядра, який дав runner, і DTO показу.
//!
//! - `api` — усе, що бачить Dart. Змінив — `flutter_rust_bridge_codegen generate` з `app/`.
//! - `marks` — оформлення тексту, `talk` — теми, папки, чернетки й пошук: так само в типи Dart
//!   (`api::talk`);
//! - `duty` — реакції, опитування, відкладене, реклама, картки, боти й посилання (`api::duty`);
//! - `panel` — стікери, GIF, емодзі й перетягнуте (`api::panel`);
//! - `reach` — кнопки ботів, картки, підказки, «Збережене» й запрошення (`api::reach`);
//! - `client` — канал: читає потік, пише команди;
//! - `chats` — чати з типів `kg_ipc` у типи Dart;
//! - `guard` — екран безпеки: паролі й пристрої, так само;
//! - `pictures` — картинки: зі шматків у пікселі, окремим потоком;
//! - `designs` — перевірка дизайну і його зображення пікселями;
//! - `scene` — вигляд чату, люди в мережі й рух, так само (`api::scene`);
//! - `films` — відео: годинник і кадри;
//! - `once` — кадр одноразового фото;
//! - `moving` — рухомі стікери: кадри за годинником, `play` — голосові й запис у типи Dart;
//! - `calls` — дзвінок із типів `kg_ipc` у типи Dart, `screens` — його кадри;
//! - `textures` — кадри фото, дзвінка й стікерів для runner, повз Dart.
//! - `frb_generated` — згенероване, руками не правиться.
// `cfg(frb_expand)` приходить із макроса `#[frb]`.
#![allow(unexpected_cfgs)]

/// Команда з паролем проходить через купу мосту, а процес екрана блокування живе й після хибного
/// пароля. Купи Dart це не стосується: її закриває лише вбивство процесу.
#[global_allocator]
static ALLOC: kg_secmem::ZeroizingAlloc = kg_secmem::ZeroizingAlloc::system();

#[cfg(target_os = "linux")]
mod acts;
pub mod api;
#[cfg(target_os = "linux")]
mod calls;
#[cfg(target_os = "linux")]
mod chats;
#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
mod client;
#[cfg(target_os = "linux")]
mod designs;
#[cfg(target_os = "linux")]
mod duty;
#[cfg(target_os = "linux")]
mod films;
#[allow(
    unsafe_code,
    clippy::unwrap_used,
    clippy::unimplemented,
    clippy::undocumented_unsafe_blocks
)]
mod frb_generated;
#[cfg(target_os = "linux")]
mod guard;
mod marks;
#[cfg(target_os = "linux")]
mod moving;
#[cfg(target_os = "linux")]
mod once;
#[cfg(target_os = "linux")]
mod panel;
#[cfg(target_os = "linux")]
mod pictures;
#[cfg(target_os = "linux")]
mod play;
#[cfg(target_os = "linux")]
mod reach;
#[cfg(target_os = "linux")]
mod scene;
#[cfg(target_os = "linux")]
mod screens;
#[cfg(target_os = "linux")]
mod studio;
#[cfg(target_os = "linux")]
mod system;
#[cfg(target_os = "linux")]
mod talk;
#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
mod textures;
#[cfg(target_os = "linux")]
mod warm;
