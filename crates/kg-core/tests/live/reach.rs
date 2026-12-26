//! Боти з кнопками й командами, inline-боти, картки, місця, контакти, коментарі, запрошення,
//! «Збережене» й пошук із підставним сервером і підставним порталом.
//!
//! Бот дістає лише те, на що людина погодилась, тож кожна згода тут ще й перевіряється навпаки:
//! поки її немає, сервер мовчить.

use kg_platform_linux::dbus::wire::Value;

use super::chats::{PERSON, Server, log_in, message, next_message, open_chat};
use super::fake_portal::{Bus as SessionBus, FakePortal, Script, chosen, handle_of};
use super::talk::until;
use super::*;

const NEWS: i64 = -1_000_000_000_004;
const GROUP: i64 = -1_000_000_000_003;
const FAR: i64 = -1_000_000_000_060;
const CLOSED: i64 = -1_000_000_000_061;
const CLUB: i64 = -1_000_000_000_050;
const BOT: i64 = 900;
const FRIEND: i64 = 100;
const STRANGER: i64 = 777;
/// Довше за перерву ядра між двома вікнами браузера.
const REST: Duration = Duration::from_millis(600);

pub fn run(base: &Path) {
    vault_with_duress(base);
    let bus = SessionBus::start("live-reach");
    let portal = FakePortal::start(&bus.socket, Script::Predicted);
    let mut server = Server::start();
    server.say(&format!("bot {BOT} clinic_bot Клініка"));
    server.say(&format!(
        "commands {BOT} start=Почати book=Записатись_до_лікаря"
    ));
    server.say(&format!("inline-bot {BOT} Кого шукаємо?"));
    server.say(&format!("stranger {FAR} far_news Далекі вісті"));
    server.say(&format!("stranger {CLOSED} closed_club Закритий клуб"));
    server.say(&format!("invitation AbCdEf {FAR}"));
    server.say(&format!("invitation Closed {CLOSED} request"));
    server.say(&format!("forum {CLUB} Гурток"));
    let core = server.core_with(base, |command| {
        command.env("KG_DEV_SESSION_BUS", &bus.socket);
    });
    let mut screen = core.ui();
    screen.expect("locked");
    let mut session = unlock(&core, screen, 0);
    log_in(&mut session);
    session.say("chats 0 20");
    while session.wait_for(&["chats "], LIMIT) != "chats 136 20 false" {}

    buttons(&mut server, &portal, &mut session);
    login(&mut server, &portal, &mut session);
    keyboard(&mut server, &mut session);
    inline(&mut server, &mut session);
    cards(&mut server, &portal, &mut session);
    places(&mut server, &portal, base, &mut session);
    contacts(&mut server, &mut session);
    comments(&mut server, &mut session);
    invitations(&mut server, &mut session);
    saved(&mut server, &mut session);
    topics(&mut server, &mut session);
    searching(&mut server, &mut session);
    locking(&mut server, &core, session);
}

/// Нічого з цього сервер не чув.
#[track_caller]
fn unheard(server: &mut Server, starts: &[&str]) {
    let said = server.said();
    let heard = |line: &&String| starts.iter().any(|start| line.starts_with(start));
    assert_eq!(said.iter().find(heard), None);
}

/// Номер щойно сказаного чужого повідомлення.
fn brought(server: &mut Server, chat: i64, line: &str) -> i64 {
    server.say(line);
    server.expect(&format!("said {chat} ")).parse().unwrap()
}

/// Портал просять відкрити саме цю адресу.
fn opened(portal: &FakePortal, url: &str) {
    let call = portal.call();
    assert_eq!(call.member(), Some("OpenURI"));
    assert_eq!(call.body[1], Value::Str(url.into()));
    portal.emit(chosen(&handle_of(&call), &[]));
    // Другого вікна браузера одразу після першого ядро не відкриє (`AUDIT.md` S131).
    std::thread::sleep(REST);
}

