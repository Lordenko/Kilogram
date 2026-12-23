//! Кольори: запис, накладання й контраст за WCAG 2.2.

/// Альфа, червоний, зелений, синій — як `Color` у Flutter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color(pub u32);

impl Color {
    pub const BLACK: Self = Self(0xff00_0000);
    pub const WHITE: Self = Self(0xffff_ffff);

    /// `#RRGGBB` чи `#RRGGBBAA`.
    pub fn read(text: &str) -> Option<Self> {
        let digits = text.strip_prefix('#')?;
        if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let number = u32::from_str_radix(digits, 16).ok()?;
        match digits.len() {
            6 => Some(Self(0xff00_0000 | number)),
            8 => Some(Self(number.rotate_right(8))),
            _ => None,
        }
    }

    fn parts(self) -> [f64; 4] {
        self.0.to_be_bytes().map(|part| f64::from(part) / 255.0)
    }

    pub const fn is_opaque(self) -> bool {
        self.0 >> 24 == 0xff
    }

    /// Частку шляху до `other`: 0 — цей колір, 1 — той. Напівпрозорий дорогою густішає.
    pub fn towards(self, other: Self, share: f64) -> Self {
        let mut mixed = [0_u8; 4];
        for ((mixed, from), to) in mixed.iter_mut().zip(self.parts()).zip(other.parts()) {
            *mixed = byte(from + (to - from) * share);
        }
        Self(u32::from_be_bytes(mixed))
    }

    /// Те, що видно, коли цей колір лежить на непрозорому `under`.
    pub fn over(self, under: Self) -> Seen {
        let [alpha, top @ ..] = self.parts();
        let [_, bottom @ ..] = under.parts();
        let mut seen = [0.0; 3];
        for ((seen, top), bottom) in seen.iter_mut().zip(top).zip(bottom) {
            *seen = top.mul_add(alpha, bottom * (1.0 - alpha));
        }
        Seen(seen)
    }
}

fn byte(part: f64) -> u8 {
    // Від 0 до 255: межі вже є.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    {
        (part.clamp(0.0, 1.0) * 255.0).round() as u8
    }
}

/// `#RRGGBB` чи `#RRGGBBAA`.
impl std::fmt::Display for Color {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.is_opaque() {
            write!(f, "#{:06x}", self.0 & 0x00ff_ffff)
        } else {
            write!(f, "#{:08x}", self.0.rotate_left(8))
        }
    }
}

/// Непрозорий колір на екрані: червоний, зелений, синій від 0 до 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen([f64; 3]);

impl Seen {
    /// Відносна яскравість: 0 — чорне, 1 — біле.
    pub fn luminance(self) -> f64 {
        let [red, green, blue] = self.0.map(|part| {
            if part <= 0.04045 {
                part / 12.92
            } else {
                ((part + 0.055) / 1.055).powf(2.4)
            }
        });
        0.0722f64.mul_add(blue, 0.2126f64.mul_add(red, 0.7152 * green))
    }

    /// Від 1 до 21.
    pub fn contrast(self, other: Self) -> f64 {
        let (one, two) = (self.luminance(), other.luminance());
        (one.max(two) + 0.05) / (one.min(two) + 0.05)
    }

    /// Знову колір: на нього кладуть наступний.
    pub fn color(self) -> Color {
        let [red, green, blue] = self.0.map(byte);
        Color(u32::from_be_bytes([0xff, red, green, blue]))
    }
}
