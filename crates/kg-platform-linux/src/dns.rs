//! Адреса сервера проксі за іменем (`FEATURES.md` F131): хто відповідає на запити DNS, питання й
//! розбір відповіді. Надсилає й чекає потік мережі ядра.
//!
//! `getaddrinfo` із glibc тут не годиться: він вантажить у процес із ключами чужі бібліотеки
//! (`/etc/nsswitch.conf`) і розбирає недовірені відповіді мовою C (інваріант 10). Ціна: імена з
//! `/etc/hosts` і мережеві домени пошуку не працюють.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

const PORT: u16 = 53;
/// Стільки ж бере й glibc.
const SERVERS: usize = 3;
/// Більше адрес одного імені нам не перебрати.
const ADDRESSES: usize = 8;
const HEAD: usize = 12;
const INTERNET: u16 = 1;

/// Що питаємо.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// IPv4.
    A,
    /// IPv6.
    Aaaa,
}

impl Kind {
    const fn code(self) -> u16 {
        match self {
            Self::A => 1,
            Self::Aaaa => 28,
        }
    }
}

/// Сервери з `/etc/resolv.conf`; без них — цей комп'ютер, як і в glibc.
#[must_use]
pub fn servers() -> Vec<SocketAddr> {
    let config = std::fs::read_to_string("/etc/resolv.conf");
    listed(&config.unwrap_or_default())
}

fn listed(config: &str) -> Vec<SocketAddr> {
    let named = config.lines().filter_map(|line| {
        let mut words = line.split_whitespace();
        (words.next()? == "nameserver").then(|| words.next()?.parse().ok())?
    });
    let mut all: Vec<_> = named
        .take(SERVERS)
        .map(|address: IpAddr| SocketAddr::new(address, PORT))
        .collect();
    if all.is_empty() {
        all.push(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), PORT));
    }
    all
}

/// Запит про `host`; `None` — такого імені не буває.
#[must_use]
pub fn question(id: u16, host: &str, kind: Kind) -> Option<Vec<u8>> {
    let mut packet = Vec::with_capacity(HEAD + host.len() + 6);
    packet.extend(id.to_be_bytes());
    // Звичайний запит, шукати до кінця; одне питання.
    packet.extend([1, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
    let host = host.strip_suffix('.').unwrap_or(host);
    if host.len() > 253 {
        return None;
    }
    for label in host.split('.') {
        let len = u8::try_from(label.len()).ok();
        packet.push(len.filter(|len| (1..=63).contains(len))?);
        packet.extend(label.bytes());
    }
    packet.push(0);
    packet.extend(kind.code().to_be_bytes());
    packet.extend(INTERNET.to_be_bytes());
    Some(packet)
}

/// Адреси з відповіді на `asked`. `None` — це не відповідь на нього: чекати далі. Відмова чи чуже в
/// самій відповіді — порожній список.
#[must_use]
pub fn answer(packet: &[u8], asked: &[u8], kind: Kind) -> Option<Vec<IpAddr>> {
    let question = asked.get(HEAD..)?;
    let echoed = packet.get(HEAD..)?.get(..question.len())?;
    let is_answer = packet.get(2)? & 0x80 != 0;
    if packet.get(..2)? != asked.get(..2)? || !is_answer || !echoed.eq_ignore_ascii_case(question) {
        return None;
    }
    let mut found = Vec::new();
    let refused = packet.get(3)? & 0x0f != 0;
    let count = u16::from_be_bytes([*packet.get(6)?, *packet.get(7)?]);
    let mut rest = packet.get(HEAD.checked_add(question.len())?..)?;
    for _ in 0..count {
        let Some((record, data, next)) = record(rest) else {
            break;
        };
        // Інші записи — це псевдоніми, якими сервер дійшов до адреси.
        let address = (record == (kind.code(), INTERNET)).then(|| address(data, kind));
        found.extend(address.flatten());
        rest = next;
    }
    found.truncate(ADDRESSES);
    Some(if refused { Vec::new() } else { found })
}

type Record<'a> = ((u16, u16), &'a [u8], &'a [u8]);

/// Перший запис: вид і клас, дані, решта.
fn record(packet: &[u8]) -> Option<Record<'_>> {
    let rest = after_name(packet)?;
    let (head, rest) = rest.split_first_chunk::<10>()?;
    let [a, b, c, d, .., high, low] = *head;
    let len = usize::from(u16::from_be_bytes([high, low]));
    let (data, next) = rest.split_at_checked(len)?;
    Some((
        (u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d])),
        data,
        next,
    ))
}

