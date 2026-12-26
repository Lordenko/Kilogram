//! Стікери, голосові, відео й запис: декодує справжній FFmpeg у пісочниці, грає й слухає справжній `pw-cat`,
//! але карта — віртуальна, у власному PipeWire: мікрофона людини перевірка не чіпає.
//!
//! У файлах — мітки: після блокування їх не мусить бути ні в пам'яті ядра, ні на диску, а процесів
//! декодера й звуку — зовсім.

use super::chats::{PERSON, Server, log_in, message, next_message, open_chat, wait_chats};
use super::fake_portal::{Bus as SessionBus, FakePortal, Script, chosen, handle_of};
use super::pipewire::{PipeWire, within};
use super::*;

mod music;
mod studio;

const FFMPEG: &str = "/usr/bin/ffmpeg";

struct World {
    server: Server,
    portal: FakePortal,
    base: PathBuf,
}

impl World {
    /// Робить файл тим самим FFmpeg; у подробицях файла — мітки.
    fn made(&self, name: &str, what: &str) -> String {
        let path = self.base.join(name);
        let mark = format!("title={}", [CANARY].repeat(300).join(" "));
        let done = Command::new(FFMPEG)
            .args(["-nostdin", "-v", "error", "-y"])
            .args(what.split_ascii_whitespace())
            .args(["-metadata", &mark])
            .arg(&path)
            .status();
        assert!(done.unwrap().success(), "{what}");
        path.to_str().unwrap().to_owned()
    }

    fn voice(&self, name: &str, seconds: u32) -> String {
        let what = format!(
            "-f lavfi -i sine=frequency=440:duration={seconds}:sample_rate=48000 -ac 1 \
             -c:a libopus -f ogg"
        );
        self.made(name, &what)
    }

    /// Відео з тоном; у кожному кадрі рухається щось своє.
    fn film(&self, name: &str, seconds: u32, more: &str) -> String {
        let what = format!(
            "-f lavfi -i testsrc2=s=128x72:r=30:d={seconds} \
             -f lavfi -i sine=frequency=440:duration={seconds} -c:v libx264 -preset ultrafast \
             -bf 2 -g 30 -pix_fmt yuv420p -c:a aac -f mp4 {more}"
        );
        self.made(name, &what)
    }

    /// Вибирає відео `path`; повертає, чим воно піде.
    fn pick(&self, session: &mut Stub, path: &str) -> String {
        session.say("pick");
        let call = self.portal.call();
        let uri = format!("file://{path}");
        self.portal.emit(chosen(&handle_of(&call), &[&uri]));
        // Спершу — що файл уже є, тоді — чим він піде.
        let early = session.wait_for(&["picked ", "not-picked "], LIMIT);
        assert!(early.contains(" true 0 false "), "{early}");
        session.wait_for(&["picked ", "not-picked "], LIMIT)
    }

    /// Одноразове: про файл у ньому UI не знає нічого.
    fn once(&mut self, session: &mut Stub, line: &str) -> (i64, String) {
        self.server.say(&format!("special {PERSON} {line}"));
        (next_message(session).0, "none".to_owned())
    }

    /// Повідомлення зі стікером чи голосовим; повертає номер і те, чим його бачить UI.
    fn letter(&mut self, session: &mut Stub, line: &str) -> (i64, String) {
        self.server.say(&format!("special {PERSON} {line}"));
        let id = next_message(session).0;
        let media = session.wait_for(&["media "], LIMIT);
        let media = media.strip_prefix(&format!("media {id} ")).unwrap();
        (id, media.to_owned())
    }
}

/// Процеси, які запустило ядро, крім UI: номер і назва.
fn helpers(core: &Core) -> Vec<(u32, String)> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir("/proc").unwrap().flatten() {
        let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else {
            continue;
        };
        let Some((name, rest)) = stat.rsplit_once(") ") else {
            continue;
        };
        let mut rest = rest.split(' ');
        let (state, parent) = (rest.next(), rest.next());
        let ours = parent == Some(&core.pid().to_string()) && state != Some("Z");
        let (pid, name) = name.split_once(" (").unwrap();
        if ours && ["ffmpeg", "pw-cat", "kilogram-camera"].contains(&name) {
            found.push((pid.parse().unwrap(), name.to_owned()));
        }
    }
    found
}

fn quiet(core: &Core) {
    within("a decoder is still alive", || helpers(core).is_empty());
}

