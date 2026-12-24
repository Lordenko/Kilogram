//! Системні сповіщення (`AUDIT.md` D88): коли вони є, що кажуть і що по них не лишається. Їх
//! показує підставна програма на приватній шині: на екрані людини нічого не з'являється.

use super::bus::Bus;
use super::chats::{self, GROUP, PERSON, Server, next_message, open_chat, type_in};
use super::fake_notify::{Asked, FakeNotify};
use super::*;

/// Назва чату: довга, щоб пошук у пам'яті щось доводив.
const NAME: &str = "KG-NAME-7c1e, котрої після блокування ніде немає";
const PLAIN: &str = "New message";
const FOREVER: i32 = i32::MAX;
/// Те саме сповіщення не оновлюється частіше, ніж раз на три секунди.
const AGAIN: Duration = Duration::from_millis(3200);

struct Scene {
    server: Server,
    service: FakeNotify,
}

impl Scene {
    /// Наступне показане: номер, кого заступило, заголовок, другий рядок.
    fn shown(&self) -> (u32, u32, String, String) {
        match self.service.next() {
            Asked::Show {
                id,
                replaces,
                title,
                body,
                urgency: 1,
            } => (id, replaces, title, body),
            other => panic!("unexpected: {other:?}"),
        }
    }

    fn plain(&self) -> u32 {
        let (id, _, title, body) = self.shown();
        assert_eq!((title.as_str(), body.as_str()), (PLAIN, ""));
        id
    }

    fn named(&self, name: &str) -> u32 {
        let (id, _, title, body) = self.shown();
        assert_eq!((title.as_str(), body.as_str()), (name, PLAIN));
        id
    }

    /// Зникло з екрана й з історії.
    fn gone(&self, id: u32) {
        assert_eq!(self.service.next(), Asked::Close(id));
        assert_eq!(self.service.next(), Asked::Forget(id));
    }

    fn silent(&self) {
        let more: Vec<_> = self.service.asked.try_iter().collect();
        assert!(more.is_empty(), "{more:?}");
    }

    /// Надсилає й чекає, доки ядро це записало: про нове в чаті, який видно, воно каже вікну.
    fn say(&mut self, session: &mut Stub, what: &str, text: &str) {
        self.server.say(&format!("{what} {text}"));
        while next_message(session).3 != text {}
    }
}

pub fn run(base: &Path) {
    let begin = Instant::now();
    let done = |what: &str| println!("{:>7.2?}  {what}", begin.elapsed());
    let bus = Bus::start("live-notes");
    let mut scene = Scene {
        server: Server::start(),
        service: FakeNotify::start(&bus.socket, "dunst"),
    };
    scene.server.say(&format!("rename {PERSON} {NAME}"));
    let core = scene.server.core_with(base, |command| {
        command.env("KG_DEV_SESSION_BUS", &bus.socket);
    });
    let mut setup = core.ui();
    setup.expect("setup");
    setup.say(&format!("create 1 {PASSWORD}"));
    let mut session = core.ui_from("hello", CREATION);
    session.expect("session");
    session.wait_for(&["notify Plain"], LIMIT);
    chats::log_in(&mut session);
    chats::wait_chats(&mut session);
    for scope in ["people", "groups", "channels"] {
        scene.server.expect(&format!("asked hush {scope}"));
    }
    open_chat(&mut session, PERSON, 20);

    plain(&mut scene, &mut session);
    done("a message says nothing but that it came, and only behind the window");
    named(&mut scene, &mut session);
    done("a name is shown when it is asked for, and muted chats are silent");
    opened(&mut scene, &mut session);
    done("a click opens the chat, in another account too");
    locked(&mut scene, &core, session);
    done("the lock takes everything away, and a locked core says only the general");
}

fn plain(scene: &mut Scene, session: &mut Stub) {
    let person = format!("say {PERSON}");
    // Людина дивиться на вікно.
    scene.say(session, &person, "видно й так");
    scene.silent();
    session.say("blurred");
    scene.say(session, &person, "перше");
    let id = scene.plain();
    // Ще одне в ту саму мить не блимає вдруге.
    scene.say(session, &person, "друге");
    scene.silent();
    // А жвавий чат не мовчить, доки не стихне (`AUDIT.md` C164).
    let begin = Instant::now();
    let again = loop {
        assert!(begin.elapsed() < AGAIN * 2, "a busy chat went silent");
        scene.say(session, &person, "ще");
        if let Ok(asked) = scene.service.asked.recv_timeout(Duration::from_secs(1)) {
            break asked;
        }
    };
    assert!(matches!(again, Asked::Show { replaces, .. } if replaces == id));
    // Прочитане на іншому пристрої вже не новина.
    scene.server.say(&format!("read-there {PERSON}"));
    scene.gone(id);
    scene.say(session, &person, "третє");
    let id = scene.plain();
    // Вийшов час: в історії його теж не мусить бути.
    scene.service.closed(id, 1);
    assert_eq!(scene.service.next(), Asked::Forget(id));
    std::thread::sleep(AGAIN);
    scene.say(session, &person, "четверте");
    let next = scene.plain();
    assert_ne!(next, id);
    session.say("focused");
    scene.gone(next);
}

