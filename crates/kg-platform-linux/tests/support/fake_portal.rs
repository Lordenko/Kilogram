//! Підставний портал робочого столу на приватній шині: володіє іменем, відповідає за сценарієм і
//! переказує тесту, що в нього просили. Портал хоста не чіпається. Файл спільний: ним користується й
//! тест діалогу `kg-core`.

use std::os::fd::AsFd;
use std::path::Path;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use kg_platform_linux::dbus::conn::Connection;
use kg_platform_linux::dbus::wire::{Kind, Message, Type, Value, field};

// Модуль оголошує сам тест: одному треба обидва підставні сервіси, а шина в них спільна.
pub use super::bus::{Bus, STEP, wait_readable};

pub const PORTAL: &str = "org.freedesktop.portal.Desktop";
pub const REQUEST: &str = "org.freedesktop.portal.Request";

/// Як портал відповідає на `OpenFile` і `SaveFile`.
#[derive(Clone, Copy)]
pub enum Script {
    /// Очікуваний шлях запиту; `Response` шле тест.
    Predicted,
    /// `Response` ще до відповіді на виклик.
    Early,
    /// Свій шлях, як у порталу до 0.9.
    Handle(&'static str),
    Refuse,
    /// На `ReadOne` — таке число теми й таке — про менше руху; решти налаштувань портал не знає.
    #[allow(dead_code)] // Не всі тести, що беруть файл, питають про тему.
    Scheme(u32, u32),
}

enum Cmd {
    Send(Message),
    Quit,
}

/// Підставний портал: потік, що володіє іменем і переказує тесту виклики.
pub struct FakePortal {
    cmds: mpsc::Sender<Cmd>,
    /// Що в порталу просили.
    pub calls: mpsc::Receiver<Message>,
    thread: Option<thread::JoinHandle<()>>,
}

impl FakePortal {
    pub fn start(socket: &Path, script: Script) -> Self {
        let (cmds, rx) = mpsc::channel();
        let (calls_tx, calls) = mpsc::channel();
        let (ready_tx, ready) = mpsc::channel();
        let socket = socket.to_path_buf();
        let thread = thread::spawn(move || {
            let mut c = own_portal_name(&socket);
            ready_tx.send(()).unwrap();
            loop {
                match rx.try_recv() {
                    Ok(Cmd::Send(m)) => {
                        c.send(m, &[]).unwrap();
                    }
                    Ok(Cmd::Quit) | Err(mpsc::TryRecvError::Disconnected) => return,
                    Err(mpsc::TryRecvError::Empty) => {}
                }
                wait_readable(c.as_fd(), Duration::from_millis(20));
                while let Some(r) = c.receive().unwrap() {
                    // Про тему ядро питає саме й не раз: тестові про файли воно не цікаве.
                    let theme = r.message.member() == Some("ReadOne");
                    if theme && !matches!(script, Script::Scheme(..)) {
                        c.send(refusal(&r.message), &[]).unwrap();
                    } else if r.message.kind == Kind::MethodCall {
                        serve(&mut c, &r.message, script);
                        let _ = calls_tx.send(r.message);
                    }
                }
            }
        });
        ready.recv_timeout(STEP).unwrap();
        Self {
            cmds,
            calls,
            thread: Some(thread),
        }
    }

    pub fn emit(&self, m: Message) {
        self.cmds.send(Cmd::Send(m)).unwrap();
    }

    pub fn call(&self) -> Message {
        self.calls.recv_timeout(STEP).unwrap()
    }

