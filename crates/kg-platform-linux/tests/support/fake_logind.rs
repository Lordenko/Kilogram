//! Приватний `dbus-daemon` і підставний logind на ньому: власник імені `org.freedesktop.login1` —
//! потік тесту, що відповідає на `GetSession` і `Inhibit` і шле сигнали. Системна шина хоста не
//! чіпається. Файл спільний: ним користується й живий тест `kg-core`.

use std::io::{BufRead, BufReader};
use std::os::fd::{AsFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use kg_platform_linux::dbus::conn::Connection;
use kg_platform_linux::dbus::wire::{Kind, Message, Value};
use rustix::event::{PollFd, PollFlags, Timespec, poll};

pub const SESSION: &str = "/org/freedesktop/login1/session/_31";
const LOGIND: &str = "org.freedesktop.login1";
pub const STEP: Duration = Duration::from_secs(5);

/// Приватна шина в тимчасовому каталозі; гине разом зі значенням.
pub struct Bus {
    daemon: Child,
    dir: PathBuf,
    pub socket: PathBuf,
}

impl Bus {
    pub fn start(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("kg-dbus-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let socket = dir.join("bus");
        let mut daemon = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--nopidfile", "--print-address=1"])
            .arg(format!("--address=unix:path={}", socket.display()))
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("dbus-daemon is required for these tests");
        // Адреса в stdout — знак, що сокет уже слухає.
        let mut line = String::new();
        BufReader::new(daemon.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        assert!(line.starts_with("unix:path="), "{line}");
        Self {
            daemon,
            dir,
            socket,
        }
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

enum Cmd {
    Signal(Message),
    Quit,
}

/// Підставний logind: володіє іменем і відповідає на виклики монітора.
pub struct FakeLogind {
    cmds: mpsc::Sender<Cmd>,
    /// Наші кінці інгібіторів: EOF на них — монітор відпустив сон.
    pub inhibitors: mpsc::Receiver<OwnedFd>,
    thread: Option<thread::JoinHandle<()>>,
}

impl FakeLogind {
    pub fn start(socket: &Path) -> Self {
        let (cmds, rx) = mpsc::channel();
        let (inh_tx, inhibitors) = mpsc::channel();
        let (ready_tx, ready) = mpsc::channel();
        let socket = socket.to_path_buf();
        let thread = thread::spawn(move || {
            let mut c = Connection::connect(&socket, STEP).unwrap();
            let r = c
                .call(
                    Message::method_call(
                        "org.freedesktop.DBus",
                        "/org/freedesktop/DBus",
                        "org.freedesktop.DBus",
                        "RequestName",
                        vec![Value::Str(LOGIND.into()), Value::U32(4)],
                    ),
                    "org.freedesktop.DBus",
                    STEP,
                )
                .unwrap();
            assert_eq!(r.message.body, vec![Value::U32(1)]);
            ready_tx.send(()).unwrap();
            loop {
                match rx.try_recv() {
                    Ok(Cmd::Signal(m)) => {
                        c.send(m, &[]).unwrap();
                    }
                    Ok(Cmd::Quit) | Err(mpsc::TryRecvError::Disconnected) => return,
                    Err(mpsc::TryRecvError::Empty) => {}
                }
                wait_readable(c.as_fd(), Duration::from_millis(20));
                while let Some(r) = c.receive().unwrap() {
                    let m = r.message;
                    if m.kind != Kind::MethodCall {
                        continue;
                    }
                    match m.member() {
                        Some("GetSession") => {
                            c.send(
                                Message::method_return(&m, vec![Value::Path(SESSION.into())]),
                                &[],
                            )
                            .unwrap();
                        }
                        Some("Inhibit") => {
                            let (ours, theirs) = kg_platform_linux::ipc_pair().unwrap();
                            c.send(
                                Message::method_return(&m, vec![Value::Fd(0)]),
                                &[theirs.as_fd()],
                            )
                            .unwrap();
                            inh_tx.send(ours).unwrap();
                        }
                        _ => {}
                    }
                }
            }
        });
        ready.recv_timeout(STEP).unwrap();
        Self {
            cmds,
            inhibitors,
            thread: Some(thread),
        }
    }

    pub fn emit(&self, m: Message) {
        self.cmds.send(Cmd::Signal(m)).unwrap();
    }

    pub fn stop(&mut self) {
        let _ = self.cmds.send(Cmd::Quit);
        if let Some(t) = self.thread.take() {
            t.join().unwrap();
        }
    }
}

impl Drop for FakeLogind {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn wait_readable(fd: std::os::fd::BorrowedFd<'_>, d: Duration) -> bool {
    let ts = Timespec::try_from(d).unwrap();
    let mut pfd = [PollFd::new(&fd, PollFlags::IN)];
    poll(&mut pfd, Some(&ts)).unwrap() > 0
}

pub fn lock_signal() -> Message {
    Message::signal(SESSION, "org.freedesktop.login1.Session", "Lock", vec![])
}

pub fn sleep_signal(start: bool) -> Message {
    Message::signal(
        "/org/freedesktop/login1",
        "org.freedesktop.login1.Manager",
        "PrepareForSleep",
        vec![Value::Bool(start)],
    )
}
