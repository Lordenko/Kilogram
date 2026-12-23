//! Відповідь порталу файлів: на шині сесії йому може відповідати й підставний. Жодної паніки, а
//! вибране — лише абсолютні шляхи без нульових байтів, не довші за самі URI, і один, якщо просили
//! один.
#![no_main]

use std::os::unix::ffi::OsStrExt;

use kg_platform_linux::dbus::wire::{Message, Type, Value};
use kg_platform_linux::{FileChoice, portal_answer};
use libfuzzer_sys::fuzz_target;

fn check(body: &[Value], len: usize) {
    for many in [false, true] {
        let Ok(FileChoice::Chosen(paths)) = portal_answer(body, many) else {
            continue;
        };
        assert!(paths.len() == 1 || (many && !paths.is_empty()));
        for path in &paths {
            let path = path.as_os_str().as_bytes();
            assert!(path.starts_with(b"/") && !path.contains(&0) && path.len() <= len);
        }
    }
}

fuzz_target!(|bytes: &[u8]| {
    if let Ok(message) = Message::decode(bytes) {
        check(&message.body, bytes.len());
    }
    // Ціле повідомлення з URI всередині фазер сам склав би нескоро.
    let Some((code, uri)) = bytes.split_first() else {
        return;
    };
    let Ok(uri) = std::str::from_utf8(uri) else {
        return;
    };
    // Кілька — через пробіл: у самому URI його бути не може, хоч розбір його й терпить.
    let uris = uri.split(' ').map(|uri| Value::Str(uri.into())).collect();
    let uris = Value::Array(Type::Basic(b's'), uris);
    let entry = Value::DictEntry(
        Box::new(Value::Str("uris".into())),
        Box::new(Value::Variant(Box::new(uris))),
    );
    let entries = Type::DictEntry(Box::new(Type::Basic(b's')), Box::new(Type::Variant));
    let body = [
        Value::U32(u32::from(*code) % 4),
        Value::Array(entries, vec![entry]),
    ];
    check(&body, uri.len());
});
