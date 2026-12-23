//! Проксі й сповіщення: з протоколу — в DTO.

use kg_ipc::{Notify, ProxyRefusal, SystemNews};

use crate::api::{FromCore, NotifyMode, ProxyInfo, ProxyNews, ProxyRefusedWhy};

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
        SystemNews::Notify(mode) => {
            event.notify = Some(match mode {
                Notify::Off => NotifyMode::Off,
                Notify::Plain => NotifyMode::Plain,
                Notify::Names => NotifyMode::Names,
            });
        }
    }
}

pub(crate) const fn mode(mode: NotifyMode) -> Notify {
    match mode {
        NotifyMode::Off => Notify::Off,
        NotifyMode::Plain => Notify::Plain,
        NotifyMode::Names => Notify::Names,
    }
}
