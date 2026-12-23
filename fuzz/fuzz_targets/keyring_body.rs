//! Тіло `keyring.bin`: довільні байти в розбір і довільні операції над канонічним тілом. Жодної
//! паніки; успішний розбір — канонічне тіло; після будь-яких вставок і видалень тіло лишається
//! канонічним, а вміст збігається з простою моделлю.
#![no_main]

use std::collections::BTreeMap;

use kg_crypto::{CryptoError, KEYRING_BODY_LEN, KEYRING_CAPACITY, KeyKind, KeyringBody};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: (Vec<u8>, Vec<(bool, u8, u8, u8)>)| {
    let (raw, ops) = input;
    let mut body = Box::new([0u8; KEYRING_BODY_LEN]);
    let n = raw.len().min(KEYRING_BODY_LEN);
    body[..n].copy_from_slice(&raw[..n]);
    if let Ok(keys) = KeyringBody::parse(&mut body) {
        assert!(keys.len() <= KEYRING_CAPACITY);
    }

    let mut body = Box::new([0u8; KEYRING_BODY_LEN]);
    let mut keys = KeyringBody::init_empty(&mut body);
    let mut model = BTreeMap::new();
    for (insert, kind, id, fill) in ops {
        let Some(kind) = KeyKind::new(u16::from(kind % 12)) else {
            continue;
        };
        let id = u32::from(id % 120);
        if insert {
            match keys.insert(kind, id, &[fill; 32]) {
                Ok(()) => {
                    model.insert((kind, id), fill);
                }
                Err(CryptoError::KeyringFull) => {
                    assert_eq!(model.len(), KEYRING_CAPACITY);
                    assert!(!model.contains_key(&(kind, id)));
                }
                Err(other) => panic!("{other}"),
            }
        } else {
            assert_eq!(keys.remove(kind, id), model.remove(&(kind, id)).is_some());
        }
    }
    assert_eq!(keys.len(), model.len());
    for (&(kind, id), &fill) in &model {
        assert_eq!(keys.get(kind, id), Some(&[fill; 32]));
    }
    KeyringBody::parse(&mut body).expect("operations keep the body canonical");
});
