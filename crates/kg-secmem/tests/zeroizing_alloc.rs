//! Обнулювальний алокатор як глобальний: кожен блок, звільнений будь-ким у процесі (тест, `Vec`
//! при рості, `String`, `HashMap`, сам тестовий раннер), до звільнення стертий.

#![allow(unsafe_code)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};

use kg_secmem::ZeroizingAlloc;

static FREES: AtomicUsize = AtomicUsize::new(0);
static DIRTY: AtomicUsize = AtomicUsize::new(0);

/// Перевіряє вміст блоку в момент звільнення — коли блок ще належить процесу.
struct Checking;

// SAFETY: усе передається системному алокатору без змін; dealloc лише читає блок, що ще живий.
unsafe impl GlobalAlloc for Checking {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: контракт передано без змін.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: ptr дійсний для читання layout.size() байтів, доки його не звільнено.
        let block = unsafe { std::slice::from_raw_parts(ptr, layout.size()) };
        if block.iter().any(|&b| b != 0) {
            DIRTY.fetch_add(1, Ordering::Relaxed);
        }
        FREES.fetch_add(1, Ordering::Relaxed);
        // SAFETY: контракт передано без змін.
        unsafe { System.dealloc(ptr, layout) };
    }
}

#[global_allocator]
static GLOBAL: ZeroizingAlloc<Checking> = ZeroizingAlloc::new(Checking);

#[test]
fn every_freed_block_is_wiped_first() {
    let before = FREES.load(Ordering::Relaxed);
    {
        // Ріст Vec іде через realloc: старий блок мусить бути стертий, хоч його й скопійовано.
        let mut numbers = Vec::new();
        for i in 0..10_000u32 {
            numbers.push(i | 0x0101_0101);
        }
        let text = "канарка ".repeat(1000);
        let mut map = HashMap::new();
        for (i, word) in text.split(' ').enumerate() {
            map.insert(i, word.to_owned());
        }
        assert!(numbers.len() + text.len() + map.len() > 0);
    }
    assert!(FREES.load(Ordering::Relaxed) > before + 1000);
    assert_eq!(DIRTY.load(Ordering::Relaxed), 0);
}
