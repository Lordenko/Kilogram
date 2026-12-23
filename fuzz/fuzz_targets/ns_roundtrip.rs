//! Значення простору імен туди й назад: будь-яке ім'я й значення в межах відкривається тим самим
//! ключем у тому самому просторі, а в іншому просторі — ні.
#![no_main]

use kg_crypto::{
    CryptoError, Entropy, KEY_LEN, KeyKind, NS_MAX_NAME_LEN, NS_MAX_VALUE_LEN, NS_NAME_TAG_LEN,
    Namespace, ns_plain_len, ns_sealed_len, open_ns_value, seal_ns_value,
};
use libfuzzer_sys::fuzz_target;

struct Fixed(u8);

impl Entropy for Fixed {
    fn fill(&mut self, out: &mut [u8]) -> Result<(), CryptoError> {
        out.fill(self.0);
        Ok(())
    }
}

fuzz_target!(|input: (u32, u8, &[u8], &[u8])| {
    let (id, nonce, name, value) = input;
    let name = &name[..name.len().min(NS_MAX_NAME_LEN)];
    let value = &value[..value.len().min(NS_MAX_VALUE_LEN)];
    let ns = Namespace::new(KeyKind::PLUGIN, id).unwrap();
    let key = [3u8; KEY_LEN];
    let mut tag = [0u8; NS_NAME_TAG_LEN];
    let mut sealed = vec![0u8; ns_sealed_len(name.len(), value.len()).unwrap()];
    seal_ns_value(
        &key,
        ns,
        name,
        value,
        &mut Fixed(nonce),
        &mut tag,
        &mut sealed,
    )
    .unwrap();
    let mut work = vec![0xaa; ns_plain_len(sealed.len()).unwrap()];
    let entry = open_ns_value(&key, ns, &tag, &sealed, &mut work).unwrap();
    assert_eq!(&work[entry.name], name);
    assert_eq!(&work[entry.value], value);
    let other = Namespace::new(KeyKind::PLUGIN, id.wrapping_add(1)).unwrap();
    assert_eq!(
        open_ns_value(&key, other, &tag, &sealed, &mut work),
        Err(CryptoError::Unauthentic)
    );
});
