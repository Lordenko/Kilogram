//! Номери й рядки, з яких починається будь-який розбір. Окремо від решти, щоб фазинг міг узяти розбір
//! без сховища й платформи.

use grammers_session::types::PeerId;
use grammers_tl_types::enums;
use kg_ipc::LINE_MAX;

/// Номер чату; `None` — такого не буває.
pub(crate) fn number(peer: &enums::Peer) -> Option<i64> {
    let id = match peer {
        enums::Peer::User(u) => PeerId::user(u.user_id),
        enums::Peer::Chat(c) => PeerId::chat(c.chat_id),
        enums::Peer::Channel(c) => PeerId::channel(c.channel_id),
    };
    id?.bot_api_dialog_id()
}

/// Номер чату з людиною.
pub(crate) fn user_number(id: i64) -> Option<i64> {
    PeerId::user(id)?.bot_api_dialog_id()
}

/// Номер чату каналу.
pub(crate) fn channel_number(id: i64) -> Option<i64> {
    PeerId::channel(id)?.bot_api_dialog_id()
}

/// Обрізає не посеред символу.
pub(crate) fn cut(mut text: String, max: usize) -> String {
    text.truncate(text.floor_char_boundary(max));
    text
}

/// Однорядкове: ім'я, назва, ім'я файла. Знаки напрямку письма викинуто: ними «exe.звіт»
/// показують як «звіт.exe», а одне ім'я — як інше.
pub(crate) fn line(text: &str) -> String {
    one_line(text, LINE_MAX)
}

/// [`line`] із власною межею.
pub(crate) fn one_line(text: &str, max: usize) -> String {
    let mut out = String::with_capacity(text.len().min(max));
    for c in text.trim().chars() {
        let c = match c {
            '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => continue,
            c if c.is_control() || c == '\u{2028}' || c == '\u{2029}' => ' ',
            c => c,
        };
        if out.len().saturating_add(c.len_utf8()) > max {
            break;
        }
        out.push(c);
    }
    out
}
