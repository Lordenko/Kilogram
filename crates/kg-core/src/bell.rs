//! Сповіщення в окремому потоці: програма, яка їх показує, — чужий процес і може не відповідати,
//! а головний потік не чекає ні на кого (правило 12 зони `kg-core`).
//!
//! Що казати й коли, вирішує [`crate::daemon`]; тут — лише номери показаного й з'єднання.
//!
//! [`Bell::clear`] прибирає все, що б не сталось (`AUDIT.md` S171): випереджає прохання, які ще
//! в черзі; номери показаного переживають обрив з'єднання; а про що програма ще не сказала номера,
//! те закривається, щойно скаже. Після цього в потоці не лишається нічого: ні сповіщень, ні
//! з'єднання.

use std::collections::BTreeMap;
use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use kg_platform_linux::{Note, NoteEvent, Notifier, NotifyError};
use rustix::event::{PollFd, PollFlags, Timespec, poll};

use crate::mailbox::{Closed, Inbox, Outbox, mailbox};
use crate::seat::Seat;

/// Програми сповіщень немає чи вона зникла: шукати знову не частіше. Кожна спроба — це чужий
/// процес, і декотрі шина запускає саме заради неї.
const SEEK: Duration = Duration::from_secs(10);
/// Не відповідає довше — зависла: нового їй не просимо, бо вона показала б усе разом, коли
/// оживе, можливо вже на заблокованому екрані.
const PATIENCE: Duration = Duration::from_secs(5);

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
    /// Перше — котрий раз усе прибирали, коли про це просили: старіше вже не показуємо.
    Show(u32, Tag, Text),
    Close(Tag),
    Clear,
}

/// Ручка головного потоку.
pub(crate) struct Bell {
    orders: Outbox<Order>,
    /// Скільки разів усе прибирали.
    era: Arc<AtomicU32>,
    /// На що натиснули.
    opened: Inbox<Tag>,
}

impl Bell {
    pub(crate) fn start(bus: PathBuf) -> io::Result<Self> {
        let (orders, inbox) = mailbox()?;
        let (outbox, opened) = mailbox()?;
        let era = Arc::new(AtomicU32::new(0));
        let ringer = Ringer {
            bus,
            era: era.clone(),
            notifier: None,
            sought: None,
            owner: String::new(),
            shown: BTreeMap::new(),
            asked: BTreeMap::new(),
            opened: outbox,
        };
        std::thread::Builder::new()
            .name("kg-bell".into())
            .spawn(move || ringer.run(&inbox))?;
        Ok(Self {
            orders,
            era,
            opened,
        })
    }

    pub(crate) fn show(&self, tag: Tag, text: Text) {
        let era = self.era.load(Ordering::SeqCst);
        self.orders.send(Order::Show(era, tag, text));
    }

    pub(crate) fn close(&self, tag: Tag) {
        self.orders.send(Order::Close(tag));
    }

    pub(crate) fn clear(&self) {
        self.era.fetch_add(1, Ordering::SeqCst);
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
        self.era.fetch_add(1, Ordering::SeqCst);
        drop(self.orders);
        self.opened.drain(limit);
    }
}

/// Прохання показати, на яке ще не відповіли.
struct Ask {
    /// `None` — воно вже не потрібне: закрити, щойно програма скаже номер.
    tag: Option<Tag>,
    /// Замість чого показати; 0 — нове.
    old: u32,
    at: Instant,
}

struct Ringer {
    bus: PathBuf,
    era: Arc<AtomicU32>,
    notifier: Option<Notifier>,
    /// Коли востаннє шукали програму сповіщень і не знайшли.
    sought: Option<Instant>,
    /// Чиї номери в `shown`: в іншої програми вони означали б чуже.
    owner: String,
    shown: BTreeMap<Tag, u32>,
    asked: BTreeMap<u32, Ask>,
    opened: Outbox<Tag>,
}

