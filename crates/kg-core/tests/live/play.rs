//! Стікери, голосові й запис: декодує справжній FFmpeg у пісочниці, грає й слухає справжній `pw-cat`,
//! але карта — віртуальна, у власному PipeWire: мікрофона людини перевірка не чіпає.
//!
//! У файлах — мітки: після блокування їх не мусить бути ні в пам'яті ядра, ні на диску, а процесів
//! декодера й звуку — зовсім.

use super::chats::{PERSON, Server, log_in, next_message, open_chat, wait_chats};
use super::pipewire::{PipeWire, within};
use super::*;

const FFMPEG: &str = "/usr/bin/ffmpeg";

struct World {
    server: Server,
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
        if ours && ["ffmpeg", "pw-cat"].contains(&name) {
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
    let mut pipewire = PipeWire::start();
    let mut world = World {
        server: Server::start(),
        base: base.to_owned(),
    };
    let core = world.server.core_with(base, |command| {
        // Без власного PipeWire не буде жодного: мікрофон людини — не для перевірки.
        let nowhere = base.join("nowhere");
        let session = pipewire.as_ref().map_or(&nowhere, |pipewire| &pipewire.dir);
        command.env("XDG_RUNTIME_DIR", session);
    });
    let mut screen = core.ui();
    screen.expect("locked");
    let mut session = unlock(&core, screen, 0);
    log_in(&mut session);
    wait_chats(&mut session);
    open_chat(&mut session, PERSON, 60);

    stickers(&mut world, &mut session);
    clips(&mut world, &core, &mut session);
    let voice = world.voice("voice.ogg", 2);
    let line = format!("2 audio/ogg 2 {voice}");
    let (id, media) = world.letter(&mut session, &line);
    assert_eq!(media, "Voice 2 63 true");
    if let Some(pipewire) = &pipewire {
        playing(&mut world, pipewire, &core, &mut session, id);
        recording(&mut world, pipewire, &core, &mut session);
        leaving(&mut world, pipewire, &core, &mut session);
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
    session.say(&format!("voice {PERSON} {id} 0 100"));
    session.wait_for(&["playing "], LIMIT);
    within("nothing plays", || pipewire.players() == 1);
    let screen = lock_online(core, session);
    quiet(core);
    within("still playing", || pipewire.players() == 0);
    core.assert_clean("a voice was playing");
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
