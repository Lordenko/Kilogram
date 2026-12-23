//! Посилання на MTProxy: <https://core.telegram.org/api/links#mtproxy-links>. Написано нами.

use std::fmt;

/// Довшого імені сайту офіційні клієнти не надсилають (TDLib, `ProxySecret::MAX_DOMAIN_LENGTH`).
pub const DOMAIN_MAX: usize = 182;
/// Найдовше ім'я в DNS.
const HOST_MAX: usize = 253;

/// Як має виглядати з'єднання збоку.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Disguise {
    /// Випадкові байти.
    None,
    /// Випадкові байти й випадкові довжини.
    Padding,
    /// TLS до чужого сайту.
    Tls,
}

/// Проксі, як його описує посилання.
#[derive(Clone, PartialEq, Eq)]
pub struct ProxyLink {
    /// Ім'я або адреса, без дужок навколо IPv6.
    pub host: String,
    pub port: u16,
    /// Байти, як у посиланні: перший каже про маскування, далі — секрет, далі — сайт.
    secret: Vec<u8>,
}

/// Секрет відкриває чужим дорогу до проксі, а адреса каже, чим людина користується.
impl fmt::Debug for ProxyLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ProxyLink")
    }
}

impl ProxyLink {
    /// `None` — це не посилання на MTProxy або такого секрету ми не розуміємо.
    pub fn parse(text: &str) -> Option<Self> {
        let query = query(text.trim())?;
        let (mut host, mut port, mut secret) = (None, None, None);
        for pair in query.split('&') {
            let (name, value) = pair.split_once('=')?;
            let place = match name {
                "server" => &mut host,
                "port" => &mut port,
                "secret" => &mut secret,
                _ => continue,
            };
            // Назване двічі кожен зрозумів би по-своєму.
            if place.replace(unescape(value)?).is_some() {
                return None;
            }
        }
        Self::new(&host?, port?.parse().ok()?, &secret?)
    }

    /// Те саме з уже розділених полів.
    pub fn new(host: &str, port: u16, secret: &str) -> Option<Self> {
        let host = host
            .strip_prefix('[')
            .and_then(|h| h.strip_suffix(']'))
            .unwrap_or(host);
        let plain = |byte: u8| byte.is_ascii_alphanumeric() || b".-_:".contains(&byte);
        if host.is_empty() || host.len() > HOST_MAX || !host.bytes().all(plain) || port == 0 {
            return None;
        }
        let secret = from_hex(secret).or_else(|| from_base64(secret))?;
        let good = match (secret.len(), secret.first()?) {
            (16, _) | (17, 0xdd) => true,
            (18.., 0xee) => {
                let site = &secret[17..];
                site.len() <= DOMAIN_MAX && site.iter().all(|byte| byte.is_ascii_graphic())
            }
            _ => false,
        };
        good.then(|| Self {
            host: host.to_owned(),
            port,
            secret,
        })
    }

    pub fn disguise(&self) -> Disguise {
        match self.secret.len() {
            16 => Disguise::None,
            17 => Disguise::Padding,
            _ => Disguise::Tls,
        }
    }

    pub fn secret(&self) -> [u8; 16] {
        let from = usize::from(self.secret.len() > 16);
        let mut secret = [0; 16];
        secret.copy_from_slice(&self.secret[from..from + 16]);
        secret
    }

    /// Сайт, під який маскується з'єднання; порожньо — жоден.
    pub fn site(&self) -> &[u8] {
        self.secret.get(17..).unwrap_or_default()
    }

    /// Посилання, яке розуміють і інші застосунки.
    pub fn to_link(&self) -> String {
        let hex: String = self
            .secret
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        format!(
            "tg://proxy?server={}&port={}&secret={hex}",
            self.host, self.port
        )
    }
}

/// Частина посилання після `?`.
fn query(link: &str) -> Option<&str> {
    let scheme = |prefix: &str| {
        let head = link.get(..prefix.len())?;
        head.eq_ignore_ascii_case(prefix)
            .then(|| &link[prefix.len()..])
    };
    if let Some(rest) = scheme("tg://").or_else(|| scheme("tg:")) {
        return rest.strip_prefix("proxy?");
    }
    let rest = scheme("https://")
        .or_else(|| scheme("http://"))
        .unwrap_or(link);
    let (host, rest) = rest.split_once('/')?;
    let host = host.to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    if !["t.me", "telegram.me", "telegram.dog"].contains(&host) {
        return None;
    }
    let rest = rest.strip_prefix("proxy")?;
    rest.strip_prefix('/').unwrap_or(rest).strip_prefix('?')
}

/// `%XX` — байт. Плюса не чіпаємо: у секреті base64 це сам плюс.
fn unescape(value: &str) -> Option<String> {
    let mut bytes = value.bytes();
    let mut text = Vec::with_capacity(value.len());
    while let Some(byte) = bytes.next() {
        text.push(match byte {
            b'%' => digit(bytes.next()?)? << 4 | digit(bytes.next()?)?,
            byte => byte,
        });
    }
    String::from_utf8(text).ok()
}

fn digit(byte: u8) -> Option<u8> {
    char::from(byte).to_digit(16)?.try_into().ok()
}

