//! Те, що стосується системи, а не чатів: дорога до серверів, сповіщення й чип, до якого
//! прив'язують сховище (`ARCHITECTURE.md` §1.14).

use crate::wire::{Reader, WireError, by_code, code, put_text};

/// Найдовше посилання на проксі: ім'я сервера, порт і секрет із назвою сайту вміщаються з запасом.
pub const PROXY_LINK_MAX: usize = 1024;
/// Найдовше ім'я в DNS.
const HOST_MAX: usize = 253;

const SET_PROXY: u16 = 0x77;
/// Прохання без тексту: яке саме — один байт.
const PLAIN: u16 = 0x79;

const PROXY: u16 = 0x17a;
const NOTIFY: u16 = 0x17b;
const OPEN: u16 = 0x17c;
const CHIP: u16 = 0x17d;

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
    FreeChip,
}

const PLAINS: [SystemAsk<'static>; 7] = [
    SystemAsk::UseProxy(false),
    SystemAsk::UseProxy(true),
    SystemAsk::ForgetProxy,
    SystemAsk::Notify(Notify::Off),
    SystemAsk::Notify(Notify::Plain),
    SystemAsk::Notify(Notify::Names),
    SystemAsk::FreeChip,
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
}

impl<'a> SystemAsk<'a> {
    pub(crate) const fn kind(self) -> u16 {
        match self {
            Self::SetProxy(_) => SET_PROXY,
            Self::UseProxy(_) | Self::ForgetProxy | Self::Notify(_) | Self::FreeChip => PLAIN,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            SET_PROXY => Some(PROXY_LINK_MAX),
            PLAIN => Some(1),
            _ => None,
        }
    }

    pub(crate) fn read(kind: u16, r: &mut Reader<'a>) -> Result<Self, WireError> {
        match kind {
            SET_PROXY => Ok(Self::SetProxy(r.text()?)),
            PLAIN => by_code(&PLAINS, r.u8()?),
            _ => Err(WireError::Kind),
        }
    }

    pub(crate) fn write(self, head: &mut Vec<u8>) -> Result<&'a str, WireError> {
        match self {
            Self::SetProxy(link) => return Ok(link),
            Self::UseProxy(_) | Self::ForgetProxy | Self::Notify(_) | Self::FreeChip => {
                head.push(code(&PLAINS, &self)?);
            }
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
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            PROXY => Some(2 + 2 + 1 + 2 + HOST_MAX),
            NOTIFY => Some(1),
            OPEN | CHIP => Some(8),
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
            OPEN => Ok(Self::Open(r.i64()?)),
            CHIP => Ok(Self::Chip {
                min_chars: r.u32()?,
                places: r.u32()?,
            }),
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
            Self::Chip { min_chars, places } => {
                body.extend(min_chars.to_le_bytes());
                body.extend(places.to_le_bytes());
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
        all.push(SystemAsk::SetProxy("tg://proxy?server=a&port=1&secret=0"));
        all
    }

    pub(crate) fn news() -> Vec<SystemNews> {
        let mut all: Vec<_> = NOTIFIES.map(SystemNews::Notify).into();
        all.push(SystemNews::Open(-1_000_000_000_009));
        all.push(SystemNews::Chip {
            min_chars: 8,
            places: 2,
        });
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