impl Ringer {
    fn run(mut self, orders: &Inbox<Order>) {
        let mut open = true;
        loop {
            while open {
                match orders.next() {
                    Ok(Some(order)) => self.obey(order),
                    Ok(None) => break,
                    Err(Closed) => {
                        self.clear();
                        open = false;
                    }
                }
            }
            self.listen();
            // Прибрано, і програма сказала все, чого від неї чекали: далі з'єднання ні до чого.
            if self.shown.is_empty() && self.asked.is_empty() {
                self.notifier = None;
            }
            if !open && (self.notifier.is_none() || self.is_stuck()) {
                return;
            }
            let buffered = self.notifier.as_ref().is_some_and(Notifier::has_buffered);
            if buffered {
                continue;
            }
            let mut fds = Vec::new();
            if open {
                fds.push(PollFd::from_borrowed_fd(orders.as_fd(), PollFlags::IN));
            }
            if let Some(notifier) = &self.notifier {
                fds.push(PollFd::from_borrowed_fd(notifier.as_fd(), PollFlags::IN));
            }
            let patience = Timespec::try_from(PATIENCE).ok();
            // Перервав сигнал — подивимось іще раз.
            let _ = poll(&mut fds, patience.as_ref().filter(|_| !open));
        }
    }

    fn obey(&mut self, order: Order) {
        match order {
            Order::Show(era, tag, text) => self.show(era, tag, &text),
            Order::Close(tag) => {
                self.disown(|asked| asked == tag);
                if self.shown.contains_key(&tag) {
                    self.connect();
                }
                let shown = self.shown.remove(&tag);
                shown.into_iter().for_each(|id| self.close(id));
            }
            Order::Clear => self.clear(),
        }
    }

    fn show(&mut self, era: u32, tag: Tag, text: &Text) {
        let current = |ringer: &Self| ringer.era.load(Ordering::SeqCst) == era;
        // З'єднання триває секунди, а людина за цей час могла й заблокувати.
        if !current(self) || self.is_stuck() || !self.connect() || !current(self) {
            return;
        }
        let note = Note {
            title: &text.title,
            body: text.body,
            call: tag == Tag::Call,
            loud: text.loud,
        };
        let old = self.shown.get(&tag).copied().unwrap_or(0);
        let Some(asked) = self.notifier.as_mut().map(|n| n.show(&note, old)) else {
            return;
        };
        // Попереднє про те саме, на яке ще не відповіли, вже застаріло.
        self.disown(|asked| asked == tag);
        match asked {
            Ok(ask) => {
                let at = Instant::now();
                let tag = Some(tag);
                self.asked.insert(ask, Ask { tag, old, at });
            }
            Err(e) => self.lose(e),
        }
    }

    /// Чи програма надто довго мовчить.
    fn is_stuck(&self) -> bool {
        let oldest = self.asked.values().map(|ask| ask.at).min();
        oldest.is_some_and(|at| at.elapsed() > PATIENCE)
    }

    /// Ще не показане, яке вже й не потрібне.
    fn disown(&mut self, whose: impl Fn(Tag) -> bool) {
        for ask in self.asked.values_mut() {
            ask.tag = ask.tag.filter(|tag| !whose(*tag));
        }
    }

    fn close(&mut self, id: u32) {
        if let Some(Err(e)) = self.notifier.as_mut().map(|n| n.close(id)) {
            self.lose(e);
        }
    }

    fn clear(&mut self) {
        self.disown(|_| true);
        // Обірвалось — номери ще чинні, доки програма та сама: друга спроба — новим з'єднанням.
        for _ in 0..2 {
            self.sought = None;
            if self.shown.is_empty() || !self.connect() {
                break;
            }
            for (tag, id) in self.shown.clone() {
                self.close(id);
                if self.notifier.is_none() {
                    break;
                }
                self.shown.remove(&tag);
            }
        }
        self.shown.clear();
    }

