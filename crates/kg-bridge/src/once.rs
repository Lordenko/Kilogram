//! Кадр одноразового фото для `Texture` (інваріант 15): пікселі не йдуть у купу Dart, де їх ніхто
//! не стирає, а runner бере їх звідси просто перед тим, як намалювати.
//!
//! Runner знаходить ці дві функції через `dlsym` у вже завантаженій бібліотеці мосту
//! (`app/linux/runner/once_texture.cc`). Кличе їх потік малювання, тож між ними кадр міг зникнути
//! чи змінитись: тому копіювання звіряє довжину.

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

/// Сторони кадру: ширина в старших 32 бітах, висота в молодших; 0 — показувати нічого.
#[unsafe(no_mangle)]
pub extern "C" fn kg_once_size() -> u64 {
    let frame = FRAME.lock().unwrap_or_else(PoisonError::into_inner);
    frame.as_ref().map_or(0, |frame| {
        u64::from(frame.width) << 32 | u64::from(frame.height)
    })
}

/// Копіює пікселі RGBA; `false` — кадр уже не той, про який казав [`kg_once_size`].
///
/// # Safety
/// `out` — на `len` байтів, доступних для запису, яких не чіпає ніхто інший.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kg_once_copy(out: *mut u8, len: usize) -> bool {
    let frame = FRAME.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(pixels) = frame.as_ref().map(|frame| frame.rgba.bytes()) else {
        return false;
    };
    if out.is_null() || pixels.len() != len {
        return false;
    }
    // SAFETY: викликач обіцяє `len` байтів, доступних для запису й лише для нас, а `pixels` рівно
    // такої довжини й живе до кінця функції — замок тримаємо.
    unsafe { std::ptr::copy_nonoverlapping(pixels.as_ptr(), out, len) };
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_is_copied_only_whole() {
        assert_eq!(kg_once_size(), 0);
        let jpeg = kg_media::tiny(include_bytes!("../../kg-media/src/tiny_sample.bin")).unwrap();
        let picture = kg_media::decode(&jpeg, &kg_media::Limits::RECEIVED).unwrap();
        let (pixels, size) = (picture.rgba().to_vec(), (picture.width(), picture.height()));
        set(picture);
        assert_eq!(kg_once_size(), u64::from(size.0) << 32 | u64::from(size.1));
        let mut out = vec![0; pixels.len()];
        let mut copy = |len: usize| {
            // SAFETY: `out` не коротший за `len`.
            unsafe { kg_once_copy(out.as_mut_ptr(), len) }
        };
        assert!(!copy(pixels.len() - 1));
        assert!(copy(pixels.len()));
        clear();
        assert!(!copy(pixels.len()));
        assert_eq!((kg_once_size(), out), (0, pixels));
    }
}
