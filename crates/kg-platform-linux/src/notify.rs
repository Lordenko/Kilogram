//! Системні сповіщення (`org.freedesktop.Notifications`, `AUDIT.md` D88).
//!
//! Шле їх ядро: сесійної шини UI-процес не має. Сповіщення показує чужа програма (dunst, mako,
//! swaync), і вона ж тримає історію, яку читає будь-який процес користувача. Тому:
//!
//! - тексту повідомлення тут немає ніколи (інваріант 7), а заголовок чистить [`safe_title`];
//! - усе, що зникло з екрана, — закрите нами, людиною чи за часом — зникає і з історії, де
//!   програма це вміє: dunst кладе в неї й позначене `transient`.
//!
//! Сигнали приймаються лише від власника служби й лише про показане цим з'єднанням: такі самі
//! йдуть усім, хто їх слухає.

#![deny(clippy::indexing_slicing, clippy::arithmetic_side_effects)]

use std::collections::BTreeSet;
use std::fmt;
use std::os::fd::{AsFd, BorrowedFd};
use std::path::Path;

use crate::dbus::conn::{BUS_NAME, BusError, Connection};
use crate::dbus::service::{ServiceError, TIMEOUT, add_match, attach, options, owner_changed};
use crate::dbus::wire::{Kind, Message, NO_REPLY_EXPECTED, Type, Value};
use crate::logind::MAX_PER_POLL;
use crate::portal::{is_direction_mark, session_bus};

const SERVICE: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
/// Чим dunst прибирає з історії.
const DUNST: &str = "org.dunstproject.cmd0";

const APP: &str = "Kilogram";
const DESKTOP_ENTRY: &str = "io.github.lordenko.kilogram";
/// Найдовший заголовок у символах.
const TITLE_MAX: usize = 64;

/// Що показати.
#[derive(Clone, Copy)]
pub struct Note<'a> {
    /// Перший рядок.
    pub title: &'a str,
    /// Другий; порожній — немає.
    pub body: &'a str,
    /// Дзвінок: не зникає сам і показується наполегливіше.
    pub call: bool,
    /// Чи просити звук.
    pub loud: bool,
}

/// Що сталось зі сповіщенням.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteEvent {
    /// Показано. `ask` — що повернув [`Notifier::show`], `id` — номер, який дала програма.
    Shown { ask: u32, id: u32 },
    /// Програма відмовила: цього сповіщення немає.
    Refused { ask: u32 },
    /// На нього натиснули.
    Opened(u32),
    /// Воно зникло не з нашої волі: людина відкинула чи вийшов час.
    Gone(u32),
}

/// Чому сповіщень немає.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum NotifyError {
    /// Показувати їх у цьому сеансі нікому.
    Unavailable,
    /// Програма сповіщень змінилась: показане зникло разом зі старою.
    OwnerChanged,
    /// Сокет сесійної шини слухає інший користувач.
    NotOurs,
    /// Помилка з'єднання чи протоколу.
    Bus(BusError),
}

impl fmt::Display for NotifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable => f.write_str("no notification service in this session"),
            Self::OwnerChanged => f.write_str("notification service owner changed"),
            Self::NotOurs => f.write_str("session bus socket belongs to another user"),
            Self::Bus(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for NotifyError {}

impl From<BusError> for NotifyError {
    fn from(e: BusError) -> Self {
        Self::Bus(e)
    }
}

impl From<ServiceError> for NotifyError {
    fn from(e: ServiceError) -> Self {
        match e {
            ServiceError::Unavailable => Self::Unavailable,
            ServiceError::NotOurs => Self::NotOurs,
            ServiceError::Bus(e) => Self::Bus(e),
        }
    }
}

/// З'єднання з програмою сповіщень. З'єднуватись — чекати на чужий процес, тож не з головного
/// потоку; далі не чекає ніщо.
pub struct Notifier {
    conn: Connection,
    owner: String,
    dunst: bool,
    /// Прохання показати, на які ще не відповіли.
    asked: BTreeSet<u32>,
    /// Показані й ще не закриті.
    ours: BTreeSet<u32>,
}

/// Без буферів з'єднання: у них — заголовки.
impl fmt::Debug for Notifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Notifier").finish_non_exhaustive()
    }
}

impl Notifier {
    /// Програма сповіщень на сесійній шині користувача.
    ///
    /// # Errors
    /// Див. [`NotifyError`].
    pub fn connect() -> Result<Self, NotifyError> {
        Self::connect_at(&session_bus())
    }

