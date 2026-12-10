//! Довільні 64 Б у декодер префікса заголовка: жодної паніки, а успішний розбір канонічний —
//! `encode` дає ті самі байти, тож два різні префікси не можуть означати одне й те саме.
#![no_main]

use kg_crypto::{HEADER_LEN, HeaderPrefix, PREFIX_LEN, read_prefix};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: [u8; PREFIX_LEN]| {
    if let Ok(prefix) = HeaderPrefix::decode(&bytes) {
        assert_eq!(prefix.encode(), bytes);
        let params = prefix.params();
        assert!(params.m_kib() <= kg_crypto::MAX_M_KIB && params.t() <= kg_crypto::MAX_T);
        let mut header = [0u8; HEADER_LEN];
        header[..PREFIX_LEN].copy_from_slice(&bytes);
        assert_eq!(read_prefix(&header), Ok(prefix));
    }
});
