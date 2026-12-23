//! Місце вікна між процесами UI (`AUDIT.md` D87): кожне блокування — новий процес і нове вікно, а
//! композитор ставить його туди, де людина зараз. Цей потік пам'ятає, де стояло попереднє, і
//! повертає нове туди ж, не забираючи фокуса.
//!
//! Окремий потік — бо композитор відповідає не раніше, ніж схоче, а головний не чекає ні на кого.
//! Знати місце треба заздалегідь: при блокуванні процес уб'ють раніше, ніж устигли б спитати.

use std::io;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use kg_platform_linux::hyprland::{Hyprland, Workspace};

/// Скільки чекати на вікно нового процесу: холодний старт Flutter із повільного диска.
const APPEARS: Duration = Duration::from_secs(10);
/// Як часто питати, чи вікно вже є: стільки людина бачить його не на місці.
const PEEK: Duration = Duration::from_millis(30);

enum Order {
    /// Запам'ятати, де вікно цього процесу.
    Look(u32),
    /// Почався новий процес: його вікно — на місце попереднього.
    Put(u32),
    /// Показати вікно й дати йому фокус.
    Raise(u32),
    /// Вікно закрила людина: наступне хай з'являється там, де вона.
    Forget,
}

/// Ручка головного потоку. Композитор не той або потоку немає — тиша: вікно тоді стоїть там, де
/// з'явилось.
pub(crate) struct Place(Option<mpsc::Sender<Order>>);

impl Place {
    pub(crate) fn start() -> io::Result<Self> {
        let Some(hyprland) = Hyprland::ours() else {
            return Ok(Self(None));
        };
        let (to, orders) = mpsc::channel();
        let keeper = Keeper {
            hyprland,
            place: None,
        };
        std::thread::Builder::new()
            .name("kg-place".into())
            .spawn(move || keeper.run(&orders))?;
        Ok(Self(Some(to)))
    }

    fn send(&self, order: Order) {
        if let Some(to) = &self.0 {
            let _ = to.send(order);
        }
    }

    pub(crate) fn look(&self, pid: u32) {
        self.send(Order::Look(pid));
    }

    pub(crate) fn put(&self, pid: u32) {
        self.send(Order::Put(pid));
    }

    pub(crate) fn raise(&self, pid: u32) {
        self.send(Order::Raise(pid));
    }

    pub(crate) fn forget(&self) {
        self.send(Order::Forget);
    }
}

struct Keeper {
    hyprland: Hyprland,
    /// Де стояло останнє вікно. Лише в пам'яті: з диска було б видно, де людина його тримає.
    place: Option<Workspace>,
}

impl Keeper {
    fn run(mut self, orders: &Receiver<Order>) {
        let mut next = orders.recv().ok();
        while let Some(order) = next.take() {
            next = self.obey(&order, orders);
            next = next.or_else(|| orders.recv().ok());
        }
    }

    /// Повертає прохання, яке прийшло, поки чекали на вікно.
    fn obey(&mut self, order: &Order, orders: &Receiver<Order>) -> Option<Order> {
        match *order {
            Order::Look(pid) => {
                // Не відповів чи вікна вже немає — останнє відоме ближче до правди.
                if let Ok(Some(place)) = self.hyprland.workspace_of(pid) {
                    self.place = Some(place);
                }
            }
            Order::Put(pid) => return self.put(pid, orders),
            Order::Raise(pid) => {
                let _ = self.hyprland.raise(pid);
            }
            Order::Forget => self.place = None,
        }
        None
    }

    fn put(&mut self, pid: u32, orders: &Receiver<Order>) -> Option<Order> {
        let begin = Instant::now();
        while begin.elapsed() < APPEARS {
            match self.hyprland.workspace_of(pid) {
                Ok(Some(now)) => {
                    match &self.place {
                        Some(place) if *place != now => {
                            let _ = self.hyprland.send(pid, place);
                        }
                        _ => self.place = Some(now),
                    }
                    return None;
                }
                Ok(None) => {}
                Err(_) => return None,
            }
            match orders.recv_timeout(PEEK) {
                // Вікна ще немає, тож і дивитись нема на що.
                Err(RecvTimeoutError::Timeout) | Ok(Order::Look(_)) => {}
                Err(RecvTimeoutError::Disconnected) => return None,
                Ok(order) => return Some(order),
            }
        }
        None
    }
}
