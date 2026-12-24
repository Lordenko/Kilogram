//! Підставна програма сповіщень на приватній шині: дає номери, пам'ятає показане й переказує тесту,
//! що в неї просили. Сповіщень людині не видно. Файл спільний: ним користуються й живі перевірки
//! `kg-core`.

use std::os::fd::AsFd;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use kg_platform_linux::dbus::conn::Connection;
use kg_platform_linux::dbus::wire::{Kind, Message, Value, field};

use super::bus::{STEP, wait_readable};

pub const NOTIFICATIONS: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";

/// Скільки чекати, доки прохання дійде: ядро живих сцен спершу мусить почути про нове від сервера.
const REACH: Duration = Duration::from_secs(20);

/// Що просили.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    Show {
        id: u32,
        replaces: u32,
        title: String,
        body: String,
        /// Терміновість із підказок.
        urgency: u8,
    },
    Close(u32),
    /// Прибрати з історії: так уміє лише dunst.
    Forget(u32),
    /// Показати, але вона відмовила.
    Refused,
}

/// Чим вона не така, як слід.
#[derive(Default)]
struct Moods {
    /// Зависла: прохання чекають.
    held: AtomicBool,
    /// Справді зависла: останнє, що почала обробляти до того, доробила.
    stuck: AtomicBool,
    /// До завислої вже дійшло прохання.
    waiting: AtomicBool,
    /// Відмовити в наступному сповіщенні.
    refuses: AtomicBool,
}

pub struct FakeNotify {
    emits: mpsc::Sender<Message>,
    pub asked: mpsc::Receiver<Asked>,
    moods: Arc<Moods>,
    stop: Option<(mpsc::Sender<()>, thread::JoinHandle<()>)>,
}

impl FakeNotify {
    pub fn start(socket: &Path, name: &'static str) -> Self {
        let (emits, to_emit) = mpsc::channel::<Message>();
        let (told, asked) = mpsc::channel();
        let (ready_tx, ready) = mpsc::channel();
        let (stop, stopped) = mpsc::channel();
        let socket = socket.to_path_buf();
        let moods = Arc::new(Moods::default());
        let own = moods.clone();
        let thread = thread::spawn(move || {
            let mut c = own_name(&socket);
            ready_tx.send(()).unwrap();
            let mut last = 0;
            while stopped.try_recv() == Err(mpsc::TryRecvError::Empty) {
                while let Ok(m) = to_emit.try_recv() {
                    c.send(m, &[]).unwrap();
                }
                let asked = wait_readable(c.as_fd(), Duration::from_millis(10));
                if own.held.load(Ordering::SeqCst) {
                    own.waiting.store(asked, Ordering::SeqCst);
                    own.stuck.store(true, Ordering::SeqCst);
                    thread::sleep(Duration::from_millis(5));
                    continue;
                }
                while let Some(r) = c.receive().unwrap() {
                    let refused = r.message.member() == Some("Notify")
                        && own.refuses.swap(false, Ordering::SeqCst);
                    if refused {
                        let why =
                            "org.freedesktop.Notifications.Error.ExcessNotificationGeneration";
                        let mut no = Message::method_return(&r.message, Vec::new());
                        no.kind = Kind::Error;
                        no.fields.push((field::ERROR_NAME, Value::Str(why.into())));
                        c.send(no, &[]).unwrap();
                        let _ = told.send(Asked::Refused);
                    } else if r.message.kind == Kind::MethodCall {
                        serve(&mut c, &r.message, name, &mut last, &told);
                    }
                }
            }
        });
        ready.recv_timeout(STEP).unwrap();
        Self {
            emits,
            asked,
            moods,
            stop: Some((stop, thread)),
        }
    }

    pub fn next(&self) -> Asked {
        self.asked.recv_timeout(STEP).unwrap()
    }

    /// Відмовити в наступному сповіщенні.
    pub fn refuse_next(&self) {
        self.moods.refuses.store(true, Ordering::SeqCst);
    }

