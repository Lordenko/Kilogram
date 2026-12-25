//! Проксі, сповіщення, автозавантаження й чип: з протоколу — в DTO.

use kg_ipc::{LastSeen, Notify, PrivacyRefusal, ProxyRefusal, SystemNews};

use crate::api::{
    ChipInfo, FromCore, LastSeenBy, NotifyMode, PrivacyInfo, PrivacyNews, PrivacyRefusedWhy,
    ProxyInfo, ProxyNews, ProxyRefusedWhy,
};

pub(crate) fn show(news: SystemNews, event: &mut FromCore) {
    match news {
        SystemNews::Proxy { saved, refused } => {
            event.proxy = Some(ProxyNews {
                saved: saved.map(|own| ProxyInfo {
                    host: own.host,
                    port: own.port,
                    on: own.on,
                }),
                refused: refused.map(|why| match why {
                    ProxyRefusal::Link => ProxyRefusedWhy::Link,
                    ProxyRefusal::Failed => ProxyRefusedWhy::Failed,
                }),
            });
        }
        SystemNews::Open(chat) => event.open = Some(chat),
        SystemNews::Chip { min_chars, places } => {
            event.chip = Some(ChipInfo { min_chars, places });
        }
        SystemNews::Privacy { now, refused } => {
            event.privacy = Some(PrivacyNews {
                now: now.map(|own| PrivacyInfo {
                    last_seen: match own.last_seen {
                        LastSeen::Everybody => LastSeenBy::Everybody,
                        LastSeen::Contacts => LastSeenBy::Contacts,
                        LastSeen::Nobody => LastSeenBy::Nobody,
                    },
                    exceptions: own.exceptions,
                    hides_read: own.hides_read,
                }),
                refused: refused.map(|why| match why {
                    PrivacyRefusal::Offline => PrivacyRefusedWhy::Offline,
                    PrivacyRefusal::TooMany => PrivacyRefusedWhy::TooMany,
                    PrivacyRefusal::Failed => PrivacyRefusedWhy::Failed,
                }),
            });
        }
        SystemNews::Autoload(on) => event.autoload = Some(on),
        SystemNews::Notify(mode) => {
            event.notify = Some(match mode {
                Notify::Off => NotifyMode::Off,
                Notify::Plain => NotifyMode::Plain,
                Notify::Names => NotifyMode::Names,
            });
        }
    }
}
