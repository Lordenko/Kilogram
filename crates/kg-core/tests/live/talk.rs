//! Теми, папки, архів, закріплене, чернетки, пересилання й пошук із підставним сервером: зміни
//! йдуть в обидва боки.

use super::chats::{PERSON, Server, log_in, next_message, open_chat};
use super::*;

const CLUB: i64 = -1_000_000_000_050;
const FAR: i64 = -1_000_000_000_060;
const NEWS: i64 = -1_000_000_000_004;
const FRIEND: i64 = 100;

pub fn run(base: &Path) {
    vault_with_duress(base);
    let mut server = Server::start();
    server.say(&format!("forum {CLUB} Гурток"));
    server.say(&format!("topic {CLUB} Книжки"));
    let books = server.expect(&format!("topic {CLUB} "));
    server.say(&format!("stranger {FAR} far_news Далекі вісті"));
    let core = server.core_with(base, |_| {});
    let mut screen = core.ui();
    screen.expect("locked");
    let mut session = unlock(&core, screen, 0);
    log_in(&mut session);
    // Чужого каналу в списку немає, а група з темами — є.
    session.say("chats 0 20");
    while session.wait_for(&["chats "], LIMIT) != "chats 135 20 false" {}

    topics(&mut server, &mut session, &books);
    folders(&mut server, &mut session);
    pins_and_forwards(&mut server, &mut session, &books);
    drafts(&mut server, &mut session, &books);
    search(&mut server, &mut session);
    locking(&mut server, &core, session);
}

/// Рядок, що починається так; проміжні стани пропускаються.
#[track_caller]
pub fn until(session: &mut Stub, start: &str) -> String {
    session.wait_for(&[start], LIMIT)
}

fn topics(server: &mut Server, session: &mut Stub, books: &str) {
    session.say(&format!("topics {CLUB} 0 20"));
    until(session, &format!("topic {books} 0 false false Книжки"));
    until(session, &format!("topics {CLUB} 2 false true"));
    server.say(&format!("talk {CLUB} {books} нова книга"));
    let row = until(session, &format!("topic {books} 1 "));
    assert!(row.ends_with("Книжки | нова книга | "), "{row}");

    session.say(&format!("open-topic {CLUB} {books}"));
    until(session, &format!("opened-topic {CLUB} {books} Книжки"));
    let read = loop {
        let (id, _, _, text) = next_message(session);
        if text == "нова книга" {
            break id;
        }
    };
    session.say(&format!("read {CLUB} {read}"));
    server.expect(&format!("read {CLUB}/{books} {read}"));
    until(session, &format!("topic {books} 0 "));

    // Своє — з оформленням і саме в цю тему.
    session.say(&format!("say-in {CLUB} {books} 0 жирне слово"));
    let (queued, ..) = next_message(session);
    assert!(queued < 0);
    until(session, &format!("marks {queued} [(Bold, 0, 5)]"));
    let formatted = server.expect(&format!("formatted {CLUB} "));
    assert!(formatted.ends_with(" 1"), "{formatted}");
    let (id, was, ..) = next_message(session);
    assert!(id > 0 && was == queued);
    until(session, &format!("in-topic {id} {books}"));
    // Чуже в іншу тему сюди не приходить.
    server.say(&format!("talk {CLUB} 1 не сюди"));
    server.say(&format!("talk {CLUB} {books} сюди"));
    assert_eq!(next_message(session).3, "сюди");
    server.say(&format!("types {CLUB} {books}"));
    until(session, &format!("types {CLUB} {books} Text Оля"));

    session.say(&format!("new-topic {CLUB} 0 Кіно"));
    let made = server.expect(&format!("topic {CLUB} "));
    let film = made.strip_suffix(" Кіно").expect(&made);
    until(session, &format!("topic {film} 0 false false Кіно"));
    session.say(&format!("close-topic {CLUB} {film} on"));
    server.expect(&format!("topic-edited {CLUB} {film} true Кіно"));
    until(session, &format!("topic {film} 0 false true Кіно"));
    session.say(&format!("pin-topic {CLUB} {film} on"));
    server.expect(&format!("topic-pinned {CLUB} {film} true"));
    until(session, &format!("topic {film} 0 true true Кіно"));
    session.say(&format!("delete-topic {CLUB} {film}"));
    server.expect(&format!("topic-gone {CLUB} {film}"));
    until(session, &format!("topics {CLUB} 2 "));
    // Без права сервер відмовляє, і це видно.
    server.say("refuse topic 403 CHAT_ADMIN_REQUIRED");
    session.say(&format!("rename-topic {CLUB} {books} Інше"));
    until(session, &format!("chat-refused {CLUB} Forbidden"));
}

