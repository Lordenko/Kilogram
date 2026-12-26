//! Кадри для `Texture`: одноразове фото, відеодзвінок, рухомі стікери й відео. Пікселі не йдуть у купу Dart, де їх ніхто не
//! стирає: runner бере їх звідси просто перед тим, як намалювати (інваріант 15).
//!
//! Runner знаходить ці функції через `dlsym` у вже завантаженій бібліотеці мосту
//! (`app/linux/runner/bridge_texture.cc`). Кличе їх потік малювання, тож між ними кадр міг зникнути
//! чи змінитись: тому копіювання звіряє довжину.

use crate::screens::{Whose, screen};
use crate::{films, moving, once};

/// Номери кадрів; ті самі — у `bridge_texture.cc`, разом із [`moving::PLACES`] і [`kg_ipc::FILMS`].
const ONCE: u32 = 0;
const THEIRS: u32 = 1;
const OURS: u32 = 2;
const ROUND: u32 = 3;
/// Перший із [`moving::PLACES`] рухомих стікерів.
const STICKERS: u32 = 4;
/// Перше з [`kg_ipc::FILMS`] відео.
const FILMS: u32 = 12;
const _: () = assert!(moving::PLACES == 8 && kg_ipc::FILMS == 3);

/// Екран дзвінка чи кружечка за номером кадру.
const fn whose(which: u32) -> Option<Whose> {
    match which {
        THEIRS => Some(Whose::Theirs),
        OURS => Some(Whose::Ours),
        ROUND => Some(Whose::Round),
        _ => None,
    }
}

/// Рухомий стікер чи відео за номером кадру.
fn moving(which: u32) -> Option<&'static moving::Screen> {
    if let Some(place) = which.checked_sub(FILMS) {
        return films::screen(usize::try_from(place).ok()?);
    }
    let place = which.checked_sub(STICKERS)?;
    moving::screen(usize::try_from(place).ok()?)
}

/// Сторони кадру: ширина в старших 32 бітах, висота в молодших; 0 — показувати нічого.
#[unsafe(no_mangle)]
pub extern "C" fn kg_texture_size(which: u32) -> u64 {
    let (width, height) = match (which, whose(which)) {
        (ONCE, _) => once::size(),
        (_, Some(whose)) => screen(whose).size(),
        _ => moving(which).map_or((0, 0), moving::Screen::size),
    };
    u64::from(width) << 32 | u64::from(height)
}

/// Число, яке міняється з кожним новим кадром дзвінка, стікера чи відео. Не чекає ні на що: runner питає його щокадру
/// з головного потоку.
#[unsafe(no_mangle)]
pub extern "C" fn kg_texture_fresh(which: u32) -> u32 {
    match whose(which) {
        Some(whose) => screen(whose).fresh(),
        None => moving(which).map_or(0, moving::Screen::fresh),
    }
}

/// Копіює пікселі RGBA; `false` — кадр уже не той, про який казав [`kg_texture_size`].
///
/// # Safety
/// `out` — на `len` байтів, доступних для запису, яких не чіпає ніхто інший.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kg_texture_copy(which: u32, out: *mut u8, len: usize) -> bool {
    let copy = |pixels: &[u8]| {
        if out.is_null() || len == 0 || pixels.len() != len {
            return false;
        }
        // SAFETY: викликач обіцяє `len` байтів, доступних для запису й лише для нас, а `pixels`
        // рівно такої довжини й живе до кінця виклику — його власник тримає замок.
        unsafe { std::ptr::copy_nonoverlapping(pixels.as_ptr(), out, len) };
        true
    };
    match (which, whose(which)) {
        (ONCE, _) => once::with(copy),
        (_, Some(whose)) => screen(whose).with(copy),
        _ => moving(which).is_some_and(|screen| screen.with(copy)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_is_copied_only_whole() {
        assert_eq!(kg_texture_size(ONCE), 0);
        let jpeg = kg_media::tiny(include_bytes!("../../kg-media/src/tiny_sample.bin")).unwrap();
        let picture = kg_media::decode(&jpeg, &kg_media::Limits::RECEIVED).unwrap();
        let (pixels, size) = (picture.rgba().to_vec(), (picture.width(), picture.height()));
        once::set(picture);
        let packed = u64::from(size.0) << 32 | u64::from(size.1);
        assert_eq!(kg_texture_size(ONCE), packed);
        // Чужий номер — чужий кадр.
        for other in [THEIRS, OURS, 100] {
            assert_eq!((kg_texture_size(other), kg_texture_fresh(other)), (0, 0));
        }
        let mut out = vec![0; pixels.len()];
        let mut copy = |which: u32, len: usize| {
            // SAFETY: `out` не коротший за `len`.
            unsafe { kg_texture_copy(which, out.as_mut_ptr(), len) }
        };
        assert!(!copy(ONCE, pixels.len() - 1));
        assert!(!copy(THEIRS, 0) && !copy(100, pixels.len()));
        assert!(copy(ONCE, pixels.len()));
        once::clear();
        assert!(!copy(ONCE, pixels.len()));
        assert_eq!((kg_texture_size(ONCE), out), (0, pixels));
    }
}
