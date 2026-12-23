//! Екран безпеки: паролі відкритого профілю, пристрої акаунта, хмарний пароль.

use super::chats::Server;
use super::*;

const NEW: &str = "KG-SECOND-51ab новий пароль";
const HIDDEN: &str = "KG-HIDDEN-0d77 пароль";
const DURESS: &str = "KG-DURESS-93fe пароль";

pub fn run(base: &Path) {
    let begin = Instant::now();
    let done = |what: &str| println!("{:>7.2?}  {what}", begin.elapsed());
    let mut server = Server::start();
    let core = server.core_with(base, |_| {});
    let mut setup = core.ui();
    setup.expect("setup");
    setup.say(&format!("create 1 {PASSWORD}"));
    let mut session = core.ui_from("hello", CREATION);
    session.expect("session");
    session = passwords(&core, session);
    done("passwords change only with the current one, and none stays in memory");
    session = hidden(&core, session);
    done("a hidden profile refuses like any other");
    chats::log_in(&mut session);
    session = devices(&mut server, &core, session);
    done("sessions, a new login and the cloud password are shown");
    session = privacy(&mut server, session);
    done("privacy changes only what was asked, and exceptions stay");
    limit(&core, session, base);
    done("the limit of failures erases an open profile");
}

/// Відповідь на дію з паролем.
fn answer(session: &mut Stub, ask: &str) -> String {
    session.say(ask);
    session.wait_for(&["done ", "guard-refused "], LIMIT)
}

/// Дія вдалась: каже про це вже свіжий процес, а той, де набирали пароль, убито
/// (`AUDIT.md` S164).
pub fn deed(core: &Core, mut session: Stub, ask: &str, expected: &str) -> Stub {
    session.say(ask);
    let mut fresh = core.ui();
    fresh.expect("session");
    session.assert_dead();
    let answer = fresh.wait_for(&["done ", "guard-refused "], LIMIT);
    assert_eq!(answer, expected, "{ask}");
    fresh
}

/// Розблоковує паролем `password`.
fn enter(core: &Core, mut screen: Stub, password: &str) -> Stub {
    screen.say(&format!("unlock {password}"));
    let mut session = core.ui();
    session.expect("session");
    screen.assert_dead();
    session
}

fn passwords(core: &Core, mut session: Stub) -> Stub {
    for (ask, expected) in [
        (
            format!("change-password wrong password/{NEW}"),
            "guard-refused WrongPassword 0",
        ),
        (
            format!("change-password {PASSWORD}/short"),
            "guard-refused TooShort 0",
        ),
        (
            format!("change-password {PASSWORD}/{PASSWORD}"),
            "guard-refused InUse 0",
        ),
    ] {
        assert_eq!(answer(&mut session, &ask), expected, "{ask}");
    }
    // Набрав і передумав: пароль лишився в тому процесі, тож і його замінюють.
    session = deed(core, session, "left", "guard-refused Closed 0");
    for (ask, expected) in [
        (
            format!("add-duress {PASSWORD}/{DURESS}"),
            "done DuressAdded false",
        ),
        (
            format!("create-hidden {PASSWORD}/{HIDDEN}"),
            "done HiddenCreated false",
        ),
        (
            format!("change-password {PASSWORD}/{NEW}"),
            "done PasswordChanged false",
        ),
    ] {
        session = deed(core, session, &ask, expected);
    }
    // Дію, на яку ще чекають, блокування кидає разом із її паролями: інакше вони лишились би в
    // арені, і ядро взялось би за новий образ.
    session.say(&format!("change-password wrong password/{PASSWORD}"));
    let screen = lock_online(core, session);
    core.assert_clean("after password changes");
    for secret in [NEW, HIDDEN, DURESS] {
        let hits = core.memory(secret);
        assert!(hits.is_empty(), "{secret} is in memory: {hits:?}");
    }
    enter(core, screen, NEW)
}

fn hidden(core: &Core, session: Stub) -> Stub {
    let screen = lock_online(core, session);
    let mut session = enter(core, screen, HIDDEN);
    for (ask, expected) in [
        (
            format!("add-duress {NEW}/{DURESS} 2"),
            "guard-refused WrongPassword 0",
        ),
        (
            format!("add-duress {HIDDEN}/{DURESS} 2"),
            "guard-refused Unavailable 0",
        ),
        (
            format!("remove-duress {HIDDEN}"),
            "guard-refused Unavailable 0",
        ),
    ] {
        assert_eq!(answer(&mut session, &ask), expected, "{ask}");
    }
    let screen = lock(core, session);
    enter(core, screen, NEW)
}

