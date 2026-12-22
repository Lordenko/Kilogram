//! Довільний потік від рушія дзвінків (`kg-calls`): його розбирає ядро, а рушій вважаємо зламаним.
//! Жодної паніки, кадр не довший за прийняте, а початок кадру — ще не кадр і не помилка.
#![no_main]

use kg_calls::engine::{Word, word};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let mut rest = bytes;
    while let Ok(Some((said, used))) = word(rest) {
        assert!(used > 0 && used <= rest.len());
        if let Word::Signal(data) = &said {
            assert!(!data.is_empty() && data.len() < used);
        }
        assert_eq!(word(&rest[..used - 1]), Ok(None));
        assert_eq!(word(&rest[..used]), Ok(Some((said, used))));
        rest = &rest[used..];
    }
});
