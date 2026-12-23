//! Рухомий векторний стікер (TGS): стиснутий gzip JSON із підмножиною Lottie → кадри.
//!
//! Свій, а не готовий: рушії Lottie приймають удесятеро ширший формат, а довіряти треба кожному
//! рядку (вердикт dep-auditor 23/12/2026, `ARCHITECTURE.md` §1.13). Чужі тут — лише розпакування й
//! растеризація. Чого Telegram у стікерах не дозволяє, того не малюємо.

mod draw;
mod json;
mod model;
mod shape;

use std::fmt;
use std::io::Read;
use std::time::Duration;

use flate2::read::GzDecoder;

use crate::{MediaError, Picture};
use draw::Canvas;
use json::Json;
use model::Model;

/// Telegram дозволяє 64 КіБ стиснутого.
const PACKED: usize = 64 << 10;
/// Розпакованого: у найбільших стікерів — до мегабайта. gzip на 64 КіБ дав би й шістдесят.
const UNPACKED: u16 = 2048;
/// Кадрів: Telegram дозволяє три секунди по 60, запас — на старі.
const FRAMES: u16 = 600;
/// Сторона полотна.
const SIDE: u16 = 512;

/// Чи це може бути TGS: початок gzip.
#[must_use]
pub fn is_vector(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x1f, 0x8b, 8])
}

/// Розібраний стікер: малює будь-який кадр.
pub struct Vector {
    model: Model,
    frames: u16,
}

// Розмір і тривалість — теж ознаки вмісту (інваріант 8).
impl fmt::Debug for Vector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Vector(..)")
    }
}

impl Vector {
    /// Розбирає стікер.
    ///
    /// # Errors
    /// [`MediaError`].
    pub fn read(bytes: &[u8]) -> Result<Self, MediaError> {
        if !is_vector(bytes) {
            return Err(MediaError::Unknown);
        }
        if bytes.len() > PACKED {
            return Err(MediaError::TooLarge);
        }
        let most = u64::from(UNPACKED).saturating_mul(1024);
        let mut text = Vec::new();
        let read = GzDecoder::new(bytes)
            .take(most.saturating_add(1))
            .read_to_end(&mut text);
        let model = match read {
            Err(_) => Err(MediaError::Damaged),
            Ok(len) if u64::try_from(len).is_ok_and(|len| len > most) => Err(MediaError::TooLarge),
            Ok(_) => Json::read(&text)
                .and_then(|json| Model::read(&json))
                .ok_or(MediaError::Damaged),
        };
        kg_secmem::wipe(&mut text);
        let model = model?;
        let side = 1.0..=f32::from(SIDE);
        let sound = model.size.iter().all(|size| side.contains(size));
        if !sound || !(1.0..=120.0).contains(&model.rate) || model.last <= model.first {
            return Err(MediaError::Damaged);
        }
        let long = model.last - model.first;
        let frames = (1..=FRAMES).find(|frames| f32::from(*frames) >= long);
        Ok(Self {
            frames: frames.ok_or(MediaError::TooLarge)?,
            model,
        })
    }

    /// Скільки кадрів; щонайменше один.
    #[must_use]
    pub const fn frames(&self) -> u16 {
        self.frames
    }

    /// Скільки триває кадр: від 1/120 до цілої секунди.
    #[must_use]
    pub fn pace(&self) -> Duration {
        Duration::from_secs_f32(1.0 / self.model.rate)
    }

    /// Малює кадр у квадраті `side`×`side`: прозорий, кольори помножено на прозорість. Як і решта
    /// декодерів, може панікувати.
    ///
    /// # Errors
    /// [`MediaError::TooLarge`] — сторона понад 512 або кадр просить забагато роботи.
    pub fn draw(&self, frame: u16, side: u16) -> Result<Picture, MediaError> {
        if side > SIDE {
            return Err(MediaError::TooLarge);
        }
        let frame = self.model.first + f32::from(frame);
        let drawn = Canvas::draw(&self.model, frame, side).map_err(|_| MediaError::TooLarge)?;
        Ok(Picture {
            width: side.into(),
            height: side.into(),
            rgba: drawn.ok_or(MediaError::Damaged)?.take(),
        })
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, clippy::arithmetic_side_effects)]
mod tests;