fn devices(server: &mut Server, core: &Core, mut session: Stub) -> Stub {
    // Питає ядро саме: про чужий вхід людина мусить дізнатись, не шукаючи.
    session.wait_for(&["two-factor true true"], LIMIT);
    session.say("devices");
    session.wait_for(&["device 0 true false Пристрій 0"], LIMIT);
    session.wait_for(&["devices 2"], LIMIT);
    server.say("intrude 22");
    session.wait_for(&["device 22 false true"], LIMIT);
    session.say("it-was-me 22");
    assert_eq!(server.expect("confirmed "), "22");
    session.wait_for(&["device 22 false false"], LIMIT);
    session.say("end-device 11");
    assert_eq!(server.expect("ended "), "11");
    session.wait_for(&["devices 2"], LIMIT);

    // Сервер просить не питати про пароль: дії людини на це не чекають (`AUDIT.md` C160).
    server.say("refuse two-factor 420 FLOOD_WAIT_300");
    session.say("devices");
    server.expect("refused two-factor");
    // Оновлення про новий вхід загубилось разом зі зв'язком (`AUDIT.md` S169).
    server.say("intrude 44 quiet");
    server.say("drop");
    session.wait_for(&["link Connecting"], LIMIT);
    session.wait_for(&["device 44 false true"], LIMIT);
    session.say("end-device 44");
    assert_eq!(server.expect("ended "), "44");
    session.wait_for(&["devices 2"], LIMIT);

    server.say("refuse end-others 406 FRESH_RESET_AUTHORISATION_FORBIDDEN");
    session.say("end-others");
    session.wait_for(&["device-refused TooFresh 0"], LIMIT);
    session.say("end-others");
    assert_eq!(server.expect("ended "), "others");
    session.wait_for(&["devices 1"], LIMIT);
    server.say("refuse devices 420 FLOOD_WAIT_2");
    session.say("devices");
    session.wait_for(&["device-refused TooMany 2"], LIMIT);
    session.wait_for(&["devices 1"], LIMIT);

    session.say("remind-later");
    session.wait_for(&["two-factor true false"], LIMIT);
    let screen = lock_online(core, session);
    // Заблоковане ядро про пристрої не питає, а після входу каже про них саме.
    server.say("intrude 33");
    let mut session = enter(core, screen, NEW);
    let mut waits = vec!["two-factor true false", "device 33 false true"];
    while !waits.is_empty() {
        let line = session.wait_for(&waits, LIMIT);
        waits.retain(|word| !line.starts_with(word));
    }
    server.say("guard on");
    session.say("devices");
    session.wait_for(&["two-factor false false"], LIMIT);
    session
}

/// Офіційна приватність: міняється лише те, про що просить людина, а виняток, заданий в іншому
/// застосунку, лишається (`FEATURES.md` F09, F10).
fn privacy(server: &mut Server, mut session: Stub) -> Stub {
    server.say("hide-from 22");
    // Правил ще не бачили: винятку не знаємо, тож і міняти нема чого.
    assert_eq!(
        settle(&mut session, "privacy nobody"),
        "privacy-refused Failed unknown"
    );
    assert_eq!(settle(&mut session, "privacy"), "privacy Everybody except");
    for (ask, expected) in [
        ("privacy contacts", "privacy Contacts except"),
        // Ніхто — то й той, від кого сховались окремо.
        ("privacy nobody", "privacy Nobody"),
        ("privacy everybody", "privacy Everybody except"),
        ("privacy hide-read", "privacy Everybody except hidden"),
        ("privacy show-read", "privacy Everybody except"),
    ] {
        assert_eq!(settle(&mut session, ask), expected, "{ask}");
    }
    server.say("refuse set-privacy 420 FLOOD_WAIT_300");
    for _ in 0..2 {
        let refused = settle(&mut session, "privacy nobody");
        assert_eq!(refused, "privacy-refused TooMany Everybody except");
    }
    // Пауза — лише для того запиту, про який сказав сервер.
    let hidden = settle(&mut session, "privacy hide-read");
    assert_eq!(hidden, "privacy Everybody except hidden");
    session
}

fn settle(session: &mut Stub, ask: &str) -> String {
    session.say(ask);
    session.wait_for(&["privacy ", "privacy-refused "], LIMIT)
}

/// Пароль відкритого профілю теж можна перебирати, і межа діє й тут (`AUDIT.md` S161).
fn limit(core: &Core, mut session: Stub, base: &Path) {
    session.say("erase-after 5");
    session.wait_for(&["erases-after 5"], LIMIT);
    // Послабити межу без пароля не можна, а з ним — так само, як і решту.
    session.say("erase-after 0");
    session.wait_for(&["erases-after 5"], LIMIT);
    session = deed(
        core,
        session,
        &format!("erase-after 10/{NEW}"),
        "done LimitChanged false",
    );
    session.say("erase-after 5");
    session.wait_for(&["erases-after 5"], LIMIT);
    let ask = format!("change-password wrong password/{PASSWORD}");
    let mut wait = String::new();
    for _ in 0..4 {
        let refused = answer(&mut session, &ask);
        wait = refused
            .strip_prefix("guard-refused WrongPassword ")
            .unwrap()
            .to_owned();
    }
    let wait: u64 = wait.parse().unwrap();
    assert!(wait > 0, "the fifth attempt has to wait");
    let early = answer(&mut session, &ask);
    assert!(early.starts_with("guard-refused TooEarly "), "{early}");
    std::thread::sleep(Duration::from_millis(wait + 500));
    session.say(&ask);
    core.ui().expect("setup");
    session.assert_dead();
    assert_eq!(files(base), [".lock"], "the limit left files");
}
