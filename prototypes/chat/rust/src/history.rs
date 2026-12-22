//! Повідомлення з фіксованим зерном. Кожне рахується зі свого номера, а не з попереднього: будь-яка
//! сторінка однакова в кожному прогоні, і тримати всю історію в пам'яті не треба.

use crate::api::{Entity, EntityKind, Message, PhotoSize};

pub(crate) const LEN: u32 = 20_000;

const SEED: u64 = 0x4b69_6c6f_6772_616d;

const WORDS: [&str; 24] = [
    "привіт",
    "завтра",
    "зустріч",
    "о",
    "восьмій",
    "не",
    "забудь",
    "документи",
    "the",
    "build",
    "is",
    "green",
    "again",
    "дякую",
    "побачимось",
    "біля",
    "входу",
    "🙂",
    "чудово",
    "maybe",
    "later",
    "надішли",
    "файл",
    "сьогодні",
];

const SIZES: [PhotoSize; 3] = [
    PhotoSize {
        width: 320,
        height: 240,
    },
    PhotoSize {
        width: 240,
        height: 320,
    },
    PhotoSize {
        width: 320,
        height: 320,
    },
];

const CODE: [&str; 4] = [
    "fn main() {",
    "    let answer = 6 * 7;",
    "    assert_eq!(answer, 42);",
    "}",
];

/// `SplitMix64`: вісім рядків замість залежності.
struct Random(u64);

impl Random {
    fn new(id: u32) -> Self {
        Self(SEED ^ u64::from(id).wrapping_mul(0xd6e8_feb8_6659_fd93))
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Від `low` до `high`, не включно. Нерівномірність залишку від ділення тут неважлива.
    fn range(&mut self, low: u32, high: u32) -> u32 {
        let span = u64::from(high.saturating_sub(low).max(1));
        low + u32::try_from(self.next() % span).unwrap_or(0)
    }

    fn of<T: Copy, const N: usize>(&mut self, from: [T; N]) -> T {
        from[usize::try_from(self.next() % N as u64).unwrap_or(0)]
    }
}

/// Частки — `docs/research/ui.md` §8: 60% коротких, 20% довгих, 10% фото, 5% анімованих, 5% важких.
pub(crate) fn message(id: u32) -> Message {
    let mut random = Random::new(id);
    let share = random.range(0, 100);
    let mut message = Message {
        id,
        mine: random.range(0, 100) < 40,
        minute: id % (24 * 60),
        text: String::new(),
        entities: Vec::new(),
        quote: None,
        code: None,
        photo: None,
        animated: false,
    };
    match share {
        0..60 => {
            let count = random.range(1, 12);
            message.text = words(&mut random, count);
        }
        60..80 => (message.text, message.entities) = long(&mut random),
        80..90 => {
            message.photo = Some(random.of(SIZES));
            if random.range(0, 2) == 0 {
                let count = random.range(2, 10);
                message.text = words(&mut random, count);
            }
        }
        90..95 => message.animated = true,
        _ => {
            message.quote = Some(words(&mut random, 14));
            let count = random.range(8, 30);
            message.text = words(&mut random, count);
            message.code = Some(CODE.repeat(3).join("\n"));
        }
    }
    message
}

/// Градієнт, свій у кожного фото: однакові пікселі драйвер міг би й стиснути.
pub(crate) fn pixels(id: u32) -> Vec<u8> {
    let Some(size) = message(id).photo else {
        return Vec::new();
    };
    let tint = id.to_le_bytes();
    let mut rgba = Vec::with_capacity(size.width as usize * size.height as usize * 4);
    for y in 0..size.height {
        for x in 0..size.width {
            // Молодший байт: переповнення тут — це візерунок, а не помилка.
            let [red, ..] = (x ^ y).to_le_bytes();
            let [green, ..] = (x + u32::from(tint[0])).to_le_bytes();
            let [blue, ..] = (y + u32::from(tint[1])).to_le_bytes();
            rgba.extend_from_slice(&[red, green, blue, u8::MAX]);
        }
    }
    rgba
}

fn words(random: &mut Random, count: u32) -> String {
    let mut text = String::new();
    for _ in 0..count {
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(random.of(WORDS));
    }
    text
}

/// Довгий текст: кожен третій шматок — зі стилем.
fn long(random: &mut Random) -> (String, Vec<Entity>) {
    let mut text = String::new();
    let mut entities = Vec::new();
    let mut at = 0;
    for part in 0..random.range(6, 24) {
        let count = random.range(2, 7);
        let chunk = words(random, count);
        // Telegram рахує в UTF-16, а `len()` — у байтах.
        let end = at + u32::try_from(chunk.encode_utf16().count()).unwrap_or(0);
        if part % 3 == 1 {
            entities.push(Entity {
                kind: random.of([EntityKind::Bold, EntityKind::Link, EntityKind::Spoiler]),
                start: at,
                end,
            });
        }
        text.push_str(&chunk);
        text.push(' ');
        at = end + 1;
    }
    (text, entities)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_every_time() {
        for id in [0, 1, 9_999, LEN, LEN + 100] {
            assert_eq!(message(id), message(id));
        }
        assert_ne!(message(1).text, message(2).text);
    }

    #[test]
    fn shares_are_as_planned() {
        let all: Vec<Message> = (0..LEN).map(message).collect();
        let percent = |test: fn(&Message) -> bool| {
            all.iter().filter(|m| test(m)).count() as f64 * 100.0 / f64::from(LEN)
        };
        for (share, planned) in [
            (percent(|m| !m.entities.is_empty()), 20.0),
            (percent(|m| m.photo.is_some()), 10.0),
            (percent(|m| m.animated), 5.0),
            (percent(|m| m.code.is_some()), 5.0),
        ] {
            assert!((share - planned).abs() < 1.0, "{share} замість {planned}");
        }
    }

    #[test]
    fn entities_fit_the_text() {
        for m in (0..LEN).map(message) {
            let units: Vec<u16> = m.text.encode_utf16().collect();
            let mut last = 0;
            for e in &m.entities {
                assert!(last <= e.start && e.start < e.end);
                // Межа посеред сурогатної пари тут би й упала.
                String::from_utf16(&units[e.start as usize..e.end as usize]).unwrap();
                last = e.end;
            }
        }
    }

    #[test]
    fn pixels_match_the_size() {
        for id in 0..200 {
            let size = message(id).photo;
            let expected = size.map_or(0, |s| s.width as usize * s.height as usize * 4);
            assert_eq!(pixels(id).len(), expected);
        }
    }
}
