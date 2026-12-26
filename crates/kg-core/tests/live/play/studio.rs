//! Кружечок: камера намальована, а мікрофон — віртуальна карта. І обрізання відео перед надсиланням.

use super::*;

/// Пише кружечок, доки в ньому не буде `least` мілісекунд; повертає, скільки є.
fn film(session: &mut Stub, least: u32) -> u32 {
    session.say("round");
    loop {
        let line = session.wait_for(&["recording ", "not-recording "], LIMIT);
        let line = line.strip_prefix("recording ").expect(&line);
        let at = line.split(' ').next().unwrap().parse().unwrap();
        if at >= least {
            return at;
        }
    }
}

/// Обрізане відео йде без того, що відрізали, а на диск не лягає й на мить.
pub fn trimming(world: &mut World, core: &Core, session: &mut Stub) {
    // Опорний кадр — щосекунди.
    let path = world.film("trim.mp4", 4, "");
    let size = std::fs::metadata(&path).unwrap().len();
    let cover = world.made(
        "trim.jpg",
        "-f lavfi -i color=blue:s=64x36:d=1 -frames:v 1 -f mjpeg",
    );
    let picture = |session: &mut Stub| {
        let first = session.wait_for(&["picture ", "no-picture "], LIMIT);
        assert!(first.starts_with("picture Picked 0 0 "), "{first}");
    };
    let trim = |session: &mut Stub, from: u32, to: u32| {
        session.say(&format!("trim 0 {from} {to}"));
        session.wait_for(&["trimmed ", "not-trimmed "], LIMIT)
    };
    world.pick(session, &path);
    picture(session);
    let trimmed = trim(session, 1500, 3000);
    let left = trimmed.strip_prefix("trimmed 0 part 1000 3000 ");
    let left: u64 = left.expect(&trimmed).parse().unwrap();
    assert!(left < size, "{left} {size}");
    picture(session);
    // Відрізок нижче за один кадр — не відео: лишається попереднє.
    assert_eq!(trim(session, 2000, 2000), "not-trimmed 0");
    // Показ і далі дає все відео: межу, яку вже посунули, людина мусить мати чим повернути.
    session.say(&format!("film {} 0 0 70 0 64", kg_ipc::PICKED));
    begins(session, 70, "64x36", 4, false);
    assert_eq!(played(session, 70), 120);
    session.say(&format!("as-photo 0 {cover}"));
    session.say(&format!("send-picked {PERSON} 0"));
    let sent = world.server.expect("media video ");
    let words: Vec<_> = sent.split(' ').collect();
    let cover = std::fs::metadata(&cover).unwrap().len().to_string();
    assert_eq!(words[2..], ["0", "128x72", "2", &cover], "{sent}");
    assert_eq!(words[0], left.to_string(), "{sent}");
    while next_message(session).0 < 0 {}

    // Відрізане можна й повернути, доки не надіслано.
    world.pick(session, &path);
    picture(session);
    trim(session, 0, 1000);
    picture(session);
    // Кінця не чіпали: точної довжини, а звук трохи довший за кадри, вікно ще може й не знати.
    let whole = trim(session, 0, u32::MAX);
    assert!(whole.starts_with("trimmed 0 whole 0 "), "{whole}");
    picture(session);
    session.say("unpick");
    quiet(core);
    core.assert_files_clean();
}

fn cameras(core: &Core) -> Vec<u32> {
    let ours = helpers(core).into_iter();
    let cameras = ours.filter(|(_, name)| name == "kilogram-camera");
    cameras.map(|(pid, _)| pid).collect()
}

pub fn rounds(world: &mut World, pipewire: &PipeWire, core: &Core, mut session: Stub) -> Stub {
    session.say("round");
    // Себе людина бачить: кадр намальованої камери — сірий.
    let mut seen = (false, false);
    while seen != (true, true) {
        let line = session.wait_for(&["frame lens ", "recording ", "not-recording "], LIMIT);
        if let Some(frame) = line.strip_prefix("frame lens ") {
            assert_eq!(frame, "320x240 128");
            seen.0 = true;
        } else {
            let line = line.strip_prefix("recording ").expect(&line);
            let at: u32 = line.split(' ').next().unwrap().parse().unwrap();
            seen.1 = at >= 1500;
        }
    }
    assert_eq!((cameras(core).len(), pipewire.listeners()), (1, 1));
    session.say(&format!("send-record {PERSON} 0"));
    let done = session.wait_for(&["not-recording "], LIMIT);
    assert_eq!(done, "not-recording None");
    // Камера гасне, щойно людина надіслала.
    assert!(cameras(core).is_empty(), "the camera is still on");
    within("still listening", || pipewire.listeners() == 0);
    let sent = world.server.expect("media round ");
    let words: Vec<_> = sent.split(' ').collect();
    // Байти, сума, строк одноразового, сторони, секунди, обкладинка.
    assert_eq!(words[2..5], ["0", "384x384", "2"], "{sent}");
    assert!(words[5].parse::<u32>().unwrap() > 500, "{sent}");
    let whole = session.wait_for(&["media "], LIMIT);
    // Своє, якого ще не бачили; хвиля лишилась тут — серверу вона ні до чого.
    assert!(whole.ends_with(" Round 2 0 true"), "{whole}");
    let id = whole.split(' ').nth(1).unwrap().to_owned();
    quiet(core);
    // Надіслане грає тут же, зі звуком.
    session.say(&format!("film {PERSON} {id} 0 70 1 640"));
    let line = session.wait_for(&["film 70 ", "film-over 70 "], LIMIT);
    assert!(line.starts_with("film 70 384x384 "), "{line}");
    session.say("stop-film 70");
    session.wait_for(&["film-over 70 "], LIMIT);

    // Одноразовий: сервер знає, що він зникне, і що це кружечок.
    film(&mut session, 800);
    session.say(&format!("send-record {PERSON} 0 1"));
    let sent = world.server.expect("media round ");
    assert!(sent.contains(" 2147483647 384x384 1 "), "{sent}");
    session.wait_for(&["not-recording "], LIMIT);

    // Камери не стало: зняте ще можна надіслати, а мікрофон уже не слухає.
    let at = film(&mut session, 1000);
    let [camera] = cameras(core)[..] else {
        panic!("no camera");
    };
    kill(camera, rustix::process::Signal::KILL);
    let kept = session.wait_for(&["recorded ", "not-recording "], LIMIT);
    let kept = kept.strip_prefix("recorded ").expect(&kept);
    assert!(kept.parse::<u32>().unwrap() >= at, "{kept}");
    within("still listening", || pipewire.listeners() == 0);
    session.say("drop-record");
    let done = session.wait_for(&["not-recording "], LIMIT);
    assert_eq!(done, "not-recording None");
    quiet(core);

    // Блокування посеред запису: камера гасне, а знятого немає ніде.
    film(&mut session, 1000);
    let screen = lock_online(core, session);
    quiet(core);
    within("still listening", || pipewire.listeners() == 0);
    core.assert_clean("a round was being filmed");
    core.assert_files_clean();
    let mut session = unlock(core, screen, 0);
    open_chat(&mut session, PERSON, 60);
    session
}
