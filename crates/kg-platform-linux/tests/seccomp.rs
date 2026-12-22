//! Фільтр рушія дзвінків у справжньому ядрі ОС. Без libtest: фільтр не знімається, тож кожна спроба —
//! окремий процес, цей самий файл з іменем спроби.
#![allow(clippy::unwrap_used, clippy::print_stdout)]

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod linux {
    use std::net::{TcpListener, UdpSocket};
    use std::os::unix::net::UnixStream;
    use std::os::unix::process::ExitStatusExt;
    use std::process::Command;

    use kg_platform_linux::{call_engine_filter, harden_process};
    use rustix::process::{Pid, Signal, getpid, kill_process};

    /// Спроба й сигнал, яким вона має скінчитись.
    const TRIES: [(&str, Option<i32>); 7] = [
        ("udp", None),
        ("file", None),
        ("tcp", Some(libc::SIGSYS)),
        ("unix", Some(libc::SIGSYS)),
        ("process", Some(libc::SIGSYS)),
        ("signal", Some(libc::SIGSYS)),
        ("new filter", Some(libc::SIGSYS)),
    ];

    pub fn main() {
        if let Some(what) = std::env::args().nth(1).filter(|arg| !arg.starts_with('-')) {
            std::process::exit(attempt(&what));
        }
        let me = std::env::current_exe().unwrap();
        for (what, expected) in TRIES {
            let status = Command::new(&me).arg(what).status().unwrap();
            assert_eq!(status.signal(), expected, "{what}: {status}");
            assert!(!status.core_dumped(), "{what}: {status}");
            assert!(expected.is_some() || status.success(), "{what}: {status}");
            println!("ok  {what}: {status}");
        }
    }

    fn attempt(what: &str) -> i32 {
        // Як у рушія: SIGSYS інакше лишив би дамп пам'яті.
        harden_process().unwrap();
        let body = call_engine_filter().unwrap();
        let mut rest = &body[..];
        while let [low, high, tail @ ..] = rest {
            let (program, tail) = tail.split_at(8 * usize::from(u16::from_le_bytes([*low, *high])));
            let steps = program.as_chunks::<8>().0.iter();
            let program: Vec<_> = steps
                .map(|&[c0, c1, jt, jf, k @ ..]| seccompiler::sock_filter {
                    code: u16::from_le_bytes([c0, c1]),
                    jt,
                    jf,
                    k: u32::from_le_bytes(k),
                })
                .collect();
            seccompiler::apply_filter_all_threads(&program).unwrap();
            rest = tail;
        }
        let done = match what {
            "udp" => UdpSocket::bind("127.0.0.1:0").is_ok(),
            "file" => std::fs::read("/proc/self/status").is_err(),
            "tcp" => TcpListener::bind("127.0.0.1:0").is_err(),
            "unix" => UnixStream::pair().is_err(),
            "process" => Command::new("/bin/true").spawn().is_err(),
            "signal" => kill_process(Pid::from_raw(1).unwrap_or(getpid()), Signal::CONT).is_err(),
            "new filter" => {
                seccompiler::apply_filter(&[]).is_ok() || {
                    let allow = seccompiler::sock_filter {
                        code: 6,
                        jt: 0,
                        jf: 0,
                        k: 0x7fff_0000,
                    };
                    seccompiler::apply_filter(&[allow]).is_ok()
                }
            }
            _ => false,
        };
        i32::from(!done)
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn main() {
    linux::main();
}

#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
fn main() {}
