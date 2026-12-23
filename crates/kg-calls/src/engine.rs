//! Кадри процесу рушія: довжина u32 LE, вид u16 LE, тіло. Другий бік —
//! `third_party/calls/host/main.cpp`.
//!
//! Рушій розбирає пакети співрозмовника, тож його слова — недовірені: кожен кадр має межу, а
//! незнайомий означає, що процес зламано.

use std::io::{self, Write};
use std::net::IpAddr;

use grammers_tl_types as tl;
use kg_e2e::SharedKey;
use tl::enums::PhoneConnection;

/// Найбільше тіло в обидва боки.
pub const BODY_MAX: usize = 64 * 1024;
const HEAD: usize = 6;

/// Скільки серверів беремо: сервер дає близько десятка.
const SERVERS_MAX: usize = 32;
/// Поля `u8 + байти`.
const TEXT_MAX: usize = 255;
/// Разом із рештою мусить влізти в кадр.
const PARAMETERS_MAX: usize = 32 * 1024;
/// Повідомлення рушія співрозмовнику: сигнальні — сотні байтів, але опис сесії буває довшим.
pub const SIGNAL_MAX: usize = BODY_MAX;

mod to {
    pub const CONFIG: u16 = 1;
    pub const SIGNAL: u16 = 2;
    pub const STOP: u16 = 3;
    pub const MICROPHONE: u16 = 4;
    pub const CAMERA: u16 = 5;
    pub const FILTER: u16 = 6;
}

mod from {
    pub const READY: u16 = 1;
    pub const SIGNAL: u16 = 2;
    pub const STATE: u16 = 3;
    pub const REMOTE: u16 = 4;
}

/// Кадр рушію, крім [`Start`].
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Order<'a> {
    /// Фільтр системних викликів — найперший, ще до ключа.
    Filter(&'a [u8]),
    Signal(&'a [u8]),
    Microphone(bool),
    Camera(bool),
    Stop,
}

impl Order<'_> {
    /// `None` — тіло завелике.
    pub fn frame(&self) -> Option<Vec<u8>> {
        let (on, off) = ([1].as_slice(), [0].as_slice());
        let (kind, body) = match *self {
            Self::Filter(program) => (to::FILTER, program),
            Self::Signal(data) => (to::SIGNAL, data),
            Self::Microphone(true) => (to::MICROPHONE, on),
            Self::Microphone(false) => (to::MICROPHONE, off),
            Self::Camera(true) => (to::CAMERA, on),
            Self::Camera(false) => (to::CAMERA, off),
            Self::Stop => (to::STOP, [].as_slice()),
        };
        let mut frame = head(kind, body.len())?.to_vec();
        frame.extend_from_slice(body);
        Some(frame)
    }
}

fn head(kind: u16, len: usize) -> Option<[u8; HEAD]> {
    let len = u32::try_from(len).ok().filter(|_| len <= BODY_MAX)?;
    let ([a, b, c, d], [e, f]) = (len.to_le_bytes(), kind.to_le_bytes());
    Some([a, b, c, d, e, f])
}

/// Реле чи STUN.
#[derive(Clone, PartialEq, Eq)]
struct Server {
    id: u8,
    turn: bool,
    tcp: bool,
    port: u16,
    host: IpAddr,
    login: String,
    password: String,
}

/// Усе, з чим рушій починає дзвінок. `Debug` немає навмисно: тут ключ.
pub struct Start {
    key: SharedKey,
    version: String,
    outgoing: bool,
    /// З'єднуватись напряму: співрозмовник побачить нашу IP-адресу.
    direct: bool,
    camera: bool,
    servers: Vec<Server>,
    parameters: String,
}

