//! З'єднання з MTProxy, схоже ззовні на TLS 1.3 із чужим сайтом. Написано нами за TDLib:
//! `td/mtproto/TlsInit.cpp`, `TcpTransport.cpp`, `TlsReaderByteFlow.cpp`.
//!
//! Захисту це не дає: під «TLS» — той самий замаскований MTProto, а «ключі» в привітанні випадкові.
//! Рукостискання доводить лише одне: проксі знає секрет.

use std::io::{self, ErrorKind, IoSlice};
use std::pin::Pin;
use std::task::{Context, Poll, ready};
use std::time::{SystemTime, UNIX_EPOCH};

use curve25519_dalek::MontgomeryPoint;
use grammers_crypto::hmac_sha256;
use grammers_mtproto::transport::DOMAIN_MAX;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};

/// Найбільший запис, який шле TDLib: як у браузера.
const RECORD_MAX: usize = 2878;
/// Найбільший запис TLS із шифруванням.
const ANSWER_MAX: usize = (1 << 14) + 256;
/// Де в привітанні й у відповіді лежить `random`.
const RANDOM: std::ops::Range<usize> = 11..43;
const DATA: [u8; 3] = [0x17, 3, 3];
/// `ChangeCipherSpec`: перед першим записом.
const FIRST: [u8; 6] = [0x14, 3, 3, 0, 1, 1];

fn invalid() -> io::Error {
    ErrorKind::InvalidData.into()
}

fn random<const N: usize>() -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| io::Error::from(ErrorKind::Other))?;
    Ok(bytes)
}

/// Рівномірне число, менше за `end`; зсув від залишку тут нікому не цікавий.
fn below(end: usize) -> io::Result<usize> {
    Ok(u32::from_le_bytes(random()?) as usize % end)
}

/// Байти привітання; відкриті поля довжини заповнюються, коли їх закрито.
#[derive(Default)]
struct Hello(Vec<u8>);

impl Hello {
    fn add(&mut self, bytes: &[u8]) -> &mut Self {
        self.0.extend_from_slice(bytes);
        self
    }

    fn random<const N: usize>(&mut self) -> io::Result<&mut Self> {
        let bytes = random::<N>()?;
        Ok(self.add(&bytes))
    }

    /// Поле з довжиною на два байти перед ним.
    fn sized(&mut self, body: impl FnOnce(&mut Self) -> io::Result<()>) -> io::Result<&mut Self> {
        let at = self.0.len();
        self.add(&[0, 0]);
        body(self)?;
        let len = u16::try_from(self.0.len() - at - 2).map_err(|_| invalid())?;
        self.0[at..at + 2].copy_from_slice(&len.to_be_bytes());
        Ok(self)
    }

    /// Справжній відкритий ключ X25519 із ключа, якого ніхто не знає: випадкові байти серед них —
    /// лише кожні другі.
    fn key(&mut self) -> io::Result<&mut Self> {
        let point = MontgomeryPoint::mul_base_clamped(random()?);
        Ok(self.add(point.as_bytes()))
    }

    /// Те саме для ML-KEM-768: 768 коефіцієнтів за модулем 3329 по 12 бітів і 32 байти.
    fn kem_key(&mut self) -> io::Result<&mut Self> {
        for _ in 0..384 {
            let (a, b) = (below(3329)?, below(3329)?);
            let packed = (a | b << 12).to_le_bytes();
            self.add(&packed[..3]);
        }
        self.random::<32>()
    }
}

/// Значення GREASE (RFC 8701): сусідні не збігаються.
fn grease() -> io::Result<[[u8; 2]; 7]> {
    let mut bytes = random::<7>()?.map(|byte| (byte & 0xf0) | 0x0a);
    for at in (1..bytes.len()).step_by(2) {
        if bytes[at] == bytes[at - 1] {
            bytes[at] ^= 0x10;
        }
    }
    Ok(bytes.map(|byte| [byte; 2]))
}

