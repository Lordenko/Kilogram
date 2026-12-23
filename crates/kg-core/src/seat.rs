//! Місце акаунта, поки профіль відкрито: спільне ім'я для головного потоку, сховища й мережі
//! (`ARCHITECTURE.md` §1.14).
//!
//! Простір у базі для цього не годиться: під час входу його ще немає, а після блокування ядро не
//! мусить його пам'ятати. Номер синхронізації міняється, щойно чати починають знову. Місце ж не
//! повторюється, поки живе ядро, тож запізніле слово про старий акаунт нового не зачепить.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Seat(u32);

impl Seat {
    /// Нічиє: новина не про акаунт або акаунтів зараз немає.
    pub(crate) const NOBODY: Self = Self(0);
}

/// Роздає місця: і входу, який починає головний потік, і акаунтам, які прочитало сховище.
#[derive(Clone, Default)]
pub(crate) struct Seats(Arc<AtomicU32>);

impl Seats {
    pub(crate) fn next(&self) -> Seat {
        // Чотири мільярди входів ядро не проживе.
        Seat(self.0.fetch_add(1, Ordering::Relaxed).wrapping_add(1))
    }
}
