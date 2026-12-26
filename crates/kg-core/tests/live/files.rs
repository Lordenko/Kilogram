//! Фото й файли: підставний сервер по один бік, підставний портал — по другий.
//!
//! Файли повні міток: після блокування й після закритого одноразового їх не мусить бути ні в
//! пам'яті ядра, ні на диску.

use kg_platform_linux::dbus::wire::{Message, Value};

use super::chats::{PERSON, Server, message, next_message, open_chat, wait_chats, wait_more_chats};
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

    /// Чого портал попросили; `path` — що вибрала людина.
    fn choose(&self, member: &str, path: &str) -> Message {
        self.choose_all(member, &[path])
    }

    fn choose_all(&self, member: &str, paths: &[&str]) -> Message {
        let call = self.portal.call();
        assert_eq!(call.member(), Some(member));
        let uris: Vec<_> = paths.iter().map(|path| format!("file://{path}")).collect();
        let uris: Vec<_> = uris.iter().map(String::as_str).collect();
        self.portal.emit(chosen(&handle_of(&call), &uris));
        call
    }

    /// Одне вибране фото, яке UI вже стиснув.
    fn pick_photo(&self, session: &mut Stub, path: &str) {
        session.say("pick");
        self.choose("OpenFile", path);
        session.wait_for(&["picked 0/1 "], LIMIT);
        session.say(&format!("as-photo 0 {path}"));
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
    let mut session = albums(&mut world, &core, session);
    postponed(&mut world, &mut session);
    let mut session = postponed_over_a_lock(&mut world, &core, session);
    cache(&mut world, &mut session);
    once(&mut world, &core, &mut session);
    let session = secret(&mut world, &core, session);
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

fn in_seconds(seconds: u64) -> u64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    now.unwrap().as_secs() + seconds
}

/// Відкладений файл лежить на сервері до свого часу, а в розмові його доти немає.
fn postponed(world: &mut World, session: &mut Stub) {
    let bytes = jpeg(20, 300_000);
    let path = world.write("потім.jpg", &bytes);
    session.say(&format!("later {PERSON}"));
    session.wait_for(&[&format!("later {PERSON} false 0")], LIMIT);
    world.server.said();

    world.pick_photo(session, &path);
    let date = in_seconds(6);
    session.say(&format!("postpone-picked {PERSON} {date} вчасно"));
    // Доки файл іде на сервер, він уже в переліку, але під своїм номером.
    let waiting = session.wait_for(&["postponed ", "message "], LIMIT);
    assert!(waiting.starts_with("postponed -"), "{waiting}");
    world.server.expect(&format!("postponed {PERSON} 1 вчасно"));
    let held = loop {
        let line = session.wait_for(&["postponed ", "message "], LIMIT);
        assert!(line.starts_with("postponed "), "{line}");
        if !line.starts_with("postponed -") {
            break line;
        }
    };
    assert_eq!(held, format!("postponed 1 {date} вчасно"));
    world.server.expect(&format!("in-time {PERSON} "));
    assert!(in_seconds(0) >= date, "it was sent too early");
    // Порядок двох новин нічого не значить.
    let gone = format!("later {PERSON} false 0");
    let (mut left, mut came) = (false, None);
    while !left || came.is_none() {
        let line = session.wait_for(&[&gone, "message "], LIMIT);
        if line == gone {
            left = true;
        } else {
            came = Some(message(&line));
        }
    }
    let (id, _, delivery, text) = came.unwrap();
    assert!(id > 0 && (delivery.as_str(), text.as_str()) == ("Sent", "вчасно"));
    show(session, id, &bytes);

    // «Щойно буде в мережі».
    world.pick_photo(session, &path);
    let online = kg_ipc::WHEN_ONLINE;
    session.say(&format!("postpone-picked {PERSON} {online} побачиш"));
    session.wait_for(&[&format!("postponed 2 {online} побачиш")], LIMIT);
    world.server.say(&format!("online {PERSON} 300"));
    world.server.expect(&format!("in-time {PERSON} "));
    let (id, _, _, text) = next_message(session);
    assert!(id > 0 && text == "побачиш");
}

