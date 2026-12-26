//! Музика: черга, медіаклавіші на приватній шині й те, що після блокування на ній не лишається нічого.

use super::*;

use kg_platform_linux::dbus::conn::{BUS_NAME, BusError, Connection};
use kg_platform_linux::dbus::wire::{Message, Value};

/// Назва, якої на шині бути не може.
const TITLE: &str = "Співак-Невидимка — Пісня";
const NAME: &str = "org.mpris.MediaPlayer2.kilogram";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";

/// Інша програма того самого користувача: панель чи `playerctl`.
struct Panel(Connection);

impl Panel {
    fn new(bus: &SessionBus) -> Self {
        Self(Connection::connect(&bus.socket, LIMIT).unwrap())
    }

    fn owner(&mut self) -> Option<String> {
        let name = vec![Value::Str(NAME.into())];
        let ask = Message::method_call(
            BUS_NAME,
            "/org/freedesktop/DBus",
            BUS_NAME,
            "GetNameOwner",
            name,
        );
        match self.0.call(ask, BUS_NAME, LIMIT) {
            Ok(reply) => match reply.message.body.as_slice() {
                [Value::Str(owner)] => Some(owner.clone()),
                other => panic!("{other:?}"),
            },
            Err(BusError::NoOwner) => None,
            Err(e) => panic!("{e}"),
        }
    }

    fn call(&mut self, interface: &str, member: &str, body: Vec<Value>) -> Vec<Value> {
        let owner = self.owner().expect("no player on the bus");
        let path = "/org/mpris/MediaPlayer2";
        let ask = Message::method_call(NAME, path, interface, member, body);
        self.0.call(ask, &owner, LIMIT).unwrap().message.body
    }

    fn press(&mut self, key: &str) {
        assert_eq!(self.call(PLAYER, key, Vec::new()), []);
    }

    /// Усе, що про музику можна прочитати на шині.
    fn sees(&mut self) -> String {
        let all = "org.freedesktop.DBus.Properties";
        ["org.mpris.MediaPlayer2", PLAYER]
            .map(|interface| {
                let ask = vec![Value::Str(interface.into())];
                format!("{:?}", self.call(all, "GetAll", ask))
            })
            .concat()
    }
}

/// Чекає, доки пісня `id` стане такою; повертає, на якому вона місці й чому стоїть.
fn wait(session: &mut Stub, id: i64, stage: &str) -> (u32, String) {
    loop {
        let line = session.wait_for(&["music "], LIMIT);
        let words: Vec<_> = line.splitn(5, ' ').collect();
        if words[1..3] == [&id.to_string(), stage] {
            return (words[3].parse().unwrap(), words[4].to_owned());
        }
        assert!(!line.contains("Some("), "{line}");
    }
}

fn play(session: &mut Stub, id: i64, from: u32) {
    session.say(&format!("music play {PERSON} {id} {from}"));
    assert_eq!(wait(session, id, "Playing").0, from);
}

pub fn songs(
    world: &mut World,
    (pipewire, bus): (&PipeWire, &SessionBus),
    core: &Core,
    mut session: Stub,
) -> Stub {
    let mut panel = Panel::new(bus);
    let tone = "-f lavfi -i sine=frequency=440:sample_rate=44100";
    // Індекс `.m4a` — у кінці, як його й пише більшість програм.
    let mut ids = Vec::new();
    for (number, (name, mime, seconds, how)) in [
        ("one.mp3", "audio/mpeg", 2, "-c:a libmp3lame -f mp3"),
        ("two.m4a", "audio/mp4", 2, "-c:a aac -f ipod"),
        ("three.flac", "audio/x-flac", 30, "-c:a flac -f flac"),
    ]
    .into_iter()
    .enumerate()
    {
        let path = world.made(name, &format!("{tone}:duration={seconds} -ac 2 {how}"));
        let title = format!("{TITLE} {number}").replace(' ', "_");
        let line = format!("2 {mime} song:{title}:{seconds} {path}");
        let (id, media) = world.letter(&mut session, &line);
        assert_eq!(media, format!("Music {seconds} 0 false"));
        ids.push(id);
    }
    let [one, two, three] = ids[..] else {
        unreachable!()
    };
    session.say(&format!("read {PERSON} {three}"));
    assert_eq!(panel.owner(), None);

    // Перша дограє — друга починається сама.
    world.server.said();
    let begin = Instant::now();
    play(&mut session, one, 0);
    within("nothing plays", || pipewire.players() == 1);
    wait(&mut session, two, "Playing");
    let took = begin.elapsed().as_millis();
    assert!((1900..5000).contains(&took), "{took}");
    println!("    play: 2 s of a song and the start of the next one took {took} ms");
    let said = world.server.said();
    let heard = said.iter().any(|line| line.starts_with("heard"));
    assert!(!heard, "{said:?}");

    // Клавіші — з чужої програми; назв вона не бачить.
    within("no player on the bus", || panel.owner().is_some());
    panel.press("Next");
    wait(&mut session, three, "Playing");
    let seen = panel.sees();
    assert!(
        seen.contains("Playing") && seen.contains("NoTrack"),
        "{seen}"
    );
    for word in ["Невидимка", "Пісня", "xesam", "length", "three"] {
        assert!(!seen.contains(word), "{word}: {seen}");
    }
    std::thread::sleep(Duration::from_millis(700));
    panel.press("PlayPause");
    let (at, why) = wait(&mut session, three, "Paused");
    assert!((600..3000).contains(&at) && why == "None", "{at} {why}");
    quiet(core);
    within("a pause is loud", || pipewire.players() == 0);
    within("the panel sees no pause", || {
        panel.sees().contains("Paused")
    });
    session.say("music seek 20000");
    assert_eq!(wait(&mut session, three, "Paused").0, 20_000);
    panel.press("Play");
    assert_eq!(wait(&mut session, three, "Playing").0, 20_000);
    // Далеко від початку «попередня» — та сама спочатку, а на початку — справді попередня.
    panel.press("Previous");
    assert_eq!(wait(&mut session, three, "Playing").0, 0);
    panel.press("Previous");
    wait(&mut session, two, "Playing");

    // Голосове ставить музику на паузу, а не гасить.
    let voice = world.voice("over.ogg", 1);
    let line = format!("2 audio/ogg 1 {voice}");
    world.server.say(&format!("special {PERSON} {line}"));
    let id = next_message(&mut session).0;
    session.say(&format!("voice {PERSON} {id} 0 100"));
    wait(&mut session, two, "Paused");
    session.wait_for(&["playing "], LIMIT);
    silent(&mut session, id);
    session.say("music resume");
    wait(&mut session, two, "Playing");

    // Закрито — і програвача на шині немає.
    session.say("music close");
    session.wait_for(&["music none"], LIMIT);
    quiet(core);
    within("the name is still there", || panel.owner().is_none());

    // Блокування посеред пісні: ні звуку, ні імені на шині, ні назви в пам'яті.
    play(&mut session, three, 5000);
    within("no player on the bus", || panel.owner().is_some());
    let screen = lock_online(core, session);
    within("the bus still knows", || panel.owner().is_none());
    quiet(core);
    within("still playing", || pipewire.players() == 0);
    core.assert_clean("a song was playing");
    core.assert_files_clean();
    let mut session = unlock(core, screen, 0);
    open_chat(&mut session, PERSON, 60);
    assert_eq!(panel.owner(), None);
    session
}
