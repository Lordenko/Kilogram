//! Тримач вікна: процес між UI-процесом і композитором, завдяки якому вікно — одне
//! (`AUDIT.md` D87, S200; рішення власника 25/12/2026).
//!
//! UI-процес убивають при кожному блокуванні, бо Dart не вміє стерти ні чатів, ні пароля
//! (інваріант 17). Вікно Wayland гинуло б разом із ним. Тож вікно відкриває цей процес, а UI
//! говорить із ним замість композитора: наступний UI дістає те саме вікно.
//!
//! Через тримача йдуть натиснуті клавіші, зокрема пароль, а сам він блокування переживає. Тому він
//! нічого з них не розбирає, прочитане й відправлене стирає одразу, а процесові не можна ні
//! файлів, ні мережі ([`Sandbox::window`](crate::Sandbox::window)). Кадрів він не бачить: лише
//! передає дескриптори буферів.

#![deny(clippy::indexing_slicing, clippy::arithmetic_side_effects)]

mod relay;
#[rustfmt::skip]
mod tables;
#[cfg(test)]
mod tests;
mod wire;

use std::fmt;
use std::io::{ErrorKind, Read, Write};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;

use rustix::event::{PollFd, PollFlags, poll};
use rustix::io::Errno;

use relay::{Drag, Relay};
use wire::Broken;

use crate::{GivenReader, send_with, wayland_socket};

/// Клієнт, який не читає стільки, завис: інакше черга росла б без кінця.
const UNREAD_MAX: usize = 4 << 20;
/// Композитор не встигає — від клієнта поки не читаємо.
const UNSENT_MAX: usize = 1 << 20;

/// Наказ — чотири байти: дія й колір.
const ORDER: usize = 4;
const ATTACH: u8 = 1;
const KEEP: u8 = 2;
const COVER: u8 = 3;
const GROUND: u8 = 4;
/// Шляхи відпущених над вікном файлів — у канал, що йде з наказом.
const TAKE_DROP: u8 = 5;
const END_DROP: u8 = 6;
/// Скопійовану картинку — у канал, що йде з наказом.
const PASTE: u8 = 7;
/// Звістка назад — один байт. Вікно просили закрити, а в ньому нікого.
const CLOSING: u8 = 1;
/// [`COVER`] виконано: про це вже знає композитор.
const COVERED: u8 = 2;
/// Файли над вікном, їх понесли далі, їх відпустили.
const OVER: u8 = 3;
const AWAY: u8 = 4;
const DROPPED: u8 = 5;

/// Колір тла: червоний, зелений, синій.
pub type Color = [u8; 3];

/// Тримача немає, або він не слухає.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowLost;

impl fmt::Display for WindowLost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the window process is lost")
    }
}

impl std::error::Error for WindowLost {}

/// Що тримач сказав ядру відтоді, як слухали востаннє.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowNews {
    /// Вікно просили закрити, доки в ньому нікого.
    pub closing: bool,
    /// Скільки наказів [`WindowLink::cover`] виконано.
    pub covered: u32,
    /// Чи несуть над вікном файли; `None` — нічого нового.
    pub dragging: Option<bool>,
    /// Їх відпустили: далі [`WindowLink::take_drop`] або одразу [`WindowLink::end_drop`].
    pub dropped: bool,
}

/// Канал ядра до тримача. Не блокує ніколи.
#[derive(Debug)]
pub struct WindowLink(UnixStream);

impl WindowLink {
    /// `socket` — неблокувальний кінець [`crate::ipc_pair`].
    #[must_use]
    pub const fn new(socket: UnixStream) -> Self {
        Self(socket)
    }

    /// Далі у вікні малює той, хто на іншому кінці `client`.
    ///
    /// # Errors
    /// [`WindowLost`].
    pub fn attach(&self, client: &OwnedFd) -> Result<(), WindowLost> {
        self.give(ATTACH, client)
    }

    /// Шляхи відпущених файлів чужа програма хай пише просто в `to`: UI-процес їх не бачить
    /// (`AUDIT.md` S240). Нічого не відпускали — `to` закриється.
    ///
    /// # Errors
    /// [`WindowLost`].
    pub fn take_drop(&self, to: &OwnedFd) -> Result<(), WindowLost> {
        self.give(TAKE_DROP, to)
    }

