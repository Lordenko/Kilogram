//! Нерухомий стікер: WebP → пікселі з прозорістю.
//!
//! `image-webp` виділяє пам'ять за розміром, який каже сам кадр, а не полотно, і робить це раніше,
//! ніж порівняє їх (`AUDIT.md` D66). Тому блоки RIFF спершу проходимо самі: кадр завбільшки з
//! 16383×16383 у файлі на сто байтів до декодера не доходить, як і анімація.

use std::io::Cursor;

use image_webp::WebPDecoder;

use crate::{Limits, MediaError, PIXEL, Picture, decode::blank};

/// Стікер Telegram — до 512 пікселів у стороні й до 512 КіБ; запас — на чужі застосунки.
const LIMITS: Limits = Limits {
    bytes: 1 << 20,
    side: 512,
    pixels: 512 * 512,
};
/// Пам'ять, яку декодер може просити під блоки за раз.
const MEMORY: usize = 4 << 20;

/// Чи це WebP.
#[must_use]
pub fn is_webp(bytes: &[u8]) -> bool {
    bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP")
}

/// Перевіряє, що кадр один і не більший за дозволене. Обрізаний файл не помилка: чого бракує,
/// скаже декодер.
fn walk(bytes: &[u8]) -> Result<(), MediaError> {
    let mut rest = bytes.get(12..).ok_or(MediaError::Damaged)?;
    while let Some((head, tail)) = rest.split_first_chunk::<8>() {
        let [name @ .., a, b, c, d] = head;
        match name {
            b"VP8 " => {
                // Три байти позначки, три сталі, далі сторони по 14 біт.
                let sides = tail.get(6..10).ok_or(MediaError::Damaged)?;
                let &[w, wide, h, high] = sides else {
                    return Err(MediaError::Damaged);
                };
                let side = |low, high| u32::from(u16::from_le_bytes([low, high]) & 0x3fff);
                LIMITS.check(side(w, wide), side(h, high))?;
            }
            b"ANIM" | b"ANMF" => return Err(MediaError::Unknown),
            _ => {}
        }
        let size = u32::from_le_bytes([*a, *b, *c, *d]);
        let size = usize::try_from(size).map_err(|_| MediaError::Damaged)?;
        // Блоки вирівняно до парного.
        let size = size.checked_next_multiple_of(2);
        rest = size.and_then(|size| tail.get(size..)).unwrap_or_default();
    }
    Ok(())
}

/// Розбирає стікер. Пікселі — вже помножені на прозорість: таких чекає `ImageDescriptor.raw`, і
/// лише такі можна усереднювати, зменшуючи. Може панікувати, як і [`decode`](crate::decode).
///
/// # Errors
/// [`MediaError`]; анімований WebP — [`MediaError::Unknown`]: таких стікерів у Telegram немає.
pub fn sticker(bytes: &[u8]) -> Result<Picture, MediaError> {
    if bytes.len() > LIMITS.bytes {
        return Err(MediaError::TooLarge);
    }
    if !is_webp(bytes) {
        return Err(MediaError::Unknown);
    }
    walk(bytes)?;
    let mut decoder = WebPDecoder::new(Cursor::new(bytes)).map_err(|_| MediaError::Damaged)?;
    decoder.set_memory_limit(MEMORY);
    if decoder.is_animated() {
        return Err(MediaError::Unknown);
    }
    let (width, height) = decoder.dimensions();
    let len = LIMITS.check(width, height)?;
    let raw = decoder.output_buffer_size().ok_or(MediaError::TooLarge)?;
    let alpha = decoder.has_alpha();
    if raw > len {
        return Err(MediaError::Damaged);
    }
    let mut picture = Picture {
        width,
        height,
        rgba: blank(len)?,
    };
    if alpha {
        decoder
            .read_image(&mut picture.rgba)
            .map_err(|_| MediaError::Damaged)?;
        for pixel in picture.rgba.as_chunks_mut::<PIXEL>().0 {
            *pixel = multiplied(*pixel);
        }
    } else {
        let mut raw = blank(raw)?;
        let read = decoder.read_image(&mut raw);
        let pixels = picture.rgba.as_chunks_mut::<PIXEL>().0;
        for (to, [r, g, b]) in pixels.iter_mut().zip(raw.as_chunks::<3>().0) {
            *to = [*r, *g, *b, 255];
        }
        kg_secmem::wipe(&mut raw);
        read.map_err(|_| MediaError::Damaged)?;
    }
    Ok(picture)
}

/// Колір, помножений на прозорість.
pub(crate) fn multiplied([r, g, b, alpha]: [u8; PIXEL]) -> [u8; PIXEL] {
    let by = |c: u8| {
        let c = u32::from(c)
            .saturating_mul(alpha.into())
            .saturating_add(127);
        u8::try_from(c / 255).unwrap_or(alpha)
    };
    [by(r), by(g), by(b), alpha]
}