fn folders(server: &mut Server, session: &mut Stub) {
    session.say("folders");
    until(session, "folders ");
    server.say(&format!("folder 2 Робота {PERSON} {CLUB}"));
    until(session, "folder 2 ");
    session.say("view 2 0 20");
    until(session, "chats 2 2 false");
    // Своя — на сервер, а місцева лишається тут.
    session.say(&format!("save-folder 0 server 0 {PERSON},{FRIEND} Рідні"));
    let saved = server.expect("folder ");
    assert_eq!(saved, format!("3 [{PERSON}, {FRIEND}] Рідні"));
    until(session, "folder 3 ");
    server.said();
    session.say(&format!("save-folder 0 local 0 {FRIEND} Тихо"));
    let local = until(session, "folder -1 ");
    assert!(local.ends_with(" Тихо"), "{local}");
    session.say("order-folders -1,0,3,2");
    assert_eq!(server.expect("folder-order "), "[0, 3, 2]");
    assert!(!server.said().iter().any(|line| line.contains("Тихо")));
    session.say("view -1 0 20");
    until(session, "chats 1 1 false");
    session.say("delete-folder 3");
    server.expect("folder-gone 3");

    session.say("view archive 0 20");
    until(session, "chats 0 0 false");
    session.say(&format!("archive {FRIEND} on"));
    server.expect(&format!("moved {FRIEND} 1"));
    until(session, "chats 1 1 false");
    session.say("view main 0 1");
    until(session, "chats 134 1 false");
    session.say(&format!("pin-chat main {PERSON} on"));
    server.expect(&format!("chat-pinned {PERSON} true"));
    until(session, &format!("row {PERSON} "));
}

fn pins_and_forwards(server: &mut Server, session: &mut Stub, books: &str) {
    let ids = open_chat(session, PERSON, 60);
    let (first, second) = (ids[58], ids[59]);
    server.say(&format!("pin {PERSON} {first}"));
    until(session, &format!("pins {PERSON} 0 1 [{first}]"));
    session.say(&format!("pin {PERSON} {second}"));
    server.expect(&format!("pinned {PERSON} {second} true true"));
    until(session, &format!("pins {PERSON} 0 2 "));
    session.say(&format!("unpin-all {PERSON} 0"));
    server.expect(&format!("unpinned {PERSON} 2"));
    until(session, &format!("pins {PERSON} 0 0 []"));

    session.say(&format!("open-topic {CLUB} {books}"));
    until(session, "history ");
    let ids = format!("{first},{second}");
    session.say(&format!("forward {PERSON} {CLUB} {books} {ids}"));
    for id in [first, second] {
        let sent = server.expect(&format!("forwarded {PERSON} {id} "));
        assert!(sent.starts_with(&format!("{CLUB}/{books} ")), "{sent}");
    }
    until(session, "origin ");
    session.say(&format!("forward {PERSON} {CLUB} {books} {first} bare"));
    server.expect(&format!("forwarded {PERSON} {first} "));
}