fn buttons(server: &mut Server, portal: &FakePortal, session: &mut Stub) {
    session.say(&format!("open {BOT} 0"));
    until(session, &format!("board {BOT} 0 0 0 "));
    until(
        session,
        &format!("commands {BOT} Commands start@clinic_bot book@clinic_bot"),
    );
    let id = brought(server, BOT, &format!("buttons {BOT} Коли прийдете?"));
    let keys = "Записатись:Data,Передати:Data/Сайт:Url,Увійти:Login/Код:Copy,Лікар:Person,\
                Сплатити:Pay";
    until(session, &format!("keys {id} {keys}"));

    session.say(&format!("press {BOT} {id} 0"));
    server.expect(&format!("pressed {BOT} {id} yes"));
    until(session, &format!("pressed {BOT} {id} 0 toast Вас записано"));

    // Хмарний пароль боту не передаємо, а оплати ще не вміємо: сервер про це й не чує.
    session.say(&format!("press {BOT} {id} 1"));
    until(session, &format!("pressed {BOT} {id} 1 later Data"));
    session.say(&format!("press {BOT} {id} 6"));
    until(session, &format!("pressed {BOT} {id} 6 later Pay"));
    session.say(&format!("press {BOT} {id} 4"));
    until(session, &format!("pressed {BOT} {id} 4 copy KG-42"));
    unheard(server, &["pressed "]);

    // Напис на кнопці — не адреса: справжню людина бачить раніше, ніж сайт побачить людину.
    let url = "https://example.org/page";
    session.say(&format!("press {BOT} {id} 2"));
    until(session, &format!("led Confirm 0 0 0 0 {url}"));
    assert!(portal.calls.try_recv().is_err());
    session.say(&format!("press {BOT} {id} 2 sure"));
    opened(portal, url);
    until(session, "led Opened ");

    // Кнопки, якої немає, теж немає.
    session.say(&format!("press {BOT} {id} 40"));
    until(session, &format!("pressed {BOT} {id} 40 failed"));
}

/// Вхід на сайт: доки людина не погодиться, сайт нічого не дізнається.
fn login(server: &mut Server, portal: &FakePortal, session: &mut Stub) {
    let id = brought(server, BOT, &format!("buttons {BOT} Особистий кабінет"));
    until(session, &format!("keys {id} "));
    session.say(&format!("press {BOT} {id} 3"));
    server.expect(&format!("asked login {BOT} 7"));
    until(
        session,
        &format!("pressed {BOT} {id} 3 ask-login example.org true true Клініка"),
    );
    unheard(server, &["entered "]);
    session.say(&format!("press {BOT} {id} 3 sure write"));
    server.expect(&format!("entered {BOT} 7 true false"));
    opened(portal, "https://example.org/in?token=1");
    until(session, &format!("pressed {BOT} {id} 3 done"));
}

/// Клавіатура під полем: слова — звичайним повідомленням, телефон і місце — лише за згодою.
fn keyboard(server: &mut Server, session: &mut Stub) {
    let id = brought(server, BOT, &format!("keyboard {BOT} Оберіть час"));
    let shown = until(session, &format!("board {BOT} 0 {id} "));
    assert!(
        shown.ends_with(" Зранку:Text,Увечері:Text/Мій номер:Phone,Де я:Place,Група:Peer"),
        "{shown}"
    );
    session.say(&format!("press {BOT} {id} 1"));
    let sent = server.expect(&format!("sent {BOT} "));
    assert!(sent.ends_with(" Увечері"), "{sent}");

    // Дати те, про що ще не питали, не можна.
    session.say(&format!("give {BOT} {id} 2 -"));
    until(session, &format!("pressed {BOT} {id} 2 failed"));
    session.say(&format!("press {BOT} {id} 2"));
    until(session, &format!("pressed {BOT} {id} 2 ask-phone Клініка"));
    unheard(server, &["shown "]);
    session.say(&format!("give {BOT} {id} 2 -"));
    server.expect(&format!("shown {BOT} +380000000000"));

    session.say(&format!("press {BOT} {id} 3"));
    until(session, &format!("pressed {BOT} {id} 3 ask-place Клініка"));
    session.say(&format!("give {BOT} {id} 3 49.841952,24.031592"));
    server.expect(&format!("shown {BOT} 49.841952 24.031592"));

    session.say(&format!("press {BOT} {id} 4"));
    until(
        session,
        &format!("pressed {BOT} {id} 4 ask-peer Group Клініка"),
    );
    session.say(&format!("give {BOT} {id} 4 {GROUP}"));
    server.expect(&format!("shared {BOT} 9 [{GROUP}]"));

    let gone = brought(server, BOT, &format!("keyboard-gone {BOT} Чекаємо"));
    let hidden = until(session, &format!("board {BOT} "));
    assert_eq!(hidden, format!("board {BOT} 0 0 0 "));
    until(session, &format!("message {gone} "));
}

