//! Довільне тіло кадру в обох напрямках (`kg-ipc`): жодної паніки, а розбір, що вдався,
//! канонічний — закодоване назад дає ті самі байти. Одним видом обидва напрямки не розбираються.
#![no_main]

use kg_ipc::{HEADER_LEN, ToCore, ToUi};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let Some((kind, body)) = bytes.split_first_chunk() else {
        return;
    };
    let kind = u16::from_le_bytes(*kind);
    let to_core = ToCore::decode(kind, body);
    let to_ui = ToUi::decode(kind, body);
    assert!(to_core.is_err() || to_ui.is_err());
    let frame = match (to_core, to_ui) {
        (Ok(message), _) => message.frame(),
        (_, Ok(message)) => message.frame(),
        _ => return,
    };
    let frame = frame.unwrap();
    assert_eq!(frame.get(HEADER_LEN..), Some(body));
});