/// Блокування посеред вивантаження відкладеного не губить, а до чату не додає: він іде з часом.
fn postponed_over_a_lock(world: &mut World, core: &Core, mut session: Stub) -> Stub {
    let paths = [("п'яте.jpg", 21), ("шосте.jpg", 22)].map(|(name, seed)| {
        let bytes = jpeg(seed, 400_000);
        world.write(name, &bytes)
    });
    session.say("pick many");
    world.choose_all("OpenFile", &[&paths[0], &paths[1]]);
    for (place, path) in paths.iter().enumerate() {
        session.wait_for(&[&format!("picked {place}/2 ")], LIMIT);
        session.say(&format!("as-photo {place} {path}"));
    }
    world.server.said();
    world.server.say("mute on");
    let date = in_seconds(3600);
    session.say(&format!("postpone-picked {PERSON} {date} альбом згодом"));
    world.server.expect("took ");
    let screen = lock_online(core, session);
    core.assert_clean("a postponed album in flight");
    core.assert_files_clean();
    world.server.say("mute off");
    world.server.say("drop");
    let mut session = unlock(core, screen, 0);
    session.say(&format!("later {PERSON}"));
    world.server.expect("album 2");
    // Двоє в переліку й доти, доки їх не взяв сервер, але під своїми номерами.
    for id in [3, 4] {
        session.wait_for(&[&format!("postponed {id} ")], LIMIT);
    }
    for id in [3, 4] {
        session.say(&format!("drop-later {PERSON} {id}"));
        world
            .server
            .expect(&format!("dropped-later {PERSON} [{id}]"));
    }
    session.wait_for(&[&format!("later {PERSON} false 0")], LIMIT);
    session.say("later 0");
    session.say(&format!("open {PERSON} 0"));
    session.wait_for(&["history "], LIMIT);
    session
}

/// Вибране доходить до сервера байт у байт: мале, велике (інший запит) і фото.
fn sending(world: &mut World, session: &mut Stub) {
    for (seed, name, len) in [(3, "лист.txt", MIB + 1), (4, "архів.zip", 11 * MIB)] {
        let bytes = content(seed, len);
        let path = world.write(name, &bytes);
        session.say("pick");
        world.choose("OpenFile", &path);
        let picked = session.wait_for(&["picked ", "not-picked "], LIMIT);
        assert_eq!(picked, format!("picked 0/1 {len} false 0 false {name}"));
        session.say(&format!("send-picked {PERSON} 0 підпис {seed}"));
        let queued = queued(session, &format!("підпис {seed}"));
        let sent = world.server.expect("media ");
        assert_eq!(sent, format!("file {len} {} 0 {name}", sum(&bytes)));
        delivered(session, queued);
    }
    let bytes = jpeg(5, 700_000);
    let path = world.write("вибране.jpg", &bytes);
    world.pick_photo(session, &path);
    session.say(&format!("send-picked {PERSON} 0"));
    let queued = queued(session, "");
    let sent = world.server.expect("media ");
    // Справжнього імені картинки сервер не бачить.
    assert_eq!(sent, format!("photo {} {} 0 ", bytes.len(), sum(&bytes)));
    world.server.said();
    let id = delivered(session, queued);
    show(session, id, &bytes);
    assert_eq!(world.count("gave "), 0, "our own photo was downloaded");
}

