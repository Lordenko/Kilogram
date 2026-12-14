//! Довільні байти в розбір повідомлення D-Bus (`kg-platform-linux`, монітор logind): жодної
//! паніки, межі розміру тримаються, а успішний розбір канонічний — закодоване назад дає ті
//! самі байти.
#![no_main]

use kg_platform_linux::dbus::wire::{MAX_MESSAGE, Message, frame_len, parse_signature};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    if let Ok(Some(len)) = frame_len(bytes) {
        assert!(len <= MAX_MESSAGE);
    }
    if let Ok(m) = Message::decode(bytes) {
        assert_eq!(m.encode().as_deref(), Ok(bytes));
    }
    if let Ok(sig) = std::str::from_utf8(bytes) {
        let _ = parse_signature(sig);
    }
});