pub fn run(base: &Path) {
    if !Path::new(FFMPEG).exists() {
        assert!(std::env::var_os("CI").is_none(), "no ffmpeg in CI");
        println!("    play: немає {FFMPEG}, сценарій пропущено");
        return;
    }
    vault_with_duress(base);
    let mut pipewire = PipeWire::start("play");
    let bus = SessionBus::start("live-play");
    let mut world = World {
        server: Server::start(),
        portal: FakePortal::start(&bus.socket, Script::Predicted),
        base: base.to_owned(),
    };
    let core = world.server.core_with(base, |command| {
        // Без власного PipeWire не буде жодного: мікрофон людини — не для перевірки.
        let nowhere = base.join("nowhere");
        let session = pipewire.as_ref().map_or(&nowhere, |pipewire| &pipewire.dir);
        command.env("XDG_RUNTIME_DIR", session);
        command.env("KG_DEV_SESSION_BUS", &bus.socket);
        // Камера людини — теж.
        command.env("KG_DEV_DRAWN_CAMERA", "1");
    });
    let mut screen = core.ui();
    screen.expect("locked");
    let mut session = unlock(&core, screen, 0);
    log_in(&mut session);
    wait_chats(&mut session);
    open_chat(&mut session, PERSON, 60);

    stickers(&mut world, &mut session);
    clips(&mut world, &core, &mut session);
    films(&mut world, &core, &mut session);
    once(&mut world, &core, &mut session);
    sending(&mut world, &core, &mut session);
    studio::trimming(&mut world, &core, &mut session);
    let voice = world.voice("voice.ogg", 2);
    let line = format!("2 audio/ogg 2 {voice}");
    let (id, media) = world.letter(&mut session, &line);
    assert_eq!(media, "Voice 2 63 true");
    if let Some(pipewire) = &pipewire {
        playing(&mut world, pipewire, &core, &mut session, id);
        loud_films(&mut world, pipewire, &core, &mut session);
        recording(&mut world, pipewire, &core, &mut session);
        leaving(&mut world, pipewire, &core, &mut session);
        session = studio::rounds(&mut world, pipewire, &core, session);
        session = music::songs(&mut world, (pipewire, &bus), &core, session);
        session = locking(&mut world, pipewire, &core, session);
    } else {
        println!("    play: немає PipeWire з pw-cat --raw, звук пропущено");
    }
    if let Some(pipewire) = &mut pipewire {
        pipewire.stop();
    }
    // Без звуку в системі про це кажуть, а не мовчать. «Заграло» тут буває, а буває й ні: де немає
    // самого `pw-cat`, як у CI, до нього не доходить.
    session.say(&format!("voice {PERSON} {id} 0 100"));
    let silent = session.wait_for(&["silent "], LIMIT);
    assert!(silent.ends_with("Some(NoDevice)"), "{silent}");
    // А відео йде й без звуку: лише каже, що його немає.
    let film = world.film("mute.mp4", 1, "");
    let (id, _) = world.letter(&mut session, &format!("2 video/mp4 film:128x72:1 {film}"));
    session.say(&format!("film {PERSON} {id} 0 90 1 640"));
    session.wait_for(&["film 90 128x72 "], LIMIT);
    session.wait_for(&["film-mute 90"], LIMIT);
    assert_eq!(over(&mut session, 90), "None");
    session.say("record");
    let refused = session.wait_for(&["not-recording "], LIMIT);
    assert_eq!(refused, "not-recording Some(NoDevice)");
    quiet(&core);
}

/// Нерухомі й векторні стікери йдуть у вікно байтами, як картинки: малює їх воно.
fn stickers(world: &mut World, session: &mut Stub) {
    let seeds = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/seeds/stickers");
    let webp = seeds.join("alpha.webp");
    for (mime, kind) in [
        ("image/webp", "Sticker"),
        ("application/x-tgsticker", "Vector"),
    ] {
        let line = format!("2 {mime} 512x512 {}", webp.display());
        let (id, media) = world.letter(session, &line);
        assert_eq!(media, format!("{kind} 0 0 false"));
        session.say(&format!("show {PERSON} {id}"));
        let shown = session.wait_for(&["picture ", "no-picture "], LIMIT);
        let size = std::fs::metadata(&webp).unwrap().len();
        let right = format!("picture Message {PERSON} {id} {size} ");
        assert!(shown.starts_with(&right), "{shown}");
        // Декодеру вони ні до чого.
        session.say(&format!("clip {PERSON} {id}"));
        let refused = session.wait_for(&["clip ", "no-clip "], LIMIT);
        assert_eq!(refused, format!("no-clip {PERSON} {id} File(Gone)"));
    }
}

/// Кадри відеостікера приходять каналом повз ядро, прозорі там, де прозорий він, а зіпсований файл
/// нічого не ламає.
fn clips(world: &mut World, core: &Core, session: &mut Stub) {
    let clear = "-f lavfi -i color=red@0.0:s=200x120:r=30:d=1,format=yuva420p -c:v libvpx-vp9 \
                 -pix_fmt yuva420p -f webm";
    let path = world.made("clip.webm", clear);
    let line = format!("2 video/webm 200x120 {path}");
    let (id, media) = world.letter(session, &line);
    assert_eq!(media, "Clip 0 0 false");
    let clip = |session: &mut Stub, id| {
        session.say(&format!("clip {PERSON} {id}"));
        let line = session.wait_for(&["clip ", "no-clip "], LIMIT);
        let right = format!("clip {PERSON} {id} 200x120 ");
        line.strip_prefix(&right).expect(&line).to_owned()
    };
    for _ in 0..2 {
        let frames = clip(session, id);
        let (count, rest) = frames.split_once(' ').unwrap();
        let right = (29..=31).contains(&count.parse::<u32>().unwrap()) && rest.starts_with("true");
        assert!(right && rest.ends_with(", 0]"), "{frames}");
    }
    let broken = world.base.join("broken.webm");
    std::fs::write(&broken, [0x1a; 5000]).unwrap();
    let line = format!("2 video/webm 200x120 {}", broken.display());
    let (id, _) = world.letter(session, &line);
    assert_eq!(clip(session, id), "0 true []");
    // Багато відразу: усі дочекались, а процесів — не більше двох.
    let (id, _) = world.letter(session, &format!("2 video/webm 200x120 {path}"));
    let mut waiting = vec![id];
    for _ in 0..4 {
        waiting.push(
            world
                .letter(session, &format!("2 video/webm 200x120 {path}"))
                .0,
        );
    }
    for id in &waiting {
        session.say(&format!("clip {PERSON} {id}"));
    }
    for _ in &waiting {
        let line = session.wait_for(&["clip ", "no-clip "], LIMIT);
        assert!(
            line.starts_with("clip ") && !line.contains(" 0 true"),
            "{line}"
        );
        assert!(helpers(core).len() <= 2);
    }
    quiet(core);
}

