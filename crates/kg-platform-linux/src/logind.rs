//! Монітор logind: блокування сесії й сон (інваріант 4; `ARCHITECTURE.md` §1.4–1.5).
//!
//! - `Lock` нашої сесії → [`LockTrigger::SessionLocked`]; `Unlock` не слухаємо зовсім:
//!   тригери ведуть лише в бік «заблокувати».
//! - `PrepareForSleep(true)` → [`LockTrigger::Sleep`]. Поки ядро блокується, сон тримає
//!   інгібітор `delay`; ядро відпускає його [`LogindMonitor::sleep_ready`]. logind чекає не
//!   довше за `InhibitDelayMaxSec` (5 с за замовчуванням).
//! - Сигнали приймаються лише від поточного власника імені `org.freedesktop.login1`
//!   (поле `SENDER`), а зміна власника — це [`LogindError::OwnerChanged`]; кінець нашої
//!   сесії — [`LogindError::SessionEnded`].
//! - Адресно писати нам може будь-хто на шині: чуже повідомлення ігнорується, а
//!   [`LogindMonitor::poll`] обробляє не більше [`MAX_PER_POLL`] за раз і повертається з
//!   першим тригером, тож потік чужих повідомлень не тримає цикл ядра (`AUDIT.md` P8).
//!
//! Рішення власника 10/12/2026: logind немає на старті — ядро працює зі статусом «блокування
//! ОС і сон не відстежуються»; будь-яка помилка посеред сесії — блокування
//! ([`LockTrigger::MonitorLost`]) і нове підключення.

use std::fmt;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::time::Duration;

use kg_platform::LockTrigger;

use rustix::io::Errno;

use crate::dbus::conn::{BUS_NAME, BusError, Connection, Received};
use crate::dbus::wire::{Kind, Message, Value};

/// Сокет системної шини за замовчуванням.
pub const SYSTEM_BUS: &str = "/run/dbus/system_bus_socket";

const LOGIND: &str = "org.freedesktop.login1";
const MANAGER_PATH: &str = "/org/freedesktop/login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";
const SESSION: &str = "org.freedesktop.login1.Session";
const BUS: &str = BUS_NAME;
const BUS_PATH: &str = "/org/freedesktop/DBus";

/// Скільки чекати на кожен крок підключення.
const TIMEOUT: Duration = Duration::from_secs(5);

/// Найбільше повідомлень за один [`LogindMonitor::poll`]: далі — повернути керування циклу
/// ядра, а решту обробити наступним викликом.
pub const MAX_PER_POLL: usize = 64;

/// Чому монітора немає чи він зупинився.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LogindError {
    /// Системної шини чи logind немає (контейнер, інший init) чи процес поза сесією: статус
    /// «не відстежується». Лише «сокета немає» й «імені немає»: інші помилки — [`Self::Bus`].
    Unavailable,
    /// Власник `org.freedesktop.login1` змінився — logind перезапущено чи підмінено.
    OwnerChanged,
    /// Наша сесія закінчилась: її `Lock` більше не прийде.
    SessionEnded,
    /// Сокет системної шини слухає не root — не системна шина.
    NotSystemBus,
    /// Помилка з'єднання чи протоколу.
    Bus(BusError),
}

