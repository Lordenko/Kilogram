//! З'єднання з шиною D-Bus через сокет Unix: автентифікація `EXTERNAL`, передача
//! дескрипторів (`SCM_RIGHTS`), кадри повідомлень. Лише клієнт, лише те, що потрібно logind.

use std::collections::VecDeque;
use std::fmt;
use std::io::{IoSlice, IoSliceMut};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::path::Path;
use std::time::{Duration, Instant};

use rustix::io::Errno;
use rustix::net::{
    AddressFamily, RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags, SocketAddrUnix, SocketFlags, SocketType, connect, recvmsg,
    sendmsg, socket_with,
};

use super::wire::{Kind, MAX_MESSAGE, Message, Value, WireError, frame_len};

/// Найбільше дескрипторів, які ми приймаємо з одним читанням. Решту ядро обріже
/// (`MSG_CTRUNC`), і з'єднання стане невалідним — це помилка, а не тихі втрати.
const MAX_FDS: usize = 8;

/// Найдовший рядок автентифікації: відповідь `OK <guid>` — 35 байтів.
const MAX_AUTH_LINE: usize = 512;

/// Помилка з'єднання. Без вмісту повідомлень і шляхів (інваріант 8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum BusError {
    /// Помилка ОС; код `errno`.
    Os(i32),
    /// Шина закрила з'єднання.
    Closed,
    /// Відповіді не було вчасно.
    Timeout,
    /// Шина відмовила в автентифікації чи передачі дескрипторів.
    Auth,
    /// Порушено формат повідомлення.
    Wire(WireError),
    /// Виклик повернув помилку D-Bus.
    Call,
    /// Відповідь не того вигляду, що чекали.
    Unexpected,
}

impl fmt::Display for BusError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Os(code) => write!(f, "d-bus socket error (errno {code})"),
            Self::Closed => f.write_str("d-bus connection closed"),
            Self::Timeout => f.write_str("d-bus call timed out"),
            Self::Auth => f.write_str("d-bus authentication failed"),
            Self::Wire(e) => e.fmt(f),
            Self::Call => f.write_str("d-bus call returned an error"),
            Self::Unexpected => f.write_str("unexpected d-bus reply"),
        }
    }
}

impl std::error::Error for BusError {}

impl From<Errno> for BusError {
    fn from(e: Errno) -> Self {
        Self::Os(crate::os_code(e))
    }
}

impl From<WireError> for BusError {
    fn from(e: WireError) -> Self {
        Self::Wire(e)
    }
}

/// Повідомлення разом із дескрипторами, що прийшли з ним.
#[derive(Debug)]
pub struct Received {
    pub message: Message,
    pub fds: Vec<OwnedFd>,
}

/// Клієнтське з'єднання з шиною.
#[derive(Debug)]
pub struct Connection {
    fd: OwnedFd,
    rbuf: Vec<u8>,
    rfds: VecDeque<OwnedFd>,
    pending: VecDeque<Received>,
    serial: u32,
    unique_name: String,
}

impl Connection {
    /// Підключається до сокета шини за `path`, проходить `AUTH EXTERNAL` і `Hello`. Кожен крок
    /// чекає не довше за `timeout`.
    pub fn connect(path: &Path, timeout: Duration) -> Result<Self, BusError> {
        let fd = socket_with(
            AddressFamily::UNIX,
            SocketType::STREAM,
            SocketFlags::CLOEXEC,
            None,
        )?;
        connect(&fd, &SocketAddrUnix::new(path)?)?;
        let mut conn = Self {
            fd,
            rbuf: Vec::new(),
            rfds: VecDeque::new(),
            pending: VecDeque::new(),
            serial: 0,
            unique_name: String::new(),
        };
        let deadline = Instant::now() + timeout;
        conn.authenticate(deadline)?;
        let reply = conn.call(
            Message::method_call(
                "org.freedesktop.DBus",
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
                "Hello",
                vec![],
            ),
            timeout,
        )?;
        match reply.message.body.as_slice() {
            [Value::Str(name)] => conn.unique_name.clone_from(name),
            _ => return Err(BusError::Unexpected),
        }
        Ok(conn)
    }

    /// Унікальне ім'я цього з'єднання на шині (`:1.42`).
    pub fn unique_name(&self) -> &str {
        &self.unique_name
    }

    fn authenticate(&mut self, deadline: Instant) -> Result<(), BusError> {
        let uid = rustix::process::geteuid().as_raw().to_string();
        let hex: String = uid.bytes().map(|b| format!("{b:02x}")).collect();
        self.write_all(format!("\0AUTH EXTERNAL {hex}\r\n").as_bytes(), &[])?;
        if !self.read_line(deadline)?.starts_with("OK ") {
            return Err(BusError::Auth);
        }
        // Дескриптори потрібні: logind віддає інгібітор сну саме дескриптором.
        self.write_all(b"NEGOTIATE_UNIX_FD\r\n", &[])?;
        if self.read_line(deadline)? != "AGREE_UNIX_FD" {
            return Err(BusError::Auth);
        }
        self.write_all(b"BEGIN\r\n", &[])
    }

    fn read_line(&mut self, deadline: Instant) -> Result<String, BusError> {
        loop {
            if let Some(end) = self.rbuf.windows(2).position(|w| w == b"\r\n") {
                let line: Vec<u8> = self.rbuf.drain(..end).collect();
                self.rbuf.drain(..2);
                return String::from_utf8(line).map_err(|_| BusError::Auth);
            }
            if self.rbuf.len() > MAX_AUTH_LINE {
                return Err(BusError::Auth);
            }
            self.fill(Some(deadline))?;
        }
    }

