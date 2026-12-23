//! Файл дизайну: його пише нейронка чи чужа людина. Жодної паніки; прийняте кодується на повну
//! довжину таблиць, а відхилене каже хоч про одну помилку.
#![no_main]

use kg_theme::{encode, read, words};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return;
    };
    let (design, problems) = read(text);
    match design {
        Some(design) => {
            assert!(problems.iter().all(|problem| problem.warning));
            assert_eq!(design.light.colors.len(), words::slots());
            assert!(encode(&design).len() > 2 * words::slots());
        }
        None => assert!(problems.iter().any(|problem| !problem.warning)),
    }
    for problem in problems {
        assert!(!problem.to_string().contains('\u{202e}'));
    }
});