    /// Те саме на шині за шляхом сокета: для перевірок із приватним `dbus-daemon`.
    ///
    /// # Errors
    /// Див. [`NotifyError`].
    pub fn connect_at(bus: &Path) -> Result<Self, NotifyError> {
        let (mut conn, owner) = attach(bus, SERVICE)?;
        for member in ["ActionInvoked", "NotificationClosed"] {
            add_match(
                &mut conn,
                &format!(
                    "type='signal',sender='{SERVICE}',interface='{SERVICE}',member='{member}',path='{PATH}'"
                ),
            )?;
        }
        let mut notifier = Self {
            conn,
            owner,
            dunst: false,
            asked: BTreeSet::new(),
            ours: BTreeSet::new(),
        };
        let about = notifier.call("GetServerInformation", Vec::new())?;
        notifier.dunst = matches!(about.first(), Some(Value::Str(name)) if name == "dunst");
        Ok(notifier)
    }

    fn call(&mut self, member: &str, body: Vec<Value>) -> Result<Vec<Value>, NotifyError> {
        let call = Message::method_call(&self.owner, PATH, SERVICE, member, body);
        let reply = self.conn.call(call, &self.owner, TIMEOUT)?;
        Ok(reply.message.body)
    }

    /// Унікальне ім'я програми: номери сповіщень щось означають лише в неї.
    #[must_use]
    pub fn owner(&self) -> &str {
        &self.owner
    }

    /// Показане іншим з'єднанням, але тією самою програмою.
    pub fn adopt(&mut self, id: u32) {
        self.ours.insert(id);
    }

    /// Просить показати сповіщення замість `replaces` (0 — нове). Відповіді не чекає: її принесе
    /// [`Self::poll`] з тим самим номером прохання. Інакше програма, що зависла, тримала б і
    /// прохання все прибрати (`AUDIT.md` S171).
    ///
    /// # Errors
    /// Див. [`NotifyError`].
    pub fn show(&mut self, note: &Note<'_>, replaces: u32) -> Result<u32, NotifyError> {
        let strings = Type::Basic(b's');
        let (category, urgency, expires) = if note.call {
            ("call.incoming", 2, 0)
        } else {
            ("im.received", 1, -1)
        };
        let title = safe_title(note.title);
        let actions = ["default", &title].map(|s| Value::Str(s.into()));
        let mut hints = vec![
            ("urgency", Value::Byte(urgency)),
            ("category", Value::Str(category.into())),
            ("desktop-entry", Value::Str(DESKTOP_ENTRY.into())),
            ("transient", Value::Bool(true)),
        ];
        hints.push(if note.loud {
            ("sound-name", Value::Str("message-new-instant".into()))
        } else {
            ("suppress-sound", Value::Bool(true))
        });
        let body = vec![
            Value::Str(APP.into()),
            Value::U32(replaces),
            Value::Str(DESKTOP_ENTRY.into()),
            Value::Str(title),
            Value::Str(note.body.into()),
            Value::Array(strings, actions.to_vec()),
            options(hints),
            Value::I32(expires),
        ];
        let call = Message::method_call(&self.owner, PATH, SERVICE, "Notify", body);
        let ask = self.conn.send(call, &[])?;
        self.asked.insert(ask);
        Ok(ask)
    }

    /// Відповідь на прохання показати; `None` — це не вона.
    fn answered(&mut self, m: &Message) -> Option<NoteEvent> {
        let ask = m.reply_serial()?;
        // Програма зникла — за неї відповідає сама шина.
        let from = [Some(self.owner.as_str()), Some(BUS_NAME)];
        let about =
            matches!(m.kind, Kind::MethodReturn | Kind::Error) && from.contains(&m.sender());
        if !about || !self.asked.remove(&ask) {
            return None;
        }
        match (m.kind, m.body.as_slice()) {
            (Kind::MethodReturn, [Value::U32(id)]) if *id != 0 => {
                self.ours.insert(*id);
                Some(NoteEvent::Shown { ask, id: *id })
            }
            _ => Some(NoteEvent::Refused { ask }),
        }
    }

    /// Закриває й прибирає з історії. Без відповіді: закритого раніше вже немає, і це не помилка.
    ///
    /// # Errors
    /// Див. [`NotifyError`].
    pub fn close(&mut self, id: u32) -> Result<(), NotifyError> {
        self.ours.remove(&id);
        self.tell(SERVICE, "CloseNotification", id)?;
        self.erase(id)
    }

    fn erase(&mut self, id: u32) -> Result<(), NotifyError> {
        if self.dunst {
            self.tell(DUNST, "NotificationRemoveFromHistory", id)?;
        }
        Ok(())
    }

