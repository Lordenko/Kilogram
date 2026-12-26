//! З'єднання з шиною D-Bus через сокет Unix: автентифікація `EXTERNAL`, передача
//! дескрипторів (`SCM_RIGHTS`), кадри повідомлень. Лише те, що потрібно logind,
//! порталу, сповіщенням і медіаклавішам.
//!
//! Адресно писати нам може будь-хто на шині, тож повідомлення, яке ми не розбираємо (більше
//! за [`MAX_MESSAGE`], не за форматом тіла), пропускається разом зі своїми дескрипторами, а
//! з'єднання живе далі: інакше чужий процес рвав би його знову й знову (`AUDIT.md` P8).

use std::collections::VecDeque;
use std::fmt;
use std::io::{IoSlice, IoSliceMut};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::path::Path;
use std::time::{Duration, Instant};

use rustix::io::Errno;
use rustix::net::{
    AddressFamily, RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, ReturnFlags,
    SendAncillaryBuffer, SendAncillaryMessage, SendFlags, SocketAddrUnix, SocketFlags, SocketType,
    connect, recvmsg, sendmsg, socket_with,
};

use super::wire::{
    Kind, MAX_MESSAGE, Message, Value, WireError, field, frame_len, header_fds, header_len,
};

/// Ім'я й відправник відповідей самої шини.
pub const BUS_NAME: &str = "org.freedesktop.DBus";

/// Дескрипторів в одному `SCM_RIGHTS` — до `SCM_MAX_FD` ядра (253): менший буфер дав би
/// `MSG_CTRUNC` на чужому повідомленні з багатьма дескрипторами, і потік розсинхронізувався б.
const MAX_FDS: usize = 253;

/// Найдовший рядок автентифікації: відповідь `OK <guid>` — 35 байтів.
const MAX_AUTH_LINE: usize = 512;

/// Найбільше повідомлень, що чекають у черзі, поки йде виклик. Більше — помилка, а не
/// необмежена пам'ять.
const MAX_PENDING: usize = 256;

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
    /// Порушено формат потоку: кадр не розділити.
    Wire(WireError),
    /// Виклик повернув помилку D-Bus.
    Call,
    /// Виклик повернув `org.freedesktop.DBus.Error.NameHasNoOwner`.
    NoOwner,
    /// Відповідь не того вигляду, що чекали.
    Unexpected,
    /// Черга повідомлень переповнена.
    Overflow,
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
            Self::NoOwner => f.write_str("d-bus name has no owner"),
            Self::Unexpected => f.write_str("unexpected d-bus reply"),
            Self::Overflow => f.write_str("d-bus message queue overflow"),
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

/// Що дав буфер читання.
enum Next {
    Message(Received),
    /// Кадр пропущено (більший за ліміт чи тіло не за форматом) — читати далі.
    Skipped,
    /// Даних ще мало.
    More,
}

/// Клієнтське з'єднання з шиною.
#[derive(Debug)]
pub struct Connection {
    fd: OwnedFd,
    rbuf: Vec<u8>,
    rfds: VecDeque<OwnedFd>,
    pending: VecDeque<Received>,
    /// Скільки байтів пропущеного кадру ще не прочитано.
    skip: usize,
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
        let addr = SocketAddrUnix::new(path)?;
        loop {
            match connect(&fd, &addr) {
                Err(Errno::INTR) => {}
                r => break r?,
            }
        }
        let mut conn = Self {
            fd,
            rbuf: Vec::new(),
            rfds: VecDeque::new(),
            pending: VecDeque::new(),
            skip: 0,
            serial: 0,
            unique_name: String::new(),
        };
        let deadline = Instant::now() + timeout;
        conn.authenticate(deadline)?;
        let reply = conn.call(
            Message::method_call(BUS_NAME, "/org/freedesktop/DBus", BUS_NAME, "Hello", vec![]),
            BUS_NAME,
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

    /// uid процесу, що слухає сокет шини (`SO_PEERCRED`): для системної шини — root.
    pub fn peer_uid(&self) -> Result<u32, BusError> {
        Ok(rustix::net::sockopt::socket_peercred(&self.fd)?
            .uid
            .as_raw())
    }

    /// Чи лишились у буфері прочитані, але не оброблені дані: тоді дескриптор може не стати
    /// читабельним, а [`Self::receive`] однаково є що віддати.
    /// Неповний кадр — ні: його решту принесе читабельний дескриптор.
    pub fn has_buffered(&self) -> bool {
        if !self.pending.is_empty() || (self.skip > 0 && !self.rbuf.is_empty()) {
            return true;
        }
        match frame_len(&self.rbuf) {
            // Помилку `receive` поверне одразу.
            Err(_) => true,
            Ok(None) => false,
            Ok(Some(total)) if total > MAX_MESSAGE => {
                matches!(header_len(&self.rbuf), Ok(Some(h)) if self.rbuf.len() >= h)
                    || header_len(&self.rbuf).is_err()
            }
            Ok(Some(total)) => self.rbuf.len() >= total,
        }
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
            msg.fields.push((field::UNIX_FDS, Value::U32(n)));
        }
        let bytes = msg.encode()?;
        self.write_all(&bytes, fds)?;
        Ok(self.serial)
    }

