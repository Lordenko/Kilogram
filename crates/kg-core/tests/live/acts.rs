//! Дії над повідомленнями й чатами з підставним сервером: цитата фрагмента, пересилання в кілька
//! чатів, звук, прочитане, переходи, хто прочитав, скарга, очищення й видалення.

use super::chats::{GROUP, PERSON, Server, log_in, message, next_message, open_chat, wait_chats};
use super::talk::until;
use super::*;

const FAMILY: i64 = -6;
const NEWS: i64 = -1_000_000_000_004;
const FRIEND: i64 = 100;
const OTHER: i64 = 101;
const FAR: i64 = -1_000_000_000_060;

pub fn run(base: &Path) {
    vault_with_duress(base);
    let mut server = Server::start();
    server.say(&format!("stranger {FAR} far_news Далекі вісті"));
    let core = server.core_with(base, |_| {});
    let mut screen = core.ui();
    screen.expect("locked");
    let mut session = unlock(&core, screen, 0);
    log_in(&mut session);
    wait_chats(&mut session);

    quoting(&mut server, &mut session);
    spreading(&mut server, &mut session);
    quieting(&mut server, &mut session);
    jumping(&mut server, &mut session);
    peeking(&mut server, &mut session);
    telling(&mut server, &mut session);
    inviting(&mut server, &mut session);
    leaving(&mut server, &mut session);

    // Фрагмент і скопійоване не лишаються в заблокованому ядрі.
    server.say(&format!("say {PERSON} {CANARY}"));
    let screen = lock_online(&core, session);
    core.assert_clean("the actions of a locked core");
    core.assert_files_clean();
    drop(screen);
}

/// Чуже повідомлення з таким текстом: його номер.
fn heard(server: &mut Server, session: &mut Stub, chat: i64, text: &str) -> i64 {
    server.say(&format!("say {chat} {text}"));
    loop {
        let (id, _, _, said) = next_message(session);
        if said == text {
            return id;
        }
    }
}

/// Номер щойно надісланого: спершу воно в черзі, а тоді — справжнє.
fn sent(session: &mut Stub, text: &str) -> i64 {
    loop {
        let (id, was, _, said) = message(&session.wait_for(&["message "], LIMIT));
        if id > 0 && was < 0 && said == text {
            return id;
        }
    }
}

/// Відповідь на фрагмент: ядро бере його зі своєї бази, а UI називає лише місце.
fn quoting(server: &mut Server, session: &mut Stub) {
    open_chat(session, PERSON, 60);
    let id = heard(server, session, PERSON, "зустріч о 🕔 п'ятій біля парку");
    // 🕔 — дві одиниці UTF-16.
    session.say(&format!("say-in {PERSON} 0 {id}:13+7 буду"));
    let quoted = server.expect("quoted ");
    assert_eq!(quoted, format!("{PERSON} {id} 13 п'ятій"));
    let own = sent(session, "буду");
    until(session, &format!("replies {own} {id} п'ятій"));

    // Місця, якого в тексті немає, сервер не побачить.
    session.say(&format!("say-in {PERSON} 0 {id}:200+5 не піде"));
    until(session, &format!("chat-refused {PERSON} Gone"));
    assert!(!server.said().iter().any(|line| line.contains("не піде")));
}

/// Десять повідомлень — у два чати одним проханням.
fn spreading(server: &mut Server, session: &mut Stub) {
    let ids = open_chat(session, PERSON, 60);
    let ten: Vec<i64> = ids[ids.len() - 10..].to_vec();
    let list = ten.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
    server.said();
    session.say(&format!("spread {PERSON} {FAMILY},{FRIEND} {list}"));
    for to in [FAMILY, FRIEND] {
        for id in &ten {
            server.expect(&format!("forwarded {PERSON} {id} {to}/0 "));
        }
    }
    // Доки сервер не відповів, номери пересланого від'ємні: видалити тоді означало б не надсилати.
    let own = loop {
        let all = open_chat(session, FRIEND, 10);
        let own = all[all.len() - 10..].to_vec();
        if own.iter().all(|id| *id > 0) {
            break own;
        }
        session.say("close-chat");
    };
    let own = own.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
    // Видалити одразу всі десять — теж одним проханням.
    session.say(&format!("delete-many {FRIEND} me {own}"));
    server.expect(&format!("deleted {FRIEND} "));
    let gone = until(session, &format!("gone {FRIEND} "));
    assert_eq!(gone.matches(',').count(), 9, "{gone}");
    // Удруге видаляти вже нічого, і мовчати про це ядро не мусить.
    session.say(&format!("delete-many {FRIEND} me {own}"));
    until(session, &format!("chat-refused {FRIEND} Gone"));
}

/// Звук, позначка й автовидалення.
fn quieting(server: &mut Server, session: &mut Stub) {
    session.say(&format!("mute {} {FRIEND},{OTHER}", i32::MAX));
    server.expect(&format!("muted {FRIEND} {}", i32::MAX));
    server.expect(&format!("muted {OTHER} {}", i32::MAX));
    session.say(&format!("mute 0 {OTHER}"));
    server.expect(&format!("muted {OTHER} 0"));

    session.say(&format!("mark unread {FRIEND}"));
    server.expect(&format!("marked {FRIEND} true"));
    session.say(&format!("mark read {FRIEND}"));
    server.expect(&format!("marked {FRIEND} false"));

    session.say(&format!("lives {FRIEND} 86400"));
    server.expect(&format!("lives {FRIEND} 86400"));

    server.say("refuse mute 400 PEER_ID_INVALID");
    session.say(&format!("mute 0 {FRIEND}"));
    until(session, &format!("chat-refused {FRIEND} "));
}

