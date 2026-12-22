//! Свіжий образ того самого процесу: без купи, стеків і чужих змінних середовища.

use std::ffi::OsString;
use std::io;
use std::os::unix::process::CommandExt;
use std::process::Command;

use crate::spawn::cloexec_range;

/// Замінює образ процесу ним самим із середовищем `env`; pid і аргументи лишаються. Повертається
/// лише з помилкою. Решту потоків ОС зупиняє сама, дескриптори, крім stdio, закриває.
///
/// Файл — `/proc/self/exe`, тобто саме той, що вже працює: підмінений за шляхом бінарник сюди не
/// потрапить. `PR_SET_DUMPABLE` `execve` скидає, тож новий образ загартовує себе знову.
pub fn reexec(env: impl IntoIterator<Item = (OsString, OsString)>) -> io::Error {
    if let Err(e) = cloexec_range(3, u32::MAX) {
        return e;
    }
    let mut args = std::env::args_os();
    let mut command = Command::new("/proc/self/exe");
    if let Some(name) = args.next() {
        command.arg0(name);
    }
    command.args(args).env_clear().envs(env).exec()
}
