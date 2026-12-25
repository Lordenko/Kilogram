//! Кольори екрана блокування: файл лежить відкритим, тож у ньому може бути будь-що
//! (`kg-theme/src/lock.rs`). Або дизайн, який можна закодувати, або відмова — і ніколи паніка.
#![no_main]

use kg_theme::{LOCK_LEN, encode, lock_design};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let _ = lock_design(bytes);
    // Майже кожен вхід був би не тієї довжини.
    let mut record = bytes.to_vec();
    record.resize(LOCK_LEN, 0xff);
    if let Some(first) = record.first_mut() {
        *first = 1;
    }
    if let Some(design) = lock_design(&record) {
        assert!(!encode(&design).is_empty());
    }
});
