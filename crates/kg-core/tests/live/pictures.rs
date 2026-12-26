//! Скільки коштує показати вже забрані фото: час від прохання до останнього байта в UI і скільки
//! при цьому записано на диск (`AUDIT.md` D260), і чи справді вимикається автозавантаження (F450).

use super::chats::{GROUP, PERSON, Server, next_message, open_chat, wait_chats};
use super::*;

/// Стільки фото вміщає екран.
const SCREEN: usize = 10;
const ROUNDS: usize = 20;

/// Скільки разів процес писав і скільки байтів дійшло до диска.
fn written(core: &Core) -> (u64, u64) {
    let io = std::fs::read_to_string(format!("/proc/{}/io", core.pid())).unwrap();
    let field = |name: &str| {
        let line = io.lines().find_map(|line| line.strip_prefix(name)).unwrap();
        line.trim().parse::<u64>().unwrap()
    };
    (field("syscw:"), field("write_bytes:"))
}

/// Записане, коли копії щойно забраного вже лягли: скільки це триває, залежить від машини.
fn written_at_rest(core: &Core) -> (u64, u64) {
    let begin = Instant::now();
    let mut before = written(core);
    loop {
        std::thread::sleep(Duration::from_secs(1));
        let now = written(core);
        if now.1 == before.1 {
            return now;
        }
        assert!(begin.elapsed() < LIMIT, "it never stops writing");
        before = now;
    }
}

fn show_all(session: &mut Stub, ids: &[i64]) -> Duration {
    let begin = Instant::now();
    for id in ids {
        session.say(&format!("show {PERSON} {id}"));
    }
    for _ in ids {
        let line = session.wait_for(&["picture ", "no-picture "], LIMIT);
        assert!(line.starts_with("picture "), "{line}");
    }
    begin.elapsed()
}

pub fn run(base: &Path) {
    vault_with_duress(base);
    let mut server = Server::start();
    let core = server.core_with(base, |_| {});
    let mut screen = core.ui();
    screen.expect("locked");
    let mut session = unlock(&core, screen, 0);
    session.wait_for(&["login phone"], LIMIT);
    session.say("phone +380 00 000 00 00");
    session.wait_for(&["login code"], LIMIT);
    session.say("code 12345");
    session.wait_for(&["account"], LIMIT);
    wait_chats(&mut session);
    open_chat(&mut session, PERSON, 60);

    // Стільки важить фото 2560×1920 з телефона і стільки — менше, яке з нього робить сервер.
    let path = base.join("photo.jpg");
    for (path, len) in [(path.clone(), 600_000), (base.join("photo.jpg.x"), 120_000)] {
        let mut bytes = vec![0x5a; len];
        bytes[..3].copy_from_slice(&[0xff, 0xd8, 0xff]);
        std::fs::write(path, bytes).unwrap();
    }
    let mut ids = Vec::new();
    for _ in 0..SCREEN {
        server.say(&format!("photo {PERSON} 2 2560x1920 {}", path.display()));
        ids.push(next_message(&mut session).0);
    }
    let first = show_all(&mut session, &ids);
    let gave = |server: &mut Server| {
        let said = server.said();
        said.iter().filter(|line| line.starts_with("gave")).count()
    };
    // Менше — одним шматком, і найбільшого сервера не просили.
    assert_eq!(gave(&mut server), SCREEN);
    let before = written_at_rest(&core);
    let mut times: Vec<_> = (0..ROUNDS).map(|_| show_all(&mut session, &ids)).collect();
    std::thread::sleep(Duration::from_millis(500));
    let after = written(&core);
    times.sort_unstable();
    let (median, p95) = (times[ROUNDS / 2], times[ROUNDS * 95 / 100]);
    let shown = (ROUNDS * SCREEN) as f64;
    let bytes = after.1 - before.1;
    println!(
        "{SCREEN} фото: із сервера {first:?}; забраних: медіана {median:?}, p95 {p95:?}; записів на показ {:.1}, байтів на диск {bytes}",
        (after.0 - before.0) as f64 / shown,
    );
    assert_eq!(bytes, 0, "looking at pictures has written to the disk");
    assert_eq!(gave(&mut server), 0, "they were downloaded again");
    assert!(p95 < Duration::from_millis(300), "{p95:?}");

    off(&mut server, &mut session, &path);
    rules(&mut server, &core, session, &path);
}

/// F450: без автозавантаження сервер не бачить жодного прохання, доки людина не натисне.
fn off(server: &mut Server, session: &mut Stub, path: &Path) {
    session.say("autoload off");
    session.wait_for(&["autoload false"], LIMIT);
    server.say(&format!("photo {PERSON} 2 2560x1920 {}", path.display()));
    let id = next_message(session).0;
    server.said();
    for how in ["", " ahead"] {
        session.say(&format!("show {PERSON} {id}{how}"));
        session.wait_for(&[&format!("no-picture Message {PERSON} {id} Off")], LIMIT);
    }
    std::thread::sleep(Duration::from_millis(300));
    let asked = server.said();
    assert!(
        !asked.iter().any(|line| line.starts_with("gave")),
        "{asked:?}"
    );
    session.say(&format!("show {PERSON} {id} tap"));
    session.wait_for(&[&format!("picture Message {PERSON} {id} 120000")], LIMIT);
    // На весь екран — уже найбільше, і воно в чаті меншого не заступає.
    session.say(&format!("show {PERSON} {id} full"));
    session.wait_for(&[&format!("no-picture Full {PERSON} {id} Off")], LIMIT);
    session.say("autoload on");
    session.wait_for(&["autoload true"], LIMIT);
    session.say(&format!("show {PERSON} {id} full"));
    session.wait_for(&[&format!("picture Full {PERSON} {id} 600000")], LIMIT);
}

/// F390: у чатах із людьми — нічого без натиску, у групах — як і було. Правило переживає блокування,
/// а загальний вимикач сильніший за нього.
fn rules(server: &mut Server, core: &Core, mut session: Stub, path: &Path) {
    let session_of = |session: &mut Stub, chat: i64, server: &mut Server| {
        open_chat(session, chat, 60);
        server.say(&format!("photo {chat} 2 2560x1920 {}", path.display()));
        next_message(session).0
    };
    let refused = |session: &mut Stub, chat: i64, id: i64| {
        session.say(&format!("show {chat} {id}"));
        session.wait_for(&[&format!("no-picture Message {chat} {id} Off")], LIMIT);
    };
    session.say("loads nothing any 1");
    let kept = "loads Nothing Any Mib1";
    session.wait_for(&[kept], LIMIT);
    let id = session_of(&mut session, PERSON, server);
    refused(&mut session, PERSON, id);
    let there = session_of(&mut session, GROUP, server);
    session.say(&format!("show {GROUP} {there}"));
    session.wait_for(&[&format!("picture Message {GROUP} {there} ")], LIMIT);

    let screen = lock_online(core, session);
    let mut session = unlock(core, screen, 0);
    session.wait_for(&[kept], LIMIT);
    open_chat(&mut session, PERSON, 60);
    refused(&mut session, PERSON, id);
    let next = session_of(&mut session, GROUP, server);
    session.say("autoload off");
    session.wait_for(&["autoload false"], LIMIT);
    refused(&mut session, GROUP, next);
    session.say(&format!("show {PERSON} {id} tap"));
    session.wait_for(&[&format!("picture Message {PERSON} {id} ")], LIMIT);
}
