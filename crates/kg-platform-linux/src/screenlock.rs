//! Блокування екрана, про яке каже композитор: протокол Wayland `hyprland_lock_notifier_v1`
//! (інваріант 4; `AUDIT.md` D32). `hyprlock`, запущений напряму, logind не бачить, а композитор
//! бачить будь-який екран блокування.
//!
//! Клієнт знає рівно цей протокол: реєстр, одна прив'язка, дві події. Композитор без нього —
//! [`ScreenLockError::Unavailable`]; GNOME і KDE кажуть про блокування через logind.

use std::fmt;
use std::io::{ErrorKind, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

const INTERFACE: &str = "hyprland_lock_notifier_v1";

// Номери об'єктів: 1 — дисплей за протоколом, решту призначаємо самі.
const DISPLAY: u32 = 1;
const REGISTRY: u32 = 2;
const LISTED: u32 = 3;
const NOTIFIER: u32 = 4;
const NOTIFICATION: u32 = 5;
const BOUND: u32 = 6;

/// Скільки чекати на відповідь композитора під час підключення.
const TIMEOUT: Duration = Duration::from_secs(5);
/// Довшого повідомлення libwayland не шле.
const MESSAGE_MAX: usize = 4096;
/// Читань за один [`ScreenLockMonitor::poll`]: далі — інші справи ядра.
const READS: usize = 16;

/// Чому композитор не скаже про блокування.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ScreenLockError {
    /// Сесія без композитора, або протоколу в ньому немає: питати ще раз марно.
    Unavailable,
    /// З'єднання обірвалось чи відповідь не за протоколом.
    Lost,
}

impl fmt::Display for ScreenLockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unavailable => "the compositor does not report screen locks",
            Self::Lost => "the compositor connection is lost",
        })
    }
}

impl std::error::Error for ScreenLockError {}

/// Підписка. Дескриптор стає читабельним, коли є що обробити, — тоді [`Self::poll`].
#[derive(Debug)]
pub struct ScreenLockMonitor {
    socket: UnixStream,
    messages: Messages,
    /// Екран уже був заблокований, коли ми підключились.
    locked: bool,
}

impl ScreenLockMonitor {
    /// Підключається до композитора сесії: `WAYLAND_DISPLAY` у `XDG_RUNTIME_DIR`. Чекає на нього,
    /// тож не з головного потоку ядра.
    pub fn connect() -> Result<Self, ScreenLockError> {
        let path = crate::wayland_socket().ok_or(ScreenLockError::Unavailable)?;
        Self::connect_at(&path)
    }

    /// Підключається до сокета за шляхом.
    pub fn connect_at(path: &Path) -> Result<Self, ScreenLockError> {
        // Композитор міг саме перезапускатись, тож це не доказ, що протоколу немає.
        let socket = UnixStream::connect(path).map_err(|_| ScreenLockError::Lost)?;
        let timeouts = socket.set_read_timeout(Some(TIMEOUT));
        timeouts
            .and_then(|()| socket.set_write_timeout(Some(TIMEOUT)))
            .map_err(|_| ScreenLockError::Lost)?;
        let mut monitor = Self {
            socket,
            messages: Messages::default(),
            locked: false,
        };
        monitor.send(DISPLAY, 1, &REGISTRY.to_ne_bytes())?;
        monitor.send(DISPLAY, 0, &LISTED.to_ne_bytes())?;
        let mut name = None;
        monitor.until_done(LISTED, |message| {
            if message.object == REGISTRY && message.opcode == 0 {
                name = name.or_else(|| global(&message.body));
            }
        })?;
        let name = name.ok_or(ScreenLockError::Unavailable)?;
        monitor.send(REGISTRY, 0, &bind(name))?;
        monitor.send(NOTIFIER, 1, &NOTIFICATION.to_ne_bytes())?;
        monitor.send(DISPLAY, 0, &BOUND.to_ne_bytes())?;
        let mut locked = false;
        monitor.until_done(BOUND, |message| locked |= message.says_locked())?;
        monitor.locked = locked;
        let nonblocking = monitor.socket.set_nonblocking(true);
        nonblocking.map_err(|_| ScreenLockError::Lost)?;
        Ok(monitor)
    }

    /// Чи заблоковано екран від попереднього виклику; без очікування. Помилка — монітора більше
    /// немає.
    pub fn poll(&mut self) -> Result<bool, ScreenLockError> {
        let mut locked = std::mem::take(&mut self.locked);
        for _ in 0..READS {
            let more = self.read()?;
            while let Some(message) = self.messages.next()? {
                if message.is_error() {
                    return Err(ScreenLockError::Lost);
                }
                locked |= message.says_locked();
            }
            if !more {
                break;
            }
        }
        Ok(locked)
    }