impl fmt::Display for LogindError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable => f.write_str("logind is not available"),
            Self::OwnerChanged => f.write_str("logind owner changed"),
            Self::SessionEnded => f.write_str("logind session ended"),
            Self::NotSystemBus => f.write_str("system bus socket is not owned by root"),
            Self::Bus(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for LogindError {}

impl From<BusError> for LogindError {
    fn from(e: BusError) -> Self {
        Self::Bus(e)
    }
}

/// Підписка на logind. Дескриптор ([`AsFd`]) стає читабельним, коли є що обробити, —
/// для `poll` у циклі ядра; тоді — [`Self::poll`].
#[derive(Debug)]
pub struct LogindMonitor {
    conn: Connection,
    owner: String,
    session: String,
    inhibitor: Option<OwnedFd>,
    inhibit_call: Option<u32>,
}

impl LogindMonitor {
    /// Підключається до системної шини: `DBUS_SYSTEM_BUS_ADDRESS` (лише `unix:path=`), інакше
    /// [`SYSTEM_BUS`]. Сокет мусить слухати root (`SO_PEERCRED`): підставлена в оточенні шина
    /// з фальшивим logind мовчала б, а статус казав би «відстежується».
    pub fn connect() -> Result<Self, LogindError> {
        let address = std::env::var("DBUS_SYSTEM_BUS_ADDRESS").ok();
        Self::open(&system_bus_path(address.as_deref()), true)
    }

    /// Підключається до шини за шляхом сокета без перевірки, що це системна шина: для тестів
    /// із приватним `dbus-daemon`.
    pub fn connect_at(bus: &Path) -> Result<Self, LogindError> {
        Self::open(bus, false)
    }

    fn open(bus: &Path, system: bool) -> Result<Self, LogindError> {
        let mut conn = Connection::connect(bus, TIMEOUT).map_err(|e| match e {
            // Лише «сокета немає»: решта (EINTR, EMFILE, обрив під час автентифікації) — не
            // доказ, що logind немає, і не мусить тихо вимикати відстеження.
            BusError::Os(c)
                if c == Errno::NOENT.raw_os_error() || c == Errno::CONNREFUSED.raw_os_error() =>
            {
                LogindError::Unavailable
            }
            e => LogindError::Bus(e),
        })?;
        if system && conn.peer_uid()? != 0 {
            return Err(LogindError::NotSystemBus);
        }
        // Спершу підписка на зміну власника, потім питання про власника: так зміна між ними
        // не загубиться.
        add_match(
            &mut conn,
            &format!(
                "type='signal',sender='{BUS}',interface='{BUS}',member='NameOwnerChanged',arg0='{LOGIND}'"
            ),
        )?;
        let owner = match call(
            &mut conn,
            BUS,
            BUS,
            BUS_PATH,
            BUS,
            "GetNameOwner",
            vec![Value::Str(LOGIND.into())],
        ) {
            Ok(r) => match r.message.body.as_slice() {
                [Value::Str(owner)] => owner.clone(),
                _ => return Err(BusError::Unexpected.into()),
            },
            Err(BusError::NoOwner) => return Err(LogindError::Unavailable),
            Err(e) => return Err(e.into()),
        };
        // `auto` — сесія процесу, а поза сесією — графічна сесія користувача.
        let session = match call(
            &mut conn,
            &owner,
            LOGIND,
            MANAGER_PATH,
            MANAGER,
            "GetSession",
            vec![Value::Str("auto".into())],
        ) {
            Ok(r) => match r.message.body.as_slice() {
                [Value::Path(p)] => p.clone(),
                _ => return Err(BusError::Unexpected.into()),
            },
            // Відповідь — від власника logind (`call` звіряє відправника): процес поза сесією.
            Err(BusError::Call) => return Err(LogindError::Unavailable),
            Err(e) => return Err(e.into()),
        };
        add_match(
            &mut conn,
            &format!(
                "type='signal',sender='{LOGIND}',interface='{SESSION}',member='Lock',path='{session}'"
            ),
        )?;
        add_match(
            &mut conn,
            &format!(
                "type='signal',sender='{LOGIND}',interface='{MANAGER}',member='PrepareForSleep',path='{MANAGER_PATH}'"
            ),
        )?;
        add_match(
            &mut conn,
            &format!(
                "type='signal',sender='{LOGIND}',interface='{MANAGER}',member='SessionRemoved',path='{MANAGER_PATH}'"
            ),
        )?;
        let mut monitor = Self {
            conn,
            owner,
            session,
            inhibitor: None,
            inhibit_call: None,
        };
        monitor.request_inhibitor()?;
        Ok(monitor)
    }

    /// Чи тримає монітор інгібітор сну. Без нього система може заснути раніше, ніж ядро
    /// заблокується, — статус у налаштуваннях.
    pub fn has_sleep_delay(&self) -> bool {
        self.inhibitor.is_some()
    }

    /// Ядро заблокувалось після [`LockTrigger::Sleep`]: відпустити сон. Новий інгібітор
    /// монітор візьме сам після `PrepareForSleep(false)`.
    pub fn sleep_ready(&mut self) {
        self.inhibitor = None;
    }

    /// Обробляє те, що вже прийшло, без очікування: до першого тригера чи до [`MAX_PER_POLL`]
    /// повідомлень. `Err` — монітор зупинився: ядро блокується з [`LockTrigger::MonitorLost`] і
    /// підключається знову.
    pub fn poll(&mut self) -> Result<Option<LockTrigger>, LogindError> {
        for _ in 0..MAX_PER_POLL {
            let Some(r) = self.conn.receive()? else {
                return Ok(None);
            };
            if let Some(t) = self.handle(r)? {
                return Ok(Some(t));
            }
        }
        Ok(None)
    }

    /// Чи лишилось у буфері готове до обробки: тоді [`Self::poll`] треба кликати знову, не
    /// чекаючи, поки дескриптор стане читабельним.
    pub fn has_buffered(&self) -> bool {
        self.conn.has_buffered()
    }

    fn handle(&mut self, r: Received) -> Result<Option<LockTrigger>, LogindError> {
        let m = &r.message;
        match m.kind {
            Kind::Signal => {
                if m.sender() == Some(BUS)
                    && m.interface() == Some(BUS)
                    && m.member() == Some("NameOwnerChanged")
                    && matches!(m.body.first(), Some(Value::Str(name)) if name == LOGIND)
                {
                    return Err(LogindError::OwnerChanged);
                }
                // Підписка вже фільтрує за власником, але сигнал можна надіслати й адресно:
                // приймаємо лише від того, хто володіє ім'ям logind.
                if m.sender() != Some(self.owner.as_str()) {
                    return Ok(None);
                }
                match (m.path(), m.interface(), m.member()) {
                    (Some(p), Some(SESSION), Some("Lock")) if p == self.session => {
                        Ok(Some(LockTrigger::SessionLocked))
                    }
                    (Some(MANAGER_PATH), Some(MANAGER), Some("SessionRemoved")) => {
                        match m.body.as_slice() {
                            [Value::Str(_), Value::Path(p)] if *p == self.session => {
                                Err(LogindError::SessionEnded)
                            }
                            _ => Ok(None),
                        }
                    }
                    (Some(MANAGER_PATH), Some(MANAGER), Some("PrepareForSleep")) => {
                        match m.body.as_slice() {
                            [Value::Bool(true)] => Ok(Some(LockTrigger::Sleep)),
                            [Value::Bool(false)] => {
                                self.request_inhibitor()?;
                                Ok(None)
                            }
                            _ => Ok(None),
                        }
                    }
                    _ => Ok(None),
                }
            }
            // Відповідь на `Inhibit` — лише від власника logind: інакше чужий процес зняв би
            // запит підробленою відповіддю з тим самим `REPLY_SERIAL`.
            Kind::MethodReturn | Kind::Error
                if m.reply_serial().is_some()
                    && m.reply_serial() == self.inhibit_call
                    && m.sender() == Some(self.owner.as_str()) =>
            {
                self.inhibit_call = None;
                if m.kind == Kind::MethodReturn
                    && let [Value::Fd(i)] = m.body.as_slice()
                {
                    let i = usize::try_from(*i).map_err(|_| BusError::Unexpected)?;
                    self.inhibitor = r.fds.into_iter().nth(i);
                }
                Ok(None)
            }
            _ => Ok(None),
        }
    }

    /// Просить інгібітор сну без очікування відповіді: вона прийде в [`Self::poll`].
    fn request_inhibitor(&mut self) -> Result<(), LogindError> {
        if self.inhibitor.is_some() || self.inhibit_call.is_some() {
            return Ok(());
        }
        let msg = Message::method_call(
            LOGIND,
            MANAGER_PATH,
            MANAGER,
            "Inhibit",
            vec![
                Value::Str("sleep".into()),
                Value::Str("Kilogram".into()),
                Value::Str("Lock before sleep".into()),
                Value::Str("delay".into()),
            ],
        );
        self.inhibit_call = Some(self.conn.send(msg, &[])?);
        Ok(())
    }
}

impl AsFd for LogindMonitor {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.conn.as_fd()
    }
}