    /// З'єднання зникло. Показане лишилось на екрані, доки програма та сама.
    fn lose(&mut self, why: NotifyError) {
        self.notifier = None;
        self.asked.clear();
        if why == NotifyError::OwnerChanged {
            self.shown.clear();
        }
    }

    fn connect(&mut self) -> bool {
        if self.notifier.is_none() && self.sought.is_none_or(|at| at.elapsed() > SEEK) {
            self.notifier = Notifier::connect_at(&self.bus).ok();
            self.sought = self.notifier.is_none().then(Instant::now);
            if let Some(notifier) = &mut self.notifier {
                if notifier.owner() != self.owner {
                    notifier.owner().clone_into(&mut self.owner);
                    self.shown.clear();
                }
                self.shown.values().for_each(|id| notifier.adopt(*id));
            }
        }
        self.notifier.is_some()
    }

    fn listen(&mut self) {
        loop {
            let Some(notifier) = &mut self.notifier else {
                return;
            };
            let event = match notifier.poll() {
                Ok(Some(event)) => event,
                Ok(None) => return,
                Err(e) => return self.lose(e),
            };
            match event {
                NoteEvent::Shown { ask, id } => self.known(ask, id),
                NoteEvent::Refused { ask } => {
                    self.asked.remove(&ask);
                }
                NoteEvent::Gone(id) => self.shown.retain(|_, shown| *shown != id),
                NoteEvent::Opened(id) => {
                    let tag = self.shown.iter().find(|(_, shown)| **shown == id);
                    if let Some((tag, _)) = tag {
                        self.opened.send(*tag);
                    }
                }
            }
        }
    }

    /// Програма сказала номер показаного.
    fn known(&mut self, ask: u32, id: u32) {
        let tag = self.asked.remove(&ask).and_then(|ask| ask.tag);
        // На зміну цьому вже просили інше, під тим самим номером: закрити його — закрити й те. Доки
        // програма не відповіла, на екрані це.
        let heir = self.asked.values().find(|ask| ask.old == id);
        let tag = tag.or_else(|| heir.and_then(|ask| ask.tag));
        let spare = match tag {
            // Програма дала інший номер: старе лишилось би назавжди.
            Some(tag) => self.shown.insert(tag, id).filter(|old| *old != id),
            // Непотрібне вже; але під цим самим номером могло стати інше, потрібне.
            None => (!self.shown.values().any(|shown| *shown == id)).then_some(id),
        };
        spare.into_iter().for_each(|id| self.close(id));
    }
}

