//! Стікери, GIF і власні емодзі з панелі, спойлер і надсилання без звуку — з підставним сервером і
//! підставним порталом.
//!
//! Що людина шукає й чим користується, не мусить лишатись після блокування ні в пам'яті ядра, ні
//! на диску; панель не питає сервер, доки її не відкрили.

use super::chats::{PERSON, Server, log_in, message, next_message, open_chat, wait_chats};
use super::fake_portal::{Bus as SessionBus, FakePortal, Script, chosen, handle_of};
use super::talk::until;
use super::*;

/// Набір, який людина має, набір, якого не має, і набір емодзі.
const CATS: i64 = 70;
const DOGS: i64 = 71;
const FACES: i64 = 72;

struct World {
    server: Server,
    base: PathBuf,
}

/// Те, чого в тексті бути не може: справжні байти тут не розбирає ніхто.
fn image(seed: u8, len: usize) -> Vec<u8> {
    let mut bytes: Vec<u8> = (0..len).map(|n| (n % 251) as u8 ^ seed).collect();
    bytes[..4].copy_from_slice(b"RIFF");
    bytes
}

impl World {
    fn write(&self, name: &str, bytes: &[u8]) -> String {
        let path = self.base.join(name);
        std::fs::write(&path, bytes).unwrap();
        path.to_str().unwrap().to_owned()
    }

    /// Новий документ на сервері; повертає його номер.
    fn doc(&mut self, set: i64, what: &str, seed: u8) -> i64 {
        let path = self.write(&format!("doc{seed}"), &image(seed, 5000));
        self.server.say(&format!("doc {set} 2 {what} {path}"));
        let said = self.server.expect(&format!("doc {set} "));
        said.parse().unwrap()
    }

    /// Чи питали сервер про щось, що починається так.
    fn heard(&mut self, start: &str) -> bool {
        let said = self.server.said();
        said.iter().any(|line| line.starts_with(start))
    }
}

/// Документи наступної порції для місця `place`.
fn docs(session: &mut Stub, place: &str) -> Vec<i64> {
    let mut docs = Vec::new();
    loop {
        let line = session.wait_for(&["doc ", "docs ", "panel-failed "], LIMIT);
        if let Some(doc) = line.strip_prefix("doc ") {
            docs.push(doc.split(' ').next().unwrap().parse().unwrap());
        } else if line.starts_with(&format!("docs {place} ")) {
            return docs;
        } else {
            assert!(line.starts_with("docs "), "{line}");
            docs.clear();
        }
    }
}

/// Документ, якого ядро не приймало, стає повідомленням лише разом із відповіддю сервера.
fn delivered(session: &mut Stub) -> i64 {
    loop {
        let (id, ..) = next_message(session);
        if id > 0 {
            return id;
        }
    }
}

pub fn run(base: &Path) {
    vault_with_duress(base);
    let bus = SessionBus::start("live-stock");
    let portal = FakePortal::start(&bus.socket, Script::Predicted);
    let mut world = World {
        server: Server::start(),
        base: base.to_owned(),
    };
    for line in [
        "stranger 901 gif GIF",
        &format!("set {CATS} stickers added Котики"),
        &format!("set {DOGS} stickers new Песики"),
        &format!("set {FACES} emoji added Мордочки"),
    ] {
        world.server.say(line);
    }
    let cats = [1, 2].map(|seed| world.doc(CATS, "image/webp 512x512", seed));
    let dog = world.doc(DOGS, "image/webp 512x512", 3);
    let face = world.doc(FACES, "image/webp 100x100", 4);
    let gifs = [5, 6, 7].map(|seed| world.doc(0, "video/mp4 gif:320x240:2", seed));
    world.server.say(&format!("kept faved {}", cats[1]));

    let core = world.server.core_with(base, |command| {
        command.env("KG_DEV_SESSION_BUS", &bus.socket);
    });
    let mut screen = core.ui();
    screen.expect("locked");
    let mut session = unlock(&core, screen, 0);
    log_in(&mut session);
    wait_chats(&mut session);
    open_chat(&mut session, PERSON, 60);

    stickers(&mut world, &mut session, &cats);
    found(&mut world, &mut session, &gifs, dog);
    emoji(&mut world, &mut session, face);
    kept(&mut world, &mut session, &cats);
    off(&mut world, &mut session, dog);
    looks(&mut world, &portal, &mut session);
    locking(&mut world, &core, session);
}

