//! Платформний шар Kilogram для Linux (`ARCHITECTURE.md` §3, §11).
//!
//! - [`harden_process`] — перші рядки `main` ядра: без core dump і без чужого `ptrace`
//!   (інваріант 3).
//! - [`DataDir`] — каталог даних XDG: `0700`, власник — ми, без symlink, один екземпляр; його
//!   файли — атомарна заміна малих із затиранням старого заголовка ([`Replaced`]) і контейнер
//!   ([`NewContainer`], [`Overwrite`]).
//! - [`boot_time`] — час від завантаження для затримки спроб пароля.
//! - [`install_status`] — чи може користувач без прав адміністратора підмінити бінарники
//!   (інваріант 12; рішення власника 10/12/2026 — статус-попередження, а не відмова).
//! - [`ipc_pair`] і [`ChildCommand`] — канал до UI-процесу й запуск UI: білий список
//!   змінних середовища, лише один успадкований дескриптор, смерть разом із ядром
//!   (інваріант 17). [`enter_child`] — перше, що робить дочірній процес на Rust; [`Sandbox`] —
//!   чого йому не дає саме ядро ОС.
//! - [`ScreenLockMonitor`] — блокування екрана від композитора; [`SleepWatch`] — сон за
//!   розбіжністю годинників; [`send_panic`] — паніка ядру, що працює;
//!   [`send_show`] — показати його вікно.
//! - [`Signals`] — сигнали завершення й паніки через дескриптор; [`reexec`] — свіжий образ того самого
//!   процесу.
//! - [`LogindMonitor`] — блокування сесії й сон від logind (інваріант 4) через власний
//!   клієнт D-Bus ([`dbus`]).
//! - [`FileDialog`] — вибір файла через портал робочого столу: шлях називає людина, а не UI.
//! - [`hyprland`] — на якому столі наше вікно і як повернути його туди.
//! - [`Notifier`] — системні сповіщення: показати, закрити й прибрати з історії.
//! - [`dns`] — запит і відповідь DNS: `getaddrinfo` у процес із ключами не пускаємо.
//! - [`TpmCells`] — комірки TPM, які чип забуває: ключі секретних чатів (інваріант 16б).
//! - [`call_engine_filter`] — фільтр syscalls для рушія дзвінків (лише x86-64).
//! - [`new_ring`], [`RingWriter`], [`RingReader`] — звук і кадри дзвінка в спільній пам'яті.
//! - [`Camera`] — кадри камери через V4L2.
//! - [`decode`], [`speaker`], [`microphone`] — голосові й відеостікери: FFmpeg у пісочниці й `pw-cat`.
//! - [`TpmKey`] — перець для пароля, який рахує TPM (`AUDIT.md` D17).
//!
//! `unsafe` тут дозволено (CLAUDE.md, «Стиль»), але лише в модулях `spawn`, `sandbox`, `child`,
//! `signals`, `ring` і `camera`: `pre_exec`, успадкований дескриптор, спільна пам'ять, буфери
//! драйвера й виклики `libc`, яких немає в `rustix`. Кожен блок — з
//! `// SAFETY:`, по одній операції.
//! Решта модулів — на безпечному API `rustix`.
//!
//! Поза Linux крейт порожній: workspace збирається й на Windows.

#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
mod camera;
#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
mod child;
#[cfg(target_os = "linux")]
mod clock;
#[cfg(target_os = "linux")]
mod container;
#[cfg(target_os = "linux")]
mod datadir;
/// Кодек і з'єднання D-Bus. Публічний, щоб ціль фазингу `dbus_message` бачила розбір;
/// ядру потрібні лише [`LogindMonitor`], [`FileDialog`] і [`Notifier`].
#[cfg(target_os = "linux")]
pub mod dbus;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod decoder;
/// Адреса сервера проксі за іменем. Надсилає й чекає потік мережі ядра.
#[cfg(target_os = "linux")]
pub mod dns;
#[cfg(target_os = "linux")]
mod exec;
#[cfg(target_os = "linux")]
mod harden;
#[cfg(target_os = "linux")]
pub mod hyprland;
#[cfg(target_os = "linux")]
mod install;
#[cfg(target_os = "linux")]
mod ipc;
#[cfg(target_os = "linux")]
mod logind;
#[cfg(target_os = "linux")]
mod media_keys;
#[cfg(target_os = "linux")]
mod notify;
#[cfg(target_os = "linux")]
mod panic;
#[cfg(target_os = "linux")]
mod portal;
#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
mod ring;
#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
mod sandbox;
#[cfg(target_os = "linux")]
mod scheme;
#[cfg(target_os = "linux")]
mod screenlock;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod seccomp;
#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
mod signals;
#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
mod spawn;
#[cfg(target_os = "linux")]
mod tape;
#[cfg(target_os = "linux")]
mod tpm;
#[cfg(target_os = "linux")]
mod window;

