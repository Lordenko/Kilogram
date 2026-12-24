//! Реакції, опитування, відкладене, реклама, картка чату, боти й посилання з підставним сервером і
//! підставним порталом.
//!
//! Реклама каже, що людина читає, а відкладене — що вона пише: після блокування їх не мусить бути
//! ні в пам'яті ядра, ні на диску.

use kg_platform_linux::dbus::wire::Value;

use super::chats::{GROUP, PERSON, Server, log_in, next_message, open_chat};
use super::fake_portal::{Bus as SessionBus, FakePortal, Script, chosen, handle_of};
use super::talk::until;
use super::*;

const FAR: i64 = -1_000_000_000_060;
const NEWS: i64 = -1_000_000_000_004;
const BOT: i64 = 900;
/// «Знайомий 35»: назва, якою не починається жодна інша.
const LIAR: i64 = 135;
/// Далеко в майбутньому: 01/01/2035.
const DATE: i32 = 2_051_222_400;

pub fn run(base: &Path) {
    vault_with_duress(base);
    let bus = SessionBus::start("live-duty");
    let portal = FakePortal::start(&bus.socket, Script::Predicted);
    let mut server = Server::start();
    server.say(&format!("stranger {FAR} far_news Далекі вісті"));
    server.say(&format!("ad 0 {FAR}"));
    server.say(&format!("ad {NEWS} https://example.org/ Купіть слона"));
    server.say(&format!("bot {BOT} helper_bot Помічник"));
    server.say(&format!("scam {LIAR}"));
    let core = server.core_with(base, |command| {
        command.env("KG_DEV_SESSION_BUS", &bus.socket);
    });
    let mut screen = core.ui();
    screen.expect("locked");
    let mut session = unlock(&core, screen, 0);
    log_in(&mut session);
    session.say("chats 0 20");
    while session.wait_for(&["chats "], LIMIT) != "chats 135 20 false" {}

    reactions(&mut server, &mut session);
    polls(&mut server, &mut session);
    later(&mut server, &mut session);
    guards(&mut server, &mut session);
    ads(&mut server, &portal, &mut session);
    bots(&mut server, &mut session);
    locking(&mut server, &core, session);
}

fn reactions(server: &mut Server, session: &mut Stub) {
    let id = open_chat(session, PERSON, 60)[59];
    server.say(&format!("react {PERSON} {id} 👍"));
    until(session, &format!("reactions {id} 👍1"));
    session.say(&format!("choice {PERSON} {id}"));
    until(session, &format!("choice {PERSON} {id} 1 👍 ❤ 🔥"));
    session.say(&format!("react {PERSON} {id} ❤"));
    server.expect(&format!("reacted {PERSON} {id} ❤"));
    until(session, &format!("reactions {id} 👍1 ❤1+"));
    // Без Premium — одна: нова замінює попередню.
    session.say(&format!("react {PERSON} {id} 👍"));
    until(session, &format!("reactions {id} 👍2+"));
    session.say(&format!("unreact {PERSON} {id} 👍"));
    until(session, &format!("reactions {id} 👍1"));
    session.say(&format!("react {PERSON} {id} 🐳"));
    until(session, &format!("chat-refused {PERSON} Forbidden"));
    session.say(&format!("facts {PERSON} {id}"));
    until(session, &format!("facts {PERSON} {id} "));
}

fn polls(server: &mut Server, session: &mut Stub) {
    server.say(&format!("poll {PERSON} Прийдеш?|так|ні"));
    let (id, ..) = next_message(session);
    let shown = until(session, &format!("poll {id} "));
    assert!(shown.ends_with(" 0 Прийдеш? | так=?, ні=?"), "{shown}");
    session.say(&format!("vote {PERSON} {id} 1"));
    // Номер відповіді UI не вигадує: як її називає сервер, знає лише ядро.
    server.expect(&format!("voted {PERSON} {id} [[2]]"));
    let shown = until(session, &format!("poll {id} "));
    assert!(shown.ends_with(" 1 Прийдеш? | так=0, ні=1+"), "{shown}");
    session.say(&format!("vote {PERSON} {id} "));
    server.expect(&format!("voted {PERSON} {id} []"));
    let shown = until(session, &format!("poll {id} "));
    assert!(shown.ends_with(" 0 Прийдеш? | так=?, ні=?"), "{shown}");

    // Удвох із людиною опитувань сервер не бере: про це ядро каже, не питаючи його.
    session.say(&format!("new-poll {PERSON} 0 0 0 Куди?|гори|море"));
    until(session, "posted 1 Some(Forbidden)");
    open_chat(session, GROUP, 1);
    session.say(&format!("new-poll {GROUP} 0 0 0 Куди?|гори|море"));
    let made = server.expect(&format!("polled {GROUP} "));
    let id = made.strip_suffix(" Куди? 2 None").expect(&made);
    both(session, &format!("poll {id} "), "posted 1 None");
    session.say(&format!("close-poll {GROUP} {id}"));
    server.expect(&format!("closed-poll {GROUP} {id}"));
    let shown = until(session, &format!("poll {id} "));
    assert!(shown.ends_with(" 0 Куди? | гори=0, море=0"), "{shown}");
    open_chat(session, PERSON, 1);
}

