//! Хто в мережі, згадки й реакції, теми й шпалери чату та вимикач руху з підставним сервером
//! (`ARCHITECTURE.md` §1.20): усе доходить одразу, а після пароля вигляд — зі сховища.

use super::chats::{GROUP, PERSON, Server, log_in, next_message, open_chat, wait_chats};
use super::talk::until;
use super::*;

const FRIEND: i64 = 100;

pub fn run(base: &Path) {
    vault_with_duress(base);
    let mut server = Server::start();
    // Фото шпалер ядро лише переносить: розбирає його міст.
    let photo = base.join("wall.jpg");
    let marks = CANARY.repeat(20);
    std::fs::write(&photo, [&[0xff, 0xd8, 0xff], marks.as_bytes()].concat()).unwrap();
    server.say(&format!("wallpaper 0 100x200:blur {}", photo.display()));
    server.say(&format!("crowd {GROUP} 17"));
    let own = base.join("me.jpg");
    std::fs::write(&own, [0xff, 0xd8, 0xff, 7]).unwrap();
    server.say(&format!("face 7 77 {}", own.display()));

    let core = server.core_with(base, |_| {});
    let mut screen = core.ui();
    screen.expect("locked");
    let mut session = unlock(&core, screen, 0);
    log_in(&mut session);
    wait_chats(&mut session);

    presence(&mut server, &mut session);
    stirs(&mut server, &mut session);
    dress(&mut server, &mut session);
    session.say("motion 9");
    assert_eq!(until(&mut session, "motion "), "motion 9");

    // Фото шпалер ядро не тримає й відкритим, і на диск не кладе: лише віддає вікну.
    assert!(core.memory(CANARY).is_empty());
    let mut screen = lock_online(&core, session);
    core.assert_files_clean();

    // Сервер мовчить, а чат уже вдягнений, і рух — як вибрала людина.
    server.say("mute on");
    screen.say(&format!("unlock {PASSWORD}"));
    let mut session = core.ui();
    // Раніше за екран: інакше він устиг би поїхати в того, хто рух вимкнув.
    assert_eq!(session.expect("motion"), "9");
    session.expect("session");
    session.say(&format!("open {PERSON} 0"));
    let line = until(&mut session, &format!("scene {PERSON} "));
    assert!(line.starts_with(&format!("scene {PERSON} 🎄 ")), "{line}");
    server.say("mute off");
}

/// «У мережі» приходить саме, а видно це лише про тих, хто у вікні.
fn presence(server: &mut Server, session: &mut Stub) {
    server.say(&format!("online {FRIEND} 300"));
    server.say(&format!("online {PERSON} 300"));
    open_chat(session, PERSON, 5);
    let line = until(session, &format!("presence {PERSON} Online"));
    assert!(line.contains("Online("), "{line}");
    server.say(&format!("away {PERSON} 60"));
    until(session, &format!("presence {PERSON} Offline"));
    server.say(&format!("away {PERSON} recently"));
    until(session, &format!("presence {PERSON} Recently"));
    session.say(&format!("open {GROUP} 0"));
    until(session, &format!("crowd {GROUP} 17"));
    // Своє фото — від самого сервера.
    session.say("chats 0 20");
    assert_eq!(until(session, "me "), "me 7 77");
    session.say("face 7");
    session.wait_for(&["face 7 77 "], LIMIT);
}

/// Згадку й реакцію рахує рядок, доки вікно не скаже, що людина їх бачила, — і сервер теж знає.
fn stirs(server: &mut Server, session: &mut Stub) {
    session.say(&format!("open {FRIEND} 0"));
    until(session, &format!("history {FRIEND} "));
    server.said();
    server.say(&format!("mention {GROUP} @perevirka"));
    let said = server.expect(&format!("said {GROUP} "));
    let line = until(session, &format!("stirred {GROUP} "));
    assert_eq!(line, format!("stirred {GROUP} 1 0"));
    session.say(&format!("open {GROUP} 0"));
    until(session, &format!("stirs {said}"));
    session.say(&format!("saw {GROUP} {said}"));
    server.expect(&format!("heard {GROUP} {said}"));

    session.say(&format!("send {PERSON} 0 моє"));
    let sent = server.expect(&format!("sent {PERSON} "));
    let id = sent.split(' ').next().unwrap().to_owned();
    server.say(&format!("react {PERSON} {id} 👍"));
    let line = until(session, &format!("stirred {PERSON} "));
    assert_eq!(line, format!("stirred {PERSON} 0 1"));
}

/// Тему видно до відповіді сервера; відмову сервера — теж.
fn dress(server: &mut Server, session: &mut Stub) {
    session.say(&format!("open {PERSON} 0"));
    until(session, &format!("scene {PERSON} - - false"));
    session.say("outfits");
    let line = until(session, "outfits Here");
    assert!(line.contains("🐥,🎄") && line.contains("+photo"), "{line}");
    let wall = line.split([' ', ',', ':']).find_map(|word| {
        let id = word.parse::<i64>().ok()?;
        (1000..2000).contains(&id).then_some(id)
    });
    let wall = wall.unwrap();
    session.say(&format!("wear {PERSON} 🎄"));
    until(session, &format!("scene {PERSON} 🎄 -"));
    server.expect(&format!("wore {PERSON} 🎄"));

    session.say(&format!("hang {PERSON} {wall} 0"));
    until(session, &format!("scene {PERSON} 🎄 {wall}:0+photo false"));
    server.expect(&format!("hung {PERSON} {wall} false false"));
    session.say(&format!("wall-photo {wall}"));
    let line = until(session, &format!("wall-photo {wall} "));
    assert!(!line.ends_with(" 0"), "{line}");

    // Співрозмовник змінив тему сам, а зняти шпалери сервер не дає: вигляд — той, що в сервера.
    server.say(&format!("worn {PERSON} 🐥"));
    next_message(session);
    until(session, &format!("scene {PERSON} 🐥 {wall}"));
    server.say("refuse hang 400 WALLPAPER_INVALID");
    session.say(&format!("hang {PERSON} 0 0"));
    until(session, &format!("scene {PERSON} 🐥 - "));
    until(session, &format!("scene {PERSON} 🐥 {wall}"));
    session.say(&format!("wear {PERSON} 🎄"));
    until(session, &format!("scene {PERSON} 🎄 {wall}"));
}
