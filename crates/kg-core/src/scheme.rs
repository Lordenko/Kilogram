//! Чого просить система — темного чи світлого й чи менше руху: стеження в окремому процесі.
//!
//! Портал не відповідає процесу, який закрив свій `/proc/<pid>` (`AUDIT.md` P11), тож питає не
//! ядро, а той самий бінарник свіжим образом, як і для діалогу (`dialog.rs`): ключів у ньому ніколи
//! не було. Живе він, доки живе ядро.
//!
//! Дитина → ядро: байт на кожну зміну, перший — одразу. Ядро мовчить: кінець потоку означає «час
//! виходити». Помилка тут нічого не коштує: діє останнє відоме, а спершу — світле.

use std::ffi::OsStr;
use std::io::{ErrorKind, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use kg_platform_linux::{Child, PortalError, SchemeWatch, enter_child};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::process::{DumpableBehavior, set_dumpable_behavior};

use crate::dialog::{ask_portal, bus};
use crate::ui::Lost;

/// Аргумент, за яким бінарник стає цим процесом.
pub(crate) const ARGUMENT: &str = "--system-theme";

const DARK: u8 = 1;
const CALM: u8 = 1 << 1;

/// Чого просить система. Спершу — світлого й звичайного руху.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Taste {
    pub(crate) dark: bool,
    /// Менше руху.
    pub(crate) calm: bool,
}

impl Taste {
    /// Як назвати це наступному образу; `None` — звичайне, і називати нема чого.
    pub(crate) const fn name(self) -> Option<&'static str> {
        match (self.dark, self.calm) {
            (false, false) => None,
            (true, false) => Some("dark"),
            (false, true) => Some("calm"),
            (true, true) => Some("dark,calm"),
        }
    }

    /// Навпаки; чого не розуміємо, те звичайне.
    pub(crate) fn named(name: Option<&OsStr>) -> Self {
        let name = name.and_then(OsStr::to_str).unwrap_or_default();
        Self {
            dark: name.split(',').any(|part| part == "dark"),
            calm: name.split(',').any(|part| part == "calm"),
        }
    }

    const fn byte(self) -> u8 {
        (if self.dark { DARK } else { 0 }) | (if self.calm { CALM } else { 0 })
    }

    const fn of(byte: u8) -> Option<Self> {
        if byte & !(DARK | CALM) != 0 {
            return None;
        }
        Some(Self {
            dark: byte & DARK != 0,
            calm: byte & CALM != 0,
        })
    }
}

/// Скільки чекати, перш ніж питати портал знову: він перезапускається або сесія лише стартує. Далі
/// вдвічі довше щоразу, але не довше за [`AGAIN_MOST`].
const AGAIN: Duration = Duration::from_secs(2);
const AGAIN_MOST: Duration = Duration::from_mins(5);

/// Процес, що стежить за темою системи.
pub(crate) struct Scheme {
    child: Child,
    socket: UnixStream,
}

impl Scheme {
    /// Лише з головного потоку (пастка 1 зони `kg-platform-linux`).
    pub(crate) fn start() -> Result<Self, Lost> {
        let (child, socket) = ask_portal(ARGUMENT)?;
        Ok(Self { child, socket })
    }

    /// Чого система просить тепер, якщо є новина. Не блокує ніколи; [`Lost`] — новин більше не буде.
    pub(crate) fn next(&self) -> Result<Option<Taste>, Lost> {
        read(&self.socket)
    }

    /// Стає читабельним, коли є новина або процес зник.
    pub(crate) fn socket(&self) -> BorrowedFd<'_> {
        self.socket.as_fd()
    }

    /// Убиває процес, не чекаючи: збирає його викликач (`AUDIT.md` D30).
    pub(crate) fn kill(self) -> Child {
        // Як в `Ui::kill`: помилка — лише «такого pidfd немає», а він наш.
        let _ = self.child.signal_kill();
        self.child
    }
}

/// Одного читання досить: що не влізло, лишається на наступний оберт, і балакучий процес не тримає
/// головного циклу.
fn read(mut socket: &UnixStream) -> Result<Option<Taste>, Lost> {
    let mut part = [0; 64];
    let read = match socket.read(&mut part) {
        Err(e) if [ErrorKind::WouldBlock, ErrorKind::Interrupted].contains(&e.kind()) => {
            return Ok(None);
        }
        Ok(read) if read > 0 => read,
        _ => return Err(Lost),
    };
    let last = part.get(..read).and_then(<[u8]>::last);
    last.and_then(|byte| Taste::of(*byte)).map(Some).ok_or(Lost)
}