#[cfg(target_os = "linux")]
pub use camera::{Camera, CameraError};
#[cfg(target_os = "linux")]
pub use child::{EnterError, claim_core_socket, enter_child, enter_child_with, inherited};
#[cfg(target_os = "linux")]
pub use clock::{SleepWatch, boot_time};
#[cfg(target_os = "linux")]
pub use container::{NewContainer, Overwrite};
#[cfg(target_os = "linux")]
pub use datadir::{Ancestors, DataDir, DataDirError, Replaced, SmallFile};
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub use decoder::{
    Decode, ROUND_SIDE, SongSort, channel, decode, feed, has_bytes, microphone, offer, speaker,
    stereo, take,
};
#[cfg(target_os = "linux")]
pub use exec::reexec;
#[cfg(target_os = "linux")]
pub use harden::{HardenError, harden_process, is_traced};
#[cfg(target_os = "linux")]
pub use install::{InstallStatus, bundle_install_status, install_status, path_install_status};
#[cfg(target_os = "linux")]
pub use ipc::{GivenReader, ipc_pair, send_with};
#[cfg(target_os = "linux")]
pub use logind::{LogindError, LogindMonitor, SYSTEM_BUS};
#[cfg(target_os = "linux")]
pub use media_keys::{MEDIA_NAME, MediaKey, MediaKeys, MediaKeysError, MediaState};
#[cfg(target_os = "linux")]
pub use notify::{Note, NoteEvent, Notifier, NotifyError, safe_title};
#[cfg(target_os = "linux")]
pub use panic::{send_panic, send_show};
#[cfg(target_os = "linux")]
pub use portal::{
    FileChoice, FileDialog, FileRequest, PortalError, answer as portal_answer, safe_file_name,
    session_bus,
};
#[cfg(target_os = "linux")]
pub use ring::{
    Picture, RingError, RingKind, RingReader, RingWriter, SOUND_RATE, SOUND_SLOT, new_ring,
};
#[cfg(target_os = "linux")]
pub use sandbox::{FULL_SANDBOX_ABI, Sandbox, landlock_abi, pipewire_socket, wayland_socket};
#[cfg(target_os = "linux")]
pub use scheme::SchemeWatch;
#[cfg(target_os = "linux")]
pub use screenlock::{ScreenLockError, ScreenLockMonitor, parse_events};
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub use seccomp::{FilterError, call_engine_filter};
#[cfg(target_os = "linux")]
pub use signals::{Notice, Signals};
#[cfg(target_os = "linux")]
pub use spawn::{
    Child, ChildCommand, IPC_FD_ENV, Output, SpawnError, UI_ENV_ALLOWED, WAYLAND_FD_ENV,
    ui_environment,
};
#[cfg(target_os = "linux")]
pub use tape::{TAPE_RATE, TAPE_SOUND, tape_frame, tape_head, tape_sound};
#[cfg(target_os = "linux")]
pub use tpm::key::{TpmKey, handles, hmac_data, permanent, primary_handle};
#[cfg(target_os = "linux")]
pub use tpm::{Mark, NvPublic, TpmCells, TpmError, answer_body, nv_data, nv_public};

#[cfg(target_os = "linux")]
#[doc(hidden)]
pub use window::window_talk;
#[cfg(target_os = "linux")]
pub use window::{Color, WindowLink, WindowLost, WindowNews, hold_window};

/// Код помилки ОС без подробиць: номер `errno` у журналі не описує ні пристрою, ні
/// користувача, а шлях описав би (інваріант 8).
#[cfg(target_os = "linux")]
fn os_code(e: rustix::io::Errno) -> i32 {
    e.raw_os_error()
}