/// Запит у полі бачить чужий бот, тож спершу людина дізнається про це.
fn inline(server: &mut Server, session: &mut Stub) {
    open_chat(session, PERSON, 1);
    session.say(&format!("hint-bots 1 {PERSON} 0 cli"));
    until(session, &format!("hints 1 {BOT}:Клініка:clinic_bot"));
    server.said();
    session.say(&format!("inline 1 {PERSON} @clinic_bot терапевт"));
    until(session, "inline 1 Ask 0 ");
    unheard(server, &["asked inline"]);
    session.say("inline-trust 1");
    server.expect(&format!("asked inline {BOT} \"терапевт\" \"\""));
    until(session, "item 0 терапевт 1 | з відповіді бота");
    until(
        session,
        "inline 1 Ready 2 true true clinic_bot | Налаштувати",
    );
    session.say("inline-more 1");
    server.expect(&format!("asked inline {BOT} \"терапевт\" \"more\""));
    until(session, "inline 1 Ready 2 false false clinic_bot | ");
    // Вдруге про того самого бота не питаємо.
    session.say(&format!("inline 2 {PERSON} @clinic_bot хірург"));
    server.expect(&format!("asked inline {BOT} \"хірург\" \"\""));
    until(session, "inline 2 Ready 2 true ");
    session.say(&format!("inline-pick 2 1 {PERSON} 0"));
    let handed = server.expect(&format!("handed {PERSON} "));
    let id = handed.strip_suffix(" Знайдене 2").expect(&handed);
    until(session, &format!("via {id} clinic_bot"));
}

/// Картку дає сервер Telegram: на сам сайт ядро не ходить.
fn cards(server: &mut Server, portal: &FakePortal, session: &mut Stub) {
    let url = "https://example.org/story";
    let id = brought(server, PERSON, &format!("card {PERSON} {url} Історія"));
    let shown = until(session, &format!("card {id} "));
    assert!(
        shown.ends_with(" example.org | Історія | example.org/story"),
        "{shown}"
    );
    session.say(&format!("open-card {PERSON} {id}"));
    until(session, "led ");
    session.say(&format!("open-card {PERSON} {id} sure"));
    opened(portal, url);
}

fn places(server: &mut Server, portal: &FakePortal, base: &Path, session: &mut Stub) {
    let map = base.join("map.jpg");
    let mut bytes = CANARY.repeat(40).into_bytes();
    bytes[..3].copy_from_slice(&[0xff, 0xd8, 0xff]);
    std::fs::write(&map, &bytes).unwrap();
    server.say(&format!("map {}", map.display()));
    let line = format!("place {PERSON} 49.841952 24.031592 Площа Ринок");
    let id = brought(server, PERSON, &line);
    until(
        session,
        &format!("place {id} 49841952 24031592 Площа Ринок"),
    );
    session.say(&format!("show {PERSON} {id}"));
    server.expect("asked map ");
    let shown = until(session, "picture ");
    let whole = format!("picture Message {PERSON} {id} {} ", bytes.len());
    assert!(shown.starts_with(&whole), "{shown}");
    // Карта — чужий сайт: спершу адреса.
    session.say(&format!("open-place {PERSON} {id}"));
    until(
        session,
        "led Confirm 0 0 0 0 https://www.openstreetmap.org/",
    );
    assert!(portal.calls.try_recv().is_err());

    session.say(&format!("say-place 5 {PERSON} 0 50.450001,30.523333"));
    server.expect(&format!("shown {PERSON} 50.450001 30.523333"));
    until(session, "posted 5 None");
    std::fs::remove_file(map).unwrap();
}

fn contacts(server: &mut Server, session: &mut Stub) {
    let line = format!("contact {PERSON} {FRIEND} 380001112233 Марія");
    let id = brought(server, PERSON, &line);
    let shown = until(session, &format!("contact {id} {FRIEND} "));
    // Сервер каже самі цифри, а набрати можна лише з плюсом.
    assert!(shown.ends_with(" Марія | +380001112233"), "{shown}");
    // Людини, якої в Telegram немає, і не додати.
    let line = format!("contact {PERSON} 0 380001112234 Петро");
    let nobody = brought(server, PERSON, &line);
    until(session, &format!("contact {nobody} 0 "));
    server.said();
    session.say(&format!("add-contact {PERSON} {nobody}"));
    until(session, "led Failed ");
    session.say(&format!("add-contact {PERSON} {id}"));
    // Номер власника їй від цього не відкривається.
    server.expect(&format!("befriended {FRIEND} Марія false"));
    // Чий телефон невідомий, того не надіслати.
    session.say(&format!("say-contact 6 {PERSON} 0 {STRANGER}"));
    until(session, "posted 6 Some(");
}