    /// Виклик методу з очікуванням відповіді від `from` — унікального імені того, кого
    /// викликаємо, чи [`BUS_NAME`]. Відповіддю вважається лише `method_return` чи `error` з
    /// нашим `serial` і від `from`: serial передбачуваний, і сигнал чужого процесу з
    /// підставленим `REPLY_SERIAL` за відповідь не пройде. Інші повідомлення лишаються в черзі
    /// для [`Self::receive`].
    pub fn call(
        &mut self,
        msg: Message,
        from: &str,
        timeout: Duration,
    ) -> Result<Received, BusError> {
        let serial = self.send(msg, &[])?;
        let deadline = Instant::now() + timeout;
        loop {
            loop {
                match self.next()? {
                    Next::Message(r) => {
                        let m = &r.message;
                        let reply = matches!(m.kind, Kind::MethodReturn | Kind::Error)
                            && m.reply_serial() == Some(serial)
                            && m.sender() == Some(from);
                        if reply {
                            return match m.kind {
                                Kind::MethodReturn => Ok(r),
                                _ if m.error_name()
                                    == Some("org.freedesktop.DBus.Error.NameHasNoOwner") =>
                                {
                                    Err(BusError::NoOwner)
                                }
                                _ => Err(BusError::Call),
                            };
                        }
                        if self.pending.len() >= MAX_PENDING {
                            return Err(BusError::Overflow);
                        }
                        self.pending.push_back(r);
                    }
                    Next::Skipped => {}
                    Next::More => break,
                }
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
            match self.next()? {
                Next::Message(r) => return Ok(Some(r)),
                Next::Skipped => {}
                Next::More => match self.fill(None) {
                    Ok(()) => {}
                    Err(BusError::Os(code)) if code == Errno::AGAIN.raw_os_error() => {
                        return Ok(None);
                    }
                    Err(e) => return Err(e),
                },
            }
        }
    }

    /// Бере з буфера читання наступний кадр.
    fn next(&mut self) -> Result<Next, BusError> {
        if self.skip > 0 {
            let n = self.skip.min(self.rbuf.len());
            self.rbuf.drain(..n);
            self.skip = self.skip.saturating_sub(n);
            return Ok(if self.skip > 0 {
                Next::More
            } else {
                Next::Skipped
            });
        }
        let Some(total) = frame_len(&self.rbuf)? else {
            return Ok(Next::More);
        };
        if total > MAX_MESSAGE {
            // Більший за ліміт кадр не розбираємо: беремо лише заголовок, щоб закрити його
            // дескриптори, а тіло пропускаємо, не буферизуючи.
            let header = header_len(&self.rbuf)?.ok_or(BusError::Unexpected)?;
            if header > MAX_MESSAGE {
                return Err(BusError::Wire(WireError::TooLarge));
            }
            if self.rbuf.len() < header {
                return Ok(Next::More);
            }
            self.drop_fds(header_fds(&self.rbuf)?)?;
            self.skip = total;
            return self.next();
        }
        if self.rbuf.len() < total {
            return Ok(Next::More);
        }
        let frame = self.rbuf.get(..total).ok_or(BusError::Unexpected)?;
        let decoded = Message::decode(frame);
        let declared = match &decoded {
            Ok(m) => m.unix_fds(),
            // Тіло не за форматом (шина пропустила те, чого ми не приймаємо) — кадр
            // пропускаємо. Не розібрався й заголовок — межі кадрів більше не знати.
            Err(_) => header_fds(frame)?,
        };
        self.rbuf.drain(..total);
        let n = usize::try_from(declared).map_err(|_| BusError::Unexpected)?;
        if n > self.rfds.len() {
            return Err(BusError::Unexpected);
        }
        let fds: Vec<OwnedFd> = self.rfds.drain(..n).collect();
        match decoded {
            Ok(message) => Ok(Next::Message(Received { message, fds })),
            Err(_) => Ok(Next::Skipped),
        }
    }

    fn drop_fds(&mut self, n: u32) -> Result<(), BusError> {
        let n = usize::try_from(n).map_err(|_| BusError::Unexpected)?;
        if n > self.rfds.len() {
            return Err(BusError::Unexpected);
        }
        self.rfds.drain(..n);
        Ok(())
    }

    /// Читає з сокета. `deadline` — блокувальне читання з `poll` до строку; `None` — без
    /// очікування (`EAGAIN`, якщо даних немає).
    fn fill(&mut self, deadline: Option<Instant>) -> Result<(), BusError> {
        if let Some(deadline) = deadline {
            loop {
                let left = deadline
                    .checked_duration_since(Instant::now())
                    .ok_or(BusError::Timeout)?;
                let ts = rustix::event::Timespec::try_from(left).map_err(|_| BusError::Timeout)?;
                let mut pfd = [rustix::event::PollFd::new(
                    &self.fd,
                    rustix::event::PollFlags::IN,
                )];
                match rustix::event::poll(&mut pfd, Some(&ts)) {
                    Ok(0) => return Err(BusError::Timeout),
                    Ok(_) => break,
                    Err(Errno::INTR) => {}
                    Err(e) => return Err(e.into()),
                }
            }
        }
        if self.rbuf.len() > MAX_MESSAGE.saturating_mul(2) {
            return Err(BusError::Wire(WireError::TooLarge));
        }
        let mut chunk = [0u8; 4096];
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(MAX_FDS))];
        let mut control = RecvAncillaryBuffer::new(&mut space);
        let msg = loop {
            match recvmsg(
                &self.fd,
                &mut [IoSliceMut::new(&mut chunk)],
                &mut control,
                RecvFlags::DONTWAIT | RecvFlags::CMSG_CLOEXEC,
            ) {
                Err(Errno::INTR) => {}
                r => break r?,
            }
        };
        if msg.flags.contains(ReturnFlags::CTRUNC) {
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
