//! Аватари, очищення за видами й повне сховище: після пароля фото беруться зі сховища, а не з
//! мережі (F334), і показуються, навіть коли покласти їх ніде (`ARCHITECTURE.md` §1.16).

use super::chats::{GROUP, PERSON, Server, open_chat, wait_chats};
use super::*;

/// Маленьке фото, як його віддає сервер. Мітка — щоб знайти його й у пам'яті, й на диску.
fn face(seed: u8) -> Vec<u8> {
    let mut bytes = vec![seed; 12_000];
    bytes[..3].copy_from_slice(&[0xff, 0xd8, 0xff]);
    let marks = CANARY.repeat(20);
    bytes[100..100 + marks.len()].copy_from_slice(marks.as_bytes());
    bytes
}

/// Чат просить фото; рядок відповіді.
fn ask(session: &mut Stub, what: &str) -> String {
    session.say(what);
    session.wait_for(&["face ", "no-face "], LIMIT)
}

fn gave(server: &mut Server) -> usize {
    let said = server.said();
    said.iter().filter(|line| line.starts_with("gave")).count()
}

/// Скільки зайняли фото й аватари й чи забракло місця.
fn used(session: &mut Stub, line: &str) -> (u64, u64, bool) {
    session.say(line);
    let said = session.wait_for(&["cache "], LIMIT);
    let of = |kind: &str| {
        let part = said.split(' ').find_map(|part| part.strip_prefix(kind));
        part.unwrap().parse().unwrap()
    };
    (of("Photos="), of("Faces="), said.contains(" true "))
}

pub fn run(base: &Path) {
    vault_with_duress(base);
    let mut server = Server::start();
    let write = |name: &str, bytes: &[u8]| {
        let path = base.join(name);
        std::fs::write(&path, bytes).unwrap();
        path.display().to_string()
    };
    for (chat, photo) in [(PERSON, 71), (GROUP, 72)] {
        let path = write(&format!("{photo}.jpg"), &face(photo));
        server.say(&format!("face {chat} {photo} {path}"));
    }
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
    server.said();

    for (chat, photo) in [(PERSON, 71), (GROUP, 72)] {
        let line = ask(&mut session, &format!("face {chat}"));
        assert_eq!(line, format!("face {chat} {photo} 12000"));
    }
    assert_eq!(gave(&mut server), 2);
    let line = ask(&mut session, "face 7");
    assert_eq!(line, "no-face 7 Gone", "there is no photo");
    assert_eq!(gave(&mut server), 0);

    // Після блокування фото немає ні в пам'яті, ні відкритим на диску.
    assert!(!core.memory(CANARY).is_empty(), "the search sees nothing");
    let screen = lock_online(&core, session);
    core.assert_clean("avatars");
    core.assert_files_clean();

    // Після пароля — зі сховища, хоч сервер і мовчить.
    server.said();
    server.say("mute on");
    let mut session = unlock(&core, screen, 0);
    let begin = Instant::now();
    for (chat, photo) in [(PERSON, 71), (GROUP, 72)] {
        let line = ask(&mut session, &format!("face {chat}"));
        assert_eq!(line, format!("face {chat} {photo} 12000"));
    }
    println!("два аватари після пароля: {:?}", begin.elapsed());
    assert_eq!(gave(&mut server), 0, "they were downloaded again");
    server.say("mute off");
    server.say("drop");
    session.wait_online();
    wait_chats(&mut session);
    open_chat(&mut session, PERSON, 60);

    changed(&mut server, &mut session, &write);
    kinds(&mut server, &mut session, &write);
}

/// Фото змінили: показуємо нове, а старе в сховищі не лишається.
fn changed(server: &mut Server, session: &mut Stub, write: &dyn Fn(&str, &[u8]) -> String) {
    let path = write("73.jpg", &face(73));
    server.say(&format!("face {PERSON} 73 {path}"));
    server.say(&format!("say {PERSON} нове фото"));
    session.wait_for(&["message "], LIMIT);
    server.said();
    let line = ask(session, &format!("face {PERSON}"));
    assert_eq!(line, format!("face {PERSON} 73 12000"));
    assert_eq!(gave(server), 1);
    assert_eq!(used(session, "cache").1, 24_000);
}

/// Чиститься лише те, що назвали; без автозавантаження забутий аватар чекає на натиск.
fn kinds(server: &mut Server, session: &mut Stub, write: &dyn Fn(&str, &[u8]) -> String) {
    let mut photo = vec![0x5a; 30_000];
    photo[..3].copy_from_slice(&[0xff, 0xd8, 0xff]);
    let path = write("photo.jpg", &photo);
    server.say(&format!("photo {PERSON} 2 40x30 {path}"));
    let id = chats::next_message(session).0;
    let picture = format!("picture Message {PERSON} {id} 30000 ");
    let show = |session: &mut Stub| {
        session.say(&format!("show {PERSON} {id}"));
        session.wait_for(&["picture ", "no-picture "], LIMIT)
    };
    assert!(show(session).starts_with(&picture));
    let begin = Instant::now();
    while used(session, "cache").0 == 0 {
        assert!(begin.elapsed() < LIMIT, "the photo is not kept");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(used(session, "cache"), (30_000, 24_000, false));

    session.say("autoload off");
    session.wait_for(&["autoload false"], LIMIT);
    assert_eq!(used(session, "cache clear faces"), (30_000, 0, false));
    server.said();
    assert!(show(session).starts_with(&picture), "it went too");
    let line = ask(session, &format!("face {PERSON}"));
    assert_eq!(line, format!("no-face {PERSON} Off"));
    assert_eq!(gave(server), 0);
    let line = ask(session, &format!("face {PERSON} tap"));
    assert_eq!(line, format!("face {PERSON} 73 12000"));
    assert_eq!(used(session, "cache clear photos"), (0, 12_000, false));
    assert!(show(session).starts_with("no-picture"));
}
