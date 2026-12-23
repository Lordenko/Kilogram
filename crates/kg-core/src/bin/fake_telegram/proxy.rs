//! Підставний MTProxy поруч із сервером: знімає маскування і передає далі звичайним транспортом.
//! Написано за описом протоколу, а не за нашим клієнтом:
//! <https://core.telegram.org/mtproto/mtproto-transports#transport-obfuscation>.
//!
//! Секрет — [`SECRET`]; чи маскується з'єднання під сайт і чи ховає довжини, вирішує клієнт, а
//! проксі каже: `proxy tls dd 2` — TLS, із доважком, до другого датацентру.

use std::io::{self, ErrorKind, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};

use grammers_crypto::{ObfuscatedCipher, hmac_sha256};
use kg_crypto::{Entropy, OsEntropy};

use crate::say;

const SECRET: [u8; 16] = *b"kilogram-proxy-1";
/// Чим починає розмову з сервером проксі: за цим сервер відрізняє його від прямого з'єднання.
pub const VIA_PROXY: [u8; 4] = [0xdd; 4];
/// Початок привітання TLS; далі — його довжина.
const HELLO: [u8; 3] = [0x16, 3, 1];

pub fn listen(server: u16) -> io::Result<u16> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let port = listener.local_addr()?.port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                if relay(stream, server).is_err() {
                    say("proxy closed");
                }
            });
        }
    });
    Ok(port)
}

fn broken() -> io::Error {
    ErrorKind::InvalidData.into()
}

/// Потік байтів клієнта: як є або з записів TLS.
struct Client {
    stream: TcpStream,
    tls: bool,
    /// Скільки байтів лишилось у записі.
    left: usize,
}

impl Read for Client {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if !self.tls {
            return self.stream.read(into);
        }
        while self.left == 0 {
            let mut head = [0; 5];
            self.stream.read_exact(&mut head)?;
            let [kind, 3, 3, high, low] = head else {
                return Err(broken());
            };
            let len = usize::from(u16::from_be_bytes([high, low]));
            match kind {
                0x17 => self.left = len,
                // `ChangeCipherSpec` перед першими даними.
                0x14 => self.stream.read_exact(&mut [0])?,
                _ => return Err(broken()),
            }
        }
        let most = self.left.min(into.len());
        let read = self.stream.read(into.get_mut(..most).ok_or_else(broken)?)?;
        self.left = self.left.saturating_sub(read);
        Ok(read)
    }
}

/// Привітання TLS, що почалось із [`HELLO`]: доводить, що клієнт знає секрет, і так само
/// відповідає.
fn meet(stream: &mut TcpStream) -> io::Result<()> {
    let mut hello = HELLO.to_vec();
    hello.resize(5, 0);
    stream.read_exact(hello.get_mut(3..).ok_or_else(broken)?)?;
    let len = u16::from_be_bytes(*hello.last_chunk().ok_or_else(broken)?);
    hello.resize(usize::from(len).saturating_add(5), 0);
    stream.read_exact(hello.get_mut(5..).ok_or_else(broken)?)?;
    let field = hello.get_mut(11..43).ok_or_else(broken)?;
    let mut client = [0; 32];
    client.copy_from_slice(field);
    field.fill(0);
    let proof = hmac_sha256(&SECRET, &[&hello]);
    if client.first_chunk::<28>() != proof.first_chunk::<28>() {
        return Err(broken());
    }
    let mut answer = vec![0x16, 3, 3, 0, 0x7a];
    answer.resize(5 + 0x7a, 1);
    answer.extend([0x14, 3, 3, 0, 1, 1, 0x17, 3, 3, 0, 200]);
    answer.resize(answer.len().saturating_add(200), 2);
    answer.get_mut(11..43).ok_or_else(broken)?.fill(0);
    let proof = hmac_sha256(&SECRET, &[&client, &answer]);
    let field = answer.get_mut(11..43).ok_or_else(broken)?;
    field.copy_from_slice(&proof);
    stream.write_all(&answer)
}

