//! Кадр одноразового фото (інваріант 15). Runner бере його через [`textures`](crate::textures).

use std::sync::{Mutex, PoisonError};

use kg_media::Picture;
use kg_secmem::Held;

/// Лежить тут, доки фото дивляться, тож сторінки заблоковано, якщо вистачило ліміту
/// (`AUDIT.md` D69).
struct Frame {
    width: u32,
    height: u32,
    rgba: Held,
}

static FRAME: Mutex<Option<Frame>> = Mutex::new(None);

pub(crate) fn set(picture: Picture) {
    let frame = Frame {
        width: picture.width(),
        height: picture.height(),
        rgba: Held::new(picture.into_rgba()),
    };
    *FRAME.lock().unwrap_or_else(PoisonError::into_inner) = Some(frame);
}

/// Стирає кадр: `Held` затирає себе сам.
pub(crate) fn clear() {
    *FRAME.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

/// Ширина й висота; нулі — кадру немає.
pub(crate) fn size() -> (u32, u32) {
    let frame = FRAME.lock().unwrap_or_else(PoisonError::into_inner);
    frame
        .as_ref()
        .map_or((0, 0), |frame| (frame.width, frame.height))
}

/// Дає пікселі RGBA, поки їх ніхто не стер; без кадру — порожні.
pub(crate) fn with<T>(look: impl FnOnce(&[u8]) -> T) -> T {
    let frame = FRAME.lock().unwrap_or_else(PoisonError::into_inner);
    look(frame.as_ref().map_or(&[], |frame| frame.rgba.bytes()))
}
