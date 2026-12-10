//! Тестові помічники: дочірні процеси для перевірок, які вбивають процес або вимагають, щоб
//! паралельно ніхто не мапив пам'ять.

use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Command, ExitStatus, Stdio};

const CHILD: &str = "KG_SECMEM_CHILD";

pub(crate) fn wait(pid: libc::pid_t) -> ExitStatus {
    let mut status = 0;
    // SAFETY: чекаємо на власного нащадка; status — на стеку.
    let rc = unsafe { libc::waitpid(pid, &mut status, 0) };
    assert_eq!(rc, pid);
    ExitStatus::from_raw(status)
}

pub(crate) fn forbid_core_dump() {
    let none = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: setrlimit async-signal-safe; аргумент — дійсна структура на стеку.
    unsafe { libc::setrlimit(libc::RLIMIT_CORE, &none) };
}

/// Запускає цей самий тестовий бінар лише з тестом `test` у режимі `mode`.
pub(crate) fn run_child(test: &str, mode: &str, memlock: Option<libc::rlim_t>) -> ExitStatus {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", test, "--test-threads=1", "--quiet"])
        .env(CHILD, mode)
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let pre_exec = move || {
        forbid_core_dump();
        if let Some(limit) = memlock {
            let memlock = libc::rlimit {
                rlim_cur: limit,
                rlim_max: limit,
            };
            // SAFETY: setrlimit async-signal-safe; аргумент — дійсна структура на стеку.
            unsafe { libc::setrlimit(libc::RLIMIT_MEMLOCK, &memlock) };
        }
        Ok(())
    };
    // SAFETY: між fork і exec замикання робить лише async-signal-safe setrlimit.
    unsafe { command.pre_exec(pre_exec) };
    command.status().unwrap()
}

pub(crate) fn child_mode() -> Option<String> {
    std::env::var(CHILD).ok()
}