fn over(session: &mut Stub, take: u32) -> String {
    let line = session.wait_for(&["film-over "], LIMIT);
    let trouble = line.strip_prefix(&format!("film-over {take} "));
    trouble.expect(&line).to_owned()
}

/// Показ почався: такого розміру, з такою тривалістю й зі звуком чи без. Звукова доріжка завжди трохи
/// довша за самі кадри.
fn begins(session: &mut Stub, take: u32, sides: &str, seconds: u32, loud: bool) {
    let over = format!("film-over {take} ");
    let line = session.wait_for(&[&format!("film {take} "), &over], LIMIT);
    let words: Vec<_> = line.split(' ').collect();
    let length: u32 = words
        .get(3)
        .and_then(|word| word.parse().ok())
        .expect(&line);
    let right = words[2] == sides && words[4] == loud.to_string();
    assert!(right && length.abs_diff(seconds * 1000) < 60, "{line}");
}

/// Відео дограло саме: скільки кадрів прийшло. Кінець каналу й слово ядра йдуть різними дорогами.
fn played(session: &mut Stub, take: u32) -> u32 {
    let (mut over, mut frames) = (false, None);
    while !over || frames.is_none() {
        let line = session.wait_for(&["film-over ", "last-frame "], LIMIT);
        if let Some(count) = line.strip_prefix(&format!("last-frame {take} ")) {
            frames = Some(count.parse().unwrap());
        } else {
            assert_eq!(line, format!("film-over {take} None"));
            over = true;
        }
    }
    frames.unwrap()
}

/// Відео грає з будь-якого місця, велике — не чекаючи всього файла, анімація — по колу, а водночас
/// їх не більше трьох.
fn films(world: &mut World, core: &Core, session: &mut Stub) {
    let path = world.film("film.mp4", 2, "-movflags +faststart");
    let cover = format!("{path}.jpg");
    std::fs::write(&cover, vec![0xab; 700]).unwrap();
    let line = format!("2 video/mp4 film:128x72:2 {path}");
    let (id, media) = world.letter(session, &line);
    assert_eq!(media, "Video 2 0 false");
    // Обкладинка — без самого відео.
    world.server.said();
    session.say(&format!("show {PERSON} {id}"));
    let shown = session.wait_for(&["picture ", "no-picture "], LIMIT);
    let right = format!("picture Message {PERSON} {id} 700 ");
    assert!(shown.starts_with(&right), "{shown}");
    let gave = |world: &mut World| {
        let said = world.server.said().into_iter();
        said.filter(|line| line.starts_with("gave ")).count()
    };
    assert_eq!(gave(world), 0);
    for round in 0..2 {
        session.say(&format!("film {PERSON} {id} 0 1 0 64"));
        begins(session, 1, "64x36", 2, false);
        assert_eq!(played(session, 1), 60);
        // Удруге — вже зі сховища.
        assert_eq!(gave(world) > 0, round == 0);
    }
    session.say(&format!("film {PERSON} {id} 1500 2 0 1280"));
    begins(session, 2, "128x72", 2, false);
    assert_eq!(played(session, 2), 15);
    session.say(&format!("film {PERSON} {id} 5000 3 0 640"));
    assert_eq!(over(session, 3), "None");

    // Відео справжнього розміру: перший кадр не влазить у буфер FFmpeg, і повернутись до нього в каналі
    // той уже не може. До трьох секунд — просто читає, а далі — вже перемотує.
    let real = "-s 1280x720 -qp 8 -movflags +faststart";
    let real = world.film("real.mp4", 4, real);
    let line = format!("2 video/mp4 film:1280x720:4 {real}");
    let (real, _) = world.letter(session, &line);
    for (take, from, frames) in [(20, 0, 120), (21, 200, 114), (22, 3000, 30)] {
        session.say(&format!("film {PERSON} {real} {from} {take} 0 640"));
        begins(session, take, "640x360", 4, false);
        assert_eq!(played(session, take), frames, "from {from}");
    }

    // Індекс у кінці, а перед ним — 30 МіБ, які не потрібні: їх сервер і не віддає.
    let big = world.base.join("big.mp4");
    // А в ньому ще й доріжка часу, як у відео з камер.
    let late = std::fs::read(world.film("late.mp4", 2, "-timecode 01:00:00:00")).unwrap();
    let index = late.windows(4).rposition(|word| word == b"moov").unwrap() - 4;
    let hole = 30_u32 << 20;
    let mut bytes = late[..index].to_vec();
    bytes.extend(hole.to_be_bytes());
    bytes.extend(b"free");
    bytes.resize(index + hole as usize, 0);
    bytes.extend(&late[index..]);
    std::fs::write(&big, bytes).unwrap();
    let line = format!("2 video/mp4 film:128x72:2 {}", big.display());
    let (big, _) = world.letter(session, &line);
    world.server.said();
    let begin = Instant::now();
    session.say(&format!("film {PERSON} {big} 0 4 0 640"));
    begins(session, 4, "128x72", 2, false);
    println!(
        "    play: a film from the server began in {} ms",
        begin.elapsed().as_millis()
    );
    assert_eq!(played(session, 4), 60);
    let parts = gave(world);
    assert!((1..8).contains(&parts), "{parts}");

    let line = format!("2 video/mp4 gif:128x72:2 {path}");
    let (gif, media) = world.letter(session, &line);
    assert_eq!(media, "Gif 2 0 false");
    session.say(&format!("film {PERSON} {gif} 0 5 0 640"));
    session.wait_for(&["frames 5 300"], LIMIT);
    // Четверте — ні, і про це кажуть; два однакові — будь ласка.
    session.say(&format!("film {PERSON} {gif} 0 6 0 640"));
    session.say(&format!("film {PERSON} {gif} 0 7 0 640"));
    session.wait_for(&["frames 7 100"], LIMIT);
    session.say(&format!("film {PERSON} {id} 0 8 0 640"));
    assert_eq!(over(session, 8), "Some(File(Busy))");
    assert_eq!(helpers(core).len(), 3);
    for take in 5..8 {
        session.say(&format!("stop-film {take}"));
        assert_eq!(over(session, take), "Some(File(Cancelled))");
    }
    quiet(core);

    for (name, bytes) in [
        ("noise.mp4", vec![0x1a; 5000]),
        ("cut.mp4", late[..late.len() / 2].to_vec()),
    ] {
        let broken = world.base.join(name);
        std::fs::write(&broken, bytes).unwrap();
        let line = format!("2 video/mp4 film:128x72:2 {}", broken.display());
        let (id, _) = world.letter(session, &line);
        session.say(&format!("film {PERSON} {id} 0 9 1 640"));
        assert_eq!(over(session, 9), "Some(File(Unreadable))");
    }
    quiet(core);
}

