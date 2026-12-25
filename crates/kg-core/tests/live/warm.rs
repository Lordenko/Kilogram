//! Повернення після пароля: та сама розмова на тому самому місці. Про секретний чат і про паніку на
//! диску не лишається нічого.

use super::chats::{PERSON, Server, log_in, message, open_chat, wait_chats};
use super::*;

pub fn run(base: &Path) {
    let begin = Instant::now();
    let done = |what: &str| println!("{:>7.2?}  {what}", begin.elapsed());
    vault_with_duress(base);
    let mut server = Server::start();
    let core = server.core_with(base, |_| {});
    let mut screen = core.ui();
    screen.expect("locked");
    let mut session = unlock(&core, screen, 0);
    log_in(&mut session);
    wait_chats(&mut session);

    let ids = open_chat(&mut session, PERSON, 60);
    let place = ids[ids.len() - 40];
    // Про розмову, якої не відкривали, UI сказати не може.
    session.say("stand 6 3 0");
    session.say(&format!("stand {PERSON} {place} -7"));
    let mut session = again(&core, session);
    assert_eq!(resumed(&mut session), Some(PERSON));
    session.say("open 6 0");
    let word = session.wait_for(&["stood 6 ", "chat-refused 6 "], LIMIT);
    assert!(word.starts_with("chat-refused"), "{word}");
    assert_eq!(comes_back(&mut session), format!("{place} -7"));
    done("the chat opens by itself, in the same place");

    // Розмову закрито: далі — список, а місце в ній лишилось.
    session.say("close-chat");
    // Закритому чатові UI ще тримає копію: стерте мусить зникнути й з неї.
    let last = *ids.last().unwrap();
    server.say(&format!("remove {PERSON} {last}"));
    let gone = session.wait_for(&["gone "], LIMIT);
    assert_eq!(gone, format!("gone {PERSON} [{last}]"));
    server.say(&format!("edit {PERSON} {place} інше"));
    let word = session.wait_for(&["forget ", "message "], LIMIT);
    assert_eq!(word, format!("forget {PERSON} 0"));
    let mut session = again(&core, session);
    assert!(resumed(&mut session).is_none());
    assert_eq!(comes_back(&mut session), format!("{place} -7"));
    done("a closed chat stays closed, and what is erased leaves it");

    // Паніка місць не записує: лишається те, що було.
    session.say(&format!("stand {PERSON} {} 5", place + 1));
    session.say("note written");
    session.wait_for(&["note written"], LIMIT);
    assert_eq!(panic_command(base, "--panic"), (Some(0), String::new()));
    let mut screen = core.ui();
    screen.expect("locked");
    session.assert_dead();
    let mut session = unlock(&core, screen, 0);
    assert!(resumed(&mut session).is_none());
    assert_eq!(comes_back(&mut session), format!("{place} -7"));
    done("panic writes no place");

    session.wait_online();
    session.say(&format!("secret {PERSON}"));
    let ready = session.wait_for(&["secret-ready ", "chat-refused"], LIMIT);
    let chat = ready.strip_prefix(&format!("secret-ready {PERSON} "));
    let secret: i64 = chat.expect(&ready).parse().unwrap();
    session.say(&format!("open {secret} 0"));
    session.wait_for(&[&format!("secret {secret} Open")], LIMIT);
    session.say(&format!("stand {secret} 1 9"));
    session.say(&format!("open {PERSON} 0"));
    session.say(&format!("open {secret} 0"));
    // У пам'яті ядра місце є — лише до блокування.
    assert_eq!(stood(&mut session, secret).as_deref(), Some("1 9"));
    let mut session = again(&core, session);
    assert!(resumed(&mut session).is_none());
    session.say(&format!("open {secret} 0"));
    assert!(stood(&mut session, secret).is_none());
    done("a secret chat is forgotten with the lock");

    // На кінці — теж місце: тоді чат відкривається, як завжди.
    session.say(&format!("open {PERSON} 0"));
    session.say(&format!("stand {PERSON} 0 0"));
    let mut session = again(&core, session);
    assert_eq!(resumed(&mut session), Some(PERSON));
    session.say(&format!("open {PERSON} 0"));
    assert!(stood(&mut session, PERSON).is_none());
    done("the end of a chat needs no place");
}

fn again(core: &Core, session: Stub) -> Stub {
    let screen = lock_online(core, session);
    unlock(core, screen, 0)
}

/// Яку розмову ядро велить відкрити свіжому вікну. Нотатка — останнє, що воно каже, вітаючись.
fn resumed(session: &mut Stub) -> Option<i64> {
    let line = session.wait_for(&["resume ", "note"], LIMIT);
    let room = line.strip_prefix("resume ")?;
    let chat = room.strip_suffix(" 0").expect(&line);
    Some(chat.parse().unwrap())
}

/// Місце, яке ядро назвало раніше за історію щойно відкритого чату.
fn stood(session: &mut Stub, chat: i64) -> Option<String> {
    let place = format!("stood {chat} 0 ");
    let line = session.wait_for(&[&place, &format!("history {chat} Opened")], LIMIT);
    line.strip_prefix(&place).map(str::to_owned)
}

/// Відкриває чат там, де людина спинилась: місце мусить бути й у самій історії.
fn comes_back(session: &mut Stub) -> String {
    session.say(&format!("open {PERSON} 0"));
    let place = stood(session, PERSON).expect("the place is lost");
    let id: i64 = place.split(' ').next().unwrap().parse().unwrap();
    while message(&session.wait_for(&["message "], LIMIT)).0 != id {}
    session.wait_for(&[&format!("history {PERSON} Opened")], LIMIT);
    place
}