fn stickers(world: &mut World, session: &mut Stub, cats: &[i64; 2]) {
    assert!(!world.heard("asked sets"), "nobody has opened the panel");
    session.say("panel stickers");
    let set = until(session, &format!("set {CATS} "));
    assert!(
        set.starts_with(&format!("set {CATS} 2 true false ")),
        "{set}"
    );
    until(session, "sets Stickers false 1");
    // Набір без обкладинки взято сам: смузі наборів треба картинка. Улюблені сервер каже іншою
    // відповіддю, і котра прийде першою, невідомо.
    let cover = format!("set {CATS} 2 true false {} Котики", cats[0]);
    let faved = format!("doc {} ", cats[1]);
    let mut wanted = vec![cover.as_str(), &faved];
    while !wanted.is_empty() {
        let line = session.wait_for(&wanted, LIMIT);
        wanted.retain(|start| !line.starts_with(start));
    }
    until(session, "docs Faved ");
    session.say(&format!("kit {CATS}"));
    assert_eq!(docs(session, &format!("Set({CATS})")), cats);

    // Картинку панель показує тими самими словами, що й чат, — і це ті самі байти.
    session.say(&format!("show {} {}", kg_ipc::LIBRARY, cats[0]));
    let shown = session.wait_for(&["picture ", "no-picture "], LIMIT);
    assert!(shown.starts_with("picture "), "{shown}");
    assert!(shown.contains(&format!(" {} 5000 ", cats[0])), "{shown}");

    // Надсилання — без вивантаження; звук вимкнено.
    world.server.said();
    session.say(&format!("post-doc {PERSON} 0 {} on", cats[0]));
    let id = delivered(session);
    world.server.expect(&format!("hushed {PERSON} {id}"));
    assert!(!world.heard("took"), "it is already there");

    // Посилання за кілька годин старіє: ядро бере свіже з набору й надсилає сам.
    world.server.say("expire");
    session.say(&format!("post-doc {PERSON} 0 {} off", cats[1]));
    let id = delivered(session);
    world.server.expect("expired ");
    world.server.expect(&format!("asked set {CATS}"));
    world.server.expect(&format!("sent {PERSON} {id} "));
    assert!(!world.heard("hushed"));
}

fn found(world: &mut World, session: &mut Stub, gifs: &[i64; 3], dog: i64) {
    session.say("find gifs кіт");
    assert_eq!(docs(session, "Found(Gifs)"), gifs[..2]);
    // Де саме людина шукає, бот не бачить.
    world.server.expect("asked name gif");
    world.server.expect("asked gifs true кіт ");
    session.say("find-more gifs кіт");
    assert_eq!(docs(session, "Found(Gifs)"), gifs[2..]);
    world.server.expect("asked gifs true кіт 2");
    session.say(&format!("post-doc {PERSON} 0 {} off", gifs[2]));
    delivered(session);

    session.say("find stickers Песики");
    let set = until(session, &format!("set {DOGS} "));
    assert!(set.starts_with(&format!("set {DOGS} 1 false false {dog} ")));
    until(session, "sets Stickers true 1");
    session.say(&format!("have set library {DOGS} on"));
    world.server.expect(&format!("set-added {DOGS}"));
    until(session, "sets Stickers false 2");
    session.say(&format!("have set library {DOGS} off"));
    world.server.expect(&format!("set-dropped {DOGS}"));
    until(session, "sets Stickers false 1");
}

fn emoji(world: &mut World, session: &mut Stub, face: i64) {
    world
        .server
        .say(&format!("smile {PERSON} {face} 🙂 привіт"));
    next_message(session);
    session.say(&format!("name-emoji {face},999"));
    assert_eq!(docs(session, "Emoji"), [face]);
    session.say("panel emoji");
    until(session, "sets Emoji false 1");
    session.say(&format!("used 🐝 {face}"));
    session.say("panel emoji");
    until(session, &format!("used false 🐝 {face}"));
}