/// Коментарі допису — розмова в групі, якої в списку чатів може й не бути.
fn comments(server: &mut Server, session: &mut Stub) {
    open_chat(session, NEWS, 1);
    let id = brought(
        server,
        NEWS,
        &format!("discussed {NEWS} {GROUP} Що думаєте?"),
    );
    until(session, &format!("commented {id} 1 "));
    session.say(&format!("comments {NEWS} {id}"));
    server.expect(&format!("asked discussion {NEWS} {id}"));
    let led = until(session, &format!("led Chat 0 {GROUP} "));
    let topic = led.split(' ').nth(4).unwrap().to_owned();
    session.say(&format!("open-topic {GROUP} {topic}"));
    until(session, &format!("opened-topic {GROUP} {topic} "));
    let said = loop {
        let (id, _, _, text) = next_message(session);
        if text == "Перший коментар" {
            break id;
        }
    };
    session.say(&format!("say-in {GROUP} {topic} 0 А я проти"));
    loop {
        let (id, was, _, text) = message(&session.wait_for(&["message "], LIMIT));
        if id > said && was < 0 && text == "А я проти" {
            break;
        }
    }
    // Група з коментарями — не форум: тем у неї немає.
    session.say(&format!("topics {GROUP} 0 20"));
    until(session, &format!("chat-refused {GROUP} Gone "));
}

/// Спершу — що це за чат, і лише тоді — вступ.
fn invitations(server: &mut Server, session: &mut Stub) {
    open_chat(session, PERSON, 1);
    let line = format!("linked {PERSON} https://t.me/+AbCdEf сюди");
    server.say(&line);
    let (id, ..) = next_message(session);
    server.said();
    session.say(&format!("link {PERSON} {id} 0 sure"));
    server.expect("asked invitation AbCdEf");
    let shown = until(session, "invite ");
    let number = shown.split(' ').nth(1).unwrap().to_owned();
    assert!(
        shown.ends_with(" Ask false 42 Далекі вісті | Оля"),
        "{shown}"
    );
    unheard(server, &["knocked", "joined"]);
    session.say(&format!("join-invite {number} on"));
    server.expect("knocked AbCdEf");
    server.expect(&format!("joined {FAR}"));
    until(session, &format!("led Chat 0 {FAR} "));

    // Того самого вдруге не питають: ми вже там.
    session.say(&format!("link {PERSON} {id} 0 sure"));
    until(session, &format!("led Chat 0 {FAR} "));

    server.say(&format!(
        "linked {PERSON} https://t.me/joinchat/Closed туди"
    ));
    let (id, ..) = next_message(session);
    session.say(&format!("link {PERSON} {id} 0 sure"));
    let shown = until(session, "invite ");
    assert!(shown.contains(" Ask true 42 Закритий клуб"), "{shown}");
    let number = shown.split(' ').nth(1).unwrap().to_owned();
    session.say(&format!("join-invite {number} on"));
    server.expect("knocked Closed");
    until(session, &format!("invite {number} Requested "));

    server.say(&format!("linked {PERSON} https://t.me/+Gone1 нікуди"));
    let (id, ..) = next_message(session);
    server.say("refuse check 400 INVITE_HASH_EXPIRED");
    session.say(&format!("link {PERSON} {id} 0 sure"));
    let shown = until(session, "invite ");
    assert!(shown.contains(" Expired "), "{shown}");
}