/// Одноразові відео й голосове: лише з пам'яті, лише доки їх не закрили, і вдруге — вже ні.
fn once(world: &mut World, core: &Core, session: &mut Stub) {
    let path = world.film("once.mp4", 2, "");
    let line = format!("2 video/mp4 round:128x128:2:30 {path}");
    let (id, media) = world.once(session, &line);
    assert_eq!(media, "none");
    // Не відкрите — не показується нічим.
    session.say(&format!("film {PERSON} {id} 0 20 0 640"));
    assert_eq!(over(session, 20), "Some(File(Gone))");
    session.say(&format!("once {PERSON} {id}"));
    session.wait_for(&[&format!("once {PERSON} {id} 30 Round 2")], LIMIT);
    for take in [21, 22] {
        session.say(&format!("film {PERSON} {id} 0 {take} 0 640"));
        begins(session, take, "128x128", 2, false);
        assert_eq!(over(session, take), "None");
    }
    session.say(&format!("film {PERSON} {id} 0 23 0 640"));
    session.wait_for(&["film 23 "], LIMIT);
    session.say("close-once");
    assert_eq!(over(session, 23), "Some(File(Cancelled))");
    session.say(&format!("film {PERSON} {id} 0 24 0 640"));
    assert_eq!(over(session, 24), "Some(File(Gone))");
    session.say(&format!("once {PERSON} {id}"));
    session.wait_for(&["no-picture Once "], LIMIT);
    quiet(core);
    core.assert_files_clean();
}

