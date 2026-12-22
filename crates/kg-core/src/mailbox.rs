//! Черга від допоміжного потоку до головного: поруч із повідомленням — `eventfd`, на якому
//! головний потік чекає разом із рештою дескрипторів.

use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError, TryRecvError};
use std::time::Duration;

use rustix::event::{EventfdFlags, eventfd};

/// Усі потоки, що писали сюди, зникли.
#[derive(Debug)]
pub(crate) struct Closed;

pub(crate) struct Outbox<T> {
    to: mpsc::Sender<T>,
    wake: Arc<OwnedFd>,
}

pub(crate) struct Inbox<T> {
    from: mpsc::Receiver<T>,
    wake: Arc<OwnedFd>,
}

pub(crate) fn mailbox<T>() -> io::Result<(Outbox<T>, Inbox<T>)> {
    let (to, from) = mpsc::channel();
    let flags = EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK;
    let wake = Arc::new(eventfd(0, flags)?);
    let theirs = Arc::clone(&wake);
    Ok((Outbox { to, wake: theirs }, Inbox { from, wake }))
}

impl<T> Clone for Outbox<T> {
    fn clone(&self) -> Self {
        Self {
            to: self.to.clone(),
            wake: Arc::clone(&self.wake),
        }
    }
}

impl<T> Outbox<T> {
    pub(crate) fn send(&self, message: T) {
        // Нікому слухати — головний потік уже виходить.
        if self.to.send(message).is_ok() {
            let _ = rustix::io::write(&*self.wake, &1u64.to_ne_bytes());
        }
    }
}

impl<T> Inbox<T> {
    /// Наступне повідомлення; `None` — поки немає.
    pub(crate) fn next(&self) -> Result<Option<T>, Closed> {
        // Спершу лічильник, потім черга: повідомлення, що прийде між ними, знову його збільшить.
        let _ = rustix::io::read(&*self.wake, &mut [0; 8]);
        match self.from.try_recv() {
            Ok(message) => Ok(Some(message)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(Closed),
        }
    }

    /// Чекає, доки зникнуть усі, хто пише, але на кожне повідомлення — не довше за `limit`.
    pub(crate) fn drain(self, limit: Duration) {
        while !matches!(
            self.from.recv_timeout(limit),
            Err(RecvTimeoutError::Disconnected | RecvTimeoutError::Timeout)
        ) {}
    }
}

/// Стає читабельним, коли є повідомлення.
impl<T> AsFd for Inbox<T> {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.wake.as_fd()
    }
}
