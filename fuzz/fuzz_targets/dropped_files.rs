//! Перелік перетягнутих файлів пише чужа програма: жодної паніки, і кожен шлях — повний, без нуля, що
//! обрізав би його вже в ОС, і не довший за свій запис.
#![no_main]

use std::os::unix::ffi::OsStrExt;

// Лише сам розбір: решта `kg-core` тягнула б сюди сховище й платформу.
#[path = "../../crates/kg-core/src/parcel/list.rs"]
mod list;

use libfuzzer_sys::fuzz_target;

fn check(bytes: &[u8]) {
    let Ok(paths) = list::files(bytes) else {
        return;
    };
    assert!((1..=kg_ipc::PICKS_MAX).contains(&paths.len()));
    let mut length = 0;
    for path in &paths {
        let path = path.as_os_str().as_bytes();
        assert!(path.starts_with(b"/") && !path.contains(&0));
        length += path.len();
    }
    assert!(length <= bytes.len());
}

fuzz_target!(|bytes: &[u8]| {
    check(bytes);
    // Початок адреси фазер складав би довго.
    check(&[b"file:///", bytes].concat());
});
