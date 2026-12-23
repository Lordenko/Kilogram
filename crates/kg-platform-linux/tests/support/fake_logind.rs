//! Приватний `dbus-daemon` і підставний logind на ньому: власник імені `org.freedesktop.login1` —
//! потік тесту, що відповідає на `GetSession`, `LockedHint` і `Inhibit` і шле сигнали. Системна шина
//! хоста не чіпається. Файл спільний: ним користується й живий тест `kg-core`.

use std::os::fd::{AsFd, OwnedFd};
use std::path::Path;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use kg_platform_linux::dbus::conn::Connection;
use kg_platform_linux::dbus::wire::{Kind, Message, Type, Value};

// Модуль оголошує сам тест: одному треба обидва підставні сервіси, а шина в них спільна.
pub use super::bus::{Bus, STEP, wait_readable};

pub const SESSION: &str = "/org/freedesktop/login1/session/_31";
const LOGIND: &str = "org.freedesktop.login1";

enum Cmd {
    Signal(Message),
    Locked(bool),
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
            let mut locked = false;
            loop {
                match rx.try_recv() {
                    Ok(Cmd::Signal(m)) => {
                        c.send(m, &[]).unwrap();
                    }
                    Ok(Cmd::Locked(now)) => {
                        locked = now;
                        c.send(hint_signal(now), &[]).unwrap();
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
                        Some("Get") => {
                            let value = Value::Variant(Box::new(Value::Bool(locked)));
                            c.send(Message::method_return(&m, vec![value]), &[])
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

    /// Екран блокування каже logind про себе сам: `SetLockedHint`.
    #[allow(dead_code)] // Потрібне не кожному тесту, що бере цей файл.
    pub fn hint(&self, locked: bool) {
        self.cmds.send(Cmd::Locked(locked)).unwrap();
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

pub fn lock_signal() -> Message {
    Message::signal(SESSION, "org.freedesktop.login1.Session", "Lock", vec![])
}

/// Те, що шле справжній logind: інтерфейс, змінене зі значеннями, змінене без них.
pub fn hint_signal(locked: bool) -> Message {
    let entry = |name: &str, value| {
        Value::DictEntry(
            Box::new(Value::Str(name.into())),
            Box::new(Value::Variant(Box::new(value))),
        )
    };
    let idle = entry("IdleHint", Value::Bool(true));
    let hint = entry("LockedHint", Value::Bool(locked));
    Message::signal(
        SESSION,
        "org.freedesktop.DBus.Properties",
        "PropertiesChanged",
        vec![
            Value::Str("org.freedesktop.login1.Session".into()),
            Value::Array(idle.ty(), vec![idle, hint]),
            Value::Array(Type::Basic(b's'), Vec::new()),
        ],
    )
}

pub fn sleep_signal(start: bool) -> Message {
    Message::signal(
        "/org/freedesktop/login1",
        "org.freedesktop.login1.Manager",
        "PrepareForSleep",
        vec![Value::Bool(start)],
    )
}
