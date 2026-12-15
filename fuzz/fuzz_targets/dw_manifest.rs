//! Маніфест подвійного запису: довільні байти в розбір. Жодної паніки; розібране кодується в ті
//! самі байти, а місця йдуть строго за зростанням.
#![no_main]

use kg_crypto::{BLOCK_PAYLOAD_LEN, DW_MAX_ENTRIES, DwManifest};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let mut payload = [0u8; BLOCK_PAYLOAD_LEN];
    let n = bytes.len().min(BLOCK_PAYLOAD_LEN);
    payload[..n].copy_from_slice(&bytes[..n]);
    let Ok(manifest) = DwManifest::parse(&payload) else {
        return;
    };
    assert!(manifest.seq > 0 && (1..=DW_MAX_ENTRIES).contains(&manifest.entries.len()));
    assert!(manifest.entries.windows(2).all(|w| w[0].home < w[1].home));
    let mut again = [0xaau8; BLOCK_PAYLOAD_LEN];
    manifest.encode(&mut again).unwrap();
    assert_eq!(again, payload);
});
