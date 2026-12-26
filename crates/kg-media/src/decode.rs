//! JPEG і PNG → пікселі.

use png::{ColorType, Transformations};
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

use crate::{Kind, Limits, MediaError, PIXEL, Picture};

/// Проходів поступового JPEG: справжні мають до десятка, а кожен зайвий — робота за чужим наказом.
const SCANS: usize = 64;
/// Пам'ять, яку PNG може просити під свої рядки, крім самих пікселів.
const PNG_MEMORY: usize = 32 << 20;

/// Що це, за першими байтами.
#[must_use]
pub fn kind(bytes: &[u8]) -> Option<Kind> {
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some(Kind::Jpeg)
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(Kind::Png)
    } else {
        None
    }
}

/// Розбирає зображення. Може панікувати — про це знають автори декодерів — тож викликач ловить.
///
/// # Errors
/// [`MediaError`].
pub fn decode(bytes: &[u8], limits: &Limits) -> Result<Picture, MediaError> {
    if bytes.len() > limits.bytes {
        return Err(MediaError::TooLarge);
    }
    match kind(bytes).ok_or(MediaError::Unknown)? {
        Kind::Jpeg => jpeg(bytes, limits),
        Kind::Png => png(bytes, limits),
    }
}

/// Біле під пікселі: брак пам'яті — помилка, а не кінець процесу.
pub(crate) fn blank(len: usize) -> Result<Vec<u8>, MediaError> {
    let mut out = Vec::new();
    out.try_reserve_exact(len)
        .map_err(|_| MediaError::TooLarge)?;
    out.resize(len, 255);
    Ok(out)
}

fn jpeg(bytes: &[u8], limits: &Limits) -> Result<Picture, MediaError> {
    let side = usize::try_from(limits.side).unwrap_or(usize::MAX);
    let options = DecoderOptions::new_safe()
        .set_max_width(side)
        .set_max_height(side)
        .jpeg_set_max_scans(SCANS)
        .jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    decoder.decode_headers().map_err(|_| MediaError::Damaged)?;
    let (width, height) = decoder.dimensions().ok_or(MediaError::Damaged)?;
    let side = |n: usize| u32::try_from(n).map_err(|_| MediaError::TooLarge);
    let (width, height) = (side(width)?, side(height)?);
    let len = limits.check(width, height)?;
    if decoder.output_buffer_size() != Some(len) {
        return Err(MediaError::Damaged);
    }
    let mut picture = Picture {
        width,
        height,
        rgba: blank(len)?,
    };
    // Обрізаний файл однаково показуємо: порожній низ кращий за нічого, і так роблять усі.
    decoder
        .decode_into(&mut picture.rgba)
        .map_err(|_| MediaError::Damaged)?;
    // Там, куди файл не дійшов, декодер лишає прозоре.
    for [.., alpha] in picture.rgba.as_chunks_mut::<PIXEL>().0 {
        *alpha = 255;
    }
    let turn = decoder.exif().map_or(1, |exif| orientation(exif));
    turned(picture, turn)
}