/// Розширення привітання: ті самі й у тому самому вигляді, що в TDLib, а порядок — випадковий.
fn extensions(domain: &[u8], grease: &[[u8; 2]; 7]) -> io::Result<Vec<Vec<u8>>> {
    let mut all: Vec<Vec<u8>> = [
        &b"\x00\x05\x00\x05\x01\x00\x00\x00\x00"[..],
        b"\x00\x0b\x00\x02\x01\x00",
        b"\x00\x0d\x00\x18\x00\x16\x09\x04\x09\x05\x09\x06\x04\x03\x08\x04\x04\x01\x05\x03\x08\x05\x05\x01\x08\x06\x06\x01",
        b"\x00\x10\x00\x0e\x00\x0c\x02\x68\x32\x08\x68\x74\x74\x70\x2f\x31\x2e\x31",
        b"\x00\x12\x00\x00",
        b"\x00\x17\x00\x00",
        b"\x00\x1b\x00\x03\x02\x00\x02",
        b"\x00\x23\x00\x00",
        b"\x00\x2d\x00\x02\x01\x01",
        b"\x44\xcd\x00\x05\x00\x03\x02\x68\x32",
        b"\xff\x01\x00\x01\x00",
    ]
    .map(<[u8]>::to_vec)
    .into();
    let mut part = |fill: &dyn Fn(&mut Hello) -> io::Result<()>| {
        let mut one = Hello::default();
        fill(&mut one)?;
        all.push(one.0);
        io::Result::Ok(())
    };
    part(&|one| {
        one.add(b"\x00\x00").sized(|list| {
            list.sized(|name| {
                name.add(b"\x00").sized(|name| {
                    name.add(domain);
                    Ok(())
                })?;
                Ok(())
            })?;
            Ok(())
        })?;
        Ok(())
    })?;
    part(&|one| {
        one.add(b"\x00\x0a\x00\x0c\x00\x0a").add(&grease[4]);
        one.add(b"\x11\xec\x00\x1d\x00\x17\x00\x18");
        Ok(())
    })?;
    part(&|one| {
        one.add(b"\x00\x2b\x00\x07\x06").add(&grease[6]);
        one.add(b"\x03\x04\x03\x03");
        Ok(())
    })?;
    part(&|one| {
        one.add(b"\x00\x33\x04\xef\x04\xed").add(&grease[4]);
        one.add(b"\x00\x01\x00\x11\xec\x04\xc0").kem_key()?.key()?;
        one.add(b"\x00\x1d\x00\x20").key()?;
        Ok(())
    })?;
    part(&|one| {
        one.add(b"\xfe\x0d").sized(|ech| {
            ech.add(b"\x00\x00\x01\x00\x01").random::<1>()?;
            ech.add(b"\x00\x20").key()?.sized(|payload| {
                payload.random::<144>()?;
                for _ in 0..below(4)? {
                    payload.random::<32>()?;
                }
                Ok(())
            })?;
            Ok(())
        })?;
        Ok(())
    })?;
    for last in (1..all.len()).rev() {
        all.swap(last, below(last + 1)?);
    }
    Ok(all)
}

/// Привітання, яке пізнає лише проксі з тим самим секретом: `random` — це HMAC усього привітання,
/// а в останніх чотирьох байтах — ще й час.
fn hello(secret: &[u8; 16], domain: &[u8], time: i32) -> io::Result<Vec<u8>> {
    let domain = &domain[..domain.len().min(DOMAIN_MAX)];
    let grease = grease()?;
    let extensions = extensions(domain, &grease)?;
    let mut hello = Hello::default();
    hello.add(b"\x16\x03\x01").sized(|record| {
        // Довжина тут — три байти, і старший завжди нуль.
        record.add(b"\x01\x00").sized(|body| {
            body.add(b"\x03\x03").add(&[0; 32]);
            body.add(b"\x20")
                .random::<32>()?
                .add(b"\x00\x20")
                .add(&grease[0]);
            body.add(b"\x13\x01\x13\x02\x13\x03\xc0\x2b\xc0\x2f\xc0\x2c\xc0\x30\xcc\xa9\xcc\xa8");
            body.add(b"\xc0\x13\xc0\x14\x00\x9c\x00\x9d\x00\x2f\x00\x35\x01\x00");
            body.sized(|list| {
                list.add(&grease[2]).add(b"\x00\x00");
                for one in &extensions {
                    list.add(one);
                }
                list.add(&grease[3]).add(b"\x00\x01\x00");
                Ok(())
            })?;
            Ok(())
        })?;
        Ok(())
    })?;
    let mut hello = hello.0;
    let mut proof = hmac_sha256(secret, &[&hello]);
    for (byte, time) in proof[28..].iter_mut().zip(time.to_le_bytes()) {
        *byte ^= time;
    }
    hello[RANDOM].copy_from_slice(&proof);
    Ok(hello)
}

