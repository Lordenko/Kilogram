//! base64 зображень дизайну (RFC 4648): звичайний і URL-алфавіт, з `=` чи без.

/// `None` — не base64. Пробіли й переноси пропускаються: нейронки ламають довгі рядки.
pub fn decode(text: &str) -> Option<Vec<u8>> {
    let text = text.trim_end().trim_end_matches('=');
    let mut bytes = Vec::with_capacity(text.len());
    let (mut bits, mut have) = (0_u32, 0_u32);
    for c in text.bytes() {
        let value = match c {
            b'A'..=b'Z' => c.wrapping_sub(b'A'),
            b'a'..=b'z' => c.wrapping_sub(b'a').wrapping_add(26),
            b'0'..=b'9' => c.wrapping_sub(b'0').wrapping_add(52),
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return None,
        };
        bits = bits << 6 | u32::from(value);
        have = have.wrapping_add(6);
        if have >= 8 {
            have = have.wrapping_sub(8);
            let [.., byte] = (bits >> have).to_be_bytes();
            bytes.push(byte);
        }
    }
    // Лишок — лише нулі, і не цілий символ.
    let tail = bits & (1_u32 << have).wrapping_sub(1);
    (have < 6 && tail == 0).then_some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_the_standard_gives() {
        for (text, bytes) in [
            ("", &b""[..]),
            ("Zg==", b"f"),
            ("Zm8=", b"fo"),
            ("Zm9v", b"foo"),
            ("Zm9v\n YmFy", b"foobar"),
            ("Zm8", b"fo"),
            ("-_8=", &[0xfb, 0xff]),
        ] {
            assert_eq!(decode(text).as_deref(), Some(bytes), "{text}");
        }
        for text in ["Z", "Zh==", "Zm9v!", "=Zg", "Zm9vY"] {
            assert_eq!(decode(text), None, "{text}");
        }
    }
}
