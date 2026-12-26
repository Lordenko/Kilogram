//! Чи просить система темне й менше руху: `org.freedesktop.appearance` порталу робочого столу.
//!
//! Про рух питаємо й у старому місці, `enable-animations` від GNOME: ключ `reduced-motion` з'явився
//! в порталі пізніше, а перемикач у людини той самий. Не знає портал жодного — руху не зменшуємо.
//!
//! Питає не ядро, а окремий процес без ключів: порталу треба `/proc/<pid>/root` того, хто просить
//! (`AUDIT.md` P11). Сигнал приймається лише від власника імені порталу, якого ми спитали.

#![deny(clippy::indexing_slicing, clippy::arithmetic_side_effects)]

use std::fmt;
use std::os::fd::{AsFd, BorrowedFd};
use std::path::Path;

use crate::dbus::conn::{BusError, Connection};
use crate::dbus::service::{TIMEOUT, add_match, attach, owner_changed};
use crate::dbus::wire::{Kind, Message, Value};
use crate::logind::MAX_PER_POLL;
use crate::portal::{PORTAL, PORTAL_PATH, PortalError};

const SETTINGS: &str = "org.freedesktop.portal.Settings";
const NAMESPACE: &str = "org.freedesktop.appearance";
const KEY: &str = "color-scheme";
/// Решта — «байдуже» (0) і «світле» (2) — для нас світле.
const PREFER_DARK: u32 = 1;

const CALM_KEY: &str = "reduced-motion";
/// Решта значень, як і невідомі, — «байдуже».
const REDUCED: u32 = 1;
const GNOME: &str = "org.gnome.desktop.interface";
const GNOME_KEY: &str = "enable-animations";

/// Стеження за темою системи й тим, чи просить вона менше руху. Дескриптор ([`AsFd`]) стає читабельним, коли є що обробити, — тоді
/// [`Self::poll`].
pub struct SchemeWatch {
    conn: Connection,
    owner: String,
    wish: Wish,
}

/// Чого просить система.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Wish {
    dark: bool,
    /// Просить `reduced-motion`.
    reduced: bool,
    /// Просить `enable-animations`.
    still: bool,
}

/// Одна новина від порталу.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum News {
    Dark(bool),
    Reduced(bool),
    Still(bool),
}

impl Wish {
    const fn take(&mut self, news: News) {
        match news {
            News::Dark(on) => self.dark = on,
            News::Reduced(on) => self.reduced = on,
            News::Still(on) => self.still = on,
        }
    }
}

impl fmt::Debug for SchemeWatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SchemeWatch")
            .field("wish", &self.wish)
            .finish_non_exhaustive()
    }
}

