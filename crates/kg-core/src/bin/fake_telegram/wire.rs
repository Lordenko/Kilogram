//! Серверний бік MTProto 2.0 (<https://core.telegram.org/mtproto/description>).

use std::io::{self, ErrorKind, Read, Write};
use std::net::TcpStream;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use flate2::read::GzDecoder;
use grammers_crypto::{AuthKey, aes, sha256};
use grammers_tl_types::{Deserializable, Serializable, enums, functions, types};

use crate::proxy::VIA_PROXY;
use crate::world::{Push, Refusal, World};
use crate::{Shared, lock, say};

const RPC_RESULT: u32 = 0xf35c_6d01;
const RPC_ERROR: u32 = 0x2144_ca19;
const CONTAINER: u32 = 0x73f1_f8dc;
const GZIP: u32 = 0x3072_cfa1;
const ACK: u32 = 0x62d6_b459;
const PONG: u32 = 0x3477_73c5;
const NEW_SESSION: u32 = 0x9ec2_0908;
/// `invokeWithoutUpdates`.
const QUIET: [u8; 4] = 0xbf94_59b7_u32.to_le_bytes();

/// Як часто дивитись, чи не треба щось надіслати самим.
const TICK: Duration = Duration::from_millis(5);

pub struct Connection {
    stream: TcpStream,
    server: Shared,
    /// Новини всіх акаунтів: свої кожне з'єднання відбирає саме.
    pushes: Receiver<(usize, Push)>,
    /// Прочитане, але ще не розібране.
    input: Vec<u8>,
    greeted: bool,
    key: Option<AuthKey>,
    session: i64,
    last_id: i64,
    /// З'єднання файлів: новин воно просило не слати.
    quiet: bool,
}

impl Connection {
    pub fn new(stream: TcpStream, server: Shared) -> Self {
        let (outbox, pushes) = channel();
        lock(&server).link(outbox);
        Self {
            stream,
            server,
            pushes,
            input: Vec::new(),
            greeted: false,
            key: None,
            session: 0,
            last_id: 0,
            quiet: false,
        }
    }

    pub fn run(mut self) {
        // Обрив — буденна річ: ядро прийде знову.
        let _ = self.serve();
        say("gone");
    }

    fn serve(&mut self) -> io::Result<()> {
        self.stream.set_read_timeout(Some(TICK))?;
        self.stream.set_nodelay(true)?;
        let mut buffer = vec![0; 64 * 1024];
        loop {
            match self.stream.read(&mut buffer) {
                Ok(0) => return Ok(()),
                Ok(read) => self.input.extend(buffer.iter().take(read)),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                Err(e) => return Err(e),
            }
            while let Some(packet) = self.packet() {
                self.take(&packet)?;
            }
            while let Ok((number, push)) = self.pushes.try_recv() {
                let owner = self.owner();
                let own = owner == Some(number) && !self.quiet;
                match push {
                    // Обрив стосується й того, хто ще не ввійшов.
                    Push::Drop if owner.is_none_or(|owner| owner == number) => return Ok(()),
                    Push::Updates(body) if own => self.send(&body, 3)?,
                    Push::Reply(id, answer) if own => self.reply(id, &answer)?,
                    _ => {}
                }
            }
        }
    }

    /// Наступний цілий пакет Intermediate.
    fn packet(&mut self) -> Option<Vec<u8>> {
        if !self.greeted {
            let tag: [u8; 4] = *self.input.first_chunk()?;
            self.input.drain(..4);
            if tag != VIA_PROXY && lock(&self.server).only_proxy {
                say("direct");
            }
            self.greeted = true;
        }
        let len = u32::from_le_bytes(*self.input.first_chunk()?);
        let end = usize::try_from(len).ok()?.checked_add(4)?;
        (self.input.len() >= end).then(|| self.input.drain(..end).skip(4).collect())
    }

    fn write(&mut self, packet: &[u8]) -> io::Result<()> {
        let len = u32::try_from(packet.len()).map_err(io::Error::other)?;
        self.stream
            .write_all(&[&len.to_le_bytes()[..], packet].concat())
    }

    fn take(&mut self, packet: &[u8]) -> io::Result<()> {
        let broken = || io::Error::from(ErrorKind::InvalidData);
        let (id, rest) = packet.split_first_chunk::<8>().ok_or_else(broken)?;
        if *id == [0; 8] {
            return self.meet(rest.get(12..).ok_or_else(broken)?);
        }
        let known = lock(&self.server).key(*id);
        let Some(key) = known else {
            say("unknown key");
            return self.write(&(-404_i32).to_le_bytes());
        };
        let plain = open(&key, rest).ok_or_else(broken)?;
        self.key = Some(key);
        let number = |at| Some(i64::from_le_bytes(*plain.get(at..)?.first_chunk()?));
        let (session, first) = number(8).zip(number(16)).ok_or_else(broken)?;
        if self.session != session {
            self.session = session;
            if lock(&self.server).sessions.insert(session) {
                let mut body = NEW_SESSION.to_le_bytes().to_vec();
                for part in [first, session, 0] {
                    body.extend(part.to_le_bytes());
                }
                self.send(&body, 3)?;
            }
        }
        self.message(plain.get(16..).ok_or_else(broken)?)
            .map(|_| ())
    }