/// Кілька вибраних файлів — одне надсилання: фото йдуть альбомом, файли — іншим, і все — байт у
/// байт. Завмерле на півдорозі доходить після блокування так само разом.
fn albums(world: &mut World, core: &Core, mut session: Stub) -> Stub {
    let files = [
        ("перше.jpg", jpeg(10, 300_000)),
        ("лист.txt", content(11, 5000)),
        ("друге.jpg", jpeg(12, 600_000)),
        ("звіт.txt", content(13, 700_000)),
    ];
    let paths: Vec<_> = files
        .iter()
        .map(|(name, bytes)| world.write(name, bytes))
        .collect();
    let all: Vec<_> = paths.iter().map(String::as_str).collect();
    let send = |world: &World, session: &mut Stub, text: &str| {
        session.say("pick many");
        world.choose_all("OpenFile", &all);
        for place in 0..files.len() {
            session.wait_for(&[&format!("picked {place}/4 ")], LIMIT);
        }
        session.say(&format!("as-photo 0 {}", paths[0]));
        session.say(&format!("as-photo 2 {}", paths[2]));
        session.say(&format!("send-picked {PERSON} 0 {text}"));
        let texts = [text, "", "", ""];
        let numbers = texts.map(|text| queued(session, text));
        assert!(numbers.is_sorted_by(|a, b| a > b), "{numbers:?}");
        numbers
    };
    world.server.said();
    let numbers = send(world, &mut session, "четверо");
    let mut ids = Vec::new();
    while ids.len() < 4 {
        let (id, was, delivery, _) = message(&session.wait_for(&["message "], LIMIT));
        if id > 0 {
            assert!(numbers.contains(&was) && delivery == "Sent", "{was}");
            ids.push(id);
        }
    }
    world.server.expect("album 2");
    world.server.expect("album 2");
    show(&mut session, *ids.iter().min().unwrap(), &files[0].1);

    // Блокування посеред вивантаження.
    world.server.said();
    world.server.say("mute on");
    let numbers = send(world, &mut session, "потім");
    world.server.expect("took ");
    let screen = lock_online(core, session);
    core.assert_clean("an album in flight");
    core.assert_files_clean();
    world.server.say("mute off");
    world.server.say("drop");
    let mut session = unlock(core, screen, 0);
    session.say(&format!("open {PERSON} 0"));
    let mut left = numbers.to_vec();
    while !left.is_empty() {
        let (id, was, ..) = message(&session.wait_for(&["message "], LIMIT));
        left.retain(|number| id < 0 || *number != was);
    }
    let said = world.server.said();
    let whole = said.iter().filter(|line| *line == "album 2").count();
    assert_eq!(whole, 2, "{said:?}");
    session.wait_online();
    wait_chats(&mut session);

    // Чужий альбом: номер спільний.
    world
        .server
        .say(&format!("album {PERSON} 3 2 40x30 {}", paths[0]));
    let mut numbers = Vec::new();
    for _ in 0..3 {
        let line = session.wait_for(&["album "], LIMIT);
        numbers.push(line.rsplit(' ').next().unwrap().to_owned());
    }
    assert!(numbers.iter().all(|number| *number == numbers[0]));
    session
}

