//! Медіаклавіші в окремому потоці: сесійна шина — чужий процес і може не відповідати, а головний
//! потік не чекає ні на кого (правило 12 зони `kg-core`).
//!
//! Що казати, вирішує [`crate::daemon`]; тут — лише з'єднання. Музики немає чи профіль заблоковано —
//! немає й самого імені на шині ([`Keys::clear`]), навіть якщо саме з'єднувались.

use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use kg_platform_linux::{MediaKey, MediaKeys, MediaState};
use rustix::event::{PollFd, PollFlags, poll};

use crate::mailbox::{Closed, Inbox, Outbox, mailbox};
use crate::pace::Pace;

/// Шини немає чи ім'я зайняте: пробувати знову не частіше.
const SEEK: Duration = Duration::from_secs(10);
/// Натисків на секунду. Натиснути може й чужа програма, а кожен — це новий декодер.
const PRESSES: u32 = 5;

enum Order {
    /// Перше — котрий раз усе прибирали, коли про це просили.
    Show(u32, MediaState),
    Clear,
}

/// Ручка головного потоку.
pub(crate) struct Keys {
    orders: Outbox<Order>,
    era: Arc<AtomicU32>,
    pressed: Inbox<MediaKey>,
}

impl Keys {
    pub(crate) fn start(bus: PathBuf) -> io::Result<Self> {
        let (orders, inbox) = mailbox()?;
        let (outbox, pressed) = mailbox()?;
        let era = Arc::new(AtomicU32::new(0));
        let listener = Listener {
            bus,
            era: era.clone(),
            keys: None,
            sought: None,
            pace: Pace::new(PRESSES, Duration::from_secs(1)),
            pressed: outbox,
        };
        std::thread::Builder::new()
            .name("kg-keys".into())
            .spawn(move || listener.run(&inbox))?;
        Ok(Self {
            orders,
            era,
            pressed,
        })
    }

    pub(crate) fn show(&self, state: MediaState) {
        let era = self.era.load(Ordering::SeqCst);
        self.orders.send(Order::Show(era, state));
    }

    /// Зникає з шини: випереджає прохання, які ще в черзі.
    pub(crate) fn clear(&self) {
        self.era.fetch_add(1, Ordering::SeqCst);
        self.orders.send(Order::Clear);
    }

    /// Що натиснули; `None` — поки нічого.
    pub(crate) fn next(&self) -> Result<Option<MediaKey>, Closed> {
        self.pressed.next()
    }

    pub(crate) fn ready(&self) -> BorrowedFd<'_> {
        self.pressed.as_fd()
    }
}

struct Listener {
    bus: PathBuf,
    era: Arc<AtomicU32>,
    keys: Option<MediaKeys>,
    /// Коли востаннє не вийшло з'явитись на шині.
    sought: Option<Instant>,
    pace: Pace,
    pressed: Outbox<MediaKey>,
}

impl Listener {
    fn run(mut self, orders: &Inbox<Order>) {
        loop {
            loop {
                match orders.next() {
                    Ok(Some(Order::Show(era, state))) => self.show(era, state),
                    Ok(Some(Order::Clear)) => self.keys = None,
                    Ok(None) => break,
                    // Ядро виходить: ім'я зникне разом зі з'єднанням.
                    Err(Closed) => return,
                }
            }
            self.listen();
            if self.keys.as_ref().is_some_and(MediaKeys::has_buffered) {
                continue;
            }
            let mut fds = vec![PollFd::from_borrowed_fd(orders.as_fd(), PollFlags::IN)];
            if let Some(keys) = &self.keys {
                fds.push(PollFd::from_borrowed_fd(keys.as_fd(), PollFlags::IN));
            }
            // Перервав сигнал — подивимось іще раз.
            let _ = poll(&mut fds, None);
        }
    }

    fn show(&mut self, era: u32, state: MediaState) {
        let current = |own: &Self| own.era.load(Ordering::SeqCst) == era;
        if !current(self) {
            return;
        }
        if let Some(keys) = &mut self.keys {
            if keys.show(state).is_err() {
                self.keys = None;
            }
        } else if self.sought.is_none_or(|at| at.elapsed() > SEEK) {
            self.keys = MediaKeys::connect_at(&self.bus, state).ok();
            self.sought = self.keys.is_none().then(Instant::now);
            // З'єднання буває й довгим, а людина за цей час могла заблокувати.
            if !current(self) {
                self.keys = None;
            }
        }
    }

    /// Не більше одного натиску за раз: хто натискає без кінця, не мусить затримати «прибрати».
    fn listen(&mut self) {
        match self.keys.as_mut().map(MediaKeys::poll) {
            Some(Ok(Some(key))) if self.pace.allows(Instant::now()) => self.pressed.send(key),
            Some(Ok(_)) | None => {}
            // Шина зникла: з'явимось знову, коли музика зміниться.
            Some(Err(_)) => self.keys = None,
        }
    }
}
