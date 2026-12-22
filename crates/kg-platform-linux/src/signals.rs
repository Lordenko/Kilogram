//! Сигнали ядра через дескриптор: обробник сигналу не міг би ні закрити базу, ні стерти ключів.

use std::io;
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, BorrowedFd, FromRawFd, OwnedFd};

use rustix::io::Errno;

/// Чого хоче той, хто надіслав сигнал.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    /// `SIGTERM`, `SIGINT` чи `SIGHUP`: кінець сесії, `systemctl stop`, Ctrl+C.
    Exit,
    /// `SIGUSR1`: паніка — [`crate::send_panic`].
    Panic,
    /// `SIGUSR2`: застосунок запустили ще раз — [`crate::send_show`].
    Show,
}

const WATCHED: [libc::c_int; 5] = [
    libc::SIGTERM,
    libc::SIGINT,
    libc::SIGHUP,
    libc::SIGUSR1,
    libc::SIGUSR2,
];

/// `signalfd`: стає читабельним, коли прийшов сигнал, — для `poll` у циклі ядра.
#[derive(Debug)]
pub struct Signals(OwnedFd);

impl Signals {
    /// Починає стежити. Кликати до запуску інших потоків: вони успадковують маску, а потік без
    /// неї отримав би сигнал замість дескриптора, і процес загинув би з відкритою базою.
    ///
    /// Заразом повертає `SIGCHLD` звичайну дію: `SIG_IGN` успадковується від того, хто запустив
    /// ядро, і тоді ОС збирала б UI без нас (правило 8 зони).
    pub fn watch() -> io::Result<Self> {
        // SAFETY: `SIG_DFL` — дозволена дія для `SIGCHLD`; обробників у процесі немає.
        if unsafe { libc::signal(libc::SIGCHLD, libc::SIG_DFL) } == libc::SIG_ERR {
            return Err(io::Error::last_os_error());
        }
        let mut set = MaybeUninit::<libc::sigset_t>::uninit();
        // SAFETY: вказівник на місце під `sigset_t`; функція його ініціалізує.
        unsafe { libc::sigemptyset(set.as_mut_ptr()) };
        for signal in WATCHED {
            // SAFETY: набір уже ініціалізовано, номер сигналу дійсний.
            unsafe { libc::sigaddset(set.as_mut_ptr(), signal) };
        }
        let set = set.as_ptr();
        // SAFETY: `set` вказує на ініціалізований набір цього кадру; старої маски не просимо.
        let blocked = unsafe { libc::pthread_sigmask(libc::SIG_BLOCK, set, std::ptr::null_mut()) };
        if blocked != 0 {
            return Err(io::Error::from_raw_os_error(blocked));
        }
        // SAFETY: як вище; -1 — новий дескриптор.
        let fd = unsafe { libc::signalfd(-1, set, libc::SFD_CLOEXEC | libc::SFD_NONBLOCK) };
        if fd == -1 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: дескриптор щойно створено, і володіє ним лише це значення.
        Ok(Self(unsafe { OwnedFd::from_raw_fd(fd) }))
    }

    /// Наступний сигнал; `None` — більше немає.
    pub fn read(&self) -> io::Result<Option<Notice>> {
        let mut info = [0u8; size_of::<libc::signalfd_siginfo>()];
        match rustix::io::read(&self.0, &mut info) {
            Ok(_) => {
                // Перше поле `signalfd_siginfo` — номер сигналу, `u32`.
                let [a, b, c, d, ..] = info;
                let number = u32::from_ne_bytes([a, b, c, d]);
                Ok(Some(match libc::c_int::try_from(number) {
                    Ok(libc::SIGUSR1) => Notice::Panic,
                    Ok(libc::SIGUSR2) => Notice::Show,
                    _ => Notice::Exit,
                }))
            }
            Err(Errno::AGAIN) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
}

impl AsFd for Signals {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}
