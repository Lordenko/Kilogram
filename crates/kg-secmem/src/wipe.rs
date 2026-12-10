use std::sync::atomic::{Ordering, compiler_fence};

/// Стирає буфер нулями так, що компілятор не викине запис як «мертвий».
pub fn wipe(buf: &mut [u8]) {
    // SAFETY: зріз дійсний для запису на всю свою довжину.
    unsafe { wipe_raw(buf.as_mut_ptr(), buf.len()) };
}

/// Стирає `len` байтів від `ptr` volatile-записами.
///
/// Звичайний `memset` перед `free` LLVM має право викинути: пам'ять «більше не читають».
/// Volatile-запис не викидається, а бар'єр не дає переставити його за звільнення. Пишемо
/// словами, а не байтами: стирання гігабайтного буфера Argon2id займає частку секунди.
///
/// # Safety
///
/// `ptr` дійсний для запису `len` байтів.
pub(crate) unsafe fn wipe_raw(ptr: *mut u8, len: usize) {
    const WORD: usize = size_of::<usize>();
    // `align_offset` може відмовити (usize::MAX) — тоді все піде байтами.
    let head = ptr.align_offset(WORD).min(len);
    let words = (len - head) / WORD;
    let tail = head + words * WORD;
    for i in 0..head {
        // SAFETY: i < len, а ptr дійсний для запису len байтів.
        unsafe { ptr.wrapping_add(i).write_volatile(0) };
    }
    let word_ptr = ptr.wrapping_add(head).cast::<usize>();
    for i in 0..words {
        // SAFETY: head + (i + 1) * WORD <= len; адресу вирівняно на WORD через align_offset.
        unsafe { word_ptr.wrapping_add(i).write_volatile(0) };
    }
    for i in tail..len {
        // SAFETY: i < len.
        unsafe { ptr.wrapping_add(i).write_volatile(0) };
    }
    compiler_fence(Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::wipe;

    #[test]
    fn wipes_every_byte_at_any_offset_and_length() {
        // Усі зсуви від межі слова і довжини навколо неї: голова, слова й хвіст окремо.
        let mut backing = [0u8; 64];
        for offset in 0..8 {
            for len in 0..40 {
                backing.fill(0xA5);
                wipe(&mut backing[offset..offset + len]);
                assert!(backing[offset..offset + len].iter().all(|&b| b == 0));
                assert!(
                    backing[..offset].iter().all(|&b| b == 0xA5),
                    "вийшло за початок"
                );
                assert!(
                    backing[offset + len..].iter().all(|&b| b == 0xA5),
                    "вийшло за кінець"
                );
            }
        }
    }
}
