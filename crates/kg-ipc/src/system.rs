//! Те, що стосується системи, а не чатів: дорога до серверів, сповіщення, чип, до якого прив'язують
//! сховище, і офіційна приватність акаунта (`ARCHITECTURE.md` §1.14).

use crate::wire::{Reader, WireError, by_code, code, put_text};

/// Найдовше посилання на проксі: ім'я сервера, порт і секрет із назвою сайту вміщаються з запасом.
pub const PROXY_LINK_MAX: usize = 1024;
/// Найдовше ім'я в DNS.
const HOST_MAX: usize = 253;

const SET_PROXY: u16 = 0x77;
/// Прохання без тексту: яке саме — один байт.
const PLAIN: u16 = 0x79;
const FREE_CHIP: u16 = 0x7c;

const PROXY: u16 = 0x17a;
const NOTIFY: u16 = 0x17b;
const OPEN: u16 = 0x17c;
const CHIP: u16 = 0x17d;
const PRIVACY: u16 = 0x17e;
const AUTOLOAD: u16 = 0x1d0;

/// Що показувати про нове повідомлення поза вікном.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Notify {
    /// Нічого.
    Off,
    /// «Нове повідомлення», без імені.
    #[default]
    Plain,
    /// Ім'я чату. Тексту не буде й тоді.
    Names,
}

/// Чого UI хоче.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SystemAsk<'a> {
    /// З'єднуватись через проксі з цього посилання.
    SetProxy(&'a str),
    /// Увімкнути чи вимкнути записаний.
    UseProxy(bool),
    /// Забути його.
    ForgetProxy,
    /// Які сповіщення показувати.
    Notify(Notify),
    /// Звільнити в чипі місця, зайняті сховищами Kilogram. Лише екран створення.
    FreeChip {
        /// Скільки їх було на екрані, коли людина погодилась: стало інакше — не чіпати жодного.
        places: u32,
    },
    /// Сказати про приватність акаунта на екрані. Відповідь на це й на решту — завжди
    /// [`SystemNews::Privacy`].
    Privacy,
    /// Хто бачить, коли людина востаннє була в мережі.
    LastSeen(LastSeen),
    /// Чи ховати час прочитання від тих, хто не бачить «востаннє в мережі».
    HideRead(bool),
    /// Чи забирати файли, щойно їх видно. Ні — лише ті, на які людина натиснула. Відповідь —
    /// [`SystemNews::Autoload`].
    Autoload(bool),
}

/// Хто бачить, коли людина востаннє була в мережі.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LastSeen {
    /// Усі.
    Everybody,
    /// Лише контакти.
    Contacts,
    /// Ніхто.
    Nobody,
}

const LAST_SEEN: [LastSeen; 3] = [LastSeen::Everybody, LastSeen::Contacts, LastSeen::Nobody];

/// Приватність акаунта: так, як її знає сервер.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Privacy {
    /// Загальне правило.
    pub last_seen: LastSeen,
    /// Чи є винятки з нього, задані в іншому застосунку.
    pub exceptions: bool,
    /// Чи сховано час прочитання.
    pub hides_read: bool,
}

/// Чому приватності не показано чи не змінено.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrivacyRefusal {
    /// Немає зв'язку.
    Offline,
    /// Сервер просить зачекати.
    TooMany,
    /// Інше.
    Failed,
}

/// `None` — усе гаразд.
const PRIVACY_REFUSALS: [Option<PrivacyRefusal>; 4] = [
    None,
    Some(PrivacyRefusal::Offline),
    Some(PrivacyRefusal::TooMany),
    Some(PrivacyRefusal::Failed),
];

const PLAINS: [SystemAsk<'static>; 14] = [
    SystemAsk::UseProxy(false),
    SystemAsk::UseProxy(true),
    SystemAsk::ForgetProxy,
    SystemAsk::Notify(Notify::Off),
    SystemAsk::Notify(Notify::Plain),
    SystemAsk::Notify(Notify::Names),
    SystemAsk::Privacy,
    SystemAsk::LastSeen(LastSeen::Everybody),
    SystemAsk::LastSeen(LastSeen::Contacts),
    SystemAsk::LastSeen(LastSeen::Nobody),
    SystemAsk::HideRead(false),
    SystemAsk::HideRead(true),
    SystemAsk::Autoload(false),
    SystemAsk::Autoload(true),
];

