//! Заблокована пам'ять для ключів ядра Kilogram (інваріант 3, `ARCHITECTURE.md` §3).
//!
//! - [`Arena`] — невелика арена поза купою. На Linux — `memfd_secret`: сторінок немає навіть у
//!   direct map ядра. Запасний шлях (і Android) — `mlock` + `MADV_DONTDUMP`. Навколо арени —
//!   guard-сторінки, а дочірній процес після `fork` її не бачить зовсім.
//! - [`SecretArray`] і [`SecretBuf`] — секрети в арені: без `Debug`, `Display` і `Clone`,
//!   стираються при `Drop`.
//! - [`Held`] — великий вміст, який не ключ: сторінки блокуються, лише якщо вистачає ліміту.
//! - [`ZeroizingAlloc`] — глобальний алокатор процесу ядра: стирає кожен блок перед звільненням
//!   (`AUDIT.md` S8).
//! - [`wipe`] — стирання, яке компілятор не викине.
//!
//! `unsafe` тут дозволено (CLAUDE.md, «Стиль»): кожен блок — з `// SAFETY:`, по одній операції.

#[allow(unsafe_code)]
mod alloc;
#[allow(unsafe_code)]
mod arena;
#[allow(unsafe_code)]
mod held;
#[allow(unsafe_code)]
mod sys;
#[cfg(test)]
#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
mod testutil;
#[allow(unsafe_code)]
mod wipe;

use std::fmt;

pub use alloc::ZeroizingAlloc;
pub use arena::{Arena, DEFAULT_CAPACITY, GRANULE, MAX_CAPACITY, SecretArray, SecretBuf};
pub use held::Held;
pub use wipe::wipe;

/// Чим підкріплена арена. Показується в налаштуваннях: запасний шлях слабший (`SECURITY.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Backing {
    /// `memfd_secret` (Linux): сторінки прибрано з page tables ядра, гібернація заблокована,
    /// поки арена існує.
    SecretMem,
    /// `mlock` + `MADV_DONTDUMP`: не в swap і не в core dump, але ядро бачить сторінки,
    /// і вони потрапляють в образ гібернації.
    Locked,
}

/// Чому арену чи секрет не створено. Жодна помилка не відкриває запасного шляху без блокування
/// сторінок: ключ, якому немає місця в заблокованій пам'яті, не створюється зовсім.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SecMemError {
    /// На цій платформі заблокованої пам'яті ще немає: Windows — фаза 11 (`AUDIT.md` D23).
    Unsupported,
    /// Арена більша за [`MAX_CAPACITY`]: вона для ключів, а не для даних.
    TooLarge,
    /// В арені немає вільного місця потрібного розміру.
    Exhausted,
    /// Секрет не влазить у місткість [`SecretBuf`].
    BufferFull,
    /// Сторінки `memfd_secret` не вдалося зайняти: бюджет `RLIMIT_MEMLOCK` вичерпано
    /// (`AUDIT.md` S11).
    SecretMemBudget,
    /// Проба `memfd_secret` завершилась не через бюджет: нащадок не зміг заборонити собі дамп,
    /// загинув від іншого сигналу чи його статус забрав хтось інший.
    ProbeFailed,
    /// Системний виклик повернув помилку.
    Os {
        /// Назва виклику.
        call: &'static str,
        /// `errno`.
        errno: i32,
    },
}

impl fmt::Display for SecMemError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str("заблокованої пам'яті на цій платформі ще немає"),
            Self::TooLarge => f.write_str("арена більша за дозволену"),
            Self::Exhausted => f.write_str("в арені не лишилось місця"),
            Self::BufferFull => f.write_str("секрет більший за місткість буфера"),
            Self::SecretMemBudget => {
                f.write_str("бюджет RLIMIT_MEMLOCK для memfd_secret вичерпано")
            }
            Self::ProbeFailed => f.write_str("проба memfd_secret завершилась не через бюджет"),
            Self::Os { call, errno } => write!(f, "{call}: errno {errno}"),
        }
    }
}

impl std::error::Error for SecMemError {}