/// Забрані файли мають межу, а «очистити» лишає лише те, що ще не надіслано.
fn cache(world: &mut World, session: &mut Stub) {
    let used = |session: &mut Stub, line: &str| {
        session.say(line);
        let said = session.wait_for(&["cache "], LIMIT);
        let mut parts = said.split(' ').skip(1);
        let mut next = || parts.next().unwrap().to_owned();
        (next().parse::<u64>().unwrap(), next())
    };
    let bytes = content(14, 200_000);
    let path = world.write("кеш.jpg", &bytes);
    let id = world.letter(session, &format!("photo {PERSON} 2 40x30 {path}"));
    show(session, id, &bytes);
    let (before, limit) = used(session, "cache");
    assert!(before >= 200_000 && limit == "Gib1", "{before} {limit}");
    assert_eq!(used(session, "cache clear"), (0, "Gib1".into()));
    world.server.said();
    show(session, id, &bytes);
    assert_eq!(world.count("gave "), 1, "it was not forgotten");
    assert_eq!(used(session, "cache 256").1, "Mib256");
    // І ще раз — коли зайве для нової межі прибрано.
    session.wait_for(&["cache "], LIMIT);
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
        assert_eq!(first, format!("once {PERSON} {id} {seconds} Picture 0"));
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

    world.pick_photo(session, &path);
    session.say(&format!("send-once {PERSON} 10"));
    let queued = queued(session, "");
    let sent = world.server.expect("media ");
    let right = sent.starts_with("photo ") && sent.ends_with(" 10 ");
    assert!(right, "{sent}");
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

/// Файли секретного чату: сервер бачить лише шифротекст, а обидва боки — ті самі байти. Недоставлене
/// переживає блокування.
fn secret(world: &mut World, core: &Core, mut session: Stub) -> Stub {
    session.say(&format!("secret {PERSON}"));
    let ready = session.wait_for(&["secret-ready ", "chat-refused"], LIMIT);
    let chat = ready.strip_prefix(&format!("secret-ready {PERSON} "));
    let chat: i64 = chat.expect(&ready).parse().unwrap();
    session.say(&format!("open {chat} 0"));
    session.wait_for(&[&format!("secret {chat} Open")], LIMIT);
    let see = |session: &mut Stub, id: i64, bytes: &[u8]| {
        session.say(&format!("show {chat} {id}"));
        let line = session.wait_for(&["picture ", "no-picture "], LIMIT);
        let (len, sum) = (bytes.len(), sum(bytes));
        assert_eq!(line, format!("picture Message {chat} {id} {len} {sum}"));
    };

    // Запрошення — теж рядок історії, і вона приходить, коли захоче: лист — лише новіший за нього.
    let mut last = 1;
    let mut letter = |world: &mut World, session: &mut Stub, line: &str| {
        let mut id = world.letter(session, line);
        while id <= last {
            id = next_message(session).0;
        }
        last = id;
        id
    };

    // Останній шматок — не цілий блок, і доповнення не мусить дійти до екрана.
    let photo = jpeg(8, 2 * 512 * 1024 + 77);
    let path = world.write("secret.jpg", &photo);
    let id = letter(
        world,
        &mut session,
        &format!("whisper-file 0 photo:40x30 {path}"),
    );
    world.server.said();
    see(&mut session, id, &photo);
    assert_eq!(world.count("gave-sealed "), 3);
    see(&mut session, id, &photo);
    assert_eq!(world.count("gave-sealed "), 0, "it was downloaded again");

    let bytes = content(9, MIB + 5);
    let path = world.write("таємний звіт.pdf", &bytes);
    let id = letter(world, &mut session, &format!("whisper-file 0 file {path}"));
    let place = world.base.join("збережене.pdf");
    session.say(&format!("save {chat} {id}"));
    world.choose("SaveFile", place.to_str().unwrap());
    let moved = session.wait_for(&["moved "], LIMIT);
    assert_eq!(moved, format!("moved {chat} {id} None"));
    assert_eq!(std::fs::read(&place).unwrap(), bytes);

    // Файл із таймером не зберегти: інакше таймер нічого б не стирав.
    let path = world.write("на хвилинку.txt", &bytes);
    let id = letter(world, &mut session, &format!("whisper-file 90 file {path}"));
    session.say(&format!("save {chat} {id}"));
    let moved = session.wait_for(&["moved "], LIMIT);
    assert_eq!(moved, format!("moved {chat} {id} Some(Forbidden)"));

    // Одноразове: на диску — лише ключ, а відкрити його можна й після блокування, але раз.
    settle(core);
    let photo = jpeg(13, 900_000);
    let path = world.write("раз.jpg", &photo);
    let id = letter(
        world,
        &mut session,
        &format!("whisper-file 30 photo:40x30 {path}"),
    );
    session.say(&format!("read {chat} {id}"));
    let screen = lock_online(core, session);
    core.assert_files_clean();
    let mut session = unlock(core, screen, 0);
    session.say(&format!("open {chat} 0"));
    session.wait_for(&[&format!("stage {id} Fresh")], LIMIT);
    session.say(&format!("show {chat} {id}"));
    session.wait_for(&["no-picture Message "], LIMIT);
    world.server.said();
    session.say(&format!("once {chat} {id}"));
    let first = session.wait_for(&["once ", "no-picture "], LIMIT);
    assert_eq!(first, format!("once {chat} {id} 30 Picture 0"));
    let line = session.wait_for(&["picture ", "no-picture "], LIMIT);
    let right = format!("picture Once {chat} {id} {} {}", photo.len(), sum(&photo));
    assert_eq!(line, right);
    assert_eq!(world.server.expect("heard-opened "), "1");
    session.say("close-once");
    settle(core);
    core.assert_files_clean();
    session.say(&format!("once {chat} {id}"));
    session.wait_for(&["no-picture Once "], LIMIT);

    for (seed, name, len) in [(10, "лист.txt", MIB + 1), (11, "архів.zip", 11 * MIB)] {
        let bytes = content(seed, len);
        let path = world.write(name, &bytes);
        session.say("pick");
        world.choose("OpenFile", &path);
        session.wait_for(&["picked "], LIMIT);
        session.say(&format!("send-picked {chat} 0 підпис {seed}"));
        world
            .server
            .expect(&format!("sealed {}", len.next_multiple_of(16)));
        let came = world.server.expect("heard-file ");
        assert_eq!(came, format!("file {len} {} 0 0 {name}", sum(&bytes)));
        while next_message(&mut session).2 != "Sent" {}
    }

    settle(core);
    let photo = jpeg(12, 3 * MIB);
    let path = world.write("вибране.jpg", &photo);
    world.pick_photo(&mut session, &path);
    world.server.say("mute on");
    world.server.said();
    session.say(&format!("send-picked {chat} 0"));
    let (own, _, delivery, _) = next_message(&mut session);
    assert!(own > 0 && delivery == "Pending", "{own} {delivery}");
    world.server.expect("took ");
    let screen = lock_online(core, session);
    core.assert_clean("a secret file in flight");
    core.assert_files_clean();
    world.server.say("mute off");
    world.server.say("drop");
    let mut session = unlock(core, screen, 0);
    session.say(&format!("open {chat} 0"));
    let came = world.server.expect("heard-file ");
    // Справжнього імені картинки не бачить ніхто.
    assert_eq!(came, format!("photo {} {} 0 0 ", photo.len(), sum(&photo)));
    loop {
        let (id, _, delivery, _) = next_message(&mut session);
        if id == own && delivery == "Sent" {
            break;
        }
    }
    world.server.said();
    see(&mut session, own, &photo);
    assert_eq!(
        world.count("gave-sealed "),
        0,
        "our own photo was downloaded"
    );
    session.wait_online();
    wait_more_chats(&mut session, 1);
    open_chat(&mut session, PERSON, 1);
    session
}

/// Чекає, доки в пам'яті не лишиться міток: останній шматок стирається вже після відповіді. Шукає
/// уламки: будь-які 16 байтів вмісту мають хоч один із них, а ціла мітка в залишок такої довжини
/// потрапляє зрідка (`AUDIT.md` S265).
fn settle(core: &Core) {
    let left = || {
        let pieces = ["KG-CAN", "ARY-9f", "9f2e6b"];
        pieces
            .into_iter()
            .find(|piece| !core.memory(piece).is_empty())
    };
    let begin = Instant::now();
    while let Some(piece) = left() {
        assert!(begin.elapsed() < LIMIT, "{:?}", core.places(piece));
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
    session.say(&format!("send-picked {PERSON} 0 пізніше"));
    let file = queued(&mut session, "пізніше");
    world.pick_photo(&mut session, &path);
    session.say(&format!("send-once {PERSON} view"));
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