/// Вітається й перевіряє, що відповів той, хто знає секрет. `offset` — на скільки годинник сервера
/// випереджає наш: проксі не приймає привітань із майбутнього.
pub(super) async fn shake<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    secret: &[u8; 16],
    domain: &[u8],
    offset: i32,
) -> io::Result<()> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.map_or(0, |now| now.as_secs() as i32);
    let hello = hello(secret, domain, now.wrapping_add(offset))?;
    stream.write_all(&hello).await?;

    // `ServerHello`, `ChangeCipherSpec` і перший запис «шифрованого».
    let mut answer = Vec::new();
    for prefix in [
        &b"\x16\x03\x03"[..],
        b"\x14\x03\x03\x00\x01\x01\x17\x03\x03",
    ] {
        let at = answer.len();
        let body = at + prefix.len() + 2;
        answer.resize(body, 0);
        stream.read_exact(&mut answer[at..]).await?;
        if !answer[at..].starts_with(prefix) {
            return Err(invalid());
        }
        let len = usize::from(u16::from_be_bytes([answer[body - 2], answer[body - 1]]));
        if len > ANSWER_MAX {
            return Err(invalid());
        }
        answer.resize(body + len, 0);
        stream.read_exact(&mut answer[body..]).await?;
    }
    // Не коротша за 43: самі заголовки з порожніми тілами коротші.
    let field = answer.get_mut(RANDOM).ok_or_else(invalid)?;
    let mut proof = [0; 32];
    proof.copy_from_slice(field);
    field.fill(0);
    if proof != hmac_sha256(secret, &[&hello[RANDOM], &answer]) {
        return Err(invalid());
    }
    Ok(())
}

/// Де ми в потоці записів. Живе довше за одне читання: обірвати його можна посеред заголовка.
#[derive(Default)]
pub struct Incoming {
    head: [u8; 5],
    have: usize,
    /// Скільки байтів ще лишилось у записі.
    left: usize,
}

pub struct Reader<'a, S> {
    pub(super) stream: S,
    pub(super) state: &'a mut Incoming,
}

impl<S: AsyncRead + Unpin> AsyncRead for Reader<'_, S> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        into: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let Reader { stream, state } = self.get_mut();
        if into.remaining() == 0 {
            return Poll::Ready(Ok(()));
        }
        while state.left == 0 {
            let mut head = ReadBuf::new(&mut state.head[state.have..]);
            ready!(Pin::new(&mut *stream).poll_read(cx, &mut head))?;
            let read = head.filled().len();
            if read == 0 {
                // Обрив посеред заголовка — теж обрив.
                return Poll::Ready(Ok(()));
            }
            state.have += read;
            if state.have == state.head.len() {
                let [a, b, c, high, low] = state.head;
                if [a, b, c] != DATA {
                    return Poll::Ready(Err(invalid()));
                }
                state.have = 0;
                state.left = usize::from(u16::from_be_bytes([high, low]));
            }
        }
        let most = into.remaining().min(state.left);
        let mut part = ReadBuf::new(into.initialize_unfilled_to(most));
        ready!(Pin::new(stream).poll_read(cx, &mut part))?;
        let read = part.filled().len();
        into.advance(read);
        state.left -= read;
        Poll::Ready(Ok(()))
    }
}

/// Запис, який ще пишеться: заголовок обіцяє довжину, тож почате мусить дійти.
#[derive(Default)]
pub struct Outgoing {
    head: Vec<u8>,
    /// Скільки байтів заголовка вже пішло.
    sent: usize,
    /// Скільки байтів даних ще належить цьому запису.
    left: usize,
    started: bool,
}