const NOTIFIES: [Notify; 3] = [Notify::Off, Notify::Plain, Notify::Names];

/// Записаний проксі. Секрету UI не бачить: показувати його нема де.
#[derive(Clone, PartialEq, Eq)]
pub struct ProxyInfo {
    /// Ім'я чи адреса сервера.
    pub host: String,
    /// Порт.
    pub port: u16,
    /// Чи з'єднуємось через нього зараз.
    pub on: bool,
}

/// Чому проксі не записано.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProxyRefusal {
    /// Це не посилання на MTProxy.
    Link,
    /// Інше.
    Failed,
}

/// `None` — усе гаразд.
const PROXY_REFUSALS: [Option<ProxyRefusal>; 3] =
    [None, Some(ProxyRefusal::Link), Some(ProxyRefusal::Failed)];

/// Що ядро каже про них. Екрану відкритого профілю, а про чип — екрану створення.
#[derive(Clone, PartialEq, Eq)]
pub enum SystemNews {
    /// Який проксі записано і чому прохання не виконано.
    Proxy {
        /// Записаний.
        saved: Option<ProxyInfo>,
        /// `None` — виконано.
        refused: Option<ProxyRefusal>,
    },
    /// Які сповіщення показуються.
    Notify(Notify),
    /// Людина натиснула на сповіщення про цей чат: відкрити його.
    Open(i64),
    /// Чи можна прив'язати нове сховище до чипа.
    Chip {
        /// Найменша довжина пароля прив'язаного; 0 — чипа немає, або ключа він не дасть.
        min_chars: u32,
        /// Скільки місць у ньому вже займають сховища Kilogram.
        places: u32,
    },
    /// Приватність акаунта на екрані.
    Privacy {
        /// Що каже сервер; `None` — ще не відомо.
        now: Option<Privacy>,
        /// `None` — виконано.
        refused: Option<PrivacyRefusal>,
    },
    /// Чи файли забираються самі.
    Autoload(bool),
}

impl<'a> SystemAsk<'a> {
    pub(crate) const fn kind(self) -> u16 {
        match self {
            Self::SetProxy(_) => SET_PROXY,
            Self::FreeChip { .. } => FREE_CHIP,
            _ => PLAIN,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            SET_PROXY => Some(PROXY_LINK_MAX),
            PLAIN => Some(1),
            FREE_CHIP => Some(4),
            _ => None,
        }
    }

    pub(crate) fn read(kind: u16, r: &mut Reader<'a>) -> Result<Self, WireError> {
        match kind {
            SET_PROXY => Ok(Self::SetProxy(r.text()?)),
            PLAIN => by_code(&PLAINS, r.u8()?),
            FREE_CHIP => Ok(Self::FreeChip { places: r.u32()? }),
            _ => Err(WireError::Kind),
        }
    }

    pub(crate) fn write(self, head: &mut Vec<u8>) -> Result<&'a str, WireError> {
        match self {
            Self::SetProxy(link) => return Ok(link),
            Self::FreeChip { places } => head.extend(places.to_le_bytes()),
            _ => head.push(code(&PLAINS, &self)?),
        }
        Ok("")
    }
}

impl SystemNews {
    pub(crate) const fn kind(&self) -> u16 {
        match self {
            Self::Proxy { .. } => PROXY,
            Self::Notify(_) => NOTIFY,
            Self::Open(_) => OPEN,
            Self::Chip { .. } => CHIP,
            Self::Privacy { .. } => PRIVACY,
            Self::Autoload(_) => AUTOLOAD,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            PROXY => Some(2 + 2 + 1 + 2 + HOST_MAX),
            NOTIFY | AUTOLOAD => Some(1),
            OPEN | CHIP => Some(8),
            PRIVACY => Some(5),
            _ => None,
        }
    }