fn drafts(server: &mut Server, session: &mut Stub, books: &str) {
    session.say(&format!("draft {CLUB} {books} 0 не дописав"));
    server.expect(&format!("draft {CLUB} {books} не дописав"));
    while !until(session, &format!("topic {books} ")).ends_with(" | не дописав") {}
    open_chat(session, PERSON, 60);
    server.say(&format!("drafted {PERSON} 0 з телефону"));
    until(session, &format!("draft {PERSON} 0 0 0 з телефону"));
    session.say(&format!("send {PERSON} 0 з телефону"));
    server.expect(&format!("sent {PERSON} "));
    server.say("notice Слово Telegram");
    until(session, "notice true Слово Telegram");
}

fn search(server: &mut Server, session: &mut Stub) {
    session.say("search 1 0 0 вісті");
    until(
        session,
        &format!("found-chat 1 {FAR} false @far_news Далекі вісті"),
    );
    server.expect("asked names вісті");
    session.say("search 2 0 0 оля");
    until(session, &format!("found-chat 2 {PERSON} true @ Оля"));
    session.say(&format!("search 3 {PERSON} 0 повідомлення 7."));
    let hit = until(session, "found-message 3 ");
    assert!(hit.contains("повідомлення"), "{hit}");
    // Сторінка за сторінкою, доки є.
    session.say(&format!("search 4 {NEWS} 0 повідомлення"));
    until(session, "found 4 true false 0 None");
    until(session, "found 4 false true 120 None");
    session.say("search-more 4");
    until(session, "found 4 false true 120 None");
    session.say("search-more 4");
    until(session, "found 4 false false 120 None");

    // Знайдений канал: видно, але в списку його немає, доки не приєднатись.
    session.say("view all 0 1");
    until(session, "chats 135 1 false");
    session.say(&format!("open {FAR} 0"));
    until(session, &format!("chat {FAR} false "));
    until(session, &format!("can-join {FAR}"));
    let (.., text) = next_message(session);
    assert!(text.starts_with("Далекі вісті"), "{text}");
    session.say(&format!("join {FAR} on"));
    server.expect(&format!("joined {FAR}"));
    until(session, "chats 136 1 false");
    session.say(&format!("join {FAR} off"));
    server.expect(&format!("left {FAR}"));
    until(session, "chats 135 1 false");

    session.say("prefs");
    until(session, "prefs false true false");
    session.say("prefs confirm");
    until(session, "prefs true false false");
}

/// Чернетка й запит пошуку — теж текст: після блокування їх у пам'яті немає.
fn locking(server: &mut Server, core: &Core, mut session: Stub) {
    let long = [CANARY].repeat(3900 / (CANARY.len() + 1)).join(" ");
    let query = [CANARY].repeat(500 / (CANARY.len() + 1)).join(" ");
    session.say(&format!("open {PERSON} 0"));
    until(&mut session, "history ");
    // Історія — з диска, а запит про неї ще в дорозі: без відповіді він не пустив би чернетки. Перша
    // чернетка стає за ним, тож дійшла вона — відповіли й на нього.
    session.say(&format!("draft {PERSON} 0 0 проба"));
    server.expect(&format!("draft {PERSON} 0 проба"));
    server.say("mute on");
    server.said();
    session.say(&format!("draft {PERSON} 0 0 {long}"));
    server.expect(&format!("draft {PERSON} 0 "));
    session.say(&format!("search 5 0 0 {query}"));
    until(&mut session, "found 5 true ");
    assert!(!core.memory(CANARY).is_empty(), "the search sees nothing");
    let screen = lock_online(core, session);
    core.assert_clean("a draft and a query");
    core.assert_files_clean();
    server.say("mute off");
    server.say("drop");

    // Чернетка, про яку сервер не встиг відповісти, доходить після розблокування.
    let mut session = unlock(core, screen, 0);
    session.wait_online();
    server.expect(&format!("draft {PERSON} 0 {CANARY}"));
    session.say("prefs");
    until(&mut session, "prefs true false false");
    session.say(&format!("open {PERSON} 0"));
    until(&mut session, &format!("draft {PERSON} 0 0 1 {CANARY}"));
}