/// Вибране відео йде як відео: зібране заново, без того, що дописала камера, і з обкладинкою.
/// Невідоме нам — файлом, а одноразове диска не торкається.
fn sending(world: &mut World, core: &Core, session: &mut Stub) {
    let tags = "-metadata location=+50.4500+030.5233/ -timecode 01:00:00:00";
    let path = world.film("camera.mp4", 2, tags);
    let size = std::fs::metadata(&path).unwrap().len();
    let cover = world.made(
        "cover.jpg",
        "-f lavfi -i color=red:s=64x36:d=1 -frames:v 1 -f mjpeg",
    );
    let cover_size = std::fs::metadata(&cover).unwrap().len();
    let pick_film = |world: &World, session: &mut Stub| {
        let picked = world.pick(session, &path);
        assert_eq!(picked, format!("picked 0/1 {size} true 2 false camera.mp4"));
        // Перший кадр — картинкою.
        let first = session.wait_for(&["picture ", "no-picture "], LIMIT);
        assert!(first.starts_with("picture Picked 0 0 "), "{first}");
        session.say(&format!("as-photo 0 {cover}"));
    };
    let queued = |session: &mut Stub| {
        let (id, _, delivery, _) = next_message(session);
        assert!(id < 0 && delivery == "Pending", "{id} {delivery}");
        id
    };
    let delivered = |session: &mut Stub, queued: i64| loop {
        let (id, was, ..) = message(&session.wait_for(&["message "], LIMIT));
        if id > 0 && was == queued {
            return id;
        }
    };

    // Доки не надіслане, обкладинка — своя, з черги.
    world.server.say("mute on");
    pick_film(world, session);
    session.say(&format!("send-picked {PERSON} 0 подорож"));
    let waits = queued(session);
    let shown = |session: &mut Stub, id: i64| {
        session.say(&format!("show {PERSON} {id}"));
        let line = session.wait_for(&["picture ", "no-picture "], LIMIT);
        let right = format!("picture Message {PERSON} {id} {cover_size} ");
        assert!(line.starts_with(&right), "{line}");
    };
    shown(session, waits);
    world.server.say("mute off");
    world.server.say("drop");
    let sent = world.server.expect("media video ");
    let words: Vec<_> = sent.split(' ').collect();
    // Байти, сума, строк одноразового, сторони, секунди, обкладинка.
    let cover_words = cover_size.to_string();
    assert_eq!(words[2..], ["0", "128x72", "2", &cover_words], "{sent}");
    assert!(words[0].parse::<u64>().unwrap() < size, "{sent}");
    let id = delivered(session, waits);
    world.server.said();
    session.say(&format!("film {PERSON} {id} 0 60 0 64"));
    begins(session, 60, "64x36", 2, false);
    assert_eq!(played(session, 60), 60);
    let said = world.server.said();
    let gave = said.iter().any(|line| line.starts_with("gave "));
    assert!(!gave, "our own film was downloaded: {said:?}");
    shown(session, id);

    // Без обкладинки від UI — той самий файл, байт у байт.
    world.pick(session, &path);
    session.wait_for(&["picture "], LIMIT);
    session.say(&format!("send-picked {PERSON} 0"));
    let waits = queued(session);
    let sent = world.server.expect("media ");
    assert!(sent.starts_with(&format!("file {size} ")), "{sent}");
    delivered(session, waits);

    pick_film(world, session);
    session.say(&format!("send-once {PERSON} 10"));
    let waits = queued(session);
    let sent = world.server.expect("media video ");
    assert!(sent.ends_with(" 10 128x72 2 0"), "{sent}");
    delivered(session, waits);

    // Кодек, якого не беремо: декодер його й не бачить.
    let strange = world.film("strange.mp4", 1, "-c:v mpeg4");
    let picked = world.pick(session, &strange);
    assert!(picked.ends_with(" false 0 true strange.mp4"), "{picked}");
    session.say("unpick");
    // Скасоване посеред обкладинки не лишає по собі процесу.
    session.say("pick");
    let call = world.portal.call();
    let uri = format!("file://{path}");
    world.portal.emit(chosen(&handle_of(&call), &[&uri]));
    session.say("unpick");
    quiet(core);
    core.assert_files_clean();
}

/// Відео зі звуком триває стільки, скільки мусить, а звучить завжди щось одне.
fn loud_films(world: &mut World, pipewire: &PipeWire, core: &Core, session: &mut Stub) {
    let path = world.film("loud.mp4", 3, "");
    let line = format!("2 video/mp4 round:128x128:3 {path}");
    let (id, media) = world.letter(session, &line);
    assert_eq!(media, "Round 3 0 true");
    world.server.said();
    session.say(&format!("film {PERSON} {id} 0 30 1 640"));
    begins(session, 30, "128x128", 3, true);
    let begin = Instant::now();
    within("nothing plays", || pipewire.players() == 1);
    assert_eq!(world.server.expect("heard "), format!("{PERSON} {id}"));
    assert_eq!(over(session, 30), "None");
    let long = begin.elapsed().as_millis();
    println!("    play: 3 s of a loud film took {long} ms");
    assert!((2900..4300).contains(&long), "{long}");
    // Друге зі звуком спиняє перше, голосове — друге, а беззвучне не заважає нікому.
    session.say(&format!("film {PERSON} {id} 0 31 1 640"));
    session.wait_for(&["film 31 "], LIMIT);
    session.say(&format!("film {PERSON} {id} 0 32 1 640"));
    // Про спинене ядро каже раніше, ніж про нове.
    assert_eq!(over(session, 31), "Some(File(Cancelled))");
    session.wait_for(&["film 32 "], LIMIT);
    let voice = world.voice("after.ogg", 2);
    let (voice, _) = world.letter(session, &format!("2 audio/ogg 2 {voice}"));
    session.say(&format!("voice {PERSON} {voice} 0 100"));
    assert_eq!(over(session, 32), "Some(File(Cancelled))");
    session.wait_for(&["playing "], LIMIT);
    session.say(&format!("film {PERSON} {id} 0 33 0 640"));
    assert_eq!(over(session, 33), "None");
    assert_eq!(silent(session, voice), (0, "None".into()));
    // Одноразове голосове замовкає разом зі своїм екраном.
    let voice = world.voice("once.ogg", 9);
    let (id, _) = world.once(session, &format!("2 audio/ogg 9:30 {voice}"));
    session.say(&format!("once {PERSON} {id}"));
    session.wait_for(&[&format!("once {PERSON} {id} 30 Voice 9")], LIMIT);
    session.say(&format!("voice {PERSON} {id} 0 100"));
    session.wait_for(&["playing "], LIMIT);
    session.say("close-once");
    silent(session, id);
    quiet(core);
    core.assert_files_clean();
}

