//! Фото й файли: підставний сервер по один бік, підставний портал — по другий.
//!
//! Файли повні міток: після блокування й після закритого одноразового їх не мусить бути ні в
//! пам'яті ядра, ні на диску.

use kg_platform_linux::dbus::wire::{Message, Value};

use super::chats::{PERSON, Server, message, next_message, open_chat, wait_chats};
use super::fake_portal::{
    Bus as SessionBus, FakePortal, Script, addressed, chosen, handle_of, option,
};
use super::*;

const MIB: usize = 1 << 20;

struct World {
    server: Server,
    portal: FakePortal,
    base: PathBuf,
}

/// Байти з мітками: `seed` відрізняє один файл від іншого.
fn content(seed: u8, len: usize) -> Vec<u8> {
    let mark = format!("{CANARY} {seed} ");
    let mut bytes: Vec<u8> = mark.bytes().cycle().take(len).collect();
    // Однакові шматки поміняні місцями сума б не помітила.
    for (n, place) in (0_u64..).zip((0..len).step_by(4096)) {
        let end = len.min(place + 8);
        bytes[place..end].copy_from_slice(&n.to_le_bytes()[..end - place]);
    }
    bytes
}

/// Те саме, але схоже на JPEG: іншого як фото ядро не надішле.
fn jpeg(seed: u8, len: usize) -> Vec<u8> {
    let mut bytes = content(seed, len);
    bytes[..3].copy_from_slice(&[0xff, 0xd8, 0xff]);
    bytes
}

