//! Медіаклавіші: їх, як і навушники, віддає програвачам середовище — через MPRIS на сесійній шині.
//!
//! Усе, що там сказано, читає будь-яка програма користувача, і вона ж може натиснути. Тому:
//!
//! - ні назви, ні виконавця, ні тривалості, ні місця тут немає (інваріант 7): лише чи грає і чи є
//!   куди перемкнути;
//! - ім'я на шині є, лише доки є музика; з'єднання закрито — немає нічого, і про це дбає викликач;
//! - натиснути можна тільки те, що є на клавіатурі: ні відкрити щось, ні показати вікно, ні
//!   перемотати на місце чужа програма не може.

#![deny(clippy::indexing_slicing, clippy::arithmetic_side_effects)]

use std::fmt;
use std::os::fd::{AsFd, BorrowedFd};
use std::path::Path;

use rustix::io::Errno;
use rustix::process::geteuid;

use crate::dbus::conn::{BusError, Connection};
use crate::dbus::service::{TIMEOUT, call_bus, options};
use crate::dbus::wire::{Kind, Message, NO_REPLY_EXPECTED, Type, Value};
use crate::logind::MAX_PER_POLL;

/// Ім'я на шині: за ним програвач знаходять і панелі, і `playerctl`.
pub const MEDIA_NAME: &str = "org.mpris.MediaPlayer2.kilogram";
const PATH: &str = "/org/mpris/MediaPlayer2";
const ROOT: &str = "org.mpris.MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const INTROSPECTABLE: &str = "org.freedesktop.DBus.Introspectable";
const PEER: &str = "org.freedesktop.DBus.Peer";

/// `DBUS_NAME_FLAG_DO_NOT_QUEUE`: зайняте ім'я не чекаємо.
const DO_NOT_QUEUE: u32 = 4;
/// `DBUS_REQUEST_NAME_REPLY_PRIMARY_OWNER`.
const OURS: u32 = 1;
/// Швидкість 1.0 бітами: обчислень із `f64` у кодеку немає.
const USUAL_RATE: u64 = 0x3ff0_0000_0000_0000;

const INTROSPECTION: &str = r#"<!DOCTYPE node PUBLIC "-//freedesktop//DTD D-BUS Object Introspection 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/introspect.dtd">
<node><interface name="org.freedesktop.DBus.Properties"><method name="Get"><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="v" direction="out"/></method><method name="GetAll"><arg type="s" direction="in"/><arg type="a{sv}" direction="out"/></method><method name="Set"><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="v" direction="in"/></method><signal name="PropertiesChanged"><arg type="s"/><arg type="a{sv}"/><arg type="as"/></signal></interface><interface name="org.mpris.MediaPlayer2"><method name="Raise"/><method name="Quit"/><property name="CanQuit" type="b" access="read"/><property name="CanRaise" type="b" access="read"/><property name="HasTrackList" type="b" access="read"/><property name="Identity" type="s" access="read"/><property name="SupportedUriSchemes" type="as" access="read"/><property name="SupportedMimeTypes" type="as" access="read"/></interface><interface name="org.mpris.MediaPlayer2.Player"><method name="Next"/><method name="Previous"/><method name="Pause"/><method name="PlayPause"/><method name="Stop"/><method name="Play"/><property name="PlaybackStatus" type="s" access="read"/><property name="Rate" type="d" access="read"/><property name="MinimumRate" type="d" access="read"/><property name="MaximumRate" type="d" access="read"/><property name="Metadata" type="a{sv}" access="read"/><property name="Volume" type="d" access="read"/><property name="Position" type="x" access="read"/><property name="CanGoNext" type="b" access="read"/><property name="CanGoPrevious" type="b" access="read"/><property name="CanPlay" type="b" access="read"/><property name="CanPause" type="b" access="read"/><property name="CanSeek" type="b" access="read"/><property name="CanControl" type="b" access="read"/></interface></node>"#;

/// Що натиснули.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKey {
    /// Грати.
    Play,
    /// Пауза.
    Pause,
    /// Те чи інше.
    Toggle,
    /// Спинити й стати на початок.
    Stop,
    /// Наступна.
    Next,
    /// Попередня.
    Previous,
}