impl Start {
    /// `None` — сервер дав те, з чим дзвонити не можна.
    pub(crate) fn new(key: SharedKey, call: &tl::types::PhoneCall, ours: Ours) -> Option<Self> {
        let tl::enums::PhoneCallProtocol::Protocol(protocol) = &call.protocol;
        let version = protocol.library_versions.first()?;
        if !crate::VERSIONS.contains(&version.as_str()) {
            return None;
        }
        let parameters = match &call.custom_parameters {
            Some(tl::enums::DataJson::Json(json)) => json.data.clone(),
            None => String::new(),
        };
        // Нуль усередині обрізав би рядок уже в C++.
        if parameters.len() > PARAMETERS_MAX || parameters.contains('\0') {
            return None;
        }
        Some(Self {
            key,
            version: version.clone(),
            outgoing: ours.outgoing,
            direct: ours.direct && call.p2p_allowed,
            camera: ours.camera,
            servers: servers(&call.connections),
            parameters,
        })
    }

    /// Чи з'єднуватиметься рушій напряму.
    pub const fn is_direct(&self) -> bool {
        self.direct
    }

    pub const fn has_camera(&self) -> bool {
        self.camera
    }

    /// Пише кадр. Ключ іде просто з арени, без копії в буфері.
    ///
    /// # Errors
    /// Помилка запису; `InvalidData` — кадр завеликий.
    pub fn write(&self, microphone: bool, out: &mut impl Write) -> io::Result<()> {
        let too_big = || io::Error::from(io::ErrorKind::InvalidData);
        let mut before = Vec::new();
        text(&mut before, &self.version).ok_or_else(too_big)?;
        let flag = |on: bool, bit: u8| if on { bit } else { 0 };
        let mut after = vec![
            flag(self.outgoing, 1)
                | flag(self.direct, 2)
                | flag(microphone, 4)
                | flag(self.camera, 8),
            u8::try_from(self.servers.len()).map_err(|_| too_big())?,
        ];
        for server in &self.servers {
            after.extend([server.id, flag(server.turn, 1) | flag(server.tcp, 2)]);
            after.extend(server.port.to_le_bytes());
            text(&mut after, &server.host.to_string()).ok_or_else(too_big)?;
            text(&mut after, &server.login).ok_or_else(too_big)?;
            text(&mut after, &server.password).ok_or_else(too_big)?;
        }
        let len = u16::try_from(self.parameters.len()).map_err(|_| too_big())?;
        after.extend(len.to_le_bytes());
        after.extend(self.parameters.as_bytes());
        let key = self.key.expose();
        let len = before
            .len()
            .saturating_add(key.len())
            .saturating_add(after.len());
        out.write_all(&head(to::CONFIG, len).ok_or_else(too_big)?)?;
        out.write_all(&before)?;
        out.write_all(key)?;
        out.write_all(&after)
    }
}

/// Що в дзвінку вирішуємо ми, а не сервер.
#[derive(Clone, Copy)]
pub(crate) struct Ours {
    pub outgoing: bool,
    pub direct: bool,
    pub camera: bool,
}

fn text(out: &mut Vec<u8>, text: &str) -> Option<()> {
    out.push(u8::try_from(text.len()).ok()?);
    out.extend_from_slice(text.as_bytes());
    Some(())
}