/// Дві новини, порядок яких нічого не значить.
fn both(session: &mut Stub, one: &str, other: &str) {
    let first = session.wait_for(&[one, other], LIMIT);
    until(session, if first.starts_with(one) { other } else { one });
}

fn later(server: &mut Server, session: &mut Stub) {
    session.say(&format!("later {PERSON}"));
    until(session, &format!("later {PERSON} false 0"));
    session.say(&format!("postpone {PERSON} 0 {DATE} прийду потім"));
    server.expect(&format!("postponed {PERSON} 1 прийду потім"));
    let shown = format!("later {PERSON} false 1");
    both(session, &shown, "posted 2 None");
    // Набране досі лише в UI: про те, що не пішло, він чує завжди.
    session.say(&format!("postpone 999 0 {DATE} нікому"));
    until(session, "posted 2 Some(Gone)");
    let date = DATE + 60;
    session.say(&format!("move-later {PERSON} 1 {date}"));
    server.expect(&format!("moved-later {PERSON} 1 {date}"));
    until(session, &format!("postponed 1 {date} прийду потім"));
    session.say(&format!("now-later {PERSON} 1"));
    server.expect(&format!("sent {PERSON} "));
    let mut news = [false, false];
    while news != [true, true] {
        let line = session.wait_for(&["message ", "later "], LIMIT);
        news[0] |= line.starts_with("message ") && line.ends_with(" прийду потім");
        news[1] |= line == format!("later {PERSON} false 0");
    }
    session.say(&format!("postpone {PERSON} 0 {DATE} передумаю"));
    until(session, "postponed 2 ");
    session.say(&format!("drop-later {PERSON} 2"));
    server.expect(&format!("dropped-later {PERSON} [2]"));
    until(session, &format!("later {PERSON} false 0"));
    session.say("later 0");
}

/// Захист, прохання його зняти й позначка шахрая.
fn guards(server: &mut Server, session: &mut Stub) {
    let guard = |session: &mut Stub, which: &str| {
        let start = format!("card {PERSON} false 0 None false {which} ");
        until(session, &start)
    };
    session.say(&format!("card {PERSON}"));
    let card = guard(session, "Off false");
    assert!(card.ends_with(&format!(" Про {PERSON}")), "{card}");
    server.say(&format!("shield {PERSON} on"));
    guard(session, "Theirs true");
    // Чужого захисту самі не знімемо: сервер передасть прохання.
    session.say(&format!("protect {PERSON} off"));
    server.expect(&format!("guarded {PERSON} false None"));
    server.say(&format!("shield {PERSON} off"));
    guard(session, "Off false");

    server.say("premium");
    server.say(&format!("say {PERSON} привіт"));
    guard(session, "Off true");
    session.say(&format!("protect {PERSON} on"));
    server.expect(&format!("guarded {PERSON} true None"));
    guard(session, "Mine true");
    server.say(&format!("ask-guard {PERSON}"));
    let request = server.expect(&format!("said {PERSON} "));
    until(session, &format!("message {request} "));
    session.say(&format!("unprotect {PERSON} {request} on"));
    server.expect(&format!("guarded {PERSON} false Some({request})"));
    guard(session, "Off true");

    session.say(&format!("card {LIAR}"));
    until(session, &format!("card {LIAR} false 0 Scam true "));
    // У знайденому позначка — теж: чужий канал людина бачить уперше саме там.
    session.say("search 1 0 0 Знайомий 35");
    until(session, &format!("found-trust 1 {LIAR} Scam"));
    session.say("search-stop");
}