    fn until_done(
        &mut self,
        callback: u32,
        mut seen: impl FnMut(&Event),
    ) -> Result<(), ScreenLockError> {
        loop {
            while let Some(message) = self.messages.next()? {
                if message.is_error() {
                    return Err(ScreenLockError::Lost);
                }
                if message.object == callback {
                    return Ok(());
                }
                seen(&message);
            }
            if !self.read()? {
                return Err(ScreenLockError::Lost);
            }
        }
    }

    /// `false` — поки нічого.
    fn read(&mut self) -> Result<bool, ScreenLockError> {
        let mut chunk = [0; MESSAGE_MAX];
        match self.socket.read(&mut chunk) {
            Ok(0) => Err(ScreenLockError::Lost),
            Ok(n) => {
                self.messages.0.extend(chunk.iter().take(n));
                Ok(true)
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => Ok(true),
            Err(e) if e.kind() == ErrorKind::WouldBlock => Ok(false),
            Err(_) => Err(ScreenLockError::Lost),
        }
    }

    fn send(&mut self, object: u32, opcode: u32, body: &[u8]) -> Result<(), ScreenLockError> {
        let size = u32::try_from(8 + body.len()).map_err(|_| ScreenLockError::Lost)?;
        let mut frame = object.to_ne_bytes().to_vec();
        frame.extend((size << 16 | opcode).to_ne_bytes());
        frame.extend(body);
        let sent = self.socket.write_all(&frame);
        sent.map_err(|_| ScreenLockError::Lost)
    }
}

impl AsFd for ScreenLockMonitor {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.socket.as_fd()
    }
}

/// Подія композитора.
#[derive(Debug)]
struct Event {
    object: u32,
    opcode: u16,
    body: Vec<u8>,
}

impl Event {
    const fn is_error(&self) -> bool {
        self.object == DISPLAY && self.opcode == 0
    }

    const fn says_locked(&self) -> bool {
        self.object == NOTIFICATION && self.opcode == 0
    }
}

/// Прийняті, але ще не розібрані байти.
#[derive(Debug, Default)]
struct Messages(std::collections::VecDeque<u8>);

impl Messages {
    fn next(&mut self) -> Result<Option<Event>, ScreenLockError> {
        let mut head = [0; 8];
        if self.0.len() < head.len() {
            return Ok(None);
        }
        for (to, from) in head.iter_mut().zip(&self.0) {
            *to = *from;
        }
        let [a, b, c, d, e, f, g, h] = head;
        let word = u32::from_ne_bytes([e, f, g, h]);
        let size = usize::try_from(word >> 16).map_err(|_| ScreenLockError::Lost)?;
        if !(head.len()..=MESSAGE_MAX).contains(&size) {
            return Err(ScreenLockError::Lost);
        }
        if self.0.len() < size {
            return Ok(None);
        }
        Ok(Some(Event {
            object: u32::from_ne_bytes([a, b, c, d]),
            opcode: u16::try_from(word & 0xffff).unwrap_or(u16::MAX),
            body: self.0.drain(..size).skip(head.len()).collect(),
        }))
    }
}

/// Розбирає довільні байти, як відповідь композитора: лише для цілі фазингу `wayland_events`.
#[doc(hidden)]
pub fn parse_events(bytes: &[u8]) {
    let mut messages = Messages::default();
    messages.0.extend(bytes);
    while let Ok(Some(event)) = messages.next() {
        assert!(event.body.len() <= MESSAGE_MAX, "a message over the limit");
        let _ = global(&event.body);
    }
}

/// Номер, під яким реєстр оголосив наш протокол: `name`, рядок `interface`, `version`.
fn global(body: &[u8]) -> Option<u32> {
    let (name, rest) = body.split_first_chunk::<4>()?;
    let (len, text) = rest.split_first_chunk::<4>()?;
    let len = usize::try_from(u32::from_ne_bytes(*len)).ok()?;
    let text = text.get(..len)?.strip_suffix(b"\0")?;
    (text == INTERFACE.as_bytes()).then(|| u32::from_ne_bytes(*name))
}

