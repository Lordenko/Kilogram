//! Блоб простору імен: довільні байти в розбір відкритого тексту й у відкриття під фіксованим
//! ключем. Жодної паніки; успішний розбір — канонічний текст; чужий тег не підробиш, тож
//! відкриття довільних байтів не вдається, а `work` після помилки — нулі.
#![no_main]

use kg_crypto::{
    KEY_LEN, KeyKind, NS_NAME_TAG_LEN, Namespace, ns_plain_len, ns_sealed_len, open_ns_value,
    parse_ns_plain,
};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: (u8, u32, [u8; NS_NAME_TAG_LEN], &[u8])| {
    let (kind, id, tag, bytes) = input;
    if let Ok(entry) = parse_ns_plain(bytes) {
        assert!(entry.name.start <= entry.name.end && entry.name.end == entry.value.start);
        assert!(entry.value.end <= bytes.len());
        assert!(bytes[entry.value.end..].iter().all(|b| *b == 0));
        let sealed = ns_sealed_len(entry.name.len(), entry.value.len()).unwrap();
        assert_eq!(ns_plain_len(sealed), Ok(bytes.len()));
    }
    let Some(ns) = KeyKind::new(u16::from(kind % 12)).and_then(|k| Namespace::new(k, id)) else {
        return;
    };
    let key = [7u8; KEY_LEN];
    let mut work = vec![0xaa; ns_plain_len(bytes.len()).unwrap_or(64)];
    assert!(open_ns_value(&key, ns, &tag, bytes, &mut work).is_err());
    assert!(work.iter().all(|b| *b == 0));
});