#[cfg(test)]
#[path = "../../kg-platform-linux/tests/support/bus.rs"]
mod bus;
#[cfg(test)]
#[path = "../../kg-platform-linux/tests/support/fake_notify.rs"]
mod fake_notify;

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::bus::Bus;
    use super::fake_notify::{Asked, FakeNotify};
    use super::*;

    fn text(title: &str) -> Text {
        Text {
            title: title.into(),
            body: "",
            loud: false,
        }
    }

    fn tag(chat: i64) -> Tag {
        Tag::Chat(Seat::default(), chat)
    }

    fn shown(service: &FakeNotify, wanted: &str) -> u32 {
        match service.next() {
            Asked::Show { id, title, .. } if title == wanted => id,
            other => panic!("{other:?}"),
        }
    }

    /// Одна відмова не забуває показаного, і блокування прибирає все (`AUDIT.md` S171).
    #[test]
    fn a_refusal_does_not_leave_names_behind() {
        let bus = Bus::start("bell-refusal");
        let service = FakeNotify::start(&bus.socket, "other");
        let bell = Bell::start(bus.socket.clone()).unwrap();
        bell.show(tag(1), text("Оля"));
        let first = shown(&service, "Оля");
        service.refuse_next();
        bell.show(tag(2), text("Тарас"));
        assert_eq!(service.next(), Asked::Refused);
        bell.show(tag(3), text("Іван"));
        let third = shown(&service, "Іван");
        bell.clear();
        assert_eq!(service.next(), Asked::Close(first));
        assert_eq!(service.next(), Asked::Close(third));
    }

    /// Програма зависла: блокування не чекає, а показане пізніше прибирається одразу.
    #[test]
    fn what_a_stuck_service_shows_late_is_taken_away() {
        let bus = Bus::start("bell-stuck");
        let service = FakeNotify::start(&bus.socket, "other");
        let bell = Bell::start(bus.socket.clone()).unwrap();
        bell.show(tag(1), text("Оля"));
        let first = shown(&service, "Оля");
        service.hold(true);
        bell.show(tag(2), text("Тарас"));
        bell.show(tag(2), text("Тарас"));
        // Щоб обидва вже пішли до програми: інакше їх просто не показали б.
        service.wait_asked();
        std::thread::sleep(Duration::from_millis(100));
        bell.clear();
        // Прибрали — і прохання, яке спізнилось, уже не показують.
        bell.orders.send(Order::Show(0, tag(3), text("Іван")));
        bell.show(tag(4), text("Нове"));
        service.hold(false);
        let mut left = BTreeSet::from([first]);
        let mut titles = Vec::new();
        while !left.is_empty() || titles.len() < 3 {
            match service.next() {
                Asked::Show { id, title, .. } => {
                    left.insert(id);
                    if title == "Нове" {
                        bell.clear();
                    }
                    titles.push(title);
                }
                Asked::Close(id) => assert!(left.remove(&id), "closed twice"),
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(titles, ["Тарас", "Тарас", "Нове"]);
    }

    /// Дві зміни поспіль, а старе саме зникло: програма дає обом його номер, і закрити першу —
    /// закрити й другу (`AUDIT.md` C165).
    #[test]
    fn a_late_answer_does_not_take_the_next_note_away() {
        let bus = Bus::start("bell-heir");
        let service = FakeNotify::start(&bus.socket, "other");
        let bell = Bell::start(bus.socket.clone()).unwrap();
        bell.show(tag(1), text("Оля"));
        let id = shown(&service, "Оля");
        service.open(id);
        let opened = || {
            let begin = Instant::now();
            while bell.next().unwrap() != Some(tag(1)) {
                assert!(begin.elapsed() < Duration::from_secs(5));
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        opened();
        service.hold(true);
        bell.show(tag(1), text("Оля"));
        bell.show(tag(1), text("Оля"));
        // Щоб обидва пішли до програми, доки вона ще не сказала, що старе зникло.
        service.wait_asked();
        std::thread::sleep(Duration::from_millis(100));
        service.closed(id, 1);
        std::thread::sleep(Duration::from_millis(100));
        service.hold(false);
        assert_eq!([shown(&service, "Оля"), shown(&service, "Оля")], [id, id]);
        service.open(id);
        opened();
        bell.show(tag(2), text("Тарас"));
        shown(&service, "Тарас");
    }

    /// Натиснули — кажемо, про що; того, чого на екрані вже немає, не заступаємо.
    #[test]
    fn a_click_tells_the_chat_and_a_gone_note_is_forgotten() {
        let bus = Bus::start("bell-click");
        let service = FakeNotify::start(&bus.socket, "other");
        let bell = Bell::start(bus.socket.clone()).unwrap();
        bell.show(tag(1), text("Оля"));
        let mut id = shown(&service, "Оля");
        service.open(id);
        let begin = Instant::now();
        while bell.next().unwrap() != Some(tag(1)) {
            assert!(begin.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }
        service.closed(id, 2);
        // Чи встигла звістка про зникле раніше за прохання, наперед не відомо.
        loop {
            assert!(begin.elapsed() < Duration::from_secs(5));
            bell.show(tag(1), text("Оля"));
            match service.next() {
                Asked::Show { replaces: 0, .. } => break,
                Asked::Show { id: again, .. } => id = again,
                // Прохання, яке заступило наступне, ядро прибирає.
                Asked::Close(_) => continue,
                other => panic!("{other:?}"),
            }
            service.closed(id, 2);
        }
    }
}