    /// Відпущене прочитано чи не потрібне.
    ///
    /// # Errors
    /// [`WindowLost`].
    pub fn end_drop(&self) -> Result<(), WindowLost> {
        self.order([END_DROP, 0, 0, 0])
    }

    /// Скопійовану картинку хай пишуть просто в `to`. Скопійовано щось інше — `to` закриється.
    ///
    /// # Errors
    /// [`WindowLost`].
    pub fn paste(&self, to: &OwnedFd) -> Result<(), WindowLost> {
        self.give(PASTE, to)
    }

    fn give(&self, what: u8, fd: &OwnedFd) -> Result<(), WindowLost> {
        let sent = send_with(&self.0, &[what, 0, 0, 0], &[fd.as_fd()]);
        (sent.ok() == Some(ORDER)).then_some(()).ok_or(WindowLost)
    }

    /// Кадр того, хто зараз у вікні, лишити, доки не намалює наступний. Діє на одну заміну.
    ///
    /// # Errors
    /// [`WindowLost`].
    pub fn keep(&self) -> Result<(), WindowLost> {
        self.order([KEEP, 0, 0, 0])
    }

    /// Негайно прибрати з вікна все: лишається рівне тло. Не чекає, доки помре процес, який малював.
    /// `Ok` — наказ у дорозі, а виконано його, коли прийде [`WindowNews::covered`]: завислий тримач
    /// лишив би кадр на екрані (`AUDIT.md` S202).
    ///
    /// # Errors
    /// [`WindowLost`].
    pub fn cover(&self, [red, green, blue]: Color) -> Result<(), WindowLost> {
        self.order([COVER, red, green, blue])
    }

    /// Лише перефарбувати тло; хто малює у вікні, той малює далі.
    ///
    /// # Errors
    /// [`WindowLost`].
    pub fn ground(&self, [red, green, blue]: Color) -> Result<(), WindowLost> {
        self.order([GROUND, red, green, blue])
    }

    fn order(&self, order: [u8; ORDER]) -> Result<(), WindowLost> {
        let sent = (&self.0).write(&order);
        (sent.ok() == Some(ORDER)).then_some(()).ok_or(WindowLost)
    }

    /// Що нового.
    ///
    /// # Errors
    /// [`WindowLost`] — процесу більше немає, або він каже незрозуміле.
    pub fn news(&self) -> Result<WindowNews, WindowLost> {
        let mut said = [0; 16];
        let count = match (&self.0).read(&mut said) {
            Ok(0) => return Err(WindowLost),
            Ok(count) => count,
            Err(e) if [ErrorKind::WouldBlock, ErrorKind::Interrupted].contains(&e.kind()) => 0,
            Err(_) => return Err(WindowLost),
        };
        let mut news = WindowNews::default();
        for word in said.iter().take(count) {
            match *word {
                CLOSING => news.closing = true,
                COVERED => news.covered = news.covered.saturating_add(1),
                OVER => news.dragging = Some(true),
                AWAY => news.dragging = Some(false),
                DROPPED => (news.dragging, news.dropped) = (Some(false), true),
                _ => return Err(WindowLost),
            }
        }
        Ok(news)
    }
}

impl AsFd for WindowLink {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}

/// Робота самого процесу: тримає вікно, доки живі ядро й композитор. `core` — канал до ядра.
///
/// # Errors
/// [`WindowLost`]: композитора немає, він не вміє потрібного або обірвав зв'язок.
pub fn hold_window(core: OwnedFd) -> Result<(), WindowLost> {
    let path = wayland_socket().ok_or(WindowLost)?;
    let server = UnixStream::connect(path).map_err(|_| WindowLost)?;
    server.set_nonblocking(true).map_err(|_| WindowLost)?;
    let core = UnixStream::from(core);
    core.set_nonblocking(true).map_err(|_| WindowLost)?;
    let mut holder = Holder {
        relay: Relay::new([0; 3]).map_err(|Broken| WindowLost)?,
        server,
        core: GivenReader::new(core.try_clone().map_err(|_| WindowLost)?),
        news: core,
        order: Vec::with_capacity(ORDER),
        client: None,
        keep: false,
        covered: 0,
    };
    loop {
        match holder.turn() {
            Ok(true) => {}
            Ok(false) => return Ok(()),
            Err(Broken) => return Err(WindowLost),
        }
    }
}