fn silent(session: &mut Stub, id: i64) -> (u32, String) {
    let line = session.wait_for(&["silent "], LIMIT);
    let rest = line.strip_prefix(&format!("silent {PERSON} {id} "));
    let (at, trouble) = rest.expect(&line).split_once(' ').unwrap();
    (at.parse().unwrap(), trouble.to_owned())
}

/// Голосове справді звучить і триває стільки, скільки мусить; «прослухано» дізнаються всі.
fn playing(world: &mut World, pipewire: &PipeWire, core: &Core, session: &mut Stub, id: i64) {
    world.server.said();
    let play = |session: &mut Stub, id, from, speed| {
        session.say(&format!("voice {PERSON} {id} {from} {speed}"));
        session.wait_for(&["playing "], LIMIT);
        Instant::now()
    };
    let begin = play(session, id, 0, 100);
    within("nothing plays", || pipewire.players() == 1);
    let heard = session.wait_for(&["media "], LIMIT);
    assert_eq!(heard, format!("media {id} Voice 2 63 false"));
    assert_eq!(world.server.expect("heard "), format!("{PERSON} {id}"));
    assert_eq!(silent(session, id), (0, "None".into()));
    let long = begin.elapsed().as_millis();
    let begin = play(session, id, 0, 200);
    assert_eq!(silent(session, id), (0, "None".into()));
    let fast = begin.elapsed().as_millis();
    println!("    play: 2 s of voice took {long} ms, at double speed {fast} ms");
    assert!((1900..3200).contains(&long) && (900..2100).contains(&fast));
    // Пауза — і далі з того самого місця.
    play(session, id, 0, 100);
    std::thread::sleep(Duration::from_millis(900));
    session.say("hush");
    let (at, trouble) = silent(session, id);
    assert!((850..1300).contains(&at) && trouble == "None", "{at}");
    let begin = play(session, id, at, 100);
    assert_eq!(silent(session, id), (0, "None".into()));
    assert!(begin.elapsed() < Duration::from_millis(2100));
    // Зіпсоване — саме зіпсоване, а не «немає звуку», і «заграло» про нього не кажуть.
    let broken = world.base.join("broken.ogg");
    std::fs::write(&broken, [0x4f; 5000]).unwrap();
    let line = format!("2 audio/ogg 9 {}", broken.display());
    let (id, _) = world.letter(session, &line);
    session.say(&format!("voice {PERSON} {id} 0 100"));
    let line = session.wait_for(&["playing ", "silent "], LIMIT);
    assert_eq!(
        line,
        format!("silent {PERSON} {id} 0 Some(File(Unreadable))")
    );
    quiet(core);
    let said = world.server.said();
    assert!(
        !said.iter().any(|line| line.starts_with("heard")),
        "{said:?}"
    );
}

/// Карта чує тон, і він доходить до сервера голосовим; коротке й забуте — ні.
fn recording(world: &mut World, pipewire: &PipeWire, core: &Core, session: &mut Stub) {
    let tone = world.made(
        "tone.raw",
        "-f lavfi -i sine=frequency=440:duration=20:sample_rate=48000 -ac 1 -af volume=8 \
         -f s16le",
    );
    let mut source = pipewire
        .command("pw-cat")
        .args(["--playback", "--raw", "--format", "s16", "--channels", "1"])
        .args(["--rate", "48000", &tone])
        .spawn()
        .unwrap();
    within("no tone", || pipewire.players() == 1);
    session.say("record");
    let mut level = 0;
    let mut at = 0;
    while at < 1500 {
        let line = session.wait_for(&["recording ", "not-recording "], LIMIT);
        let line = line.strip_prefix("recording ").expect(&line);
        let (ms, loud) = line.split_once(' ').unwrap();
        at = ms.parse().unwrap();
        level = level.max(loud.parse::<u8>().unwrap());
    }
    assert!(level > 5, "{level}");
    assert_eq!(pipewire.listeners(), 1);
    session.say(&format!("send-record {PERSON} 0"));
    let done = session.wait_for(&["not-recording "], LIMIT);
    assert_eq!(done, "not-recording None");
    // Мікрофон вимкнено одразу, а не колись.
    within("still listening", || pipewire.listeners() == 0);
    let sent = world.server.expect("media voice ");
    let words: Vec<_> = sent.split(' ').collect();
    // Байти, сума, строк одноразового, секунди, довжина хвилі.
    let size: u32 = words[0].parse().unwrap();
    assert!((3000..40_000).contains(&size), "{sent}");
    assert_eq!(words[2..], ["0", "2", "63"], "{sent}");
    let whole = session.wait_for(&["media "], LIMIT);
    assert!(whole.contains(" Voice 2 63 "), "{whole}");

    // Одноразове: сервер знає, що голосове зникне, а на диск воно не лягає.
    session.say("record");
    while {
        let line = session.wait_for(&["recording "], LIMIT);
        line.split(' ').nth(1).unwrap().parse::<u32>().unwrap() < 1000
    } {}
    session.say(&format!("send-record {PERSON} 0 1"));
    let done = session.wait_for(&["not-recording "], LIMIT);
    assert_eq!(done, "not-recording None");
    let sent = world.server.expect("media voice ");
    assert!(sent.contains(" 2147483647 1 "), "{sent}");

    world.server.said();
    for (command, answer) in [
        ("send-record 5 0", "not-recording Some(TooShort)"),
        ("drop-record", "not-recording None"),
    ] {
        session.say("record");
        session.wait_for(&["recording "], LIMIT);
        session.say(command);
        assert_eq!(session.wait_for(&["not-recording "], LIMIT), answer);
        within("still listening", || pipewire.listeners() == 0);
    }
    quiet(core);
    let said = world.server.said();
    assert!(
        !said.iter().any(|line| line.starts_with("took")),
        "{said:?}"
    );
    // Мікрофон висмикнули: людина дізнається одразу, а сказане досі ще можна надіслати.
    session.say("record");
    let mut at = 0;
    while at < 1000 {
        let line = session.wait_for(&["recording "], LIMIT);
        at = line.split(' ').nth(1).unwrap().parse().unwrap();
    }
    let ours = helpers(core);
    let (microphone, _) = ours.iter().find(|(_, name)| name == "pw-cat").unwrap();
    kill(*microphone, rustix::process::Signal::KILL);
    let kept = session.wait_for(&["recorded ", "not-recording "], LIMIT);
    let kept = kept.strip_prefix("recorded ").expect(&kept);
    assert!(kept.parse::<u32>().unwrap() >= at, "{kept}");
    session.say(&format!("send-record {PERSON} 0"));
    let done = session.wait_for(&["not-recording "], LIMIT);
    assert_eq!(done, "not-recording None");
    world.server.expect("media voice ");
    quiet(core);
    source.kill().unwrap();
    source.wait().unwrap();
}