/// Та сама сума, що в заглушки UI й підставного сервера: FNV-1a.
fn sum(bytes: &[u8]) -> String {
    let sum = bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |sum, byte| {
        (sum ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{sum:016x}")
}

impl World {
    fn write(&self, name: &str, bytes: &[u8]) -> String {
        let path = self.base.join(name);
        std::fs::write(&path, bytes).unwrap();
        path.to_str().unwrap().to_owned()
    }

    /// Повідомлення з файлом від співрозмовника; повертає його номер.
    fn letter(&mut self, session: &mut Stub, line: &str) -> i64 {
        self.server.say(line);
        next_message(session).0
    }

    /// Чого портал попросили; `answer` — що вибрала людина.
    fn choose(&self, member: &str, path: &str) -> Message {
        let call = self.portal.call();
        assert_eq!(call.member(), Some(member));
        let uri = format!("file://{path}");
        self.portal.emit(chosen(&handle_of(&call), &[&uri]));
        call
    }

    fn count(&mut self, start: &str) -> usize {
        let said = self.server.said();
        said.iter().filter(|line| line.starts_with(start)).count()
    }
}

/// Показана картинка мусить бути тими самими байтами.
fn show(session: &mut Stub, id: i64, bytes: &[u8]) {
    session.say(&format!("show {PERSON} {id}"));
    shown(session, "Message", id, bytes);
}

fn shown(session: &mut Stub, of: &str, id: i64, bytes: &[u8]) {
    let line = session.wait_for(&["picture ", "no-picture "], LIMIT);
    let (len, sum) = (bytes.len(), sum(bytes));
    assert_eq!(line, format!("picture {of} {PERSON} {id} {len} {sum}"));
}

pub fn run(base: &Path) {
    vault_with_duress(base);
    let bus = SessionBus::start("live-files");
    let mut world = World {
        server: Server::start(),
        portal: FakePortal::start(&bus.socket, Script::Predicted),
        base: base.to_owned(),
    };
    let core = world.server.core_with(base, |command| {
        command.env("KG_DEV_SESSION_BUS", &bus.socket);
    });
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

    receiving(&mut world, &mut session);
    saving(&mut world, &mut session);
    not_picking(&mut world, &bus, &mut session);
    designs(&world, &mut session);
    let mut session = leaving(&world, &core, session);
    sending(&mut world, &mut session);
    once(&mut world, &core, &mut session);
    locking(&mut world, &core, session);
}

/// Картинка приходить цілою з будь-якого датацентру, зі старим посиланням і крізь обрив, а вдруге
/// — вже зі сховища.
fn receiving(world: &mut World, session: &mut Stub) {
    let bytes = content(1, 2 * 512 * 1024 + 77);
    let path = world.write("photo.jpg", &bytes);
    let id = world.letter(session, &format!("photo {PERSON} 2 40x30 {path}"));
    show(session, id, &bytes);
    assert_eq!(world.count("gave "), 3);
    show(session, id, &bytes);
    assert_eq!(world.count("gave "), 0, "it was downloaded again");

    // Чужий датацентр: вхід переносять раз. Другий файл лежить не там, де каже повідомлення.
    for (place, asked) in [("4", 1), ("4", 0), ("2/5", 1)] {
        let line = format!("photo {PERSON} {place} 40x30 {path}");
        let id = world.letter(session, &line);
        show(session, id, &bytes);
        assert_eq!(world.count("exported "), asked, "{place}");
    }

    let id = world.letter(session, &format!("photo {PERSON} 2 40x30 {path}"));
    world.server.say("expire");
    show(session, id, &bytes);
    world.server.expect("expired ");
    world.server.expect("asked letters ");

    let id = world.letter(session, &format!("photo {PERSON} 2 40x30 {path}"));
    world.server.said();
    world.server.say("mute on");
    session.say(&format!("show {PERSON} {id}"));
    world.server.expect("gave ");
    world.server.say("mute off");
    world.server.say("drop");
    shown(session, "Message", id, &bytes);
    session.wait_online();
    // Про решту питали без новин: їх несе з'єднання повідомлень.
    assert_eq!(world.count("asked aloud"), 0);
}

/// Файл лягає туди, куди показала людина, цілим і під своїм ім'ям.
fn saving(world: &mut World, session: &mut Stub) {
    let bytes = content(2, 3 * MIB + 5);
    let path = world.write("звіт.pdf", &bytes);
    let id = world.letter(session, &format!("file {PERSON} 2 0 {path}"));
    let target = world.base.join("saved");
    std::fs::create_dir(&target).unwrap();
    let place = target.join("мій звіт.pdf");
    session.say(&format!("save {PERSON} {id}"));
    let call = world.choose("SaveFile", place.to_str().unwrap());
    let name = Value::Str("звіт.pdf".into());
    assert_eq!(option(&call, "current_name"), Some(name));
    let moved = session.wait_for(&["moved "], LIMIT);
    assert_eq!(moved, format!("moved {PERSON} {id} None"));
    assert_eq!(std::fs::read(&place).unwrap(), bytes);

    // Кинуте збереження не лишає нічого.
    std::fs::remove_file(&place).unwrap();
    world.server.say("mute on");
    world.server.said();
    session.say(&format!("save {PERSON} {id}"));
    world.choose("SaveFile", place.to_str().unwrap());
    world.server.expect("gave ");
    session.say(&format!("stop {PERSON} {id}"));
    let moved = session.wait_for(&["moved "], LIMIT);
    assert_eq!(moved, format!("moved {PERSON} {id} Some(Cancelled)"));
    world.server.say("mute off");
    world.server.say("drop");
    let begin = Instant::now();
    while std::fs::read_dir(&target).unwrap().next().is_some() {
        assert!(begin.elapsed() < LIMIT, "a piece of the file was left");
        std::thread::sleep(Duration::from_millis(5));
    }
    session.wait_online();
}

/// Вибране доходить до сервера байт у байт: мале, велике (інший запит) і фото.
fn sending(world: &mut World, session: &mut Stub) {
    for (seed, name, len) in [(3, "лист.txt", MIB + 1), (4, "архів.zip", 11 * MIB)] {
        let bytes = content(seed, len);
        let path = world.write(name, &bytes);
        session.say("pick");
        world.choose("OpenFile", &path);
        let picked = session.wait_for(&["picked ", "not-picked "], LIMIT);
        assert_eq!(picked, format!("picked {len} false {name}"));
        session.say(&format!("send-file {PERSON} 0 підпис {seed}"));
        let queued = queued(session, &format!("підпис {seed}"));
        let sent = world.server.expect("media ");
        assert_eq!(sent, format!("file {len} {} 0 {name}", sum(&bytes)));
        delivered(session, queued);
    }
    let bytes = jpeg(5, 700_000);
    let path = world.write("вибране.jpg", &bytes);
    session.say(&format!("photo {PERSON} {path}"));
    let queued = queued(session, "");
    let sent = world.server.expect("media ");
    // Справжнього імені картинки сервер не бачить.
    assert_eq!(sent, format!("photo {} {} 0 ", bytes.len(), sum(&bytes)));
    world.server.said();
    let id = delivered(session, queued);
    show(session, id, &bytes);
    assert_eq!(world.count("gave "), 0, "our own photo was downloaded");
}

/// Файла не буде: портал відмовив або показав на те, чого вже немає.
fn not_picking(world: &mut World, bus: &SessionBus, session: &mut Stub) {
    const OLD: &str = "/org/freedesktop/portal/desktop/request/old/1";
    for (script, why) in [
        (Script::Refuse, "NoDialog"),
        (Script::Early, "Failed"),
        (Script::Handle(OLD), "Failed"),
    ] {
        world.portal.stop();
        world.portal = FakePortal::start(&bus.socket, script);
        session.say("pick");
        let call = world.portal.call();
        let answer = addressed(&call, chosen(OLD, &["file:///nowhere"]));
        world.portal.emit(answer);
        let line = session.wait_for(&["picked ", "not-picked "], LIMIT);
        assert_eq!(line, format!("not-picked {why}"));
    }
    world.portal.stop();
    world.portal = FakePortal::start(&bus.socket, Script::Predicted);
}

/// Файл дизайну читає ядро, а проба без відповіді людини закінчується сама.
fn designs(world: &World, session: &mut Stub) {
    let small = world.write("design.json", &content(9, 1000 * 1024));
    let large = world.write("large.json", &content(9, 1000 * 1024 + 1));
    for (path, line) in [(&small, "picked 1024000"), (&large, "not picked TooLarge")] {
        rest();
        session.say("design");
        world.choose("OpenFile", path);
        assert_eq!(session.wait_for(&["picked ", "not picked "], LIMIT), line);
    }
    // Без паузи зламаний UI засипав би екран діалогами.
    session.say("design");
    assert_eq!(session.wait_for(&["not picked "], LIMIT), "not picked Busy");
    // Діалог на екрані один: файл для чату заступає дизайн, а не навпаки.
    rest();
    session.say("design");
    world.portal.call();
    session.say("design");
    assert_eq!(session.wait_for(&["not picked "], LIMIT), "not picked Busy");
    session.say("pick");
    assert_eq!(
        session.wait_for(&["not picked "], LIMIT),
        "not picked Cancelled"
    );
    while world.portal.call().member() != Some("OpenFile") {}
    session.say("unpick");

    session.say("try new");
    let begin = Instant::now();
    assert_eq!(session.expect("design"), "Trial new");
    assert_eq!(session.wait_for(&["design "], LIMIT), "design Kept ");
    let took = begin.elapsed();
    assert!((14..17).contains(&took.as_secs()), "{took:?}");
}

/// Довше за паузу між діалогами.
fn rest() {
    std::thread::sleep(Duration::from_millis(600));
}

/// Наш діалог забрав фокус — це не «людина пішла». Але рух миші над вікном без фокуса не каже, що
/// вона повернулась: нового `blurred` після цього вже не буде (`AUDIT.md` S71).
fn leaving(world: &World, core: &Core, mut session: Stub) -> Stub {
    /// Довше, ніж ядро чекає на фокус після діалогу.
    const RETURN: Duration = Duration::from_millis(5500);
    let dialog = |session: &mut Stub| {
        session.say("pick");
        world.portal.call();
        session.say("blurred");
        session.say("active");
    };
    session.say("set blur 60");
    session.wait_for(&["settings"], LIMIT);
    dialog(&mut session);
    session.say("focused");
    session.say("unpick");
    std::thread::sleep(RETURN);
    assert!(alive(session.pid), "it was locked");
    dialog(&mut session);
    let begin = Instant::now();
    session.say("unpick");
    let mut screen = core.ui();
    screen.expect("locked");
    assert!(begin.elapsed() > Duration::from_secs(4), "too early");
    session.assert_dead();
    let mut session = unlock(core, screen, 0);
    session.say("set 60");
    session.wait_for(&["settings"], LIMIT);
    session.wait_online();
    wait_chats(&mut session);
    open_chat(&mut session, PERSON, 60);
    session
}

fn queued(session: &mut Stub, text: &str) -> i64 {
    let (queued, _, delivery, shown) = next_message(session);
    assert_eq!((delivery.as_str(), shown.as_str()), ("Pending", text));
    assert!(queued < 0);
    queued
}

fn delivered(session: &mut Stub, queued: i64) -> i64 {
    let (id, was, delivery, _) = next_message(session);
    assert!(id > 0 && was == queued, "{id} {was} {delivery}");
    id
}

/// Одноразове: співрозмовник дізнається, що його відкрили, а закрите не лишається ніде.
fn once(world: &mut World, core: &Core, session: &mut Stub) {
    // Нічого з попереднього не лишилось: далі шукаємо саме одноразове.
    settle(core);
    let path = world.write("once.jpg", &jpeg(6, 900_000));
    // Мале йде одним шматком, і після нього в ядрі нічого не стається: сказати «відкрито» воно
    // мусить саме, а не з наступною подією (`AUDIT.md` P13).
    for (seconds, len) in [(30, 900_000), (60, 30_000)] {
        let bytes = jpeg(6, len);
        std::fs::write(&path, &bytes).unwrap();
        let line = format!("once {PERSON} {seconds} 2 40x30 {path}");
        let id = world.letter(session, &line);
        world.server.said();
        session.say(&format!("show {PERSON} {id}"));
        let refused = session.wait_for(&["picture ", "no-picture "], LIMIT);
        assert!(refused.starts_with("no-picture"), "{refused}");
        session.say(&format!("once {PERSON} {id}"));
        let first = session.wait_for(&["once ", "picture "], LIMIT);
        assert_eq!(first, format!("once {PERSON} {id} {seconds}"));
        shown(session, "Once", id, &bytes);
        let opened = world.server.expect("opened ");
        assert_eq!(opened, format!("{PERSON} {id}"));
        session.say("close-once");
        settle(core);
        core.assert_files_clean();
        session.say(&format!("once {PERSON} {id}"));
        let again = session.wait_for(&["once ", "no-picture "], LIMIT);
        assert_eq!(again, format!("no-picture Once {PERSON} {id} Gone"));
    }

    session.say(&format!("once-photo {PERSON} {path}"));
    let queued = queued(session, "");
    let sent = world.server.expect("media ");
    assert!(
        sent.starts_with("photo ") && !sent.ends_with(" 0 "),
        "{sent}"
    );
    // «Відкрито» — лише за словом сервера, і з часом (`AUDIT.md` U28).
    let id = delivered(session, queued);
    let stage = session.wait_for(&["stage "], LIMIT);
    assert_eq!(stage, format!("stage {id} Waiting "));
    world.server.say(&format!("viewed {PERSON} {id}"));
    let stage = session.wait_for(&[&format!("stage {id} Seen ")], LIMIT);
    let when = stage.rsplit(' ').next().map(str::parse::<i64>);
    assert!(matches!(when, Some(Ok(when)) if when > 0), "{stage}");
    settle(core);
}

/// Чекає, доки в пам'яті не лишиться міток: останній шматок стирається вже після відповіді.
fn settle(core: &Core) {
    let begin = Instant::now();
    while !core.memory(CANARY).is_empty() {
        assert!(begin.elapsed() < LIMIT, "{:?}", core.memory(CANARY));
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Блокування посеред файлів: у пам'яті нічого, а після входу файл доходить сам. Одноразове,
/// якого не встигли надіслати, пропадає — на диск воно не лягало.
fn locking(world: &mut World, core: &Core, mut session: Stub) {
    let bytes = jpeg(7, 4 * MIB);
    let path = world.write("довгий.bin", &bytes);
    let id = world.letter(&mut session, &format!("photo {PERSON} 2 40x30 {path}"));
    session.say("pick");
    world.choose("OpenFile", &path);
    session.wait_for(&["picked "], LIMIT);
    world.server.said();
    world.server.say("mute on");
    session.say(&format!("send-file {PERSON} 0 пізніше"));
    let file = queued(&mut session, "пізніше");
    session.say(&format!("once-photo {PERSON} {path}"));
    let once = queued(&mut session, "");
    session.say(&format!("show {PERSON} {id}"));
    world.server.expect("took ");
    assert!(!core.memory(CANARY).is_empty(), "the search sees nothing");
    let screen = lock_online(core, session);
    core.assert_clean("files in flight");
    core.assert_files_clean();
    world.server.said();
    world.server.say("mute off");
    world.server.say("drop");
    std::thread::sleep(Duration::from_secs(1));
    let said = world.server.said();
    let files = |line: &&String| line.starts_with("took ") || line.starts_with("gave ");
    assert!(!said.iter().any(|line| files(&line)), "{said:?}");

    let mut session = unlock(core, screen, 0);
    session.say(&format!("open {PERSON} 0"));
    let sent = world.server.expect("media ");
    let name = "довгий.bin";
    assert_eq!(
        sent,
        format!("file {} {} 0 {name}", bytes.len(), sum(&bytes))
    );
    let (mut arrived, mut lost) = (false, false);
    while !(arrived && lost) {
        let (id, was, delivery, _) = message(&session.wait_for(&["message "], LIMIT));
        arrived |= was == file && id > 0;
        lost |= id == once && delivery == "Failed";
    }
    show(&mut session, id, &bytes);

    // Акаунт вийшов, а профіль відкрито: екран дизайну мусить почути, що файла не буде.
    rest();
    session.wait_online();
    session.say("design");
    world.portal.call();
    session.say("log-out");
    let line = session.wait_for(&["picked ", "not picked "], LIMIT);
    assert_eq!(line, "not picked Cancelled");
    session.wait_for(&["login phone"], LIMIT);
}