    /// Надсилає повідомлення з наступним `serial` і повертає його.
    pub fn send(&mut self, mut msg: Message, fds: &[BorrowedFd<'_>]) -> Result<u32, BusError> {
        self.serial = self.serial.checked_add(1).unwrap_or(1);
        msg.serial = self.serial;
        if !fds.is_empty() {
            let n = u32::try_from(fds.len()).map_err(|_| BusError::Unexpected)?;
            msg.fields
                .push((super::wire::field::UNIX_FDS, Value::U32(n)));
        }
        let bytes = msg.encode()?;
        self.write_all(&bytes, fds)?;
        Ok(self.serial)
    }

    /// Виклик методу з очікуванням відповіді. Інші повідомлення, що прийдуть тим часом,
    /// лишаються в черзі для [`Self::receive`].
    pub fn call(&mut self, msg: Message, timeout: Duration) -> Result<Received, BusError> {
        let serial = self.send(msg, &[])?;
        let deadline = Instant::now() + timeout;
        loop {
            while let Some(r) = self.next_message()? {
                if r.message.reply_serial() == Some(serial) {
                    return match r.message.kind {
                        Kind::MethodReturn => Ok(r),
                        _ => Err(BusError::Call),
                    };
                }
                self.pending.push_back(r);
            }
            self.fill(Some(deadline))?;
        }
    }

    /// Наступне повідомлення без очікування: спершу з черги, далі — що вже є в сокеті.
    pub fn receive(&mut self) -> Result<Option<Received>, BusError> {
        if let Some(r) = self.pending.pop_front() {
            return Ok(Some(r));
        }
        loop {
            if let Some(r) = self.next_message()? {
                return Ok(Some(r));
            }
            match self.fill(None) {
                Ok(()) => {}
                Err(BusError::Os(code)) if code == Errno::AGAIN.raw_os_error() => return Ok(None),
                Err(e) => return Err(e),
            }
        }
    }

    /// Розбирає повне повідомлення з буфера, якщо воно вже там.
    fn next_message(&mut self) -> Result<Option<Received>, BusError> {
        let Some(len) = frame_len(&self.rbuf)? else {
            return Ok(None);
        };
        if self.rbuf.len() < len {
            return Ok(None);
        }
        let message = Message::decode(self.rbuf.get(..len).ok_or(BusError::Unexpected)?)?;
        self.rbuf.drain(..len);
        let n = usize::try_from(message.unix_fds()).map_err(|_| BusError::Unexpected)?;
        if n > self.rfds.len() {
            return Err(BusError::Unexpected);
        }
        let fds = self.rfds.drain(..n).collect();
        Ok(Some(Received { message, fds }))
    }

    /// Читає з сокета. `deadline` — блокувальне читання з `poll` до строку; `None` — без
    /// очікування (`EAGAIN`, якщо даних немає).
    fn fill(&mut self, deadline: Option<Instant>) -> Result<(), BusError> {
        if let Some(deadline) = deadline {
            let left = deadline
                .checked_duration_since(Instant::now())
                .ok_or(BusError::Timeout)?;
            let ts = rustix::event::Timespec::try_from(left).map_err(|_| BusError::Timeout)?;
            let mut pfd = [rustix::event::PollFd::new(
                &self.fd,
                rustix::event::PollFlags::IN,
            )];
            if rustix::event::poll(&mut pfd, Some(&ts))? == 0 {
                return Err(BusError::Timeout);
            }
        }
        if self.rbuf.len() > MAX_MESSAGE.saturating_mul(2) {
            return Err(BusError::Wire(WireError::TooLarge));
        }
        let mut chunk = [0u8; 4096];
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(MAX_FDS))];
        let mut control = RecvAncillaryBuffer::new(&mut space);
        let msg = recvmsg(
            &self.fd,
            &mut [IoSliceMut::new(&mut chunk)],
            &mut control,
            RecvFlags::DONTWAIT | RecvFlags::CMSG_CLOEXEC,
        )?;
        if msg.flags.contains(rustix::net::ReturnFlags::CTRUNC) {
            return Err(BusError::Unexpected);
        }
        for m in control.drain() {
            if let RecvAncillaryMessage::ScmRights(fds) = m {
                self.rfds.extend(fds);
            }
        }
        if msg.bytes == 0 {
            return Err(BusError::Closed);
        }
        self.rbuf
            .extend_from_slice(chunk.get(..msg.bytes).ok_or(BusError::Unexpected)?);
        Ok(())
    }

    /// Пише все; дескриптори йдуть із першим шматком.
    fn write_all(&mut self, mut bytes: &[u8], fds: &[BorrowedFd<'_>]) -> Result<(), BusError> {
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(MAX_FDS))];
        let mut control = SendAncillaryBuffer::new(&mut space);
        if !fds.is_empty() && !control.push(SendAncillaryMessage::ScmRights(fds)) {
            return Err(BusError::Unexpected);
        }
        let mut first = true;
        while !bytes.is_empty() {
            let n = if first {
                sendmsg(
                    &self.fd,
                    &[IoSlice::new(bytes)],
                    &mut control,
                    SendFlags::NOSIGNAL,
                )
            } else {
                rustix::net::send(&self.fd, bytes, SendFlags::NOSIGNAL)
            };
            let n = match n {
                Ok(n) => n,
                Err(Errno::INTR) => continue,
                Err(e) => return Err(e.into()),
            };
            first = false;
            bytes = bytes.get(n..).ok_or(BusError::Unexpected)?;
        }
        Ok(())
    }
}

impl AsFd for Connection {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }
}