/// На екрані інший акаунт: тиша одразу, мікрофон ніхто не слухає, а вже надіслане голосове йде від
/// того, хто його записав.
fn leaving(world: &mut World, pipewire: &PipeWire, core: &Core, session: &mut Stub) {
    let there = |session: &mut Stub| {
        session.say("add-account");
        session.wait_for(&["switched"], LIMIT);
    };
    let back = |session: &mut Stub| {
        session.say("switch 1");
        session.wait_for(&["switched"], LIMIT);
        session.wait_for(&["account "], LIMIT);
        // Одна частина, без гортання: посеред нього голосове могло б стати надісланим.
        open_chat(session, PERSON, 1)
    };
    let long = world.voice("left.ogg", 30);
    let (id, _) = world.letter(session, &format!("2 audio/ogg 30 {long}"));
    session.say(&format!("voice {PERSON} {id} 0 100"));
    session.wait_for(&["playing "], LIMIT);
    within("nothing plays", || pipewire.players() == 1);
    there(session);
    quiet(core);
    within("still playing", || pipewire.players() == 0);
    back(session);

    world.server.said();
    for sent in [false, true] {
        session.say("record");
        let mut at = 0;
        while at < 1000 {
            let line = session.wait_for(&["recording ", "not-recording "], LIMIT);
            let line = line.strip_prefix("recording ").expect(&line);
            at = line.split(' ').next().unwrap().parse().unwrap();
        }
        if sent {
            session.say(&format!("send-record {PERSON} 0"));
        }
        there(session);
        within("still listening", || pipewire.listeners() == 0);
        quiet(core);
        if sent {
            world.server.expect("media voice ");
        } else {
            let said = world.server.said();
            let took = said.iter().any(|line| line.starts_with("took"));
            assert!(!took, "{said:?}");
        }
        // Відповідь сервера могла ще не дійти, але надісланим голосове стати мусить.
        let last = back(session).last().copied();
        if let Some(queued) = last.filter(|id| *id < 0) {
            assert!(sent, "a voice nobody sent is in the chat");
            while next_message(session).1 != queued {}
        }
    }
}

/// Блокування посеред голосового й посеред запису: тиша одразу, а в пам'яті й на диску — нічого.
fn locking(world: &mut World, pipewire: &PipeWire, core: &Core, mut session: Stub) -> Stub {
    let long = world.voice("long.ogg", 30);
    let (id, _) = world.letter(&mut session, &format!("2 audio/ogg 30 {long}"));
    // Непрочитаного назбиралось на півсторінки: чат відкрився б на його початку, і про нове внизу ядро
    // мовчало б, доки людина туди не догорне (C8).
    session.say(&format!("read {PERSON} {id}"));
    session.say(&format!("voice {PERSON} {id} 0 100"));
    session.wait_for(&["playing "], LIMIT);
    within("nothing plays", || pipewire.players() == 1);
    let screen = lock_online(core, session);
    quiet(core);
    within("still playing", || pipewire.players() == 0);
    core.assert_clean("a voice was playing");
    core.assert_files_clean();

    // І посеред відео, з одноразовим у пам'яті.
    let mut session = unlock(core, screen, 0);
    open_chat(&mut session, PERSON, 60);
    let path = world.film("locked.mp4", 20, "");
    let line = format!("2 video/mp4 round:128x128:20:30 {path}");
    let (id, _) = world.once(&mut session, &line);
    session.say(&format!("once {PERSON} {id}"));
    session.wait_for(&["once "], LIMIT);
    session.say(&format!("film {PERSON} {id} 0 40 1 640"));
    session.wait_for(&["film 40 "], LIMIT);
    let screen = lock_online(core, session);
    quiet(core);
    within("still playing", || pipewire.players() == 0);
    core.assert_clean("a one-time film was playing");
    core.assert_files_clean();

    let mut session = unlock(core, screen, 0);
    open_chat(&mut session, PERSON, 60);
    session.say("record");
    session.wait_for(&["recording "], LIMIT);
    let screen = lock_online(core, session);
    quiet(core);
    within("still listening", || pipewire.listeners() == 0);
    core.assert_clean("a voice was being recorded");

    let mut session = unlock(core, screen, 0);
    open_chat(&mut session, PERSON, 60);
    session
}

