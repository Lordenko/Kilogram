//! Секретний чат із підставним співрозмовником: протокол справжній, а сервер губить і обриває,
//! поки ядро заблоковане.

use super::chats::{PERSON, Server, log_in, message, wait_chats};
use super::*;

/// Наше: заглушка не каже, хто автор. Порожнє — службові рядки чату.
const HELLO: &str = "привіт";
const ANSWER: &str = "прочитано все";

pub fn run(base: &Path) {
    vault_with_duress(base);
    let mut server = Server::start();
    let core = server.core_with(base, |_| {});
    let mut screen = core.ui();
    screen.expect("locked");
    let mut session = unlock(&core, screen, 0);
    log_in(&mut session);
    wait_chats(&mut session);

    session.say(&format!("secret {PERSON}"));
    let ready = session.wait_for(&["secret-ready ", "chat-refused"], LIMIT);
    let chat = ready.strip_prefix(&format!("secret-ready {PERSON} "));
    let chat: i64 = chat.expect(&ready).parse().unwrap();
    session.say(&format!("open {chat} 0"));
    session.wait_for(&[&format!("secret {chat} Open")], LIMIT);
    session.say(&format!("send {chat} 0 {HELLO}"));
    server.expect(&format!("heard {HELLO}"));
    server.say("whisper і тобі");
    assert_eq!(heard(&mut session, 1), ["і тобі"]);

    let (core, mut session) = locked(&mut server, base, core, session, chat);
    timed(&mut server, &mut session, chat);
    invited(&mut server, &core, session);
}

/// Тексти наступних `count` чужих повідомлень.
fn heard(session: &mut Stub, count: usize) -> Vec<String> {
    let mut texts = Vec::new();
    while texts.len() < count {
        let (.., text) = message(&session.wait_for(&["message "], LIMIT));
        if !["", HELLO, ANSWER].contains(&text.as_str()) {
            texts.push(text);
        }
    }
    texts
}

/// Скільки листів сервер ще тримає після підтвердження останнього з них.
fn forgot(server: &mut Server, qts: i32) -> String {
    loop {
        let said = server.expect("forgot ");
        let (upto, left) = said.split_once(' ').unwrap();
        if upto == qts.to_string() {
            return left.to_owned();
        }
    }
}

fn whisper(server: &mut Server, how: &str, text: &str) -> i32 {
    server.say(&format!("{how} {text}"));
    server.expect("whispered ").parse().unwrap()
}

/// Листи, що прийшли до заблокованого ядра, сервер забуває — а людина їх читає. Навіть коли ядро
/// вбили, не давши йому нічого доробити.
fn locked(
    server: &mut Server,
    base: &Path,
    mut core: Core,
    session: Stub,
    chat: i64,
) -> (Core, Stub) {
    let long = [CANARY].repeat(3900 / (CANARY.len() + 1)).join(" ");
    let mut screen = lock_online(&core, session);
    // Профіль заблокували ще під час відкриття: місця в акаунтів уже нові, а листи приходять далі
    // (`AUDIT.md` S168).
    screen.say(&format!("unlock {PASSWORD}"));
    screen.say("crash");
    let mut screen = core.ui();
    screen.expect("locked");
    server.said();
    for n in 1..=3 {
        let qts = whisper(server, "whisper", &format!("{long} {n}"));
        assert_eq!(forgot(server, qts), "0");
    }
    // Про ці сервер не сказав: видно їх лише з різниці, коли прийде наступний чи після обриву.
    whisper(server, "whisper-miss", &format!("{long} 4"));
    let qts = whisper(server, "whisper", &format!("{long} 5"));
    assert_eq!(forgot(server, qts), "0");
    let qts = whisper(server, "whisper-miss", &format!("{long} 6"));
    server.say("drop");
    assert_eq!(forgot(server, qts), "0");
    core.assert_clean("secret letters to a locked core");
    core.assert_files_clean();

    drop(screen);
    core.process.kill().unwrap();
    core.process.wait().unwrap();
    drop(core);
    let core = server.core_with(base, |_| {});
    let mut screen = core.ui();
    screen.expect("locked");
    let mut session = unlock(&core, screen, 0);
    session.say(&format!("open {chat} 0"));
    let texts = heard(&mut session, 7);
    for (text, n) in texts[1..].iter().zip(1..) {
        assert!(text.ends_with(&format!(" {n}")), "{n}");
    }
    // Протокол не помітив перерви: відповідь доходить, і чат живий.
    session.say(&format!("send {chat} 0 {ANSWER}"));
    server.expect(&format!("heard {ANSWER}"));

    // Друге блокування: скринька порожня, і старих листів у ній немає.
    session.wait_online();
    let screen = lock_online(&core, session);
    let qts = whisper(server, "whisper", "сьомий");
    assert_eq!(forgot(server, qts), "0");
    let mut session = unlock(&core, screen, 0);
    session.say(&format!("open {chat} 0"));
    assert_eq!(heard(&mut session, 8)[7], "сьомий");
    session.wait_online();
    (core, session)
}

/// Прочитане з таймером зникає й тоді, коли сервер мовчить: нагадати про строк більше нікому.
fn timed(server: &mut Server, session: &mut Stub, chat: i64) {
    whisper(server, "whisper-for 2", "зникне");
    let id = loop {
        let (id, .., text) = message(&session.wait_for(&["message "], LIMIT));
        if text == "зникне" {
            break id;
        }
    };
    // Поки сервер відповідав, строки перевірялись і без нас.
    session.wait_online();
    server.say("mute on");
    server.said();
    session.say(&format!("read {chat} {id}"));
    let gone = session.wait_for(&["gone "], LIMIT);
    assert_eq!(gone, format!("gone {chat} [{id}]"));
    server.say("mute off");
    server.say("drop");
    session.wait_online();
}

/// Запрошення, що прийшло до заблокованого ядра, чекає на рішення людини.
fn invited(server: &mut Server, core: &Core, session: Stub) {
    let screen = lock_online(core, session);
    server.say("invite 77");
    let mut session = unlock(core, screen, 0);
    session.say("chats 0 3");
    let row = loop {
        let row = session.wait_for(&["row "], LIMIT);
        if row.starts_with("row -") && row.contains("Оля") && row.ends_with("| ") {
            break row;
        }
        session.say("chats 0 3");
    };
    let chat = row.split(' ').nth(1).unwrap().to_owned();
    session.say(&format!("open {chat} 0"));
    session.wait_for(&[&format!("secret {chat} Invited")], LIMIT);
    session.say(&format!("accept {chat}"));
    session.wait_for(&[&format!("secret {chat} Open")], LIMIT);
    server.expect("secret 77");
    server.say("whisper новий чат");
    assert_eq!(heard(&mut session, 1), ["новий чат"]);
}