/// Усе, що про музику бачать інші програми.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MediaState {
    /// Грає, а не стоїть на паузі.
    pub playing: bool,
    /// Чи є наступна.
    pub next: bool,
}

/// Чому клавіш немає.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MediaKeysError {
    /// Сесійної шини немає.
    Unavailable,
    /// Ім'я вже зайняте.
    Taken,
    /// Сокет сесійної шини слухає інший користувач.
    NotOurs,
    /// Помилка з'єднання чи протоколу.
    Bus(BusError),
}

impl fmt::Display for MediaKeysError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable => f.write_str("no session bus"),
            Self::Taken => f.write_str("media player name is taken"),
            Self::NotOurs => f.write_str("session bus socket belongs to another user"),
            Self::Bus(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for MediaKeysError {}

impl From<BusError> for MediaKeysError {
    fn from(e: BusError) -> Self {
        Self::Bus(e)
    }
}

/// Програвач на шині. `Drop` закриває з'єднання, і шина одразу забуває його ім'я.
#[derive(Debug)]
pub struct MediaKeys {
    conn: Connection,
    state: MediaState,
}

impl MediaKeys {
    /// З'являється на шині `bus`. Чекає на неї, тож не з головного потоку.
    ///
    /// # Errors
    /// [`MediaKeysError`].
    pub fn connect_at(bus: &Path, state: MediaState) -> Result<Self, MediaKeysError> {
        let mut conn = Connection::connect(bus, TIMEOUT).map_err(|e| match e {
            BusError::Os(c)
                if c == Errno::NOENT.raw_os_error() || c == Errno::CONNREFUSED.raw_os_error() =>
            {
                MediaKeysError::Unavailable
            }
            e => MediaKeysError::Bus(e),
        })?;
        if conn.peer_uid()? != geteuid().as_raw() {
            return Err(MediaKeysError::NotOurs);
        }
        let ask = vec![Value::Str(MEDIA_NAME.into()), Value::U32(DO_NOT_QUEUE)];
        let reply = call_bus(&mut conn, "RequestName", ask)?;
        if reply.message.body.as_slice() != [Value::U32(OURS)] {
            return Err(MediaKeysError::Taken);
        }
        Ok(Self { conn, state })
    }

    /// Музика змінилась.
    ///
    /// # Errors
    /// [`BusError`]: з'єднання більше немає.
    pub fn show(&mut self, state: MediaState) -> Result<(), MediaKeysError> {
        if state == self.state {
            return Ok(());
        }
        self.state = state;
        let changed = options(state.changing());
        let none = Value::Array(Type::Basic(b's'), Vec::new());
        let body = vec![Value::Str(PLAYER.into()), changed, none];
        let signal = Message::signal(PATH, PROPERTIES, "PropertiesChanged", body);
        self.conn.send(signal, &[])?;
        Ok(())
    }

    /// Відповідає на все, що спитали, до першого натиску. `None` — поки ні на що.
    ///
    /// # Errors
    /// [`BusError`]: з'єднання більше немає.
    pub fn poll(&mut self) -> Result<Option<MediaKey>, MediaKeysError> {
        for _ in 0..MAX_PER_POLL {
            let Some(received) = self.conn.receive()? else {
                return Ok(None);
            };
            let call = received.message;
            if call.kind != Kind::MethodCall {
                continue;
            }
            let (answer, key) = self.answer(&call);
            if call.flags & NO_REPLY_EXPECTED == 0 {
                self.conn.send(answer, &[])?;
            }
            if key.is_some() {
                return Ok(key);
            }
        }
        Ok(None)
    }

    /// Чи лишилось прочитане, про яке `poll` ще скаже.
    #[must_use]
    pub fn has_buffered(&self) -> bool {
        self.conn.has_buffered()
    }

    fn answer(&self, call: &Message) -> (Message, Option<MediaKey>) {
        let refuse = |name: &str| (Message::error(call, name), None);
        let unknown = "org.freedesktop.DBus.Error.UnknownMethod";
        if call.path() != Some(PATH) {
            return refuse("org.freedesktop.DBus.Error.UnknownObject");
        }
        let Some(member) = call.member() else {
            return refuse(unknown);
        };
        let done = |body| (Message::method_return(call, body), None);
        // Без інтерфейсу назву методу шукають в усіх: наші імена не збігаються.
        let of = |name: &str| call.interface().is_none_or(|interface| interface == name);
        if of(PLAYER) {
            let key = match member {
                "Play" => Some(MediaKey::Play),
                "Pause" => Some(MediaKey::Pause),
                "PlayPause" => Some(MediaKey::Toggle),
                "Stop" => Some(MediaKey::Stop),
                "Next" => Some(MediaKey::Next),
                "Previous" => Some(MediaKey::Previous),
                _ => None,
            };
            if key.is_some() {
                return (Message::method_return(call, Vec::new()), key);
            }
        }
        // Обіцяно, що не вміємо; специфікація велить мовчки не робити нічого.
        if of(ROOT) && matches!(member, "Raise" | "Quit") {
            return done(Vec::new());
        }
        if of(PROPERTIES) {
            let state = self.state;
            return match (member, call.body.as_slice()) {
                ("Get", [Value::Str(interface), Value::Str(name)]) => {
                    let mut all = state.all(interface).into_iter();
                    match all.find(|(known, _)| known == name) {
                        Some((_, value)) => done(vec![Value::Variant(Box::new(value))]),
                        None => refuse("org.freedesktop.DBus.Error.UnknownProperty"),
                    }
                }
                ("GetAll", [Value::Str(interface)]) => done(vec![options(state.all(interface))]),
                ("Set", _) => refuse("org.freedesktop.DBus.Error.PropertyReadOnly"),
                _ => refuse(unknown),
            };
        }
        match member {
            "Introspect" if of(INTROSPECTABLE) => done(vec![Value::Str(INTROSPECTION.into())]),
            "Ping" if of(PEER) => done(Vec::new()),
            _ => refuse(unknown),
        }
    }
}

impl AsFd for MediaKeys {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.conn.as_fd()
    }
}

