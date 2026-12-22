//! Перші кроки дочірнього процесу ядра (`AUDIT.md` D30). Runner Flutter робить те саме на C++.

use std::fmt;
use std::os::fd::{FromRawFd, OwnedFd};

use rustix::net::SocketType;
use rustix::net::sockopt::{socket_peercred, socket_type};
use rustix::process::{getppid, getuid};

use crate::harden::status_field;
use crate::{HardenError, IPC_FD_ENV, harden_process, is_traced};

/// Чому процес не може бути дочірнім процесом ядра.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum EnterError {
    /// Загартування не вдалося.
    Harden(HardenError),
    /// Процес уже трасують: `ptrace` міг встигнути між `execve` і загартуванням.
    Traced,
    /// `KG_IPC_FD` немає або це не дескриптор сокета: запущено не ядром.
    NoCore,
    /// Сокет створив не батьківський процес цього користувача.
    WrongPeer,
}

impl fmt::Display for EnterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Harden(e) => e.fmt(f),
            Self::Traced => f.write_str("the process is being traced"),
            Self::NoCore => f.write_str("not started by the core process"),
            Self::WrongPeer => f.write_str("the ipc socket does not belong to the parent process"),
        }
    }
}

impl std::error::Error for EnterError {}

/// Загартовує процес і забирає канал до ядра. Кликати першим рядком `main`: змінна середовища
/// прибирається, і вдруге виклик поверне [`EnterError::NoCore`].
///
/// # Errors
/// [`EnterError`]: далі працювати не можна.
pub fn enter_child() -> Result<OwnedFd, EnterError> {
    harden_process().map_err(EnterError::Harden)?;
    if is_traced() {
        return Err(EnterError::Traced);
    }
    let number = std::env::var(IPC_FD_ENV).map_err(|_| EnterError::NoCore)?;
    let number: i32 = number.parse().map_err(|_| EnterError::NoCore)?;
    if status_field("Threads:").as_deref() != Some("1") {
        return Err(EnterError::NoCore);
    }
    // SAFETY: рядком вище перевірено, що потік у процесі один: середовища ніхто не читає.
    unsafe { std::env::remove_var(IPC_FD_ENV) };
    // SAFETY: дескриптор успадкований для нас: номер назвав той, хто запустив процес, а змінну вже
    // прибрано, тож удруге власника не буде.
    unsafe { claim_core_socket(number) }
}

/// Забирає канал до ядра за номером дескриптора: для процесу, у якого змінну й загартування вже
/// зробив хтось інший (runner Flutter на C++).
///
/// # Safety
/// Дескриптор `number`, якщо відкритий, більше ніхто в процесі не вважає своїм і не забирав.
///
/// # Errors
/// [`EnterError::NoCore`], [`EnterError::WrongPeer`].
pub unsafe fn claim_core_socket(number: i32) -> Result<OwnedFd, EnterError> {
    if number <= 2 {
        return Err(EnterError::NoCore);
    }
    // SAFETY: `F_SETFD` на будь-якому номері лише міняє прапорець або повертає `EBADF`.
    if unsafe { libc::fcntl(number, libc::F_SETFD, libc::FD_CLOEXEC) } == -1 {
        return Err(EnterError::NoCore);
    }
    // SAFETY: рядком вище перевірено, що дескриптор відкритий, а єдиного власника обіцяє викликач.
    let fd = unsafe { OwnedFd::from_raw_fd(number) };
    if socket_type(&fd) != Ok(SocketType::STREAM) {
        return Err(EnterError::NoCore);
    }
    // На `socketpair` це облікові дані творця пари — ядра (`AUDIT.md` P3).
    let peer = socket_peercred(&fd).map_err(|_| EnterError::NoCore)?;
    if peer.uid != getuid() || Some(peer.pid) != getppid() {
        return Err(EnterError::WrongPeer);
    }
    Ok(fd)
}
