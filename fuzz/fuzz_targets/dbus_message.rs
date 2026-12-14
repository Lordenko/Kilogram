//! Довільні байти в розбір повідомлення D-Bus (`kg-platform-linux`, монітор logind): жодної
//! паніки, межі розміру тримаються, а успішний розбір канонічний — закодоване назад дає ті
//! самі байти. Бюджет розбору (вузлів на байт) — у самому кодеку; ганяти з
//! `-max_len=65536`, щоб доходило до ліміту повідомлення.
#![no_main]

use kg_platform_linux::dbus::wire::{
    MAX_WIRE, Message, frame_len, header_fds, header_len, parse_signature,
};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    if let Ok(Some(len)) = frame_len(bytes) {
        assert!(len <= MAX_WIRE);
        if let Ok(Some(h)) = header_len(bytes) {
            assert!(h <= len);
            if let Some(head) = bytes.get(..h) {
                let _ = header_fds(head);
            }
        }
    }
    if let Ok(m) = Message::decode(bytes) {
        assert_eq!(m.encode().as_deref(), Ok(bytes));
    }
    if let Ok(sig) = std::str::from_utf8(bytes) {
        let _ = parse_signature(sig);
    }
});