/// Для фазингу: `script` — розмова, в якій і клієнт, і композитор кажуть будь-що. Хоч би що вони
/// казали, після [`WindowLink::cover`] від клієнта не лишається нічого.
#[doc(hidden)]
pub fn window_talk(script: &[u8]) {
    let _ = talk(script);
}

fn talk(mut script: &[u8]) -> Result<(), Broken> {
    let mut relay = Relay::new([0; 3])?;
    relay.meet_everything()?;
    while let Some(([what, object, opcode, len], rest)) = script.split_first_chunk() {
        let (body, rest) = rest
            .split_at_checked(usize::from(*len))
            .unwrap_or((rest, &[]));
        script = rest;
        match what % 8 {
            0 => match opcode {
                0 => relay.attach(false)?,
                _ => relay.ground([*object, *opcode, *len])?,
            },
            1 => relay.lose(true)?,
            2 => {
                relay.cover([*object, *opcode, *len])?;
                assert!(relay.is_covered(), "something of the client is left");
            }
            6 => {
                let to = || std::io::stderr().as_fd().try_clone_to_owned();
                match opcode % 3 {
                    0 => relay.take_drop(to().map_err(|_| Broken)?)?,
                    1 => relay.end_drop()?,
                    _ => relay.paste(to().map_err(|_| Broken)?)?,
                }
                relay.take_drags();
            }
            // Номери від сервера — в обох по одному байту.
            3 => {
                let object = 0xff00_0000 | u32::from(*object);
                relay.from_server.put(&message(object, *opcode, body)?);
                relay.serve_server()?;
            }
            4 => {
                relay
                    .from_server
                    .put(&message((*object).into(), *opcode, body)?);
                relay.serve_server()?;
            }
            _ => {
                relay
                    .from_client
                    .put(&message((*object).into(), *opcode, body)?);
                relay.serve_client()?;
            }
        }
        relay.to_server.take();
        relay.to_client.take();
    }
    Ok(())
}

/// Повідомлення з байтів, доповнених до слова.
fn message(object: u32, opcode: u8, body: &[u8]) -> Result<Vec<u8>, Broken> {
    let mut bytes = body.to_vec();
    bytes.resize(body.len().next_multiple_of(4), 0);
    let size = u32::try_from(bytes.len().saturating_add(wire::HEAD)).map_err(|_| Broken)?;
    let mut all = wire::words(&[object, size << 16 | u32::from(opcode)]);
    all.extend(bytes);
    Ok(all)
}

struct Holder {
    relay: Relay,
    server: UnixStream,
    core: GivenReader<UnixStream>,
    news: UnixStream,
    /// Недочитаний наказ.
    order: Vec<u8>,
    client: Option<UnixStream>,
    keep: bool,
    /// Виконані накази закрити вікно, про які композитор іще не знає.
    covered: u32,
}

impl Holder {
    /// `false` — ядро закрило канал.
    fn turn(&mut self) -> Result<bool, Broken> {
        self.flush()?;
        let [from_core, from_server, from_client] = self.wait()?;
        // Наказ «прибрати» — раніше за все, що ще встиг сказати клієнт.
        if from_core && !self.obey()? {
            return Ok(false);
        }
        if from_server && self.relay.from_server.fill(&self.server)? {
            self.relay.serve_server()?;
        }
        if from_client && let Some(client) = &self.client {
            match self.relay.from_client.fill(client) {
                Ok(_) => {}
                Err(Broken) => self.lose()?,
            }
        }
        if self.relay.ready() {
            self.relay.serve_client()?;
        }
        if self.relay.to_client.len() > UNREAD_MAX {
            self.lose()?;
        }
        if !self.relay.has_client() {
            self.client = None;
        }
        if self.relay.take_closing() {
            // Не вийшло сказати — канал повний чи закритий, і про це дізнаємось наступного оберту.
            let _ = self.news.write(&[CLOSING]);
        }
        for drag in self.relay.take_drags() {
            let word = match drag {
                Drag::Over => OVER,
                Drag::Away => AWAY,
                Drag::Dropped => DROPPED,
            };
            let _ = self.news.write(&[word]);
        }
        Ok(true)
    }

