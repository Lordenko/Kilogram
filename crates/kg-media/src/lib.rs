//! Зображення з недовірених байтів (інваріант 10): фото з Telegram, мініатюри й файл, який людина
//! хоче надіслати. Розбирає Rust без `unsafe`, а назовні йдуть лише пікселі.
//!
//! **Живе в UI-процесі, а не в ядрі.** Автори декодерів самі знають про паніки на битих файлах
//! (`AUDIT.md` D66), а паніка в ядрі — це abort процесу з ключами. Тож викликач мусить бути там, де
//! ключів немає, і ловити паніку: `kg-bridge/src/pictures.rs`.
//!
//! - Межі — до виділення пам'яті: розмір файла, сторони й площа беруться із заголовка.
//! - Вид — за вмістом, а не за назвою.
//! - Пікселі фото непрозорі: прозоре лягає на біле, як це зробив би й сервер, перетворюючи його на
//!   JPEG. Прозорість лишається лише у стікера.
//! - Повернуте за EXIF — уже повернуте: далі EXIF немає, і без цього фото лежало б на боці.
#![forbid(unsafe_code)]
#![deny(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

mod decode;
mod edit;
mod pack;
mod resize;
mod sticker;
mod vector;

use std::fmt;

use jpeg_encoder::{ColorType, Encoder, SamplingFactor};

pub use decode::{decode, kind};
pub use edit::Frame;
pub use pack::{pack, unpack};
pub use sticker::{is_webp, sticker};
pub use vector::{Vector, is_vector};

/// Байтів на піксель: RGBA.
const PIXEL: usize = 4;

/// Чому зображення не буде.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaError {
    /// Не те, що ми вміємо.
    Unknown,
    /// Більше, ніж дозволено.
    TooLarge,
    /// Не читається.
    Damaged,
}

impl fmt::Display for MediaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unknown => "unknown image format",
            Self::TooLarge => "image is too large",
            Self::Damaged => "image is damaged",
        })
    }
}

impl std::error::Error for MediaError {}

/// Вид зображення.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// JPEG: усі фото й мініатюри Telegram.
    Jpeg,
    /// PNG: знімки екрана, які надсилають.
    Png,
}

/// Скільки дозволено.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Байтів файла.
    pub bytes: usize,
    /// Пікселів у стороні.
    pub side: u32,
    /// Пікселів разом.
    pub pixels: u64,
}

impl Limits {
    /// Для отриманого: Telegram віддає фото до 2560 пікселів.
    pub const RECEIVED: Self = Self {
        bytes: 20 << 20,
        side: 4096,
        pixels: 10_000_000,
    };
    /// Для аватара: маленьке фото профілю має 160 пікселів і завжди JPEG.
    pub const FACE: Self = Self {
        bytes: 64 << 10,
        side: 640,
        pixels: 640 * 640,
    };
    /// Для файла, який людина вибрала сама: знімок сучасної камери.
    pub const PICKED: Self = Self {
        bytes: 32 << 20,
        side: 16_384,
        pixels: 50_000_000,
    };

    /// Байтів пікселів такого зображення.
    fn check(&self, width: u32, height: u32) -> Result<usize, MediaError> {
        if width == 0 || height == 0 {
            return Err(MediaError::Damaged);
        }
        let area = u64::from(width).saturating_mul(height.into());
        if width.max(height) > self.side || area > self.pixels {
            return Err(MediaError::TooLarge);
        }
        let area = usize::try_from(area).ok();
        area.and_then(|area| area.checked_mul(PIXEL))
            .ok_or(MediaError::TooLarge)
    }
}

/// Зображення RGBA, рядок за рядком; кольори помножено на прозорість. Кинуте — стирається.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

// Розмір — теж ознака вмісту (інваріант 8).
impl fmt::Debug for Picture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Picture(..)")
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        kg_secmem::wipe(&mut self.rgba);
    }
}

impl Picture {
    /// Ширина.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Висота.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Пікселі.
    #[must_use]
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    /// Забирає пікселі: стирати їх далі — справа викликача.
    #[must_use]
    pub fn into_rgba(mut self) -> Vec<u8> {
        std::mem::take(&mut self.rgba)
    }

    /// Кадр відео з прозорістю: кольори ще не помножено. `None` — байтів не стільки, скільки треба.
    #[must_use]
    pub fn from_frame(width: u16, height: u16, mut rgba: Vec<u8>) -> Option<Self> {
        let area = usize::from(width).checked_mul(height.into())?;
        if area == 0 || area.checked_mul(PIXEL)? != rgba.len() {
            return None;
        }
        for pixel in rgba.as_chunks_mut::<PIXEL>().0 {
            *pixel = sticker::multiplied(*pixel);
        }
        Some(Self {
            width: width.into(),
            height: height.into(),
            rgba,
        })
    }

    /// Зменшує так, щоб довша сторона була не більша за `side`; менше не чіпає.
    #[must_use]
    pub fn fit(self, side: u32) -> Self {
        resize::fit(self, side)
    }

    /// JPEG без жодних метаданих. Прозорого в ньому немає, тож це не для стікерів.
    ///
    /// # Errors
    /// [`MediaError::TooLarge`] — сторона понад 65535.
    pub fn to_jpeg(&self, quality: u8) -> Result<Vec<u8>, MediaError> {
        let side = |n: u32| u16::try_from(n).map_err(|_| MediaError::TooLarge);
        let (width, height) = (side(self.width)?, side(self.height)?);
        let mut out = Vec::new();
        // Оптимізованих таблиць, поступового JPEG і міток перезапуску не вмикати: там у
        // кодувальника відомі вади (вердикт dep-auditor 22/12/2026).
        let mut encoder = Encoder::new(&mut out, quality);
        encoder.set_sampling_factor(SamplingFactor::F_2_2);
        encoder
            .encode(&self.rgba, width, height, ColorType::Rgba)
            .map_err(|_| MediaError::Damaged)?;
        Ok(out)
    }
}

/// Мініатюра `photoStrippedSize`: JPEG без сталого початку. Повертає його цілим.
#[must_use]
pub fn tiny(stripped: &[u8]) -> Option<Vec<u8>> {
    /// Початок, спільний для всіх: таблиці JPEG з якістю 20 і нульовими сторонами.
    const HEADER: &[u8; 623] = include_bytes!("tiny_header.bin");
    /// Молодші байти висоти й ширини: старших немає, бо сторона — до 40 пікселів.
    const HEIGHT: usize = 164;
    const WIDTH: usize = 166;

    let [1, height, width, data @ ..] = stripped else {
        return None;
    };
    let mut out = Vec::with_capacity(HEADER.len().saturating_add(stripped.len()));
    out.extend_from_slice(HEADER);
    *out.get_mut(HEIGHT)? = *height;
    *out.get_mut(WIDTH)? = *width;
    out.extend_from_slice(data);
    out.extend([0xff, 0xd9]);
    Some(out)
}

#[cfg(test)]
#[allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]
mod tests;