impl MediaState {
    fn changing(self) -> Vec<(&'static str, Value)> {
        let status = if self.playing { "Playing" } else { "Paused" };
        vec![
            ("PlaybackStatus", Value::Str(status.into())),
            ("CanGoNext", Value::Bool(self.next)),
        ]
    }

    /// Усі властивості інтерфейсу; чужого — жодної.
    fn all(self, interface: &str) -> Vec<(&'static str, Value)> {
        let texts = || Value::Array(Type::Basic(b's'), Vec::new());
        match interface {
            ROOT => vec![
                ("CanQuit", Value::Bool(false)),
                ("CanRaise", Value::Bool(false)),
                ("HasTrackList", Value::Bool(false)),
                ("Identity", Value::Str("Kilogram".into())),
                ("SupportedUriSchemes", texts()),
                ("SupportedMimeTypes", texts()),
            ],
            PLAYER => {
                let track = Value::Path("/org/mpris/MediaPlayer2/TrackList/NoTrack".into());
                let mut all = self.changing();
                all.extend([
                    // Лише обов'язковий номер, і той — «нічого»: назву, виконавця й тривалість
                    // прочитала б кожна програма.
                    ("Metadata", options(vec![("mpris:trackid", track)])),
                    ("Rate", Value::Double(USUAL_RATE)),
                    ("MinimumRate", Value::Double(USUAL_RATE)),
                    ("MaximumRate", Value::Double(USUAL_RATE)),
                    ("Volume", Value::Double(USUAL_RATE)),
                    ("Position", Value::I64(0)),
                    // Попередньої немає — та сама спочатку.
                    ("CanGoPrevious", Value::Bool(true)),
                    ("CanPlay", Value::Bool(true)),
                    ("CanPause", Value::Bool(true)),
                    ("CanSeek", Value::Bool(false)),
                    ("CanControl", Value::Bool(true)),
                ]);
                all
            }
            _ => Vec::new(),
        }
    }
}