    pub fn stop(&mut self) {
        let _ = self.cmds.send(Cmd::Quit);
        if let Some(t) = self.thread.take() {
            t.join().unwrap();
        }
    }
}

impl Drop for FakePortal {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn own_portal_name(socket: &Path) -> Connection {
    let mut c = Connection::connect(socket, STEP).unwrap();
    let r = c
        .call(
            Message::method_call(
                "org.freedesktop.DBus",
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
                "RequestName",
                vec![Value::Str(PORTAL.into()), Value::U32(4)],
            ),
            "org.freedesktop.DBus",
            STEP,
        )
        .unwrap();
    assert_eq!(r.message.body, vec![Value::U32(1)]);
    c
}

pub fn serve(c: &mut Connection, call: &Message, script: Script) {
    if call.member() == Some("Close") {
        return;
    }
    if let Script::Scheme(scheme, motion) = script {
        let number = match call.body.as_slice() {
            [Value::Str(space), Value::Str(key)] if space == "org.freedesktop.appearance" => {
                match key.as_str() {
                    "color-scheme" => Some(scheme),
                    "reduced-motion" => Some(motion),
                    _ => None,
                }
            }
            _ => None,
        };
        let reply = number.map_or_else(
            || refusal(call),
            |number| {
                let number = Value::Variant(Box::new(Value::U32(number)));
                Message::method_return(call, vec![number])
            },
        );
        c.send(reply, &[]).unwrap();
        return;
    }
    let handle = match script {
        Script::Handle(h) => h.to_owned(),
        _ => handle_of(call),
    };
    if matches!(script, Script::Early) {
        c.send(chosen(&handle, &["file:///early"]), &[]).unwrap();
    }
    let mut reply = Message::method_return(call, vec![Value::Path(handle)]);
    if matches!(script, Script::Refuse) {
        reply = refusal(call);
    }
    c.send(reply, &[]).unwrap();
}

fn refusal(call: &Message) -> Message {
    let mut reply = Message::method_return(call, vec![]);
    reply.kind = Kind::Error;
    let name = Value::Str("org.example.Refused".into());
    reply.fields.push((field::ERROR_NAME, name));
    reply
}

pub fn option(call: &Message, key: &str) -> Option<Value> {
    let [Value::Str(_), Value::Str(_), Value::Array(_, options)] = call.body.as_slice() else {
        panic!("unexpected arguments: {:?}", call.body);
    };
    options.iter().find_map(|o| match o {
        Value::DictEntry(k, v) if **k == Value::Str(key.into()) => match &**v {
            Value::Variant(v) => Some((**v).clone()),
            _ => None,
        },
        _ => None,
    })
}

/// Шлях запиту за специфікацією порталу.
pub fn handle_of(call: &Message) -> String {
    let Some(Value::Str(token)) = option(call, "handle_token") else {
        panic!("no handle_token");
    };
    let sender = call.sender().unwrap()[1..].replace('.', "_");
    format!("/org/freedesktop/portal/desktop/request/{sender}/{token}")
}

pub fn response(handle: &str, code: u32, uris: &[&str]) -> Message {
    let uris = uris.iter().map(|u| Value::Str((*u).into())).collect();
    let uris = Value::Array(Type::Basic(b's'), uris);
    let results = Value::Array(
        Type::DictEntry(Box::new(Type::Basic(b's')), Box::new(Type::Variant)),
        vec![Value::DictEntry(
            Box::new(Value::Str("uris".into())),
            Box::new(Value::Variant(Box::new(uris))),
        )],
    );
    Message::signal(handle, REQUEST, "Response", vec![Value::U32(code), results])
}

/// Система перемкнулась на тему `number`.
#[allow(dead_code)] // Як і `Script::Scheme`.
pub fn scheme_changed(number: u32) -> Message {
    setting_changed("color-scheme", number)
}

/// Людина попросила менше руху чи звичайного.
#[allow(dead_code)] // Як і `Script::Scheme`.
pub fn motion_changed(number: u32) -> Message {
    setting_changed("reduced-motion", number)
}

#[allow(dead_code)] // Як і `Script::Scheme`.
fn setting_changed(key: &str, number: u32) -> Message {
    Message::signal(
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.Settings",
        "SettingChanged",
        vec![
            Value::Str("org.freedesktop.appearance".into()),
            Value::Str(key.into()),
            Value::Variant(Box::new(Value::U32(number))),
        ],
    )
}

/// Лише тому, хто просив: так сигнал доходить і до того, хто ще не підписався на шлях, про який
/// дізнався з відповіді. Інакше тест залежав би від того, хто встигне першим.
pub fn addressed(call: &Message, mut signal: Message) -> Message {
    let to = Value::Str(call.sender().unwrap().into());
    signal.fields.push((field::DESTINATION, to));
    signal
}

pub fn chosen(handle: &str, uris: &[&str]) -> Message {
    response(handle, 0, uris)
}
