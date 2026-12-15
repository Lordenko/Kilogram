//! Лічильник спроб: файл відкритий, тож байти в ньому — чиї завгодно. Жодної паніки; розібране
//! кодується в ті самі байти.
#![no_main]

use kg_crypto::{ATTEMPTS_LEN, Attempts};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let mut file = [0u8; ATTEMPTS_LEN];
    let n = bytes.len().min(ATTEMPTS_LEN);
    file[..n].copy_from_slice(&bytes[..n]);
    if let Ok(attempts) = Attempts::decode(&file) {
        assert_eq!(attempts.encode(), file);
    }
});
