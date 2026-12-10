//! Довільний заголовок і KEK: перевірка пароля не панікує, на чужих байтах жоден слот не
//! відкривається (тег не підробити), а `record_out` після помилки — нулі.
#![no_main]

use kg_crypto::{HEADER_LEN, KEY_LEN, RECORD_LEN, open_slots};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: ([u8; KEY_LEN], Vec<u8>)| {
    let (kek, raw) = input;
    let mut header = Box::new([0u8; HEADER_LEN]);
    let n = raw.len().min(HEADER_LEN);
    header[..n].copy_from_slice(&raw[..n]);
    // Префікс, що проходить розбір, частіше: інакше фазер рідко доходить до слотів.
    if raw.first() == Some(&1) {
        header[..16].copy_from_slice(&[1, 0, 0, 0, 0, 0x4c, 0, 0, 2, 0, 0, 0, 1, 0, 0, 0]);
        header[48..64].fill(0);
    }
    let mut out = [0xaau8; RECORD_LEN];
    assert!(open_slots(&header, &kek, &mut out).is_err());
    assert_eq!(out, [0; RECORD_LEN]);
});
