//! Перелік вікон від Hyprland: заголовки в ньому вигадують чужі програми. Жодної паніки, а чужий
//! заголовок не змінює ні того, чи знайдеться наше вікно, ні його стола.
#![no_main]

use kg_platform_linux::hyprland::find_workspace;
use libfuzzer_sys::fuzz_target;

const OURS: u32 = 7;

fn clients(title: &str) -> String {
    let place = r#""workspace":{"id":3,"name":"3"}"#;
    let foreign =
        format!(r#"{{"title":"{title}","workspace":{{"id":5,"name":"{title}"}},"pid":8}}"#);
    let ours = format!(r#"{{"address":"0x1","title":"{title}","at":[1,2],{place},"pid":{OURS}}}"#);
    format!("[{foreign},{ours},{foreign}]")
}

/// Рядок JSON так, як його пише Hyprland: спеціальне — з косою рискою, решта — як є.
fn escaped(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out
}

fuzz_target!(|bytes: &[u8]| {
    let _ = find_workspace(bytes, OURS);
    if let Ok(title) = std::str::from_utf8(bytes) {
        let quiet = find_workspace(clients("").as_bytes(), OURS);
        assert!(matches!(quiet, Some(Some(_))));
        assert!(find_workspace(clients(&escaped(title)).as_bytes(), OURS) == quiet);
    }
});
