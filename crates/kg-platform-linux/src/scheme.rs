//! Чи просить система темне: `org.freedesktop.appearance` порталу робочого столу.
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

/// Стеження за темою системи. Дескриптор ([`AsFd`]) стає читабельним, коли є що обробити, — тоді
/// [`Self::poll`].
pub struct SchemeWatch {
    conn: Connection,
    owner: String,
    dark: bool,
}

impl fmt::Debug for SchemeWatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SchemeWatch")
            .field("dark", &self.dark)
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
        add_match(
            &mut conn,
            &format!(
                "type='signal',sender='{PORTAL}',interface='{SETTINGS}',member='SettingChanged',path='{PORTAL_PATH}',arg0='{NAMESPACE}'"
            ),
        )?;
        let ask = vec![Value::Str(NAMESPACE.into()), Value::Str(KEY.into())];
        let reply = conn.call(
            Message::method_call(&owner, PORTAL_PATH, SETTINGS, "ReadOne", ask),
            &owner,
            TIMEOUT,
        )?;
        let [value] = reply.message.body.as_slice() else {
            return Err(BusError::Unexpected.into());
        };
        let dark = prefers_dark(value).ok_or(PortalError::BadAnswer)?;
        Ok(Self { conn, owner, dark })
    }

    /// Чого система просить зараз — за тим, що вже оброблено.
    #[must_use]
    pub const fn is_dark(&self) -> bool {
        self.dark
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
            if let Some(dark) = judge(&r.message, &self.owner)? {
                self.dark = dark;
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

/// Нова тема з повідомлення; `None` — не про неї.
fn judge(m: &Message, owner: &str) -> Result<Option<bool>, PortalError> {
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
        [Value::Str(namespace), Value::Str(key), value] if namespace == NAMESPACE && key == KEY => {
            prefers_dark(value)
        }
        _ => None,
    })
}

/// Число у варіанті, а в старих порталів — у варіанті варіанта.
fn prefers_dark(value: &Value) -> Option<bool> {
    let Value::Variant(value) = value else {
        return None;
    };
    match &**value {
        Value::U32(scheme) => Some(*scheme == PREFER_DARK),
        Value::Variant(inner) => match &**inner {
            Value::U32(scheme) => Some(*scheme == PREFER_DARK),
            _ => None,
        },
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
        assert_eq!(judged(changed(OWNER, KEY, dark.clone())), Ok(Some(true)));
        assert_eq!(judged(changed(":1.8", KEY, dark.clone())), Ok(None));
        assert_eq!(judged(changed(OWNER, "contrast", dark)), Ok(None));
        let broken = variant(Value::Str("dark".into()));
        assert_eq!(judged(changed(OWNER, KEY, broken)), Ok(None));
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
        for (number, dark) in [(0, false), (1, true), (2, false), (7, false)] {
            let one = variant(Value::U32(number));
            assert_eq!(prefers_dark(&one), Some(dark));
            assert_eq!(prefers_dark(&variant(one)), Some(dark));
        }
        assert_eq!(prefers_dark(&Value::U32(1)), None);
    }
}
