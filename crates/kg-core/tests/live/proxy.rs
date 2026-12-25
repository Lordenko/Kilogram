//! Вхід і зв'язок через MTProxy (`FEATURES.md` F131): жодного з'єднання повз нього, хоч би що
//! сталося, доки людина його не вимкнула.

use super::chats::{PERSON, Server, next_message, open_chat, type_number, wait_chats};
use super::*;

/// `kilogram-proxy-1`.
const SECRET: &str = "6b696c6f6772616d2d70726f78792d31";
/// `example.org`.
const SITE: &str = "6578616d706c652e6f7267";
const LETTER: &str = "через проксі";

pub fn run(base: &Path) {
    let begin = Instant::now();
    let done = |what: &str| println!("{:>7.2?}  {what}", begin.elapsed());
    let mut server = Server::start();
    let port = server.expect("proxy-port ");
    let core = server.core_with(base, |_| {});
    let mut setup = core.ui();
    setup.expect("setup");
    setup.say(&format!("create 1 {PASSWORD}"));
    let mut session = core.ui_from("hello", CREATION);
    session.expect("session");
    session.wait_for(&["proxy none"], LIMIT);

    session.say("proxy https://example.org/proxy?server=a&port=1&secret=00");
    session.wait_for(&["proxy-refused Link none"], LIMIT);
    server.say("only-proxy");
    let link = |secret: &str| format!("tg://proxy?server=127.0.0.1&port={port}&secret={secret}");
    let on = format!("proxy 127.0.0.1:{port} on");
    let off = format!("proxy 127.0.0.1:{port} off");
    session.say(&format!("proxy {}", link(&format!("ee{SECRET}{SITE}"))));
    session.wait_for(&[&on], LIMIT);
    server.expect("proxy tls dd 2");
    // Номер питали ще до проксі, і той рядок уже минув.
    type_number(&mut session, 0);
    session.wait_for(&["account Перевірка"], LIMIT);
    session.wait_online();
    wait_chats(&mut session);
    done("a login goes through a proxy that looks like a site");

    open_chat(&mut session, PERSON, 20);
    session.say(&format!("send {PERSON} 0 {LETTER}"));
    while next_message(&mut session).2 != "Sent" {}
    server.say(&format!("say {PERSON} {LETTER}"));
    assert_eq!(next_message(&mut session).3, LETTER);
    done("messages go both ways");

    // Інший проксі — інше з'єднання, одразу.
    for (secret, seen) in [
        (SECRET.to_owned(), "proxy plain ee 2"),
        (format!("dd{SECRET}"), "proxy plain dd 2"),
    ] {
        session.link.clear();
        session.say(&format!("proxy {}", link(&secret)));
        session.wait_for(&[&on], LIMIT);
        server.expect(seen);
        session.wait_online();
    }
    // Заблоковане ядро тримається тієї самої дороги, і після обриву теж.
    server.said();
    session.say("lock");
    let mut screen = core.ui();
    screen.expect("locked");
    server.say("drop");
    server.expect("proxy plain dd 2");
    server.say(&format!("say {PERSON} {LETTER}"));
    screen.say(&format!("unlock {PASSWORD}"));
    let mut session = core.ui();
    session.expect("session");
    session.wait_for(&[&on], LIMIT);
    session.wait_online();
    done("the locked core keeps to the proxy");
    drop(core);

    // Записано: свіже ядро прямо не ходить і з самого початку.
    let core = server.core_with(base, |_| {});
    let mut screen = core.ui();
    screen.expect("locked");
    screen.say(&format!("unlock {PASSWORD}"));
    let mut session = core.ui();
    session.expect("session");
    session.wait_for(&[&on], LIMIT);
    session.wait_online();
    // Проксі не знає такого секрету: зв'язку немає, але й прямого немає.
    let wrong = SECRET.replace('6', "7");
    for secret in [wrong.clone(), format!("ee{wrong}{SITE}")] {
        session.say(&format!("proxy {}", link(&secret)));
        session.wait_for(&[&on], LIMIT);
        // Далі стан той самий, і вдруге про нього не кажуть.
        if session.link != "Connecting" {
            session.wait_for(&["link Connecting"], LIMIT);
        }
        server.expect("proxy closed");
        server.expect("proxy closed");
    }
    let said = server.said();
    assert!(!said.iter().any(|line| line == "direct"), "{said:?}");
    done("a proxy that does not answer is no reason to go directly");

    session.link.clear();
    session.say("proxy off");
    session.wait_for(&[&off], LIMIT);
    server.expect("direct");
    session.wait_online();

    // Увімкнути й одразу заблокувати: заблоковане ядро напряму вже не ходить (`AUDIT.md` S172).
    session.say(&format!("proxy {}", link(SECRET)));
    session.say("lock");
    let mut screen = core.ui();
    screen.expect("locked");
    server.expect("proxy plain ee 2");
    // Проксі каже про з'єднання раніше, ніж його прийняв сервер: обрив, сказаний між ними, не
    // дістався б нікому (`AUDIT.md` W201).
    let begin = Instant::now();
    server.said();
    let mut said = Vec::new();
    while !said.iter().any(|line| line == "proxy plain ee 2") {
        assert!(begin.elapsed() < LIMIT, "{said:?}");
        server.say("drop");
        std::thread::sleep(Duration::from_millis(500));
        said.extend(server.said());
    }
    assert!(!said.iter().any(|line| line == "direct"), "{said:?}");
    screen.say(&format!("unlock {PASSWORD}"));
    let mut session = core.ui();
    session.expect("session");
    session.wait_for(&[&on], LIMIT);
    done("a proxy chosen right before the lock is the one the locked core uses");
    session.say("proxy forget");
    session.wait_for(&["proxy none"], LIMIT);
    done("without it the core connects directly");
}