    pub(crate) fn read(kind: u16, r: &mut Reader<'_>) -> Result<Self, WireError> {
        match kind {
            PROXY => {
                let refused = by_code(&PROXY_REFUSALS, r.u8()?)?;
                let saved = if r.bool()? {
                    Some(ProxyInfo {
                        on: r.bool()?,
                        port: r.u16()?,
                        host: r.string(HOST_MAX)?,
                    })
                } else {
                    None
                };
                Ok(Self::Proxy { saved, refused })
            }
            NOTIFY => Ok(Self::Notify(by_code(&NOTIFIES, r.u8()?)?)),
            AUTOLOAD => Ok(Self::Autoload(r.bool()?)),
            OPEN => Ok(Self::Open(r.i64()?)),
            CHIP => Ok(Self::Chip {
                min_chars: r.u32()?,
                places: r.u32()?,
            }),
            PRIVACY => {
                let refused = by_code(&PRIVACY_REFUSALS, r.u8()?)?;
                let now = if r.bool()? {
                    Some(Privacy {
                        last_seen: by_code(&LAST_SEEN, r.u8()?)?,
                        exceptions: r.bool()?,
                        hides_read: r.bool()?,
                    })
                } else {
                    None
                };
                Ok(Self::Privacy { now, refused })
            }
            _ => Err(WireError::Kind),
        }
    }

    pub(crate) fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::Proxy { saved, refused } => {
                body.push(code(&PROXY_REFUSALS, refused)?);
                body.push(saved.is_some().into());
                if let Some(ProxyInfo { host, port, on }) = saved {
                    body.push((*on).into());
                    body.extend(port.to_le_bytes());
                    put_text(body, host, HOST_MAX)?;
                }
            }
            Self::Notify(mode) => body.push(code(&NOTIFIES, mode)?),
            Self::Open(chat) => body.extend(chat.to_le_bytes()),
            Self::Autoload(on) => body.push((*on).into()),
            Self::Chip { min_chars, places } => {
                body.extend(min_chars.to_le_bytes());
                body.extend(places.to_le_bytes());
            }
            Self::Privacy { now, refused } => {
                body.push(code(&PRIVACY_REFUSALS, refused)?);
                body.push(now.is_some().into());
                if let Some(now) = now {
                    body.push(code(&LAST_SEEN, &now.last_seen)?);
                    body.push(now.exceptions.into());
                    body.push(now.hides_read.into());
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod samples {
    use super::*;

    pub(crate) fn asks() -> Vec<SystemAsk<'static>> {
        let mut all = PLAINS.to_vec();
        all.push(SystemAsk::FreeChip {
            places: 0x0102_0304,
        });
        all.push(SystemAsk::SetProxy("tg://proxy?server=a&port=1&secret=0"));
        all
    }

    pub(crate) fn news() -> Vec<SystemNews> {
        let mut all: Vec<_> = NOTIFIES.map(SystemNews::Notify).into();
        all.push(SystemNews::Open(-1_000_000_000_009));
        all.extend([false, true].map(SystemNews::Autoload));
        all.push(SystemNews::Chip {
            min_chars: 8,
            places: 2,
        });
        for refused in PRIVACY_REFUSALS {
            all.push(SystemNews::Privacy { now: None, refused });
            all.extend(LAST_SEEN.map(|last_seen| {
                let now = Some(Privacy {
                    last_seen,
                    exceptions: refused.is_some(),
                    hides_read: refused.is_none(),
                });
                SystemNews::Privacy { now, refused }
            }));
        }
        for refused in PROXY_REFUSALS {
            for on in [false, true] {
                let host = "h".repeat(HOST_MAX);
                let saved = Some(ProxyInfo {
                    host,
                    port: 443,
                    on,
                });
                all.push(SystemNews::Proxy { saved, refused });
            }
            let saved = None;
            all.push(SystemNews::Proxy { saved, refused });
        }
        all
    }
}
