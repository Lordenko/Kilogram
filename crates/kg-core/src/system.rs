//! Налаштування профілю, які стосуються системи: через який проксі з'єднуватись, що казати у
//! сповіщенні й чи забирати файли без натиску. Лежать у профілі, тож без пароля про них не каже ніщо на диску (інваріант 1).

use std::sync::Arc;

use grammers_mtproto::transport::ProxyLink;
use kg_crypto::{KeyKind, Namespace, OsEntropy};
use kg_ipc::{LoadRules, Notify, ProxyInfo};
use kg_store::{FileDevice, NsStore};
use kg_vault::Unlocked;

use crate::net::Route;

const PROXY: &[u8] = b"net/proxy";
const NOTIFY: &[u8] = b"system/notify";
const AUTOLOAD: &[u8] = b"files/auto";
const LOADS: &[u8] = b"files/loads";

const NOTIFIES: [Notify; 3] = [Notify::Off, Notify::Plain, Notify::Names];

/// Записаний проксі: вимкнений теж пам'ятаємо, щоб не шукати посилання знову.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Saved {
    pub(crate) link: Arc<ProxyLink>,
    pub(crate) on: bool,
}

impl Saved {
    pub(crate) fn shown(&self) -> ProxyInfo {
        ProxyInfo {
            host: self.link.host.clone(),
            port: self.link.port,
            on: self.on,
        }
    }

    fn read(saved: &[u8]) -> Option<Self> {
        let (on, link) = saved.split_first()?;
        Some(Self {
            link: Arc::new(ProxyLink::parse(std::str::from_utf8(link).ok()?)?),
            on: *on == 1,
        })
    }
}

/// Одне налаштування: записати.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Setting {
    /// `None` — забути.
    Proxy(Option<Saved>),
    Notify(Notify),
    Autoload(bool),
    Loads(LoadRules),
}

impl Setting {
    pub(crate) fn save(&self, profile: &mut Unlocked<FileDevice>) -> Option<()> {
        with(profile, |store| {
            let (name, value) = match self {
                Self::Proxy(None) => return store.delete(PROXY).ok().map(|_| ()),
                Self::Proxy(Some(saved)) => {
                    let mut value = vec![u8::from(saved.on)];
                    value.extend(saved.link.to_link().bytes());
                    (PROXY, value)
                }
                Self::Notify(mode) => {
                    let place = NOTIFIES.iter().position(|one| one == mode)?;
                    (NOTIFY, vec![u8::try_from(place).ok()?])
                }
                Self::Autoload(on) => (AUTOLOAD, vec![u8::from(*on)]),
                Self::Loads(rules) => (LOADS, rules.encode().to_vec()),
            };
            store.put(name, &value, &mut OsEntropy).ok()
        })
    }
}

/// Усі налаштування відкритого профілю.
pub(crate) struct Settings {
    pub(crate) proxy: Option<Saved>,
    /// Проксі, можливо, є, але не прочитався.
    pub(crate) unsure: bool,
    pub(crate) notify: Notify,
    /// Чи забирати із сервера файли, на які людина не натискала.
    pub(crate) autoload: bool,
    /// Які з них і в яких чатах, коли забирати взагалі можна.
    pub(crate) loads: LoadRules,
}

impl Settings {
    /// Профіль закрито.
    pub(crate) const NONE: Self = Self {
        proxy: None,
        unsure: true,
        notify: Notify::Plain,
        autoload: false,
        loads: LoadRules::NOTHING,
    };

    pub(crate) fn load(profile: &mut Unlocked<FileDevice>) -> Self {
        let proxy = with(profile, |store| {
            let saved = store.get(PROXY).ok()?;
            saved.map_or(Some(None), |s| Saved::read(s.value()).map(Some))
        });
        let notify = with(profile, |store| {
            let saved = store.get(NOTIFY).ok()?;
            let place = saved.map_or(Some(1), |s| s.value().first().copied())?;
            NOTIFIES.get(usize::from(place)).copied()
        });
        let autoload = with(profile, |store| {
            let saved = store.get(AUTOLOAD).ok()?;
            Some(saved.is_none_or(|s| s.value() == [1]))
        });
        let loads = with(profile, |store| {
            let saved = store.get(LOADS).ok()?;
            saved.map_or(Some(LoadRules::default()), |s| LoadRules::decode(s.value()))
        });
        Self {
            unsure: proxy.is_none(),
            proxy: proxy.flatten(),
            // Не прочиталось — менше, а не більше.
            notify: notify.unwrap_or(Notify::Off),
            autoload: autoload.unwrap_or(false),
            loads: loads.unwrap_or(LoadRules::NOTHING),
        }
    }

    /// Якою дорогою з'єднуватись. Не знаємо напевно — жодною: прямо пішло б те, що людина пустила
    /// через проксі.
    pub(crate) fn route(&self) -> Route {
        match &self.proxy {
            _ if self.unsure => Route::Unknown,
            Some(saved) if saved.on => Route::Through(saved.link.clone()),
            _ => Route::Direct,
        }
    }
}

fn with<T>(
    profile: &mut Unlocked<FileDevice>,
    what: impl FnOnce(&NsStore<'_>) -> Option<T>,
) -> Option<T> {
    let (db, keys) = profile.parts().ok()?;
    let store = db.namespace(Namespace::new(KeyKind::PREFS, 0)?, &keys);
    what(&store.ok()?)
}
