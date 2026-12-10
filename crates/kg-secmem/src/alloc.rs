use std::alloc::{GlobalAlloc, Layout, System};

use crate::wipe::wipe_raw;

/// Глобальний алокатор процесу ядра: кожен блок стирається перед звільненням (`AUDIT.md` S8).
///
/// В онлайн-режимі блокування ядро живе далі, а розшифрований текст через нього вже пройшов:
/// рядки з бази, DTO для UI. Звільнена пам'ять сама не стирається, тож без цього алокатора
/// канарка знаходилась би в купі ядра й після блокування.
///
/// ```ignore
/// #[global_allocator]
/// static ALLOC: kg_secmem::ZeroizingAlloc = kg_secmem::ZeroizingAlloc::system();
/// ```
///
/// `realloc` навмисно не передається внутрішньому алокатору: той може перенести блок і
/// звільнити старий нестертим. Типова реалізація трейта — новий блок, копія, `dealloc` — іде
/// через стирання.
///
/// Чого не покриває: стеки потоків, регістри, ще не звільнену пам'ять і буфери C-бібліотек
/// зі своїм `malloc` (SQLCipher стирає свої сам — `cipher_memory_security`).
pub struct ZeroizingAlloc<A = System> {
    inner: A,
}

impl ZeroizingAlloc<System> {
    /// Поверх системного алокатора.
    pub const fn system() -> Self {
        Self { inner: System }
    }
}

impl<A> ZeroizingAlloc<A> {
    /// Поверх будь-якого алокатора (у тестах — того, що перевіряє стирання).
    pub const fn new(inner: A) -> Self {
        Self { inner }
    }
}

// SAFETY: блоки видає й приймає внутрішній алокатор із тими самими Layout; стирання пише лише
// в межах блоку, який іще належить викликачу, і до того, як блок повернуто.
unsafe impl<A: GlobalAlloc> GlobalAlloc for ZeroizingAlloc<A> {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: контракт GlobalAlloc::alloc передано без змін.
        unsafe { self.inner.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: контракт GlobalAlloc::alloc_zeroed передано без змін.
        unsafe { self.inner.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: ptr виділено цим алокатором із layout і ще не звільнено, тож він дійсний для
        // запису layout.size() байтів.
        unsafe { wipe_raw(ptr, layout.size()) };
        // SAFETY: контракт GlobalAlloc::dealloc передано без змін.
        unsafe { self.inner.dealloc(ptr, layout) };
    }
}