/// Ім'я запису нам не потрібне: сервер відповідає лише на те, що його спитали. Стиснуте ім'я
/// закінчується посиланням, за яким не йдемо.
fn after_name(mut packet: &[u8]) -> Option<&[u8]> {
    loop {
        let (len, rest) = packet.split_first()?;
        match len {
            0 => return Some(rest),
            0xc0.. => return rest.get(1..),
            1..=63 => packet = rest.get(usize::from(*len)..)?,
            _ => return None,
        }
    }
}

fn address(data: &[u8], kind: Kind) -> Option<IpAddr> {
    match kind {
        Kind::A => <[u8; 4]>::try_from(data)
            .ok()
            .map(|b| Ipv4Addr::from(b).into()),
        Kind::Aaaa => <[u8; 16]>::try_from(data)
            .ok()
            .map(|b| Ipv6Addr::from(b).into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST: &str = "Proxy.example";

    /// Відповідь із псевдонімом: `proxy.example` → `a.example` → адреси.
    fn reply(asked: &[u8], kind: Kind, addresses: &[&[u8]]) -> Vec<u8> {
        let mut packet = asked.to_ascii_lowercase();
        packet[..2].copy_from_slice(&asked[..2]);
        packet[2] = 0x81;
        packet[3] = 0x80;
        packet[7] = u8::try_from(addresses.len()).unwrap() + 1;
        packet.extend([0xc0, 12, 0, 5, 0, 1, 0, 0, 0, 9, 0, 4, 1, b'a', 0xc0, 18]);
        for address in addresses {
            packet.extend([
                1,
                b'a',
                0xc0,
                18,
                0,
                u8::try_from(kind.code()).unwrap(),
                0,
                1,
            ]);
            packet.extend([0, 0, 0, 9, 0, u8::try_from(address.len()).unwrap()]);
            packet.extend(*address);
        }
        packet
    }

    #[test]
    fn servers_come_from_the_system() {
        let config = "# nameserver 9.9.9.9\nsearch lan\nnameserver 127.0.0.53\nnameserver fe80::1%eth0\n\
                      nameserver 2001:db8::1 \nnameserver 1.1.1.1\nnameserver 8.8.8.8\noptions edns0";
        let all: Vec<_> = listed(config).iter().map(ToString::to_string).collect();
        assert_eq!(all, ["127.0.0.53:53", "[2001:db8::1]:53", "1.1.1.1:53"]);
        assert_eq!(listed("").len(), 1);
    }

    #[test]
    fn a_question_is_asked_as_the_standard_says() {
        let asked = question(0x1234, "a.bc", Kind::Aaaa).unwrap();
        let expected =
            b"\x12\x34\x01\x00\x00\x01\x00\x00\x00\x00\x00\x00\x01a\x02bc\x00\x00\x1c\x00\x01";
        assert_eq!(asked, expected);
        assert_eq!(question(0x1234, "a.bc.", Kind::Aaaa), Some(asked));
        for bad in ["", ".", "a..b", &"a".repeat(64), &["a"; 130].join(".")] {
            assert_eq!(question(1, bad, Kind::A), None, "{bad}");
        }
    }

    #[test]
    fn addresses_are_read_through_an_alias() {
        for (kind, address) in [(Kind::A, &[192, 0, 2, 7][..]), (Kind::Aaaa, &[7; 16])] {
            let asked = question(7, HOST, kind).unwrap();
            let packet = reply(&asked, kind, &[address, address]);
            assert_eq!(answer(&packet, &asked, kind).unwrap().len(), 2);
            // Обірвана відповідь дає те, що встигла сказати.
            assert_eq!(
                answer(&packet[..packet.len() - 1], &asked, kind)
                    .unwrap()
                    .len(),
                1
            );
            let many = reply(&asked, kind, &[address; 20]);
            assert_eq!(answer(&many, &asked, kind).unwrap().len(), ADDRESSES);
        }
    }

    #[test]
    fn an_answer_to_something_else_is_not_ours() {
        let asked = question(7, HOST, Kind::A).unwrap();
        let good = reply(&asked, Kind::A, &[&[192, 0, 2, 7]]);
        let other = question(8, HOST, Kind::A).unwrap();
        assert_eq!(answer(&good, &other, Kind::A), None);
        let other = question(7, "proxy.exampla", Kind::A).unwrap();
        assert_eq!(answer(&good, &other, Kind::A), None);
        assert_eq!(
            answer(&asked, &asked, Kind::A),
            None,
            "питання — не відповідь"
        );
        assert_eq!(answer(&[], &asked, Kind::A), None);

        // Сервер відмовив; адреса не того розміру.
        let mut refused = good.clone();
        refused[3] = 0x83;
        assert_eq!(answer(&refused, &asked, Kind::A), Some(Vec::new()));
        let odd = reply(&asked, Kind::A, &[&[1, 2, 3]]);
        assert_eq!(answer(&odd, &asked, Kind::A), Some(Vec::new()));
    }
}