/// Підчати й теги «Збереженого».
fn saved(server: &mut Server, session: &mut Stub) {
    server.say(&format!("keep {PERSON} Адреса кав'ярні"));
    server.say(&format!("keep {NEWS} Стаття про котів"));
    session.say("saved on");
    server.expect("asked saved");
    let shown = loop {
        let shown = until(session, "saved-chat ");
        if shown.ends_with("Стаття про котів") {
            break shown;
        }
    };
    // Теги в кожному переліку стоять після розмов.
    until(session, "saved-tag 🔥0 2 Важливе");
    let mut words = shown.split(' ').skip(1);
    let (topic, from) = (words.next().unwrap().to_owned(), words.next().unwrap());
    assert_eq!(from, NEWS.to_string());
    let me = loop {
        let list = until(session, "saved ");
        let words: Vec<&str> = list.split(' ').collect();
        if words[2] == "false" {
            break words[1].to_owned();
        }
    };
    session.say(&format!("open-topic {me} {topic}"));
    until(session, &format!("opened-topic {me} {topic} "));
    let (id, _, _, text) = next_message(session);
    assert_eq!(text, "Стаття про котів");
    // Старіші — від того самого, від кого й розмова, а не за нашим номером.
    session.say(&format!("older {me} {id}"));
    server.expect(&format!("asked saved {NEWS}"));
    session.say("saved off");
}

/// Порядок закріплених тем і «як один чат».
fn topics(server: &mut Server, session: &mut Stub) {
    for name in ["Книжки", "Фільми"] {
        server.say(&format!("topic {CLUB} {name}"));
    }
    let ids: Vec<i64> = (0..2)
        .map(|_| {
            let said = server.expect(&format!("topic {CLUB} "));
            said.split(' ').next().unwrap().parse().unwrap()
        })
        .collect();
    session.say(&format!("topics {CLUB} 0 20"));
    until(session, &format!("topics {CLUB} 3 false "));
    for id in &ids {
        session.say(&format!("pin-topic {CLUB} {id} on"));
        server.expect(&format!("topic-pinned {CLUB} {id} true"));
        until(session, &format!("topic {id} 0 true "));
    }
    session.say(&format!("order-topics {CLUB} {},{}", ids[0], ids[1]));
    server.expect(&format!("ordered {CLUB} [{}, {}]", ids[0], ids[1]));
    session.say(&format!("flat {CLUB} on"));
    server.expect(&format!("flat {CLUB} true"));
    session.say(&format!("flat {CLUB} off"));
    server.expect(&format!("flat {CLUB} false"));
}

/// За людиною, датою, тегом і серед публічних дописів.
fn searching(server: &mut Server, session: &mut Stub) {
    server.say(&format!("say {GROUP} звіт за #місяць"));
    server.said();
    session.say(&format!("find-by 3 {GROUP} 0 {PERSON} 0 0 - звіт"));
    server.expect(&format!("asked quest {GROUP} {PERSON} 0 0 0 звіт"));
    until(session, "found 3 ");
    session.say(&format!("find-by 4 {GROUP} 0 0 1000 2000 - звіт"));
    let asked = server.expect(&format!("asked quest {GROUP} 0 "));
    assert!(asked.ends_with(" 0 звіт"), "{asked}");
    until(session, "found 4 ");

    // Публічне шукає сервер, і платити за це ядро не погоджується ніколи.
    server.say("stranger -1000000000062 cats_daily Котячий вісник");
    server.say("miss -1000000000062 сьогодні #коти");
    session.say("find-public 5 0 0 0 0 0 - #коти");
    server.expect("asked posts коти false");
    until(session, "found 5 ");
}

/// Натиснуте, набране боту, картки й карти зникають разом із ключами.
fn locking(server: &mut Server, core: &Core, mut session: Stub) {
    let long = [CANARY].repeat(3900 / (CANARY.len() + 1)).join(" ");
    session.say(&format!("open {BOT} 0"));
    until(&mut session, &format!("board {BOT} "));
    for _ in 0..4 {
        let id = brought(server, BOT, &format!("buttons {BOT} {long}"));
        until(&mut session, &format!("keys {id} "));
        let url = format!("https://example.org/{CANARY}");
        let id = brought(server, BOT, &format!("card {BOT} {url} {long}"));
        until(&mut session, &format!("card {id} "));
        let id = brought(server, BOT, &format!("place {BOT} 1.5 2.5 {CANARY}"));
        until(&mut session, &format!("place {id} "));
    }
    session.say(&format!("inline 9 {BOT} @clinic_bot {CANARY}"));
    until(&mut session, "inline 9 Ready ");
    assert!(!core.memory(CANARY).is_empty(), "the search sees nothing");
    let screen = lock_online(core, session);
    core.assert_clean("buttons, cards and places");
    core.assert_files_clean();

    // Після паролю бот і його кнопки на місці.
    let mut session = unlock(core, screen, 0);
    session.wait_online();
    session.say(&format!("open {BOT} 0"));
    until(&mut session, "keys ");
}