/// Сервери, які рушій зрозуміє. Решту мовчки минаємо: без одного з десяти реле дзвінок відбудеться.
///
/// Номер реле однаковий у двох співрозмовників — місце його id серед відсортованих: так рахують
/// офіційні клієнти.
fn servers(connections: &[PhoneConnection]) -> Vec<Server> {
    let mut ids: Vec<i64> = connections
        .iter()
        .filter_map(|connection| match connection {
            PhoneConnection::Connection(c) => Some(c.id),
            PhoneConnection::Webrtc(_) => None,
        })
        .collect();
    ids.sort_unstable_by_key(|id| id.cast_unsigned());
    ids.dedup();
    let mut servers = Vec::new();
    for connection in connections {
        let (hosts, port, kinds) = match connection {
            PhoneConnection::Connection(c) => {
                let place = ids.iter().position(|id| *id == c.id).unwrap_or(0);
                let id = u8::try_from(place.saturating_add(1)).unwrap_or(0);
                let tag = c
                    .peer_tag
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect();
                let reflector = (id, true, c.tcp, "reflector".to_owned(), tag);
                ([&c.ip, &c.ipv6], c.port, vec![reflector])
            }
            PhoneConnection::Webrtc(c) => {
                let mut kinds = Vec::new();
                if c.stun {
                    kinds.push((0, false, false, String::new(), String::new()));
                }
                if c.turn && !c.username.is_empty() && !c.password.is_empty() {
                    kinds.push((0, true, false, c.username.clone(), c.password.clone()));
                }
                ([&c.ip, &c.ipv6], c.port, kinds)
            }
        };
        let Some(port) = u16::try_from(port).ok().filter(|port| *port != 0) else {
            continue;
        };
        for (id, turn, tcp, login, password) in kinds {
            let fits = |text: &str| text.len() <= TEXT_MAX && !text.contains('\0');
            if !fits(&login) || !fits(&password) {
                continue;
            }
            for host in hosts {
                // Лише адреса: ім'я довелося б питати в DNS, тобто сказати про дзвінок сторонньому.
                if let Ok(host) = host.parse::<IpAddr>()
                    && servers.len() < SERVERS_MAX
                {
                    servers.push(Server {
                        id,
                        turn,
                        tcp,
                        port,
                        host,
                        login: login.clone(),
                        password: password.clone(),
                    });
                }
            }
        }
    }
    servers
}

#[cfg(all(test, unix))]
pub(crate) fn count(connections: &[PhoneConnection]) -> usize {
    servers(connections).len()
}

/// Стан з'єднання, як його бачить рушій.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    /// Ще не з'єднались.
    Waiting,
    Established,
    Reconnecting,
    Failed,
}

/// Що сказав рушій.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Word {
    /// Готовий; версії протоколу через кому.
    Ready(String),
    /// Передати співрозмовнику.
    Signal(Vec<u8>),
    Link(Link),
    /// Чи ввімкнені в співрозмовника мікрофон і камера.
    Remote {
        microphone: bool,
        camera: bool,
    },
}

/// Рушій каже не те: процес зламано, дзвінок закінчено.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Broken;

/// Перший цілий кадр із початку `bytes` і скільки він зайняв. `Ok(None)` — кадр ще не весь.
///
/// # Errors
/// [`Broken`].
pub fn word(bytes: &[u8]) -> Result<Option<(Word, usize)>, Broken> {
    let Some((head, rest)) = bytes.split_first_chunk::<HEAD>() else {
        return Ok(None);
    };
    let [a, b, c, d, e, f] = *head;
    let len = usize::try_from(u32::from_le_bytes([a, b, c, d])).map_err(|_| Broken)?;
    if len > BODY_MAX {
        return Err(Broken);
    }
    let Some(body) = rest.get(..len) else {
        return Ok(None);
    };
    let flag = |byte: u8| match byte {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(Broken),
    };
    let word = match (u16::from_le_bytes([e, f]), body) {
        (from::READY, body) => Word::Ready(String::from_utf8(body.to_vec()).map_err(|_| Broken)?),
        (from::SIGNAL, body) if !body.is_empty() => Word::Signal(body.to_vec()),
        (from::STATE, [state]) => Word::Link(match state {
            0 | 1 => Link::Waiting,
            2 => Link::Established,
            3 => Link::Failed,
            4 => Link::Reconnecting,
            _ => return Err(Broken),
        }),
        (from::REMOTE, [microphone, camera]) => Word::Remote {
            microphone: flag(*microphone)?,
            camera: flag(*camera)?,
        },
        _ => return Err(Broken),
    };
    Ok(Some((word, HEAD.saturating_add(len))))
}