pub struct Writer<'a, S> {
    pub(super) stream: S,
    pub(super) state: &'a mut Outgoing,
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Writer<'_, S> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<io::Result<usize>> {
        let Writer { stream, state } = self.get_mut();
        if data.is_empty() {
            return Poll::Ready(Ok(0));
        }
        if state.left == 0 {
            let len = data.len().min(RECORD_MAX);
            state.head.clear();
            if !state.started {
                state.head.extend(FIRST);
                state.started = true;
            }
            state.head.extend(DATA);
            state.head.extend((len as u16).to_be_bytes());
            (state.sent, state.left) = (0, len);
        }
        loop {
            let head = &state.head[state.sent..];
            let body = &data[..data.len().min(state.left)];
            // Разом: окремий пакет на п'ять байтів заголовка видавав би підробку.
            let both = [IoSlice::new(head), IoSlice::new(body)];
            let wrote = ready!(Pin::new(&mut *stream).poll_write_vectored(cx, &both))?;
            if wrote == 0 {
                return Poll::Ready(Err(ErrorKind::WriteZero.into()));
            }
            let of_head = wrote.min(head.len());
            state.sent += of_head;
            let of_body = wrote - of_head;
            if of_body > 0 {
                state.left -= of_body;
                return Poll::Ready(Ok(of_body));
            }
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().stream).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().stream).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{DuplexStream, duplex};

    use super::*;

    const SECRET: [u8; 16] = [7; 16];
    const SITE: &[u8] = b"example.org";

    fn u16_at(bytes: &[u8], at: usize) -> usize {
        usize::from(u16::from_be_bytes([bytes[at], bytes[at + 1]]))
    }

    /// Розширення привітання: вид і тіло.
    fn parse(hello: &[u8]) -> Vec<(usize, &[u8])> {
        assert_eq!(&hello[..3], b"\x16\x03\x01");
        assert_eq!(u16_at(hello, 3), hello.len() - 5);
        assert_eq!(&hello[5..7], b"\x01\x00");
        assert_eq!(u16_at(hello, 7), hello.len() - 9);
        assert_eq!(hello[43], 32);
        let at = 44 + 32;
        let at = at + 2 + u16_at(hello, at) + 2;
        let mut rest = &hello[at + 2..];
        assert_eq!(u16_at(hello, at), rest.len());
        let mut all = Vec::new();
        while !rest.is_empty() {
            let (one, next) = rest.split_at(4 + u16_at(rest, 2));
            all.push((u16_at(one, 0), &one[4..]));
            rest = next;
        }
        all
    }

    #[test]
    fn the_hello_is_a_whole_tls_hello_and_never_repeats() {
        let first = hello(&SECRET, SITE, 1_800_000_000).unwrap();
        let second = hello(&SECRET, SITE, 1_800_000_000).unwrap();
        let (one, two) = (parse(&first), parse(&second));
        let kinds = |all: &[(usize, &[u8])]| all.iter().map(|(kind, _)| *kind).collect::<Vec<_>>();
        assert_eq!(one.len(), 18);
        assert_ne!(
            kinds(&one),
            kinds(&two),
            "порядок розширень завжди той самий"
        );
        let named = one.iter().find(|(kind, _)| *kind == 0).unwrap().1;
        assert_eq!(&named[5..], SITE);
        let shares = one.iter().find(|(kind, _)| *kind == 0x33).unwrap().1;
        assert_eq!(shares.len(), 2 + 0x4ed);
        // Спільне для всіх привітань — лише те, що спільне й для браузерів.
        assert_ne!(first[RANDOM], second[RANDOM]);
        let long = hello(&SECRET, &[b'a'; 500], 0).unwrap();
        let long = parse(&long).into_iter().find(|(kind, _)| *kind == 0);
        assert_eq!(long.unwrap().1.len(), 5 + DOMAIN_MAX);
    }

    /// Проксі: перевіряє привітання, як `tcp_rpcs_compact_parse_execute`, і відповідає.
    async fn meet(stream: &mut DuplexStream, secret: &[u8; 16]) -> i32 {
        let mut head = [0; 5];
        stream.read_exact(&mut head).await.unwrap();
        let mut got = head.to_vec();
        got.resize(5 + u16_at(&head, 3), 0);
        stream.read_exact(&mut got[5..]).await.unwrap();
        let client: [u8; 32] = got[RANDOM].try_into().unwrap();
        got[RANDOM].fill(0);
        let proof = hmac_sha256(&SECRET, &[&got]);
        assert_eq!(client[..28], proof[..28]);
        let time: Vec<u8> = client[28..]
            .iter()
            .zip(&proof[28..])
            .map(|(a, b)| a ^ b)
            .collect();

        let mut answer = b"\x16\x03\x03\x00\x7a".to_vec();
        answer.resize(5 + 0x7a, 9);
        answer.extend(b"\x14\x03\x03\x00\x01\x01\x17\x03\x03\x01\x00");
        answer.resize(answer.len() + 256, 8);
        answer[RANDOM].fill(0);
        let proof = hmac_sha256(secret, &[&client, &answer]);
        answer[RANDOM].copy_from_slice(&proof);
        stream.write_all(&answer).await.unwrap();
        i32::from_le_bytes(time.try_into().unwrap())
    }

    #[tokio::test]
    async fn only_the_one_who_knows_the_secret_is_believed() {
        for (secret, good) in [(SECRET, true), ([8; 16], false)] {
            let (mut ours, mut theirs) = duplex(64);
            let shaken = shake(&mut ours, &SECRET, SITE, 1_000);
            let (shaken, time) = tokio::join!(shaken, meet(&mut theirs, &secret));
            assert_eq!(shaken.is_ok(), good);
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_secs() as i32;
            assert!((time - now - 1_000).abs() < 5, "{time}");
        }
    }

    #[tokio::test]
    async fn a_strange_answer_is_an_error() {
        for answer in [
            &b"HTTP/1.1 400 Bad Request\r\n\r\n"[..],
            b"\x15\x03\x01\x00\x02\x02\x46\x15\x03\x01",
            b"\x16\x03\x03\xff\xff\x00\x00\x00",
            b"\x16\x03\x03\x00\x00\x14\x03\x03\x00\x01\x01\x17\x03\x03\x00\x00",
            b"\x16\x03",
        ] {
            let (mut ours, mut theirs) = duplex(4096);
            theirs.write_all(answer).await.unwrap();
            theirs.shutdown().await.unwrap();
            assert!(shake(&mut ours, &SECRET, SITE, 0).await.is_err());
        }
    }

    /// Канал на один байт і обірвані чекання: жоден байт не губиться й не подвоюється.
    #[tokio::test]
    async fn records_survive_every_interruption() {
        let data: Vec<u8> = (0..7_000_u32).map(|n| (n % 251) as u8).collect();
        let (mut near, mut far) = duplex(1);
        // Перші шість байтів — не дані: їх читає сам проксі.
        let mut outgoing = Outgoing {
            started: true,
            ..Outgoing::default()
        };
        let mut incoming = Incoming::default();
        let (mut sent, mut got) = (0, Vec::<u8>::new());
        while got.len() < data.len() {
            let mut writer = Writer {
                stream: &mut near,
                state: &mut outgoing,
            };
            let mut reader = Reader {
                stream: &mut far,
                state: &mut incoming,
            };
            let mut into = [0; 3];
            tokio::select! {
                n = writer.write(&data[sent..]), if sent < data.len() => sent += n.unwrap(),
                n = reader.read(&mut into) => got.extend(&into[..n.unwrap()]),
            }
        }
        assert_eq!(got, data);
    }

    #[tokio::test]
    async fn records_are_not_longer_than_a_browsers() {
        let (near, mut far) = duplex(1 << 16);
        let mut state = Outgoing::default();
        let mut writer = Writer {
            stream: near,
            state: &mut state,
        };
        writer.write_all(&[5; 6_000]).await.unwrap();
        writer.shutdown().await.unwrap();
        let mut sent = Vec::new();
        far.read_to_end(&mut sent).await.unwrap();
        assert_eq!(sent[..6], FIRST);
        let (mut rest, mut lengths) = (&sent[6..], Vec::new());
        while !rest.is_empty() {
            assert_eq!(rest[..3], DATA);
            lengths.push(u16_at(rest, 3));
            rest = &rest[5 + u16_at(rest, 3)..];
        }
        assert_eq!(lengths, [RECORD_MAX, RECORD_MAX, 6_000 - 2 * RECORD_MAX]);
    }

    #[tokio::test]
    async fn anything_but_data_ends_the_connection() {
        let (near, mut far) = duplex(64);
        far.write_all(b"\x15\x03\x03\x00\x02\x01\x00")
            .await
            .unwrap();
        let mut state = Incoming::default();
        let mut reader = Reader {
            stream: near,
            state: &mut state,
        };
        assert!(reader.read(&mut [0; 8]).await.is_err());
    }
}