    /// Зависнути чи ожити.
    pub fn hold(&self, held: bool) {
        self.moods.waiting.store(false, Ordering::SeqCst);
        self.moods.stuck.store(false, Ordering::SeqCst);
        self.moods.held.store(held, Ordering::SeqCst);
        if held {
            until(&self.moods.stuck, "the service goes on");
        }
    }

    /// Чекає, доки до завислої дійде прохання.
    pub fn wait_asked(&self) {
        until(&self.moods.waiting, "nobody asked");
    }

    /// Людина натиснула на сповіщення.
    pub fn open(&self, id: u32) {
        let body = vec![Value::U32(id), Value::Str("default".into())];
        self.emit("ActionInvoked", body);
    }

    /// Сповіщення зникло; `reason` — як у специфікації: 1 — вийшов час, 2 — відкинула людина.
    pub fn closed(&self, id: u32, reason: u32) {
        let body = vec![Value::U32(id), Value::U32(reason)];
        self.emit("NotificationClosed", body);
    }

    fn emit(&self, member: &str, body: Vec<Value>) {
        let signal = Message::signal(PATH, NOTIFICATIONS, member, body);
        self.emits.send(signal).unwrap();
    }
}

impl Drop for FakeNotify {
    fn drop(&mut self) {
        if let Some((stop, thread)) = self.stop.take() {
            let _ = stop.send(());
            let _ = thread.join();
        }
    }
}

fn until(flag: &AtomicBool, otherwise: &str) {
    let begin = Instant::now();
    while !flag.load(Ordering::SeqCst) {
        assert!(begin.elapsed() < REACH, "{otherwise}");
        thread::sleep(Duration::from_millis(5));
    }
}

fn own_name(socket: &Path) -> Connection {
    let mut c = Connection::connect(socket, STEP).unwrap();
    let bus = "org.freedesktop.DBus";
    let name = vec![Value::Str(NOTIFICATIONS.into()), Value::U32(4)];
    let call = Message::method_call(bus, "/org/freedesktop/DBus", bus, "RequestName", name);
    let r = c.call(call, bus, STEP).unwrap();
    assert_eq!(r.message.body, vec![Value::U32(1)]);
    c
}

fn serve(
    c: &mut Connection,
    call: &Message,
    name: &str,
    last: &mut u32,
    told: &mpsc::Sender<Asked>,
) {
    let (asked, body) = match (call.member().unwrap(), call.body.as_slice()) {
        ("GetServerInformation", []) => {
            let about = [name, "tests", "1", "1.2"].map(|s| Value::Str(s.into()));
            (None, about.to_vec())
        }
        (
            "Notify",
            [
                Value::Str(_),
                Value::U32(replaces),
                Value::Str(_),
                Value::Str(title),
                Value::Str(body),
                Value::Array(_, actions),
                Value::Array(_, hints),
                Value::I32(_),
            ],
        ) => {
            assert_eq!(actions.first(), Some(&Value::Str("default".into())));
            let urgency = hints.iter().find_map(|hint| match hint {
                Value::DictEntry(key, value) if **key == Value::Str("urgency".into()) => {
                    match &**value {
                        Value::Variant(value) => match **value {
                            Value::Byte(urgency) => Some(urgency),
                            _ => None,
                        },
                        _ => None,
                    }
                }
                _ => None,
            });
            let id = if *replaces == 0 {
                *last = last.wrapping_add(1);
                *last
            } else {
                *replaces
            };
            let asked = Asked::Show {
                id,
                replaces: *replaces,
                title: title.clone(),
                body: body.clone(),
                urgency: urgency.unwrap(),
            };
            (Some(asked), vec![Value::U32(id)])
        }
        ("CloseNotification", [Value::U32(id)]) => (Some(Asked::Close(*id)), Vec::new()),
        ("NotificationRemoveFromHistory", [Value::U32(id)]) => {
            assert_eq!(call.interface(), Some("org.dunstproject.cmd0"));
            (Some(Asked::Forget(*id)), Vec::new())
        }
        other => panic!("unexpected call: {other:?}"),
    };
    // Тих, хто відповіді не чекає, шина однаково пропустить.
    c.send(Message::method_return(call, body), &[]).unwrap();
    if let Some(asked) = asked {
        let _ = told.send(asked);
    }
}