fn kept(world: &mut World, session: &mut Stub, cats: &[i64; 2]) {
    session.say("panel stickers");
    docs(session, "Faved");
    session.say(&format!("have sticker library {} on", cats[0]));
    world.server.expect(&format!("fave {} true", cats[0]));
    assert_eq!(docs(session, "Faved"), [cats[0], cats[1]]);
    // GIF із повідомлення, та ще й зі старим посиланням.
    let path = world.write("own.mp4", &image(9, 5000));
    let what = "video/mp4 gif:320x240:2";
    world
        .server
        .say(&format!("special {PERSON} 2 {what} {path}"));
    let id = next_message(session).0;
    session.say("panel gifs");
    until(session, "docs Gifs true true 0");
    world.server.say("expire");
    session.say(&format!("have gif {PERSON} {id} on"));
    world.server.expect("expired ");
    let saved = world.server.expect("save-gif ");
    assert!(saved.ends_with(" true"), "{saved}");
    assert_eq!(docs(session, "Gifs").len(), 1);
}

/// F450: без автозавантаження панель показує назви, а файли — лише з натиску.
fn off(world: &mut World, session: &mut Stub, dog: i64) {
    let library = kg_ipc::LIBRARY;
    session.say("autoload off");
    session.wait_for(&["autoload false"], LIMIT);
    world.server.said();
    session.say(&format!("show {library} {dog}"));
    until(session, &format!("no-picture Message {library} {dog} Off"));
    std::thread::sleep(Duration::from_millis(300));
    assert!(!world.heard("gave"), "nobody has pressed it");
    session.say(&format!("show {library} {dog} tap"));
    until(session, &format!("picture Message {library} {dog} 5000 "));
    session.say("autoload on");
    session.wait_for(&["autoload true"], LIMIT);
}

/// Спойлер і свій підпис кожного — і без звуку все разом.
fn looks(world: &mut World, portal: &FakePortal, session: &mut Stub) {
    let paths = [1_u8, 2].map(|seed| {
        let mut bytes = image(seed, 9000);
        bytes[..3].copy_from_slice(&[0xff, 0xd8, 0xff]);
        world.write(&format!("photo{seed}.jpg"), &bytes)
    });
    session.say("pick many");
    let uris = paths.each_ref().map(|path| format!("file://{path}"));
    let uris: Vec<_> = uris.iter().map(String::as_str).collect();
    portal.emit(chosen(&handle_of(&portal.call()), &uris));
    for (place, path) in paths.iter().enumerate() {
        session.wait_for(&[&format!("picked {place}/2 ")], LIMIT);
        session.say(&format!("as-photo {place} {path}"));
    }
    session.say("label 1 on друге");
    world.server.said();
    session.say(&format!("send-quietly {PERSON} 0 спільний"));
    let mut sent = Vec::new();
    while sent.len() < 2 {
        let (id, _, _, text) = message(&session.wait_for(&["message "], LIMIT));
        if id > 0 {
            sent.push((id, text));
        }
    }
    sent.sort_unstable();
    let texts: Vec<_> = sent.iter().map(|(_, text)| text.as_str()).collect();
    assert_eq!(texts, ["спільний", "друге"]);
    let said = world.server.said();
    let about = |what: &str| -> Vec<&String> {
        let own = said.iter().filter(|line| line.starts_with(what));
        own.collect()
    };
    assert_eq!(
        about("covered "),
        [&format!("covered {PERSON} {}", sent[1].0)]
    );
    assert_eq!(about("hushed ").len(), 2);
}

fn locking(world: &mut World, core: &Core, mut session: Stub) {
    // Не довше, ніж ядро взагалі бере: одну коротку мітку глушить і сам `free` (пастка 2).
    let long = [CANARY]
        .repeat(kg_ipc::QUERY_MAX / (CANARY.len() + 1))
        .join(" ");
    session.say(&format!("find stickers {long}"));
    world
        .server
        .expect(&format!("asked stickers false {CANARY}"));
    until(&mut session, "sets Stickers true 0");
    let screen = lock_online(core, session);
    core.assert_clean("a search in the panel");
    core.assert_files_clean();
    let mut session = unlock(core, screen, 0);
    session.wait_online();
    // Панель закрило саме блокування: питати про неї далі нема чого.
    world.server.said();
    std::thread::sleep(Duration::from_millis(500));
    assert!(!world.heard("asked sets"));
    session.say("panel stickers");
    until(&mut session, "sets Stickers false 1");
}