fn relay(mut stream: TcpStream, server: u16) -> io::Result<()> {
    stream.set_nodelay(true)?;
    // Усі три байти: з самого 0x16 починається й кожен 256-й заголовок без TLS.
    let mut first = [0; 3];
    stream.read_exact(&mut first)?;
    let tls = first == HELLO;
    if tls {
        meet(&mut stream)?;
    }
    let sink = stream.try_clone()?;
    let mut client = Client {
        stream,
        tls,
        left: 0,
    };
    let mut head = [0; 64];
    if tls {
        client.read_exact(&mut head)?;
    } else {
        let (start, rest) = head.split_first_chunk_mut().ok_or_else(broken)?;
        *start = first;
        client.read_exact(rest)?;
    }
    let side = || ObfuscatedCipher::with_secret(&head, &SECRET).other_side();
    let (mut reads, writes) = (side(), side());
    let mut plain = head;
    reads.decrypt(&mut plain);
    let [.., a, b, c, d, dc, high, _, _] = plain;
    let padded = match [a, b, c, d] {
        [0xee, 0xee, 0xee, 0xee] => false,
        [0xdd, 0xdd, 0xdd, 0xdd] => true,
        _ => return Err(broken()),
    };
    say(&format!(
        "proxy {} {} {}",
        if tls { "tls" } else { "plain" },
        if padded { "dd" } else { "ee" },
        i16::from_le_bytes([dc, high])
    ));

    let mut upstream = TcpStream::connect((Ipv4Addr::LOCALHOST, server))?;
    upstream.set_nodelay(true)?;
    upstream.write_all(&VIA_PROXY)?;
    let back = upstream.try_clone()?;
    std::thread::spawn(move || {
        let done = answer(&back, &sink, writes, tls, padded);
        let _ = sink.shutdown(std::net::Shutdown::Both);
        done
    });
    let mut read = |len: usize| {
        let mut bytes = vec![0; len];
        client.read_exact(&mut bytes)?;
        reads.decrypt(&mut bytes);
        io::Result::Ok(bytes)
    };
    loop {
        let len = u32::from_le_bytes(*read(4)?.first_chunk().ok_or_else(broken)?);
        let mut packet = read(usize::try_from(len).map_err(io::Error::other)?)?;
        packet.truncate(message(&packet).ok_or_else(broken)?);
        let len = u32::try_from(packet.len()).map_err(io::Error::other)?;
        upstream.write_all(&[&len.to_le_bytes()[..], &packet].concat())?;
    }
}

/// Довжина повідомлення без доважка.
fn message(packet: &[u8]) -> Option<usize> {
    let sealed = *packet.first_chunk::<8>()? != [0; 8];
    if sealed {
        let body = packet.len().checked_sub(24)?;
        packet.len().checked_sub(body % 16)
    } else {
        let len = u32::from_le_bytes(*packet.get(16..)?.first_chunk()?);
        usize::try_from(len).ok()?.checked_add(20)
    }
}

/// Відповіді сервера — клієнтові.
fn answer(
    mut from: &TcpStream,
    mut to: &TcpStream,
    mut cipher: ObfuscatedCipher,
    tls: bool,
    padded: bool,
) -> io::Result<()> {
    loop {
        let mut head = [0; 4];
        from.read_exact(&mut head)?;
        let len = usize::try_from(u32::from_le_bytes(head)).map_err(io::Error::other)?;
        let mut packet = vec![0; len];
        from.read_exact(&mut packet)?;
        if padded && len > 4 {
            let mut pad = [0; 16];
            OsEntropy.fill(&mut pad).map_err(io::Error::other)?;
            let [size, pad @ ..] = pad;
            packet.extend(pad.iter().take(usize::from(size % 16)));
        }
        let len = u32::try_from(packet.len()).map_err(io::Error::other)?;
        let mut sent = [&len.to_le_bytes()[..], &packet].concat();
        cipher.encrypt(&mut sent);
        if !tls {
            to.write_all(&sent)?;
            continue;
        }
        // Записи будь-якої довжини: пакет може кінчатись посеред одного.
        for part in sent.chunks(1_000) {
            let len = u16::try_from(part.len()).map_err(io::Error::other)?;
            let head = [&[0x17, 3, 3][..], &len.to_be_bytes()].concat();
            to.write_all(&[&head, part].concat())?;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use grammers_mtproto::DequeBuffer;
    use grammers_mtproto::transport::{Proxy, Transport, Wire};

    use super::*;

    /// Заголовок без TLS може випадково початись із 0x16 (`AUDIT.md` W160).
    #[test]
    fn a_header_that_starts_like_tls_is_not_taken_for_it() {
        let server = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listen(server.local_addr().unwrap().port()).unwrap();
        let sent = loop {
            let mut sent = DequeBuffer::with_capacity(64, 0);
            sent.extend_back(&[0; 40]);
            let proxy = Proxy {
                secret: &SECRET,
                dc: 2,
            };
            Wire::proxied(proxy, true).pack(&mut sent);
            if sent[0] == HELLO[0] {
                break sent[..].to_vec();
            }
        };
        let mut client = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        client.write_all(&sent).unwrap();
        // Не дійшло б — чекали б вічно.
        let (told, reached) = std::sync::mpsc::channel();
        std::thread::spawn(move || told.send(server.accept().unwrap().0));
        let mut upstream = reached.recv_timeout(Duration::from_secs(10)).unwrap();
        let mut start = [0; 4];
        upstream.read_exact(&mut start).unwrap();
        assert_eq!(start, VIA_PROXY);
    }
}