    fn flush(&mut self) -> Result<(), Broken> {
        self.relay.to_server.flush(&self.server)?;
        if self.relay.to_server.len() == 0 {
            for _ in 0..std::mem::take(&mut self.covered) {
                // Не вийшло сказати — ядро вб'є нас, коли мине строк.
                let _ = self.news.write(&[COVERED]);
            }
        }
        let Some(client) = &self.client else {
            return Ok(());
        };
        match self.relay.to_client.flush(client) {
            Ok(()) => Ok(()),
            Err(Broken) => {
                self.lose()?;
                self.relay.to_server.flush(&self.server)
            }
        }
    }

    fn lose(&mut self) -> Result<(), Broken> {
        self.client = None;
        self.relay.lose(std::mem::take(&mut self.keep))
    }

    /// Чекає, доки комусь буде що сказати.
    fn wait(&self) -> Result<[bool; 3], Broken> {
        let flags = |reads: bool, writes: usize| {
            let mut flags = PollFlags::empty();
            flags.set(PollFlags::IN, reads);
            flags.set(PollFlags::OUT, writes > 0);
            flags
        };
        let to_server = self.relay.to_server.len();
        let mut fds = vec![
            PollFd::new(&self.news, PollFlags::IN),
            PollFd::new(&self.server, flags(true, to_server)),
        ];
        if let Some(client) = &self.client {
            let reads = self.relay.ready() && to_server < UNSENT_MAX;
            fds.push(PollFd::new(
                client,
                flags(reads, self.relay.to_client.len()),
            ));
        }
        match poll(&mut fds, None) {
            Ok(_) | Err(Errno::INTR) => {}
            Err(_) => return Err(Broken),
        }
        // Обірваний канал дізнаємось із читання, тож `HUP` і `ERR` — теж привід читати.
        let reads = PollFlags::IN | PollFlags::HUP | PollFlags::ERR;
        let mut ready = fds.iter().map(|fd| fd.revents().intersects(reads));
        let mut next = || ready.next().unwrap_or(false);
        Ok([next(), next(), next()])
    }

    /// Виконує накази ядра. `false` — ядра більше немає.
    fn obey(&mut self) -> Result<bool, Broken> {
        loop {
            let mut part = [0; ORDER];
            let left = ORDER.saturating_sub(self.order.len());
            let to = part.get_mut(..left).ok_or(Broken)?;
            match self.core.read(to) {
                Ok(0) => return Ok(false),
                Ok(read) => self.order.extend(part.iter().take(read)),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(true),
                Err(_) => return Err(Broken),
            }
            let Some([what, red, green, blue]) = self.order.first_chunk().copied() else {
                continue;
            };
            self.order.clear();
            match what {
                ATTACH => {
                    let [client] = self.core.given().ok_or(Broken)?;
                    let client = UnixStream::from(client);
                    client.set_nonblocking(true).map_err(|_| Broken)?;
                    self.relay.attach(std::mem::take(&mut self.keep))?;
                    self.client = Some(client);
                }
                KEEP => self.keep = true,
                COVER => {
                    self.keep = false;
                    self.relay.cover([red, green, blue])?;
                    self.client = None;
                    self.covered = self.covered.saturating_add(1);
                }
                GROUND => self.relay.ground([red, green, blue])?,
                TAKE_DROP => {
                    let [to] = self.core.given().ok_or(Broken)?;
                    self.relay.take_drop(to)?;
                }
                END_DROP => self.relay.end_drop()?,
                PASTE => {
                    let [to] = self.core.given().ok_or(Broken)?;
                    self.relay.paste(to)?;
                }
                _ => return Err(Broken),
            }
        }
    }
}
