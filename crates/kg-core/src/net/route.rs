//! Якою дорогою йдуть з'єднання акаунта: прямо чи через MTProxy (`FEATURES.md` F131).
//!
//! Дорога — у кожного акаунта своя копія: той, хто прощається з сервером після примусу, доробляє
//! старою, хоч би що вибрав профіль, який саме відкрили.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use grammers_mtproto::transport::{Disguise, Proxy, ProxyLink, Wire};
use grammers_mtsender::ServerAddr;
use kg_crypto::{Entropy, OsEntropy};
use kg_platform_linux::dns;
use tokio::net::UdpSocket;
use tokio::sync::watch;
use tokio::time::timeout;

use super::Dc;

/// Скільки чекати на один сервер DNS.
const NAME: Duration = Duration::from_secs(3);
/// Скільки адрес одного проксі пробувати.
const ADDRESSES: usize = 2;

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Route {
    /// Профіль іще не сказав. З'єднуватись не можна: прямо пішло б те, що людина пустила через
    /// проксі.
    Unknown,
    Direct,
    Through(Arc<ProxyLink>),
}

/// Дорога одного з'єднання: змінили її — з'єднання більше не потрібне.
#[derive(Clone)]
pub(super) struct Road(watch::Receiver<Route>);

impl Road {
    pub(super) fn new(route: Route) -> (Self, watch::Sender<Route>) {
        let (sender, receiver) = watch::channel(route);
        (Self(receiver), sender)
    }

    /// Дорога зараз; про зміни після цього скаже [`Self::changed`].
    pub(super) fn now(&mut self) -> Route {
        self.0.borrow_and_update().clone()
    }

    /// Людина вибрала іншу дорогу. Міняти її нікому — чекає вічно.
    pub(super) async fn changed(&mut self) {
        if self.0.changed().await.is_err() {
            std::future::pending().await
        }
    }

    /// Робить `work`, доки дорога та сама.
    pub(super) async fn hold<T, E>(
        &mut self,
        work: impl Future<Output = Result<T, E>>,
        lost: E,
    ) -> Result<T, E> {
        tokio::select! {
            biased;
            () = self.changed() => Err(lost),
            done = work => done,
        }
    }
}

/// Куди й чим з'єднуватись із датацентром через цей проксі. `offset` — на скільки годинник сервера
/// попереду.
pub(super) async fn through(proxy: &ProxyLink, offset: i32) -> Vec<ServerAddr> {
    let addresses = resolve(&proxy.host).await.into_iter().take(ADDRESSES);
    addresses
        .map(|address| {
            let address = SocketAddr::new(address, proxy.port);
            match proxy.disguise() {
                Disguise::Tls => ServerAddr::Tls {
                    address,
                    secret: proxy.secret(),
                    domain: proxy.site().to_vec(),
                    offset,
                },
                Disguise::None | Disguise::Padding => ServerAddr::Tcp { address },
            }
        })
        .collect()
}

/// Транспорт до датацентру `dc`: його номер проксі дізнається звідси.
pub(super) fn wire(proxy: &ProxyLink, dc: Dc) -> Wire {
    let dc = i16::try_from(dc.wire()).unwrap_or_default();
    let secret = &proxy.secret();
    Wire::proxied(Proxy { secret, dc }, proxy.disguise() != Disguise::None)
}

/// Адреси проксі: спершу IPv4, тоді IPv6.
async fn resolve(host: &str) -> Vec<IpAddr> {
    if let Ok(address) = host.parse() {
        return vec![address];
    }
    for server in dns::servers() {
        let (v4, v6) = tokio::join!(
            ask(server, host, dns::Kind::A),
            ask(server, host, dns::Kind::Aaaa)
        );
        // По одній кожного виду: де немає IPv4, там є IPv6, і навпаки.
        let mut found = Vec::new();
        found.extend(v4.first().copied());
        found.extend(v6.first().copied());
        if !found.is_empty() {
            return found;
        }
    }
    Vec::new()
}

async fn ask(server: SocketAddr, host: &str, kind: dns::Kind) -> Vec<IpAddr> {
    let work = async {
        let mut id = [0; 2];
        OsEntropy.fill(&mut id).ok()?;
        let question = dns::question(u16::from_be_bytes(id), host, kind)?;
        let any: IpAddr = match server {
            SocketAddr::V4(_) => std::net::Ipv4Addr::UNSPECIFIED.into(),
            SocketAddr::V6(_) => std::net::Ipv6Addr::UNSPECIFIED.into(),
        };
        // Новий порт на кожен запит, і чує сокет лише того, кого питали: підробити відповідь
        // здалеку мусив би той, хто вгадав і порт, і номер.
        let socket = UdpSocket::bind((any, 0)).await.ok()?;
        socket.connect(server).await.ok()?;
        socket.send(&question).await.ok()?;
        let mut packet = [0; 1232];
        loop {
            let len = socket.recv(&mut packet).await.ok()?;
            if let Some(found) = dns::answer(packet.get(..len)?, &question, kind) {
                return Some(found);
            }
        }
    };
    let found = timeout(NAME, work).await;
    found.ok().flatten().unwrap_or_default()
}