    fn tell(&mut self, interface: &str, member: &str, id: u32) -> Result<(), NotifyError> {
        let body = vec![Value::U32(id)];
        let mut call = Message::method_call(&self.owner, PATH, interface, member, body);
        call.flags = NO_REPLY_EXPECTED;
        self.conn.send(call, &[])?;
        Ok(())
    }

    /// Обробляє те, що вже прийшло, без очікування; `None` — поки нічого.
    ///
    /// # Errors
    /// Див. [`NotifyError`]; після помилки з'єднання слід кинути.
    pub fn poll(&mut self) -> Result<Option<NoteEvent>, NotifyError> {
        for _ in 0..MAX_PER_POLL {
            let Some(r) = self.conn.receive()? else {
                return Ok(None);
            };
            if owner_changed(&r.message, SERVICE, &self.owner) {
                return Err(NotifyError::OwnerChanged);
            }
            if let Some(event) = self.answered(&r.message) {
                return Ok(Some(event));
            }
            match judge(&r.message, &self.owner) {
                Some(NoteEvent::Gone(id)) if self.ours.remove(&id) => {
                    self.erase(id)?;
                    return Ok(Some(NoteEvent::Gone(id)));
                }
                Some(NoteEvent::Opened(id)) if self.ours.contains(&id) => {
                    return Ok(Some(NoteEvent::Opened(id)));
                }
                _ => {}
            }
        }
        Ok(None)
    }

    /// Чи лишилось у буфері готове до обробки: дескриптор про таке не скаже.
    #[must_use]
    pub fn has_buffered(&self) -> bool {
        self.conn.has_buffered()
    }
}

impl AsFd for Notifier {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.conn.as_fd()
    }
}

/// Що сказала програма сповіщень; `None` — не про нас.
fn judge(m: &Message, owner: &str) -> Option<NoteEvent> {
    // Підписка вже фільтрує, але сигнал можна надіслати й адресно, повз неї.
    if m.kind != Kind::Signal || m.sender() != Some(owner) || m.interface() != Some(SERVICE) {
        return None;
    }
    match (m.member()?, m.body.as_slice()) {
        ("ActionInvoked", [Value::U32(id), Value::Str(action)]) if action == "default" => {
            Some(NoteEvent::Opened(*id))
        }
        ("NotificationClosed", [Value::U32(id), Value::U32(_)]) => Some(NoteEvent::Gone(*id)),
        _ => None,
    }
}

/// Назва чату для сповіщення: її вигадала чужа людина. Без керівних символів і символів
/// напрямку, в один рядок і не довша за [`TITLE_MAX`].
#[must_use]
pub fn safe_title(title: &str) -> String {
    let mut clean = String::new();
    let mut left = TITLE_MAX;
    for c in title.trim().chars() {
        let c = if c.is_whitespace() { ' ' } else { c };
        if c.is_control() || is_direction_mark(c) {
            continue;
        }
        if left == 0 {
            clean.push('…');
            break;
        }
        left = left.saturating_sub(1);
        clean.push(c);
    }
    clean
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, clippy::arithmetic_side_effects)]
mod tests {
    use super::*;
    use crate::dbus::wire::field;

    fn signal(sender: &str, member: &str, body: Vec<Value>) -> Message {
        let mut m = Message::signal(PATH, SERVICE, member, body);
        m.fields.push((field::SENDER, Value::Str(sender.into())));
        m
    }

    #[test]
    fn only_the_service_speaks_for_a_notification() {
        let opened = |sender, action: &str| {
            let body = vec![Value::U32(7), Value::Str(action.into())];
            judge(&signal(sender, "ActionInvoked", body), ":1.5")
        };
        assert_eq!(opened(":1.5", "default"), Some(NoteEvent::Opened(7)));
        assert_eq!(opened(":1.6", "default"), None);
        assert_eq!(opened(":1.5", "other"), None);
        let body = vec![Value::U32(7), Value::U32(1)];
        let gone = signal(":1.5", "NotificationClosed", body);
        assert_eq!(judge(&gone, ":1.5"), Some(NoteEvent::Gone(7)));
        let short = signal(":1.5", "NotificationClosed", vec![Value::U32(7)]);
        assert_eq!(judge(&short, ":1.5"), None);
    }

    #[test]
    fn titles_from_strangers_are_cleaned() {
        assert_eq!(safe_title("  Оля\n\u{7}Коваль "), "Оля Коваль");
        assert_eq!(safe_title("a\u{202E}b"), "ab");
        assert_eq!(safe_title(&"я".repeat(64)), "я".repeat(64));
        assert_eq!(safe_title(&"я".repeat(65)), format!("{}…", "я".repeat(64)));
        assert_eq!(safe_title("\u{202E}\n"), "");
    }
}