    /// Замість обміну ключами: ядро просто каже, який ключ узяло.
    fn meet(&mut self, body: &[u8]) -> io::Result<()> {
        let broken = |_| io::Error::from(ErrorKind::InvalidData);
        let body = body.get(4..).unwrap_or_default();
        let request = functions::ReqDhParams::from_bytes(body).map_err(broken)?;
        let key = request.encrypted_data.as_slice().try_into();
        lock(&self.server).meet(AuthKey::from_bytes(key.map_err(io::Error::other)?));
        let answer: enums::ServerDhParams = types::ServerDhParamsFail {
            nonce: request.nonce,
            server_nonce: request.server_nonce,
            new_nonce_hash: [0; 16],
        }
        .into();
        let answer = answer.to_bytes();
        let mut packet = vec![0; 8];
        packet.extend(self.next_id(1).to_le_bytes());
        packet.extend(length(&answer).to_le_bytes());
        packet.extend(answer);
        self.write(&packet)
    }

    /// Одне повідомлення з заголовком; повертає, скільки байтів воно зайняло.
    fn message(&mut self, data: &[u8]) -> io::Result<usize> {
        let broken = || io::Error::from(ErrorKind::InvalidData);
        let (id, rest) = data.split_first_chunk().ok_or_else(broken)?;
        let id = i64::from_le_bytes(*id);
        let len = rest.get(4..).and_then(|rest| rest.first_chunk());
        let len = usize::try_from(u32::from_le_bytes(*len.ok_or_else(broken)?));
        let len = len.map_err(io::Error::other)?;
        let body = rest.get(8..).and_then(|rest| rest.get(..len));
        self.request(id, body.ok_or_else(broken)?)?;
        Ok(len.saturating_add(16))
    }

    fn request(&mut self, id: i64, body: &[u8]) -> io::Result<()> {
        let broken = || io::Error::from(ErrorKind::InvalidData);
        let (kind, rest) = body.split_first_chunk().ok_or_else(broken)?;
        match u32::from_le_bytes(*kind) {
            CONTAINER => {
                let mut rest = rest.get(4..).unwrap_or_default();
                while !rest.is_empty() {
                    let taken = self.message(rest)?;
                    rest = rest.get(taken..).unwrap_or_default();
                }
                Ok(())
            }
            GZIP => {
                let packed = Vec::<u8>::from_bytes(rest).map_err(|_| broken())?;
                let mut plain = Vec::new();
                GzDecoder::new(packed.as_slice()).read_to_end(&mut plain)?;
                self.request(id, &plain)
            }
            ACK => Ok(()),
            _ if body.starts_with(&ping_id()) => {
                let mut pong = PONG.to_le_bytes().to_vec();
                pong.extend(id.to_le_bytes());
                pong.extend(rest.get(..8).ok_or_else(broken)?);
                self.send(&pong, 1)
            }
            _ => self.call(id, body),
        }
    }

    fn call(&mut self, id: i64, body: &[u8]) -> io::Result<()> {
        let key = self.key.as_ref().map(AuthKey::key_id).unwrap_or_default();
        let (body, greeting) = unwrap(body);
        let asked = body.strip_prefix(&QUIET);
        if greeting {
            self.quiet = asked.is_some();
        } else if self.quiet && asked.is_none() && !World::is_about_files(body) {
            say("asked aloud");
        }
        // Дзвінки веде той, хто керує сервером: відповідь прийде рядком `reply`.
        let owner = self.owner();
        if let Some(number) = owner.filter(|_| World::is_about_calls(asked.unwrap_or(body))) {
            let mut server = lock(&self.server);
            let refused = server.world(number).and_then(|own| own.refused("phone"));
            drop(server);
            let Some(Err(Refusal { code, name })) = refused else {
                let hex: String = body.iter().map(|b| format!("{b:02x}")).collect();
                say(&format!("phone {id} {hex}"));
                return Ok(());
            };
            return self.reply(id, &rpc_error(code, &name));
        }
        // Сам собі новин не слати: їх несе відповідь.
        let answer = lock(&self.server).answer(key, asked.unwrap_or(body));
        let answer = match answer {
            Some(Ok(answer)) => answer,
            // Не відповідь, а обрив саме на цьому запиті.
            Some(Err(Refusal { code: 0, .. })) => return Err(ErrorKind::ConnectionReset.into()),
            Some(Err(Refusal { code, name })) => rpc_error(code, &name),
            // Мовчить: так перевіряють обрив посеред запиту.
            None => return Ok(()),
        };
        self.reply(id, &answer)
    }

