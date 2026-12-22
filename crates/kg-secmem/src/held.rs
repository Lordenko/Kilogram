use std::fmt;

use crate::sys::{lock_pages, unlock_pages};
use crate::wipe::wipe_raw;

/// Вміст, який довго лежить у пам'яті, але не ключ: одноразове фото (інваріант 15).
///
/// Для арени він завеликий, тож сторінки блокуються на місці, і лише як вийде: бюджет
/// `RLIMIT_MEMLOCK` — кілька МіБ. Не вийшло — вміст однаково тут, а [`Held::is_locked`] про це
/// каже. Ключам такого запасного шляху немає — їм місце в [`crate::Arena`].
pub struct Held {
    bytes: Vec<u8>,
    locked: bool,
}

impl Held {
    /// Забирає буфер і блокує його сторінки. Попередні копії вмісту — справа того, хто дає.
    #[must_use]
    pub fn new(bytes: Vec<u8>) -> Self {
        let locked = !bytes.is_empty() && lock_pages(&bytes);
        Self { bytes, locked }
    }

    /// Вміст.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Чи не піде цей буфер у swap.
    #[must_use]
    pub const fn is_locked(&self) -> bool {
        self.locked
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let len = self.bytes.len();
        // SAFETY: вектор дійсний для запису на всю довжину, і він наш до кінця цього тіла.
        unsafe { wipe_raw(self.bytes.as_mut_ptr(), len) };
        // Після стирання: доти сторінка могла б піти в swap. Крайні сторінки можуть бути спільні
        // з сусідом у купі — тоді він теж розблокується.
        if self.locked {
            unlock_pages(&self.bytes);
        }
    }
}

// Довжина — теж ознака вмісту (інваріант 8).
impl fmt::Debug for Held {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Held(..)")
    }
}

#[cfg(test)]
#[cfg(target_os = "linux")]
mod tests {
    use super::*;
    use crate::testutil::{child_mode, run_child};

    const LEN: usize = 256 * 1024;

    fn locked_kib() -> usize {
        let status = std::fs::read_to_string("/proc/self/status").unwrap();
        let line = status.lines().find_map(|l| l.strip_prefix("VmLck:"));
        let number = line.unwrap().trim().split(' ').next().unwrap();
        number.parse().unwrap()
    }

    /// В окремому процесі: `VmLck` спільний для всіх паралельних тестів.
    #[test]
    fn pages_are_locked_while_it_lives() {
        const NAME: &str = "held::tests::pages_are_locked_while_it_lives";
        match child_mode().as_deref() {
            None => {
                assert!(run_child(NAME, "fits", Some(1024 * 1024)).success());
                assert!(run_child(NAME, "tight", Some(64 * 1024)).success());
            }
            Some("fits") => {
                let held = Held::new(vec![7; LEN]);
                assert!(held.is_locked());
                assert!(locked_kib() >= LEN / 1024);
                assert!(held.bytes().iter().all(|byte| *byte == 7));
                drop(held);
                assert_eq!(locked_kib(), 0);
            }
            Some(_) => {
                let held = Held::new(vec![7; LEN]);
                assert!(!held.is_locked());
                assert_eq!((held.bytes().len(), locked_kib()), (LEN, 0));
            }
        }
    }
}