fn png(bytes: &[u8], limits: &Limits) -> Result<Picture, MediaError> {
    let damaged = |_| MediaError::Damaged;
    let memory = png::Limits { bytes: PNG_MEMORY };
    let mut decoder = png::Decoder::new_with_limits(std::io::Cursor::new(bytes), memory);
    // Тексти й профіль кольорів нам ні до чого, а розпаковуються вони без міри.
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    decoder.set_transformations(Transformations::EXPAND | Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(damaged)?;
    let info = reader.info();
    let (width, height) = (info.width, info.height);
    let len = limits.check(width, height)?;
    // Палітра з неповним кольором: на такій `png` 0.18.1 виходить за межі зрізу (`AUDIT.md` D66).
    let palette = info.palette.as_ref().map_or(0, |palette| palette.len());
    if !palette.is_multiple_of(3) {
        return Err(MediaError::Damaged);
    }
    let raw = reader.output_buffer_size().ok_or(MediaError::TooLarge)?;
    if raw > len {
        return Err(MediaError::Damaged);
    }
    let mut raw = blank(raw)?;
    let frame = reader.next_frame(&mut raw).map_err(damaged)?;
    if (frame.width, frame.height) != (width, height) {
        return Err(MediaError::Damaged);
    }
    let mut rgba = blank(len)?;
    let pixels = rgba.as_chunks_mut::<PIXEL>().0.iter_mut();
    match frame.color_type {
        ColorType::Rgba => {
            let from = raw.as_chunks::<4>().0;
            pixels
                .zip(from)
                .for_each(|(to, [r, g, b, a])| *to = over_white([*r, *g, *b], *a));
        }
        ColorType::Rgb => {
            let from = raw.as_chunks::<3>().0;
            pixels
                .zip(from)
                .for_each(|(to, [r, g, b])| *to = [*r, *g, *b, 255]);
        }
        ColorType::GrayscaleAlpha => {
            let from = raw.as_chunks::<2>().0;
            pixels
                .zip(from)
                .for_each(|(to, [l, a])| *to = over_white([*l; 3], *a));
        }
        ColorType::Grayscale => {
            pixels.zip(&raw).for_each(|(to, l)| *to = [*l, *l, *l, 255]);
        }
        // `EXPAND` палітру вже розгорнув.
        ColorType::Indexed => return Err(MediaError::Damaged),
    }
    kg_secmem::wipe(&mut raw);
    Ok(Picture {
        width,
        height,
        rgba,
    })
}

fn over_white(rgb: [u8; 3], alpha: u8) -> [u8; PIXEL] {
    let (alpha, rest) = (u32::from(alpha), u32::from(255_u8.saturating_sub(alpha)));
    let [r, g, b] = rgb.map(|c| {
        let mixed = u32::from(c)
            .saturating_mul(alpha)
            .saturating_add(rest.saturating_mul(255))
            .saturating_add(127);
        u8::try_from(mixed / 255).unwrap_or(255)
    });
    [r, g, b, 255]
}

/// Як повернути фото: 1–8 за EXIF. Не розібрали — як є.
fn orientation(tiff: &[u8]) -> u16 {
    /// Тег `Orientation`.
    const TAG: u16 = 0x0112;
    let little = match tiff.first_chunk::<4>() {
        Some(b"II\x2a\x00") => true,
        Some(b"MM\x00\x2a") => false,
        _ => return 1,
    };
    let u16_at = |at: usize| {
        let bytes = *tiff.get(at..)?.first_chunk::<2>()?;
        Some(if little {
            u16::from_le_bytes(bytes)
        } else {
            u16::from_be_bytes(bytes)
        })
    };
    let find = || {
        let start = *tiff.get(4..)?.first_chunk::<4>()?;
        let start = if little {
            u32::from_le_bytes(start)
        } else {
            u32::from_be_bytes(start)
        };
        let start = usize::try_from(start).ok()?;
        let count = usize::from(u16_at(start)?);
        (0..count).find_map(|n| {
            let entry = n.checked_mul(12)?.checked_add(start)?.checked_add(2)?;
            (u16_at(entry)? == TAG).then(|| u16_at(entry.checked_add(8)?))?
        })
    };
    find().filter(|turn| (1..=8).contains(turn)).unwrap_or(1)
}

/// Повертає й віддзеркалює.
pub(crate) fn turned(picture: Picture, turn: u16) -> Result<Picture, MediaError> {
    if turn <= 1 {
        return Ok(picture);
    }
    let side = |n: u32| usize::try_from(n).map_err(|_| MediaError::TooLarge);
    let (width, height) = (side(picture.width)?, side(picture.height)?);
    let on_side = turn >= 5;
    let (new_width, new_height) = if on_side {
        (height, width)
    } else {
        (width, height)
    };
    let mut out = Picture {
        width: if on_side {
            picture.height
        } else {
            picture.width
        },
        height: if on_side {
            picture.width
        } else {
            picture.height
        },
        rgba: blank(picture.rgba.len())?,
    };
    let from = picture.rgba.as_chunks::<PIXEL>().0;
    let rows = out.rgba.as_chunks_mut::<PIXEL>().0;
    for (y, row) in rows.chunks_exact_mut(new_width).enumerate() {
        let far_y = new_height.saturating_sub(1).saturating_sub(y);
        for (x, pixel) in row.iter_mut().enumerate() {
            let far_x = new_width.saturating_sub(1).saturating_sub(x);
            // Звідки взяти піксель (x, y) повернутого.
            let (old_x, old_y) = match turn {
                2 => (far_x, y),
                3 => (far_x, far_y),
                4 => (x, far_y),
                5 => (y, x),
                6 => (y, far_x),
                7 => (far_y, far_x),
                _ => (far_y, x),
            };
            let at = old_y.saturating_mul(width).saturating_add(old_x);
            *pixel = *from.get(at).ok_or(MediaError::Damaged)?;
        }
    }
    Ok(out)
}