fn from_hex(text: &str) -> Option<Vec<u8>> {
    let pairs = text.as_bytes().chunks(2);
    pairs
        .map(|pair| Some(digit(*pair.first()?)? << 4 | digit(*pair.get(1)?)?))
        .collect()
}

/// Обидва алфавіти: у посиланнях трапляються й `+/`, і `-_`, з `=` наприкінці й без.
fn from_base64(text: &str) -> Option<Vec<u8>> {
    let text = text.trim_end_matches('=');
    if text.len() % 4 == 1 {
        return None;
    }
    let (mut bits, mut have) = (0_u32, 0);
    let mut bytes = Vec::with_capacity(text.len());
    for byte in text.bytes() {
        let six = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        bits = bits << 6 | u32::from(six);
        have += 6;
        if have >= 8 {
            have -= 8;
            bytes.push((bits >> have) as u8);
            bits &= (1 << have) - 1;
        }
    }
    // Хвіст, який нічого не означає, мусить бути нульовим: інакше два різні тексти — один секрет.
    (bits == 0).then_some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: &str = "000102030405060708090a0b0c0d0e0f";

    fn secret(text: &str) -> Option<ProxyLink> {
        ProxyLink::new("proxy.example", 443, text)
    }

    #[test]
    fn every_form_of_the_link_is_the_same_proxy() {
        let expected = secret(PLAIN).unwrap();
        for link in [
            "tg://proxy?server=proxy.example&port=443&secret=000102030405060708090a0b0c0d0e0f",
            "TG:proxy?port=443&secret=000102030405060708090A0B0C0D0E0F&server=proxy.example",
            "https://t.me/proxy?server=proxy%2Eexample&port=443&secret=AAECAwQFBgcICQoLDA0ODw",
            " http://www.Telegram.me/proxy/?server=proxy.example&port=443&secret=AAECAwQFBgcICQoLDA0ODw==&x=1\n",
            "t.me/proxy?server=proxy.example&port=443&secret=AAECAwQFBgcICQoLDA0ODw%3D%3D",
        ] {
            let parsed = ProxyLink::parse(link);
            assert!(parsed.as_ref() == Some(&expected), "{link}");
        }
        assert!(ProxyLink::parse(&expected.to_link()).unwrap() == expected);
        assert_eq!(expected.secret(), std::array::from_fn(|n| n as u8));
        let v6 = ProxyLink::parse(&format!(
            "tg://proxy?server=[2001:db8::1]&port=8443&secret={PLAIN}"
        ));
        assert_eq!(v6.unwrap().host, "2001:db8::1");
    }

    #[test]
    fn the_first_byte_says_how_to_hide() {
        let plain = secret(PLAIN).unwrap();
        let padded = secret(&format!("dd{PLAIN}")).unwrap();
        // `ee`, секрет і `example.org`.
        let tls = secret(&format!("ee{PLAIN}6578616d706c652e6f7267")).unwrap();
        assert_eq!(plain.disguise(), Disguise::None);
        assert_eq!(padded.disguise(), Disguise::Padding);
        assert_eq!(tls.disguise(), Disguise::Tls);
        assert!(
            [&plain, &padded, &tls]
                .iter()
                .all(|p| p.secret() == plain.secret())
        );
        assert_eq!((padded.site(), tls.site()), (&b""[..], &b"example.org"[..]));
    }

    #[test]
    fn anything_else_is_refused() {
        for text in [
            "",
            "00",
            "ee",
            "xyz!",
            // П'ятнадцять байтів; сімнадцять із чужим першим; TLS без сайту.
            "000102030405060708090a0b0c0d0e",
            "cc000102030405060708090a0b0c0d0e0f",
            "ee000102030405060708090a0b0c0d0e0f",
            // Сайт із переведенням рядка.
            "ee000102030405060708090a0b0c0d0e0f610a62",
            // Base64 із зайвими бітами.
            "AAECAwQFBgcICQoLDA0ODx",
        ] {
            assert!(secret(text).is_none(), "{text}");
        }
        assert!(secret(&format!("ee{PLAIN}{}", "61".repeat(DOMAIN_MAX))).is_some());
        assert!(secret(&format!("ee{PLAIN}{}", "61".repeat(DOMAIN_MAX + 1))).is_none());
        for (host, port) in [
            ("", 1),
            ("a b", 1),
            ("a/b", 1),
            ("a", 0),
            ("a\n", 1),
            ("ї", 1),
        ] {
            assert!(ProxyLink::new(host, port, PLAIN).is_none(), "{host}");
        }
        for link in [
            "tg://socks?server=a&port=1&secret=000102030405060708090a0b0c0d0e0f",
            "https://t.me.evil.example/proxy?server=a&port=1&secret=000102030405060708090a0b0c0d0e0f",
            "https://t.me/proxyx?server=a&port=1&secret=000102030405060708090a0b0c0d0e0f",
            "tg://proxy?server=a&port=65536&secret=000102030405060708090a0b0c0d0e0f",
            "tg://proxy?server=a&port=1",
            "tg://proxy?server=a&server=b&port=1&secret=000102030405060708090a0b0c0d0e0f",
            "tg://proxy?server=a%0&port=1&secret=000102030405060708090a0b0c0d0e0f",
        ] {
            assert!(ProxyLink::parse(link).is_none(), "{link}");
        }
    }
}