impl SchemeWatch {
    /// Питає портал на шині `bus` і підписується на зміни. Чекає на шину й портал, тож не з
    /// головного потоку ядра.
    ///
    /// # Errors
    /// [`PortalError`]; [`BusError::Call`] — портал про тему не знає або відмовив.
    pub fn open_at(bus: &Path) -> Result<Self, PortalError> {
        let (mut conn, owner) = attach(bus, PORTAL)?;
        // Спершу підписка: зміна між нею й питанням інакше загубилась би.
        for namespace in [NAMESPACE, GNOME] {
            add_match(
                &mut conn,
                &format!(
                    "type='signal',sender='{PORTAL}',interface='{SETTINGS}',member='SettingChanged',path='{PORTAL_PATH}',arg0='{namespace}'"
                ),
            )?;
        }
        let dark = ask(&mut conn, &owner, NAMESPACE, KEY)?;
        let dark = number(&dark).ok_or(PortalError::BadAnswer)?;
        let mut wish = Wish {
            dark: dark == PREFER_DARK,
            ..Wish::default()
        };
        for (namespace, key) in [(NAMESPACE, CALM_KEY), (GNOME, GNOME_KEY)] {
            match ask(&mut conn, &owner, namespace, key) {
                Ok(value) => {
                    if let Some(news) = meaning(namespace, key, &value) {
                        wish.take(news);
                    }
                }
                // Про рух цей портал не знає: тема від того не гірша.
                Err(PortalError::Bus(BusError::Call)) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(Self { conn, owner, wish })
    }

    /// Чого система просить зараз — за тим, що вже оброблено.
    #[must_use]
    pub const fn is_dark(&self) -> bool {
        self.wish.dark
    }

    /// Чи просить система менше руху.
    #[must_use]
    pub const fn is_calm(&self) -> bool {
        self.wish.reduced || self.wish.still
    }

    /// Обробляє те, що вже прийшло, без очікування.
    ///
    /// # Errors
    /// [`PortalError`]: далі стежити нічим.
    pub fn poll(&mut self) -> Result<(), PortalError> {
        for _ in 0..MAX_PER_POLL {
            let Some(r) = self.conn.receive()? else {
                break;
            };
            if let Some(news) = judge(&r.message, &self.owner)? {
                self.wish.take(news);
            }
        }
        Ok(())
    }

    /// Чи лишилось у буфері готове до обробки: тоді [`Self::poll`] треба кликати знову, не чекаючи
    /// на дескриптор.
    #[must_use]
    pub fn has_buffered(&self) -> bool {
        self.conn.has_buffered()
    }
}

impl AsFd for SchemeWatch {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.conn.as_fd()
    }
}

fn ask(
    conn: &mut Connection,
    owner: &str,
    namespace: &str,
    key: &str,
) -> Result<Value, PortalError> {
    let ask = vec![Value::Str(namespace.into()), Value::Str(key.into())];
    let mut reply = conn.call(
        Message::method_call(owner, PORTAL_PATH, SETTINGS, "ReadOne", ask),
        owner,
        TIMEOUT,
    )?;
    match (reply.message.body.pop(), reply.message.body.is_empty()) {
        (Some(value), true) => Ok(value),
        _ => Err(BusError::Unexpected.into()),
    }
}

/// Новина з повідомлення; `None` — не про нас.
fn judge(m: &Message, owner: &str) -> Result<Option<News>, PortalError> {
    if m.kind != Kind::Signal {
        return Ok(None);
    }
    if owner_changed(m, PORTAL, owner) {
        return Err(PortalError::OwnerChanged);
    }
    // Підписка вже фільтрує, але сигнал можна надіслати й адресно, повз неї.
    if m.sender() != Some(owner)
        || m.interface() != Some(SETTINGS)
        || m.member() != Some("SettingChanged")
    {
        return Ok(None);
    }
    Ok(match m.body.as_slice() {
        [Value::Str(namespace), Value::Str(key), value] => meaning(namespace, key, value),
        _ => None,
    })
}

/// Що каже ключ; незнайомий чи не того виду — нічого.
fn meaning(namespace: &str, key: &str, value: &Value) -> Option<News> {
    Some(match (namespace, key) {
        (NAMESPACE, KEY) => News::Dark(number(value)? == PREFER_DARK),
        (NAMESPACE, CALM_KEY) => News::Reduced(number(value)? == REDUCED),
        (GNOME, GNOME_KEY) => match bare(value)? {
            Value::Bool(moves) => News::Still(!moves),
            _ => return None,
        },
        _ => return None,
    })
}

/// Те, що у варіанті, а в старих порталів — у варіанті варіанта.
fn bare(value: &Value) -> Option<&Value> {
    let Value::Variant(value) = value else {
        return None;
    };
    Some(match &**value {
        Value::Variant(inner) => inner,
        value => value,
    })
}

fn number(value: &Value) -> Option<u32> {
    match bare(value)? {
        Value::U32(number) => Some(*number),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dbus::conn::BUS_NAME;
    use crate::dbus::wire::field;

    const OWNER: &str = ":1.7";

    fn variant(value: Value) -> Value {
        Value::Variant(Box::new(value))
    }

    fn changed(from: &str, key: &str, value: Value) -> Message {
        let body = vec![Value::Str(NAMESPACE.into()), Value::Str(key.into()), value];
        let mut m = Message::signal(PORTAL_PATH, SETTINGS, "SettingChanged", body);
        m.fields.push((field::SENDER, Value::Str(from.into())));
        m
    }

    #[test]
    fn only_the_portal_changes_the_theme() {
        let dark = variant(Value::U32(1));
        let judged = |m| judge(&m, OWNER);
        let is_dark = Ok(Some(News::Dark(true)));
        assert_eq!(judged(changed(OWNER, KEY, dark.clone())), is_dark);
        assert_eq!(judged(changed(":1.8", KEY, dark.clone())), Ok(None));
        assert_eq!(judged(changed(OWNER, "contrast", dark)), Ok(None));
        let broken = variant(Value::Str("dark".into()));
        assert_eq!(judged(changed(OWNER, KEY, broken)), Ok(None));
    }

    #[test]
    fn less_motion_is_heard_from_both_places() {
        let said = |on| meaning(NAMESPACE, CALM_KEY, &variant(Value::U32(on)));
        assert_eq!(said(0), Some(News::Reduced(false)));
        assert_eq!(said(1), Some(News::Reduced(true)));
        assert_eq!(said(9), Some(News::Reduced(false)));
        let gnome = |on| meaning(GNOME, GNOME_KEY, &variant(Value::Bool(on)));
        assert_eq!(gnome(true), Some(News::Still(false)));
        assert_eq!(gnome(false), Some(News::Still(true)));
        // Той самий ключ у чужому просторі — не він.
        let moves = variant(Value::Bool(false));
        assert_eq!(meaning(NAMESPACE, GNOME_KEY, &moves), None);
        assert_eq!(meaning(GNOME, GNOME_KEY, &variant(Value::U32(0))), None);
    }

    #[test]
    fn a_new_portal_ends_the_watch() {
        let body = [PORTAL, OWNER, ":1.9"].map(|s| Value::Str(s.into())).into();
        let mut m = Message::signal("/org/freedesktop/DBus", BUS_NAME, "NameOwnerChanged", body);
        m.fields.push((field::SENDER, Value::Str(BUS_NAME.into())));
        assert_eq!(judge(&m, OWNER), Err(PortalError::OwnerChanged));
    }

    #[test]
    fn numbers_mean_dark_only_when_they_say_so() {
        for (code, dark) in [(0, false), (1, true), (2, false), (7, false)] {
            let one = variant(Value::U32(code));
            let news = Some(News::Dark(dark));
            assert_eq!(meaning(NAMESPACE, KEY, &one), news);
            assert_eq!(meaning(NAMESPACE, KEY, &variant(one)), news);
        }
        assert_eq!(number(&Value::U32(1)), None);
    }
}