fn named(scene: &mut Scene, session: &mut Stub) {
    let person = format!("say {PERSON}");
    session.say("blurred");
    scene.say(session, &person, "ще без імені");
    let id = scene.plain();
    // Іншого вигляду — вже не те сповіщення.
    session.say("notify names");
    session.wait_for(&["notify Names"], LIMIT);
    scene.gone(id);
    scene.say(session, &person, "з іменем");
    let person_note = scene.named(NAME);
    scene.server.say(&format!("say {GROUP} у групі"));
    let group_note = scene.named("Клуб");
    session.say("focused");
    scene.gone(person_note);
    scene.gone(group_note);

    session.say("blurred");
    scene.server.say(&format!("hush groups {FOREVER}"));
    scene.server.say(&format!("hush {PERSON} {FOREVER}"));
    scene.server.say(&format!("say {GROUP} тихо"));
    scene.say(session, &person, "тихо");
    scene.silent();
    // Звертання чути й з вимкненого чату.
    scene.server.say(&format!("mention {GROUP} агов"));
    let id = scene.named("Клуб");
    scene.server.say(&format!("read-there {PERSON}"));
    session.say("focused");
    scene.gone(id);
    session.say("notify off");
    session.wait_for(&["notify Off"], LIMIT);
    session.say("blurred");
    scene.server.say(&format!("hush {PERSON} 0"));
    scene.say(session, &person, "вимкнено все");
    scene.silent();
    session.say("notify names");
    session.wait_for(&["notify Names"], LIMIT);
    session.say("focused");
}

fn opened(scene: &mut Scene, session: &mut Stub) {
    session.say("blurred");
    scene.say(session, &format!("say {PERSON}"), "відкрий");
    let id = scene.named(NAME);
    scene.service.open(id);
    session.wait_for(&[&format!("open-note {PERSON}")], LIMIT);
    session.say("focused");
    scene.gone(id);

    session.say("add-account");
    type_in(session, 1);
    session.wait_for(&["account Друга"], LIMIT);
    // Перший уже не на екрані, тож каже й тоді, коли вікно перед очима.
    scene.server.say(&format!("say {PERSON} першому"));
    let id = scene.named(NAME);
    scene.service.open(id);
    session.wait_for(&["switched"], LIMIT);
    session.wait_for(&["account Перевірка"], LIMIT);
    session.wait_for(&[&format!("open-note {PERSON}")], LIMIT);
    scene.gone(id);
    open_chat(session, PERSON, 20);
}

fn locked(scene: &mut Scene, core: &Core, mut session: Stub) {
    session.say("blurred");
    scene.say(&mut session, &format!("say {PERSON}"), "перед замком");
    let id = scene.named(NAME);
    let screen = lock_online(core, session);
    scene.gone(id);
    core.assert_clean("notes behind the lock");
    let hits = core.memory(NAME);
    assert!(hits.is_empty(), "a name is in memory: {hits:?}");

    scene.server.say(&format!("say {GROUP} у групі"));
    scene.server.say(&format!("say {PERSON} за замком"));
    let first = scene.plain();
    std::thread::sleep(AGAIN);
    scene.server.say(&format!("mention {GROUP} агов"));
    let (second, replaces, title, _) = scene.shown();
    assert_eq!((second, replaces, title.as_str()), (first, first, PLAIN));
    // Натиснути — побачити екран блокування, і більше нічого.
    scene.service.open(first);
    std::thread::sleep(Duration::from_millis(300));
    scene.silent();
    let mut session = unlock(core, screen, 0);
    scene.gone(first);
    session.wait_for(&["account Перевірка"], LIMIT);

    // Програма відмовила в одному й зависла на іншому: блокування однаково прибирає все
    // (`AUDIT.md` S171).
    session.say("blurred");
    scene.server.say(&format!("say {PERSON} ім'я"));
    let id = scene.named(NAME);
    scene.service.refuse_next();
    scene.server.say(&format!("say {GROUP} відмова"));
    scene.server.say(&format!("mention {GROUP} відмова"));
    assert_eq!(scene.service.next(), Asked::Refused);
    std::thread::sleep(AGAIN);
    scene.service.hold(true);
    scene.server.say(&format!("mention {GROUP} зависла"));
    // Не пауза: повільна машина не встигала, і блокування випереджало прохання (`AUDIT.md` W162).
    scene.service.wait_asked();
    let screen = lock_online(core, session);
    scene.service.hold(false);
    let late = scene.named("Клуб");
    scene.gone(id);
    scene.gone(late);
    let mut session = unlock(core, screen, 0);

    // Вимкнути й одразу заблокувати: останнє слово — за людиною, а не за диском (`AUDIT.md` S172).
    session.say("notify off");
    let _screen = lock_online(core, session);
    scene.server.say(&format!("say {PERSON} мовчки"));
    std::thread::sleep(Duration::from_millis(500));
    scene.silent();
}
