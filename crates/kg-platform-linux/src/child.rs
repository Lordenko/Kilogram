//! Перші кроки дочірнього процесу ядра (`AUDIT.md` D30). Runner Flutter робить те саме на C++.

use std::fmt;
use std::os::fd::{FromRawFd, OwnedFd};

use rustix::net::SocketType;
use rustix::net::sockopt::{socket_peercred, socket_type};
use rustix::process::{getpid, getppid, getuid};

use crate::harden::status_field;
use crate::{Child, HardenError, IPC_FD_ENV, harden_process, is_traced};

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
    enter_child_with([]).map(|(core, [])| core)
}

/// Те саме, але з дескрипторами, які ядро віддало поіменно ([`crate::ChildCommand::give`]); `None` —
/// такого не дало.
///
/// # Errors
/// Як у [`enter_child`].
pub fn enter_child_with<const N: usize>(
    names: [&str; N],
) -> Result<(OwnedFd, [Option<OwnedFd>; N]), EnterError> {
    harden_process().map_err(EnterError::Harden)?;
    if is_traced() {
        return Err(EnterError::Traced);
    }
    let number = std::env::var(IPC_FD_ENV).map_err(|_| EnterError::NoCore)?;
    let number: i32 = number.parse().map_err(|_| EnterError::NoCore)?;
    let mut taken = vec![number];
    let given = names.map(|name| {
        let number = std::env::var(name).ok()?.parse().ok()?;
        // Один номер двічі — два власники одного дескриптора.
        let fresh = number > 2 && !taken.contains(&number);
        taken.push(number);
        fresh.then_some(number)
    });
    if status_field("Threads:").as_deref() != Some("1") {
        return Err(EnterError::NoCore);
    }
    // SAFETY: рядком вище перевірено, що потік у процесі один: середовища ніхто не читає.
    unsafe { std::env::remove_var(IPC_FD_ENV) };
    for name in names {
        // SAFETY: те саме.
        unsafe { std::env::remove_var(name) };
    }
    // SAFETY: дескриптор успадкований для нас: номер назвав той, хто запустив процес, а змінну вже
    // прибрано, тож удруге власника не буде.
    let core = unsafe { claim_core_socket(number) }?;
    // Лише тепер відомо, що номери назвало ядро.
    let given = given.map(|number| {
        let number = number?;
        // SAFETY: `F_SETFD` на будь-якому номері лише міняє прапорець або повертає `EBADF`.
        let open = unsafe { libc::fcntl(number, libc::F_SETFD, libc::FD_CLOEXEC) } != -1;
        // SAFETY: дескриптор відкритий і успадкований для нас, змінну прибрано, а повтори номерів
        // відкинуто вище: власник один.
        open.then(|| unsafe { OwnedFd::from_raw_fd(number) })
    });
    Ok((core, given))
}

/// Канал і процес, які лишив собі попередній образ цього ж процесу ([`crate::reexec`]). Канал мусить
/// бути створений цим процесом, а процес — бути його дитиною; ні — `None`. Це проти чужого
/// значення в `name`, а не проти того, хто нас запустив: `execve` зберігає pid і дітей, тож він міг
/// би підготувати й те, й інше — але він міг би підмінити й сам композитор. Кликати до першого
/// потоку: змінна прибирається.
#[must_use]
pub fn inherited(name: &str) -> Option<(OwnedFd, Child)> {
    let value = std::env::var(name).ok()?;
    if status_field("Threads:").as_deref() != Some("1") {
        return None;
    }
    // SAFETY: рядком вище перевірено, що потік у процесі один: середовища ніхто не читає.
    unsafe { std::env::remove_var(name) };
    let (number, pid) = value.split_once(' ')?;
    // SAFETY: номер назвав попередній образ, який лишив відкритим саме цей дескриптор; змінну вже
    // прибрано, а інших дескрипторів, крім stdio, на старті процесу ніхто ще не відкривав.
    let fd = unsafe { claim_socket(number.parse().ok()?) }.ok()?;
    let peer = socket_peercred(&fd).ok()?;
    let ours = peer.uid == getuid() && peer.pid == getpid();
    let child = Child::inherit(pid.parse().ok()?).ok()?;
    ours.then_some((fd, child))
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
    // SAFETY: ту саму обіцянку дає викликач.
    let fd = unsafe { claim_socket(number) }?;
    // На `socketpair` це облікові дані творця пари — ядра (`AUDIT.md` P3).
    let peer = socket_peercred(&fd).map_err(|_| EnterError::NoCore)?;
    if peer.uid != getuid() || Some(peer.pid) != getppid() {
        return Err(EnterError::WrongPeer);
    }
    Ok(fd)
}

/// # Safety
/// Як у [`claim_core_socket`].
unsafe fn claim_socket(number: i32) -> Result<OwnedFd, EnterError> {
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
    Ok(fd)
}