/// `wl_registry.bind`: рядок — із нулем у кінці й вирівняний до чотирьох байтів.
fn bind(name: u32) -> Vec<u8> {
    let mut text = INTERFACE.as_bytes().to_vec();
    text.push(0);
    let len = u32::try_from(text.len()).unwrap_or(0);
    text.resize(text.len().next_multiple_of(4), 0);
    let mut body = name.to_ne_bytes().to_vec();
    body.extend(len.to_ne_bytes());
    body.extend(text);
    body.extend(1u32.to_ne_bytes());
    body.extend(NOTIFIER.to_ne_bytes());
    body
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;
    use std::path::PathBuf;

    use super::*;

    fn event(object: u32, opcode: u32, body: &[u8]) -> Vec<u8> {
        let size = u32::try_from(8 + body.len()).unwrap();
        let mut out = object.to_ne_bytes().to_vec();
        out.extend((size << 16 | opcode).to_ne_bytes());
        out.extend(body);
        out
    }

    fn announce(name: u32, interface: &str) -> Vec<u8> {
        let mut body = name.to_ne_bytes().to_vec();
        let mut text = interface.as_bytes().to_vec();
        text.push(0);
        body.extend(u32::try_from(text.len()).unwrap().to_ne_bytes());
        text.resize(text.len().next_multiple_of(4), 0);
        body.extend(text);
        body.extend(1u32.to_ne_bytes());
        event(REGISTRY, 0, &body)
    }

    /// Композитор, що відповідає рівно тим, що йому дали: на реєстр і на прив'язку.
    fn serve(
        name: &str,
        listed: Vec<u8>,
        bound: Vec<u8>,
    ) -> (PathBuf, std::thread::JoinHandle<UnixStream>) {
        let path = std::env::temp_dir().join(format!("kg-wl-{name}-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        let server = std::thread::spawn(move || {
            let (mut client, _) = listener.accept().unwrap();
            let mut request = [0; 24];
            client.read_exact(&mut request).unwrap();
            client.write_all(&listed).unwrap();
            client.write_all(&event(LISTED, 0, &[0; 4])).unwrap();
            // Прив'язка: заголовок, номер, довжина, 28 байтів імені, версія й номер об'єкта.
            let mut request = [0; 8 + 4 + 4 + 28 + 4 + 4 + 12 + 12];
            if client.read_exact(&mut request).is_ok() {
                client.write_all(&bound).unwrap();
                client.write_all(&event(BOUND, 0, &[0; 4])).unwrap();
            }
            client
        });
        (path, server)
    }

    #[test]
    fn locks_are_reported_once_and_unlocks_are_ignored() {
        let globals = [announce(1, "wl_seat"), announce(26, INTERFACE)].concat();
        let (path, server) = serve("lock", globals, Vec::new());
        let mut monitor = ScreenLockMonitor::connect_at(&path).unwrap();
        let mut compositor = server.join().unwrap();
        assert_eq!(monitor.poll(), Ok(false));
        compositor.write_all(&event(NOTIFICATION, 0, &[])).unwrap();
        assert_eq!(monitor.poll(), Ok(true));
        assert_eq!(monitor.poll(), Ok(false));
        compositor.write_all(&event(NOTIFICATION, 1, &[])).unwrap();
        assert_eq!(monitor.poll(), Ok(false));
        drop(compositor);
        assert_eq!(monitor.poll(), Err(ScreenLockError::Lost));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_screen_locked_before_us_counts() {
        let (path, server) = serve("early", announce(3, INTERFACE), event(NOTIFICATION, 0, &[]));
        let mut monitor = ScreenLockMonitor::connect_at(&path).unwrap();
        assert_eq!(monitor.poll(), Ok(true));
        drop(server.join().unwrap());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_compositor_without_the_protocol_is_unavailable() {
        let (path, server) = serve("none", announce(1, "wl_seat"), Vec::new());
        let error = ScreenLockMonitor::connect_at(&path).unwrap_err();
        assert_eq!(error, ScreenLockError::Unavailable);
        drop(server.join().unwrap());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn broken_messages_stop_the_monitor() {
        for size in [0u32, 7, 4097, 0xffff] {
            let head = [DISPLAY.to_ne_bytes(), (size << 16).to_ne_bytes()].concat();
            let mut messages = Messages(head.into());
            assert_eq!(messages.next().unwrap_err(), ScreenLockError::Lost);
        }
        let mut short = Messages(event(2, 0, &[1, 2, 3, 4])[..11].to_vec().into());
        assert!(short.next().unwrap().is_none());
        for bad in [&[][..], &[1, 0, 0, 0], &[1, 0, 0, 0, 200, 0, 0, 0, 1]] {
            assert_eq!(global(bad), None);
        }
    }

    #[test]
    fn a_missing_socket_is_worth_another_try() {
        let path = std::env::temp_dir().join(format!("kg-no-wayland-{}", std::process::id()));
        let error = ScreenLockMonitor::connect_at(&path).unwrap_err();
        assert_eq!(error, ScreenLockError::Lost);
    }
}