/// Сам процес. Запущений не ядром — мовчки код 2.
pub(crate) fn serve() -> ExitCode {
    let Ok(core) = enter_child() else {
        return ExitCode::from(2);
    };
    match watch(core.into()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(Lost) => ExitCode::FAILURE,
    }
}

fn watch(mut core: UnixStream) -> Result<(), Lost> {
    rustix::thread::set_name(c"kilogram-theme").map_err(|_| Lost)?;
    // Чому можна — у `dialog.rs`: образ свіжий, ключів у ньому не було.
    set_dumpable_behavior(DumpableBehavior::Dumpable).map_err(|_| Lost)?;
    let (mut told, mut pause) = (None, AGAIN);
    loop {
        let started = Instant::now();
        let ended = follow(&mut core, &mut told);
        // Довго працював — почався новий збій, а не триває старий.
        if started.elapsed() > AGAIN_MOST {
            pause = AGAIN;
        }
        if !ended.is_some_and(PortalError::may_pass) || is_over(&core, pause)? {
            return Ok(());
        }
        pause = pause.saturating_mul(2).min(AGAIN_MOST);
    }
}

/// Стежить, доки портал відповідає; `None` — ядро закрило канал.
fn follow(core: &mut UnixStream, told: &mut Option<Taste>) -> Option<PortalError> {
    let mut scheme = match SchemeWatch::open_at(&bus()) {
        Ok(scheme) => scheme,
        Err(e) => return Some(e),
    };
    loop {
        let taste = Taste {
            dark: scheme.is_dark(),
            calm: scheme.is_calm(),
        };
        if *told != Some(taste) {
            core.write_all(&[taste.byte()]).ok()?;
            *told = Some(taste);
        }
        let mut fds = [
            PollFd::new(&*core, PollFlags::IN),
            PollFd::new(&scheme, PollFlags::IN),
        ];
        // Прочитане, але не оброблене, дескриптор уже не покаже.
        let timeout = scheme.has_buffered().then(Timespec::default);
        match poll(&mut fds, timeout.as_ref()) {
            Ok(_) | Err(rustix::io::Errno::INTR) => {}
            Err(_) => return None,
        }
        let [from_core, _] = &fds;
        if !from_core.revents().is_empty() {
            return None;
        }
        if let Err(e) = scheme.poll() {
            return Some(e);
        }
    }
}

/// Чи закрило ядро канал за `time`.
fn is_over(core: &UnixStream, time: Duration) -> Result<bool, Lost> {
    let mut fds = [PollFd::new(core, PollFlags::IN)];
    let time = Timespec::try_from(time).map_err(|_| Lost)?;
    match poll(&mut fds, Some(&time)) {
        Ok(ready) => Ok(ready > 0),
        Err(rustix::io::Errno::INTR) => Ok(false),
        Err(_) => Err(Lost),
    }
}

#[cfg(test)]
mod tests {
    use kg_platform_linux::ipc_pair;

    use super::*;

    /// Що ядро зрозуміє з `said`.
    fn heard(said: &[u8], open: bool) -> Result<Option<Taste>, Lost> {
        let (ours, theirs) = ipc_pair().unwrap();
        let (socket, mut theirs) = (UnixStream::from(ours), UnixStream::from(theirs));
        socket.set_nonblocking(true).unwrap();
        theirs.write_all(said).unwrap();
        let _open = open.then_some(theirs);
        read(&socket)
    }

    #[test]
    fn the_last_word_counts() {
        let said = |dark, calm| Ok(Some(Taste { dark, calm }));
        assert_eq!(heard(&[], true), Ok(None));
        assert_eq!(heard(&[0], true), said(false, false));
        assert_eq!(heard(&[0, DARK], true), said(true, false));
        assert_eq!(heard(&[DARK, CALM], true), said(false, true));
        assert_eq!(heard(&[DARK | CALM], false), said(true, true));
    }

    #[test]
    fn silence_and_nonsense_end_it() {
        assert_eq!(heard(&[], false), Err(Lost));
        assert_eq!(heard(&[DARK, 7], true), Err(Lost));
    }
}