fn ads(server: &mut Server, portal: &FakePortal, session: &mut Stub) {
    session.say(&format!("open {NEWS} 0"));
    server.expect(&format!("asked ads {NEWS}"));
    // Реклама з пошуку, який щойно спинили, ще може дійти: у неї є чат, а в цієї — ні.
    let shown = loop {
        let shown = until(session, "ad ");
        if shown.split(' ').nth(2) == Some("0") {
            break shown;
        }
    };
    let ad = shown.split(' ').nth(1).unwrap().to_owned();
    let whole = "true Спонсор | Купіть слона | Відкрити | ТОВ Приклад";
    assert_eq!(shown, format!("ad {ad} 0 {whole}"));
    until(session, &format!("ads {NEWS} Post 0 1"));
    // Показ — один, хоч UI й сказав про нього двічі.
    session.say(&format!("ad-seen {ad}"));
    session.say(&format!("ad-seen {ad}"));
    server.expect("ad-seen ad1");
    session.say(&format!("ad-click {ad}"));
    server.expect("ad-clicked ad1 false");
    assert!(!server.said().iter().any(|line| line.starts_with("ad-seen")));
    // Чужу адресу спершу показуємо, а відкриває її система.
    until(
        session,
        &format!("led Confirm {ad} 0 0 0 https://example.org/"),
    );
    assert!(portal.calls.try_recv().is_err());
    session.say(&format!("ad-go {ad}"));
    let call = portal.call();
    assert_eq!(call.member(), Some("OpenURI"));
    assert_eq!(call.body[1], Value::Str("https://example.org/".into()));
    portal.emit(chosen(&handle_of(&call), &[]));
    until(session, &format!("led Opened {ad} "));
    // Згода — на один раз.
    session.say(&format!("ad-go {ad}"));
    until(session, &format!("led Confirm {ad} "));
    assert!(portal.calls.try_recv().is_err());

    session.say(&format!("ad-report {ad} "));
    until(
        session,
        &format!("ad-report {ad} Choose Що не так? | Спам, Обман"),
    );
    session.say(&format!("ad-report {ad} 1"));
    server.expect("ad-reported ad1 []");
    server.expect("ad-reported ad1 [8]");
    until(session, &format!("ad-report {ad} Done"));

    // Удруге за п'ять хвилин про рекламу не питаємо, але показуємо.
    session.say(&format!("open {PERSON} 0"));
    until(session, "history ");
    server.said();
    session.say(&format!("open {NEWS} 0"));
    until(session, &format!("ads {NEWS} Post 0 "));
    until(session, "history ");
    assert!(
        !server
            .said()
            .iter()
            .any(|line| line.starts_with("asked ads"))
    );

    session.say("search 1 0 0 вісті");
    let shown = until(session, "ad ");
    assert!(shown.contains(&format!(" {FAR} ")), "{shown}");
    until(session, "ads 0 Search 0 1");
    session.say("search-stop");
}

fn bots(server: &mut Server, session: &mut Stub) {
    session.say(&format!("open {PERSON} 0"));
    until(session, &format!("bar {PERSON} none"));
    server.say(&format!("manage {PERSON} {BOT}"));
    until(session, &format!("bar {PERSON} {BOT} true false Помічник"));
    session.say(&format!("pause {PERSON} on"));
    server.expect(&format!("bot-paused {PERSON} true"));
    until(session, &format!("bar {PERSON} {BOT} true true Помічник"));
    // Посилання керування веде в бота, але сам він нічого не дістане, доки людина не натисне.
    session.say(&format!("manage {PERSON}"));
    until(session, &format!("led Start 0 {BOT} "));
    assert!(!server.said().iter().any(|line| line.starts_with("started")));
    session.say(&format!("start-bot {BOT}"));
    server.expect(&format!("started {BOT} manage"));
    session.say(&format!("unmanage {PERSON}"));
    server.expect(&format!("bot-gone {PERSON}"));
    until(session, &format!("bar {PERSON} none"));

    session.say("find-bot @helper_bot");
    until(session, &format!("found-bot {BOT} true None Помічник"));
    session.say(&format!("connect-bot {BOT} 3 1 1 {PERSON},{LIAR}"));
    server.expect(&format!("bot-connected {BOT} true true"));
    let bot = until(session, &format!("bot {BOT} 3 1 "));
    let people = format!(" [{PERSON}] [{LIAR}] Помічник | Linux | Київ");
    assert!(bot.ends_with(&people), "{bot}");
    session.say(&format!("disconnect-bot {BOT}"));
    server.expect(&format!("bot-connected {BOT} false "));
    until(session, "bots 0 false");
}

/// Реклама й відкладене зникають разом із ключами.
fn locking(server: &mut Server, core: &Core, mut session: Stub) {
    let long = [CANARY].repeat(3900 / (CANARY.len() + 1)).join(" ");
    let chat = NEWS - 100;
    server.say(&format!("stranger {chat} other_news Інші вісті"));
    server.say(&format!("ad {chat} https://example.org/{CANARY} {long}"));
    session.say(&format!("later {PERSON}"));
    for _ in 0..8 {
        session.say(&format!("postpone {PERSON} 0 {DATE} {long}"));
        server.expect(&format!("postponed {PERSON} "));
    }
    until(&mut session, &format!("later {PERSON} false 8"));
    session.say("search 2 0 0 Інші");
    until(&mut session, &format!("found-chat 2 {chat} "));
    session.say(&format!("open {chat} 0"));
    until(&mut session, &format!("ads {chat} Post 0 1"));
    session.say(&format!("later {PERSON}"));
    until(&mut session, &format!("later {PERSON} false 8"));
    assert!(!core.memory(CANARY).is_empty(), "the search sees nothing");
    let screen = lock_online(core, session);
    core.assert_clean("an advert and postponed messages");
    core.assert_files_clean();

    let mut session = unlock(core, screen, 0);
    session.wait_online();
    session.say("prefs");
    until(&mut session, "prefs ");
}
