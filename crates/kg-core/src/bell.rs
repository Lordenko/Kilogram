//! Сповіщення в окремому потоці: програма, яка їх показує, — чужий процес і може не відповідати,
//! а головний потік не чекає ні на кого (правило 12 зони `kg-core`).
//!
//! Що казати й коли, вирішує [`crate::daemon`]; тут — лише номери показаного й з'єднання. Після
//! [`Bell::clear`] у потоці не лишається нічого: ні сповіщень, ні з'єднання, у буферах якого були
//! назви чатів.

use std::collections::BTreeMap;
use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use kg_platform_linux::{Note, NoteEvent, Notifier};
use rustix::event::{PollFd, PollFlags, poll};

use crate::mailbox::{Closed, Inbox, Outbox, mailbox};
use crate::seat::Seat;

/// Програми сповіщень немає чи вона зникла: шукати знову не частіше. Кожна спроба — це чужий
/// процес, і декотрі шина запускає саме заради неї.
const SEEK: Duration = Duration::from_secs(10);

/// Про що сповіщення. Одне про одне й те саме: нове заступає старе.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Tag {
    /// Загальне про повідомлення.
    Message,
    /// Про повідомлення в чаті цього акаунта.
    Chat(Seat, i64),
    Call,
}

/// Текст сповіщення.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Text {
    /// Назва чату чи загальні слова.
    pub(crate) title: String,
    pub(crate) body: &'static str,
    pub(crate) loud: bool,
}

enum Order {
    Show(Tag, Text),
    Close(Tag),
    Clear,
}

/// Ручка головного потоку.
pub(crate) struct Bell {
    orders: Outbox<Order>,
    /// На що натиснули.
    opened: Inbox<Tag>,
}

impl Bell {
    pub(crate) fn start(bus: PathBuf) -> io::Result<Self> {
        let (orders, inbox) = mailbox()?;
        let (outbox, opened) = mailbox()?;
        let ringer = Ringer {
            bus,
            notifier: None,
            sought: None,
            shown: BTreeMap::new(),
            opened: outbox,
        };
        std::thread::Builder::new()
            .name("kg-bell".into())
            .spawn(move || ringer.run(&inbox))?;
        Ok(Self { orders, opened })
    }

    pub(crate) fn show(&self, tag: Tag, text: Text) {
        self.orders.send(Order::Show(tag, text));
    }

    pub(crate) fn close(&self, tag: Tag) {
        self.orders.send(Order::Close(tag));
    }

    pub(crate) fn clear(&self) {
        self.orders.send(Order::Clear);
    }

    /// На що натиснула людина; `None` — поки ні на що.
    pub(crate) fn next(&self) -> Result<Option<Tag>, Closed> {
        self.opened.next()
    }

    pub(crate) fn ready(&self) -> BorrowedFd<'_> {
        self.opened.as_fd()
    }

    /// Прибирає все показане. Довше за `limit` не чекає: програма сповіщень могла зависнути.
    pub(crate) fn stop(self, limit: Duration) {
        drop(self.orders);
        self.opened.drain(limit);
    }
}

struct Ringer {
    bus: PathBuf,
    notifier: Option<Notifier>,
    /// Коли востаннє шукали програму сповіщень і не знайшли.
    sought: Option<Instant>,
    shown: BTreeMap<Tag, u32>,
    opened: Outbox<Tag>,
}

impl Ringer {
    fn run(mut self, orders: &Inbox<Order>) {
        loop {
            loop {
                match orders.next() {
                    Ok(Some(order)) => self.obey(order),
                    Ok(None) => break,
                    Err(Closed) => {
                        self.clear();
                        return;
                    }
                }
            }
            self.listen();
            let buffered = self.notifier.as_ref().is_some_and(Notifier::has_buffered);
            if buffered {
                continue;
            }
            let mut fds = vec![PollFd::from_borrowed_fd(orders.as_fd(), PollFlags::IN)];
            if let Some(notifier) = &self.notifier {
                fds.push(PollFd::from_borrowed_fd(notifier.as_fd(), PollFlags::IN));
            }
            // Перервав сигнал — подивимось іще раз.
            let _ = poll(&mut fds, None);
        }
    }

    fn obey(&mut self, order: Order) {
        match order {
            Order::Show(tag, text) => {
                let old = self.shown.get(&tag).copied();
                let call = tag == Tag::Call;
                let note = Note {
                    title: &text.title,
                    body: text.body,
                    call,
                    loud: text.loud,
                };
                let Some(notifier) = self.connected() else {
                    return;
                };
                match notifier.show(&note, old.unwrap_or(0)) {
                    Ok(id) => {
                        let old = self.shown.insert(tag, id).filter(|old| *old != id);
                        // Програма дала інший номер: старе лишилось би назавжди.
                        old.into_iter().for_each(|old| self.close(old));
                    }
                    Err(_) => self.lose(),
                }
            }
            Order::Close(tag) => {
                let shown = self.shown.remove(&tag);
                shown.into_iter().for_each(|id| self.close(id));
            }
            Order::Clear => self.clear(),
        }
    }

    fn close(&mut self, id: u32) {
        if self.notifier.as_mut().is_some_and(|n| n.close(id).is_err()) {
            self.lose();
        }
    }

    fn clear(&mut self) {
        for id in std::mem::take(&mut self.shown).into_values() {
            self.close(id);
        }
        self.notifier = None;
    }

    /// З'єднання зникло, і номери разом із ним: у нової програми вони означали б чуже.
    fn lose(&mut self) {
        self.notifier = None;
        self.shown.clear();
    }

    fn connected(&mut self) -> Option<&mut Notifier> {
        if self.notifier.is_none() && self.sought.is_none_or(|at| at.elapsed() > SEEK) {
            self.notifier = Notifier::connect_at(&self.bus).ok();
            self.sought = self.notifier.is_none().then(Instant::now);
        }
        self.notifier.as_mut()
    }

    fn listen(&mut self) {
        loop {
            let Some(notifier) = &mut self.notifier else {
                return;
            };
            let event = match notifier.poll() {
                Ok(Some(event)) => event,
                Ok(None) => return,
                Err(_) => return self.lose(),
            };
            let (NoteEvent::Opened(id) | NoteEvent::Gone(id)) = event;
            let tag = self.shown.iter().find(|(_, shown)| **shown == id);
            let Some(tag) = tag.map(|(tag, _)| *tag) else {
                continue;
            };
            match event {
                NoteEvent::Gone(_) => {
                    self.shown.remove(&tag);
                }
                NoteEvent::Opened(_) => self.opened.send(tag),
            }
        }
    }
}