/// Згадка, дата й початок чату.
fn jumping(server: &mut Server, session: &mut Stub) {
    server.say(&format!("mention {GROUP} агов, ти де"));
    let asked = server.expect(&format!("said {GROUP} "));
    // Місце ядро каже лише про відкритий чат.
    let _ = open_chat(session, GROUP, 3);
    session.say(&format!("seek {GROUP} 0 mention"));
    until(session, &format!("place {GROUP} 0 {asked}"));
    session.say(&format!("saw {GROUP} {asked}"));
    server.expect(&format!("heard {GROUP} {asked}"));

    let _ = open_chat(session, PERSON, 1);
    session.say(&format!("seek {PERSON} 0 start"));
    until(session, &format!("place {PERSON} 0 "));
    session.say(&format!("seek {PERSON} 0 1"));
    until(session, &format!("place {PERSON} 0 "));
}

/// Переглянуте без прочитання так і лишається непрочитаним.
fn peeking(server: &mut Server, session: &mut Stub) {
    server.say(&format!("say {OTHER} побач, та не кажи"));
    let id = server.expect(&format!("said {OTHER} "));
    session.say(&format!("peek {OTHER} 0"));
    until(session, &format!("chat {OTHER} "));
    server.said();
    session.say(&format!("read {OTHER} {id}"));
    // Наступне прохання сервер чує вже після місця, де було б «прочитано».
    session.say(&format!("mark unread {OTHER}"));
    server.expect(&format!("marked {OTHER} true"));
    let said = server.said();
    let read = format!("read {OTHER}");
    assert!(!said.iter().any(|line| line.starts_with(&read)), "{said:?}");
}

/// Хто прочитав, посилання й скарга.
fn telling(server: &mut Server, session: &mut Stub) {
    let _ = open_chat(session, FAMILY, 20);
    session.say(&format!("send {FAMILY} 0 хто бачив"));
    let id = sent(session, "хто бачив");
    server.say(&format!("react {FAMILY} {id} 🔥"));
    // Про тих, хто відреагував, ядро питає, лише коли саме вже чуло про реакцію (`AUDIT.md` D226).
    until(session, &format!("reactions {id} 🔥1"));
    session.say(&format!("who {FAMILY} {id}"));
    let who = until(session, &format!("who {FAMILY} {id} false true "));
    assert!(who.contains("Оля+"), "{who}");

    // Скаржитись можна лише на те, що ядро має в себе.
    let shown = open_chat(session, GROUP, 1)[0];
    session.say(&format!("report {GROUP} - {shown}"));
    until(session, &format!("reported {GROUP} Choose Спам, Інше"));
    session.say(&format!("report {GROUP} 1 {shown}"));
    until(session, &format!("reported {GROUP} MustExplain"));
    session.say(&format!("report {GROUP} 0 {shown} ображає"));
    until(session, &format!("reported {GROUP} Done"));

    session.say(&format!("open {NEWS} 0"));
    let (post, ..) = next_message(session);
    session.say(&format!("message-link {NEWS} {post}"));
    let link = until(session, &format!("link-to {NEWS} {post} "));
    assert!(link.contains("https://t.me/c/4/"), "{link}");
}

/// Папка за посиланням: своє запрошення й чуже.
fn inviting(server: &mut Server, session: &mut Stub) {
    let _ = open_chat(session, PERSON, 1);
    server.say(&format!(
        "linked {PERSON} https://t.me/addlist/friends папка друзям"
    ));
    let id = server.expect(&format!("said {PERSON} "));
    until(session, &format!("message {id} "));
    session.say(&format!("link {PERSON} {id} 0"));
    server.expect("asked invite friends");
    until(session, &format!("invited false [({FAR}, false)] Друзям"));
    session.say(&format!("take-invite {FAR}"));
    server.expect(&format!("accepted friends [{FAR}]"));
}

/// Очищення, вихід і видалення.
fn leaving(server: &mut Server, session: &mut Stub) {
    let _ = open_chat(session, FRIEND, 1);
    session.say(&format!("clear me {FRIEND}"));
    server.expect(&format!("cleared {FRIEND} false"));
    // Ядро перепитує про чат, і з міткою «історію очищено» він лишається в списку.
    server.expect(&format!("asked peek [{FRIEND}]"));
    session.say(&format!("drop both {OTHER}"));
    server.expect(&format!("dropped {OTHER} true"));
    session.say(&format!("drop me {FAMILY}"));
    server.expect(&format!("quit {FAMILY} true"));
    // Видалений і покинутий зникають зі списку.
    session.say("chats 0 200");
    loop {
        let mut rows = Vec::new();
        let line = loop {
            let line = session.wait_for(&["row ", "chats "], LIMIT);
            if line.starts_with("chats ") {
                break line;
            }
            rows.push(line);
        };
        let left = |chat: i64| {
            rows.iter()
                .any(|row| row.starts_with(&format!("row {chat} ")))
        };
        if !left(OTHER) && !left(FAMILY) {
            assert!(left(FRIEND), "очищений чат зник зі списку");
            break;
        }
        assert!(line.starts_with("chats "));
    }
}
