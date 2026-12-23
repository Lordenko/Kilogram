//! Кадри рухомого стікера, стиснуті в пам'яті: сто кадрів 256×256 — це 25 МіБ, а стиснутих — один-два.

use std::io::{Read, Write};

use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;

/// Стискає швидко, а не щільно.
#[must_use]
pub fn pack(pixels: &[u8]) -> Vec<u8> {
    let mut out = DeflateEncoder::new(Vec::new(), Compression::fast());
    // У пам'ять запис не відмовляє; а якби й так — `unpack` скаже, що кадр не цілий.
    let _ = out.write_all(pixels);
    out.finish().unwrap_or_default()
}

/// Розпаковує рівно `pixels.len()` байтів; `false` — там було не стільки.
#[must_use]
pub fn unpack(packed: &[u8], pixels: &mut [u8]) -> bool {
    DeflateDecoder::new(packed).read_exact(pixels).is_ok()
}