    fn reply(&mut self, id: i64, answer: &[u8]) -> io::Result<()> {
        let mut result = RPC_RESULT.to_le_bytes().to_vec();
        result.extend(id.to_le_bytes());
        result.extend(answer);
        self.send(&result, 1)
    }

    /// Чиє це з'єднання.
    fn owner(&self) -> Option<usize> {
        let id = self.key.as_ref().map(AuthKey::key_id)?;
        lock(&self.server).owner(id)
    }

    /// Номер повідомлення сервера: `kind` — 1 для відповіді, 3 для решти.
    fn next_id(&mut self, kind: i64) -> i64 {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let now = now.map_or(0, |now| now.as_secs()).cast_signed() << 32;
        let next = now.max(self.last_id.saturating_add(4)) & !3;
        self.last_id = next;
        next | kind
    }

    fn send(&mut self, body: &[u8], kind: i64) -> io::Result<()> {
        let mut plain = vec![0; 8];
        plain.extend(self.session.to_le_bytes());
        plain.extend(self.next_id(kind).to_le_bytes());
        plain.extend(1_i32.to_le_bytes());
        plain.extend(length(body).to_le_bytes());
        plain.extend(body);
        let padded = plain.len().saturating_add(12).next_multiple_of(16);
        plain.resize(padded, 0);
        let Some(key) = &self.key else {
            return Ok(());
        };
        let packet = seal(key, plain).ok_or(ErrorKind::InvalidData)?;
        self.write(&packet)
    }
}

fn rpc_error(code: i32, name: &str) -> Vec<u8> {
    let mut body = RPC_ERROR.to_le_bytes().to_vec();
    body.extend(code.to_le_bytes());
    body.extend(name.to_owned().to_bytes());
    body
}

fn length(body: &[u8]) -> u32 {
    u32::try_from(body.len()).unwrap_or(u32::MAX)
}

fn ping_id() -> [u8; 4] {
    use grammers_tl_types::Identifiable;
    functions::PingDelayDisconnect::CONSTRUCTOR_ID.to_le_bytes()
}

/// Знімає `invokeWithLayer` і `initConnection`: на початку з'єднання запит іде в них. Каже й те,
/// чи були вони.
fn unwrap(body: &[u8]) -> (&[u8], bool) {
    const LAYER: [u8; 4] = 0xda9b_0d0d_u32.to_le_bytes();
    const INIT: [u8; 4] = 0xc1cd_5ea9_u32.to_le_bytes();
    let inner = |body: &[u8]| {
        let mut rest = body.strip_prefix(&LAYER)?.get(4..)?.strip_prefix(&INIT)?;
        // Прапорці й `api_id`, далі — шість рядків.
        rest = rest.get(8..)?;
        for _ in 0..6 {
            let text = Vec::<u8>::from_bytes(rest).ok()?;
            rest = rest.get(text.to_bytes().len()..)?;
        }
        Some(body.len().saturating_sub(rest.len()))
    };
    let at = inner(body);
    let rest = body.get(at.unwrap_or(0)..).unwrap_or_default();
    (rest, at.is_some())
}

/// Ключ і вектор AES-IGE; `x` — 0 для пакетів клієнта, 8 — для своїх.
fn aes_key(key: &AuthKey, msg_key: &[u8], x: usize) -> Option<([u8; 32], [u8; 32])> {
    let part = |from: usize| key.expose().get(from..)?.get(..36);
    let a = sha256!(msg_key, part(x)?);
    let b = sha256!(part(x.checked_add(40)?)?, msg_key);
    let mix = |a: &[u8], b: &[u8]| {
        [a.get(..8)?, b.get(8..24)?, a.get(24..)?]
            .concat()
            .try_into()
            .ok()
    };
    Some((mix(&a, &b)?, mix(&b, &a)?))
}

fn open(key: &AuthKey, packet: &[u8]) -> Option<Vec<u8>> {
    let (msg_key, data) = packet.split_at_checked(16)?;
    let (aes_key, iv) = aes_key(key, msg_key, 0)?;
    let mut data = data.to_vec();
    (data.len() % 16 == 0).then(|| aes::ige_decrypt(&mut data, &aes_key, &iv))?;
    let check = sha256!(key.expose().get(88..120)?, &data);
    (check.get(8..24)? == msg_key).then_some(data)
}

fn seal(key: &AuthKey, mut plain: Vec<u8>) -> Option<Vec<u8>> {
    let hash = sha256!(key.expose().get(96..128)?, &plain);
    let msg_key = hash.get(8..24)?;
    let (aes_key, iv) = aes_key(key, msg_key, 8)?;
    aes::ige_encrypt(&mut plain, &aes_key, &iv);
    Some([&key.key_id()[..], msg_key, &plain].concat())
}
