//! Свіжий образ того самого процесу: без купи, стеків і чужих змінних середовища.

use std::ffi::OsString;
use std::io;
use std::os::fd::{AsRawFd, BorrowedFd};
use std::os::unix::process::CommandExt;
use std::process::Command;

use rustix::io::{FdFlags, fcntl_setfd};

use crate::Child;
use crate::spawn::cloexec_range;

/// Замінює образ процесу ним самим із середовищем `env`; pid і аргументи лишаються. Повертається
/// лише з помилкою. Решту потоків ОС зупиняє сама, дескриптори, крім stdio, закриває.
///
/// `kept` — канал і дочірній процес, які новий образ забере під цим іменем ([`crate::inherited`]).
///
/// Файл — `/proc/self/exe`, тобто саме той, що вже працює: підмінений за шляхом бінарник сюди не
/// потрапить. `PR_SET_DUMPABLE` `execve` скидає, тож новий образ загартовує себе знову.
pub fn reexec(
    env: impl IntoIterator<Item = (OsString, OsString)>,
    kept: Option<(&str, BorrowedFd<'_>, &Child)>,
) -> io::Error {
    if let Err(e) = cloexec_range(3, u32::MAX) {
        return e;
    }
    let mut env: Vec<_> = env.into_iter().collect();
    if let Some((name, fd, child)) = kept {
        if let Err(e) = fcntl_setfd(fd, FdFlags::empty()) {
            return e.into();
        }
        let value = format!("{} {}", fd.as_raw_fd(), child.id());
        env.push((name.into(), value.into()));
    }
    let mut args = std::env::args_os();
    let mut command = Command::new("/proc/self/exe");
    if let Some(name) = args.next() {
        command.arg0(name);
    }
    command.args(args).env_clear().envs(env).exec()
}