/// Виклик `member` у `dest`; відповідь приймається лише від `from` — унікального імені
/// власника `dest` чи самої шини.
fn call(
    conn: &mut Connection,
    from: &str,
    dest: &str,
    path: &str,
    iface: &str,
    member: &str,
    body: Vec<Value>,
) -> Result<Received, BusError> {
    conn.call(
        Message::method_call(dest, path, iface, member, body),
        from,
        TIMEOUT,
    )
}

fn add_match(conn: &mut Connection, rule: &str) -> Result<(), LogindError> {
    call(
        conn,
        BUS,
        BUS,
        BUS_PATH,
        BUS,
        "AddMatch",
        vec![Value::Str(rule.into())],
    )?;
    Ok(())
}

/// Шлях сокета з адреси шини. Підтримується лише перший запис `unix:path=…`; решта (TCP,
/// `abstract=`, `unixexec:`) — сокет за замовчуванням: ядро не йде на шину, яку не можна
/// перевірити як файл.
fn system_bus_path(address: Option<&str>) -> PathBuf {
    address
        .and_then(|a| a.split(';').next())
        .and_then(|a| a.strip_prefix("unix:path="))
        .map(|rest| rest.split(',').next().unwrap_or(rest))
        .filter(|p| p.starts_with('/'))
        .map_or_else(|| PathBuf::from(SYSTEM_BUS), PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bus_address_parsing() {
        assert_eq!(system_bus_path(None), PathBuf::from(SYSTEM_BUS));
        assert_eq!(
            system_bus_path(Some("unix:path=/run/bus,guid=abc;tcp:host=x")),
            PathBuf::from("/run/bus")
        );
        assert_eq!(
            system_bus_path(Some("tcp:host=example,port=1")),
            PathBuf::from(SYSTEM_BUS)
        );
        assert_eq!(
            system_bus_path(Some("unix:path=relative")),
            PathBuf::from(SYSTEM_BUS)
        );
    }
}
