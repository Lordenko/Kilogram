//! Відповідь DNS підробить будь-хто в мережі. Жодної паніки, а чужа відповідь — не наша.
#![no_main]

use kg_platform_linux::dns::{Kind, answer, question};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    for kind in [Kind::A, Kind::Aaaa] {
        let Some(asked) = question(0x1234, "proxy.example", kind) else {
            return;
        };
        if let Some(found) = answer(bytes, &asked, kind) {
            assert_eq!(bytes[..2], asked[..2]);
            assert!(found.len() <= 8);
            assert!(found.iter().all(|a| a.is_ipv4() == (kind == Kind::A)));
        }
        // Правильний початок: далі — лише записи.
        let mut packet = asked.clone();
        packet[2] |= 0x80;
        packet[7] = 9;
        packet.extend(bytes);
        assert!(answer(&packet, &asked, kind).is_some());
    }
});