/// Поки грає те, що людина ввімкнула, профіль не блокується, хоч вона нічого й не чіпає. Лише поки
/// воно справді грає, вікно живе й видно блокування екрана. Хвилини тут — секунди.
pub fn awake(base: &Path) {
    const LONG: Duration = Duration::from_secs(8);
    // Без проміжку між словами: останнє могло бути раніше за початок заміру.
    const IDLE: Duration = Duration::from_millis(1500);
    let pipewire = Path::new(FFMPEG)
        .exists()
        .then(|| PipeWire::start("awake"))
        .flatten();
    let Some(mut pipewire) = pipewire else {
        println!("    awake: немає {FFMPEG} чи PipeWire з pw-cat --raw, сценарій пропущено");
        return;
    };
    vault_with_duress(base);
    let bus = Bus::start("awake");
    let session_bus = SessionBus::start("live-awake");
    let mut world = World {
        server: Server::start(),
        portal: FakePortal::start(&session_bus.socket, Script::Predicted),
        base: base.to_owned(),
    };
    let core = world.server.core_with(base, |command| {
        command
            .env("XDG_RUNTIME_DIR", &pipewire.dir)
            .env("KG_DEV_SESSION_BUS", &session_bus.socket)
            .env("KG_DEV_BUS", &bus.socket)
            .env("KG_DEV_HASTE", "1");
    });
    let enter = |screen: Stub| {
        let mut session = unlock(&core, screen, 0);
        session.say("set 60");
        session
    };
    let mut screen = core.ui();
    screen.expect("locked");
    let mut session = enter(screen);
    log_in(&mut session);
    wait_chats(&mut session);
    open_chat(&mut session, PERSON, 60);
    let voice = world.voice("awake.ogg", 7);
    let voice = world
        .letter(&mut session, &format!("2 audio/ogg 7 {voice}"))
        .0;
    // Те саме, але зі слів відправника воно триває мить: далі відлік іде, як завжди.
    let liar = world.voice("liar.ogg", 60);
    let liar = world
        .letter(&mut session, &format!("2 audio/ogg 0 {liar}"))
        .0;
    let film = world.film("awake.mp4", 7, "");
    let line = format!("2 video/mp4 film:128x72:7 {film}");
    let film = world.letter(&mut session, &line).0;
    let voice = format!("voice {PERSON} {voice} 0 100");
    let liar = format!("voice {PERSON} {liar} 0 100");
    let film = format!("film {PERSON} {film} 0 70 1 640");

    // Вмикає й каже «вікно живе», доки `limit`. Через скільки ядро вбило вікно; `None` — не вбило.
    let hold = |session: &mut Stub, what: &str, limit: Duration, says: bool| {
        session.say(what);
        session.wait_for(&["playing ", "film 70 "], LIMIT);
        session.say("set 2");
        session.wait_for(&["settings false false false 2"], LIMIT);
        let begin = Instant::now();
        while begin.elapsed() < limit {
            if !alive(session.pid) {
                return Some(begin.elapsed());
            }
            if says {
                // Вбити могли саме зараз.
                let _ = writeln!(session.to, "filming");
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        None
    };
    let again = |session: Stub| {
        let mut screen = core.ui();
        screen.expect("locked");
        session.assert_dead();
        let mut session = enter(screen);
        open_chat(&mut session, PERSON, 60);
        session
    };

    let took = hold(&mut session, &voice, LONG, true);
    // Тримало б — то не менш ніж сім секунд звуку й ще дві: зайнятій машині лишається запас.
    let soon = |took: Option<Duration>| took.is_some_and(|t| t > IDLE && t < IDLE * 4);
    assert!(soon(took), "no one watches the screen: {took:?}");
    session = again(session);
    // Уже після входу: сказане під час нього ніхто б не почув.
    let _logind = FakeLogind::start(&bus.socket);
    session.say("set 60");
    session.wait_for(&["status false false"], LIMIT);
    for what in [&voice, &film] {
        let took = hold(&mut session, what, Duration::from_secs(5), true);
        assert_eq!(took, None, "locked while it plays: {what}");
        // Дограло — і відлік знову йде.
        let took = hold_words(&mut session, LONG);
        assert!(took.is_some_and(|t| t > IDLE), "after the end: {took:?}");
        session = again(session);
        let took = hold(&mut session, what, LONG, false);
        assert!(soon(took), "a hung window: {took:?}");
        session = again(session);
    }
    let took = hold(&mut session, &liar, LONG, true);
    assert!(soon(took), "of an unknown length: {took:?}");
    drop(again(session));
    pipewire.stop();
}

/// Вікно каже, що живе, і нічого більше.
fn hold_words(session: &mut Stub, limit: Duration) -> Option<Duration> {
    let begin = Instant::now();
    while begin.elapsed() < limit {
        if !alive(session.pid) {
            return Some(begin.elapsed());
        }
        let _ = writeln!(session.to, "filming");
        std::thread::sleep(Duration::from_millis(300));
    }
    None
}
