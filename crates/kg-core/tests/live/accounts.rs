//! Кілька акаунтів: двоє на зв'язку одночасно, резервний, у який увійшли з основного профілю, і
//! пароль-примус, що його відкриває.

use super::chats::{PERSON, Server, next_message, open_chat, type_in, type_number};
use super::guard::deed;
use super::*;

const HIDDEN: &str = "KG-HIDDEN-0d77 пароль";
const DURESS: &str = "KG-DURESS-93fe пароль";
/// Лист у першому акаунті: після примусу його не мусить бути ніде.
const LETTER: &str = "KG-LETTER-41c8";

pub fn run(base: &Path) {
    let begin = Instant::now();
    let done = |what: &str| println!("{:>7.2?}  {what}", begin.elapsed());
    let mut server = Server::start();
    let core = server.core_with(base, |_| {});
    let mut setup = core.ui();
    setup.expect("setup");
    setup.say(&format!("create 1 {PASSWORD}"));
    let mut session = core.ui_from("hello", CREATION);
    session.expect("session");
    session = two(&mut server, session);
    done("two accounts are online, and only the shown one speaks");
    same(&mut session);
    done("nobody is added twice, and a login can be left");
    session = locked(&mut server, &core, session);
    done("both stay online behind the lock");
    session = flooded(&core, session);
    done("a flood of switches does not hold the lock back");
    session = hidden(&core, session);
    done("a hidden profile knows nothing of them, nor they of it");
    session = reserve(&mut server, &core, session);
    done("the reserve account is logged in from the main profile");
    session = lost(&mut server, session);
    done("an account ended elsewhere leaves without the others");
    duress(&mut server, &core, session, base);
    done("duress opens the reserve account and nothing else is left");
}

/// Список акаунтів, у якому є все з `parts`.
fn list(session: &mut Stub, parts: &[&str]) -> String {
    loop {
        let line = session.wait_for(&["accounts "], LIMIT);
        if parts.iter().all(|part| line.contains(part)) {
            return line;
        }
    }
}

/// Те саме, але доти на екран не йде нічого про лист: він іншого акаунта.
fn list_in_silence(session: &mut Stub, part: &str) {
    loop {
        let line = session.line(LIMIT);
        assert!(!line.contains(LETTER), "{line}");
        assert!(!line.starts_with("message "), "{line}");
        assert!(!line.starts_with("notice "), "{line}");
        if line.starts_with("accounts ") && line.contains(part) {
            return;
        }
    }
}

/// Показує акаунт `slot`, чекає, доки ядро це підтвердить, і повертає список, який воно каже одразу.
fn switch(session: &mut Stub, slot: u8, name: &str) -> String {
    session.say(&format!("switch {slot}"));
    session.wait_for(&["switched"], LIMIT);
    let all = session.wait_for(&["accounts "], LIMIT);
    session.wait_for(&[&format!("account {name}")], LIMIT);
    all
}

fn two(server: &mut Server, mut session: Stub) -> Stub {
    chats::log_in(&mut session);
    chats::wait_chats(&mut session);
    session.say("add-account");
    session.wait_for(&["switched"], LIMIT);
    let all = list(&mut session, &["Own"]);
    assert_eq!(all, "accounts 2 Own false: 1 0 false Перевірка");
    type_in(&mut session, 1);
    session.wait_for(&["account Друга"], LIMIT);
    list(&mut session, &["2 Nobody", "1 0 false Перевірка", "Друга"]);
    session.say("chats 0 20");
    session.wait_for(&["chats 2 "], LIMIT);

    // Перший на зв'язку далі: пише в базу, а на екрані росте лише число. Слово самого Telegram
    // чекає, доки його акаунт покажуть.
    server.say("notice Слово першому");
    server.say(&format!("say {PERSON} {LETTER} першому"));
    list_in_silence(&mut session, "1 1 false Перевірка");
    open_chat(&mut session, PERSON, 5);
    server.say(&format!("@1 say {PERSON} другому"));
    assert_eq!(next_message(&mut session).3, "другому");

    switch(&mut session, 1, "Перевірка");
    session.wait_for(&["notice true Слово першому"], LIMIT);
    open_chat(&mut session, PERSON, 100);
    server.say(&format!("@1 say {PERSON} ще раз другому"));
    server.say(&format!("say {PERSON} ще раз першому"));
    assert_eq!(next_message(&mut session).3, "ще раз першому");
    // Номера, якого немає, ядро не лякається: відповідь та сама, акаунт теж.
    session.say("switch 77");
    session.wait_for(&["switched"], LIMIT);
    session.wait_for(&["account Перевірка"], LIMIT);
    // Надіслане одразу перед перемиканням іде від того, хто був на екрані.
    session.say(&format!("send {PERSON} 0 від першого"));
    switch(&mut session, 2, "Друга");
    session.say(&format!("send {PERSON} 0 від другого"));
    // Номери рахує кожен акаунт свої: у другому їх було шість, з новими — вісім.
    let mut sent = [server.expect("sent "), server.expect("sent ")];
    sent.sort_by_key(|line| line.ends_with("від другого"));
    assert!(sent[0].ends_with("від першого"), "{sent:?}");
    assert_eq!(sent[1], format!("{PERSON} 11 від другого"));
    // Чи ходити Telegram за посиланнями — одне на профіль: вимкнене тут не діє й там.
    let mut link = |session: &mut Stub| {
        session.say(&format!("send {PERSON} 0 https://example.org/"));
        let visits = server.expect("visits ");
        server.expect("sent ");
        visits
    };
    session.say("prefs previews for-all");
    session.wait_for(&["prefs false true true"], LIMIT);
    switch(&mut session, 1, "Перевірка");
    assert_eq!(link(&mut session), "true");
    session.say("prefs for-all");
    session.wait_for(&["prefs false true false"], LIMIT);
    switch(&mut session, 2, "Друга");
    assert_eq!(link(&mut session), "false");
    session
}

fn same(session: &mut Stub) {
    session.say("add-account");
    type_in(session, 0);
    // Повертається той, хто був на екрані.
    session.wait_for(&["switched"], LIMIT);
    session.wait_for(&["account Друга"], LIMIT);
    session.wait_for(&["notice Same"], LIMIT);
    session.say("add-account");
    session.wait_for(&["login phone"], LIMIT);
    let all = switch(session, 1, "Перевірка");
    assert!(all.starts_with("accounts 1 Nobody false: "), "{all}");
    assert_eq!(all.matches(", ").count(), 1, "{all}");
}

fn locked(server: &mut Server, core: &Core, mut session: Stub) -> Stub {
    switch(&mut session, 2, "Друга");
    let screen = lock_online(core, session);
    core.assert_clean("two accounts behind the lock");
    let hits = core.memory(LETTER);
    assert!(hits.is_empty(), "a letter is in memory: {hits:?}");
    server.say(&format!("miss {PERSON} поки замкнено"));
    server.say(&format!("@1 miss {PERSON} поки замкнено"));
    let mut session = unlock(core, screen, 0);
    // На екрані той, хто був на ньому востаннє, а наздоганяють обидва.
    session.wait_for(&["account Друга"], LIMIT);
    open_chat(&mut session, PERSON, 5);
    wait_text(&mut session, "поки замкнено");
    switch(&mut session, 1, "Перевірка");
    open_chat(&mut session, PERSON, 50);
    wait_text(&mut session, "поки замкнено");
    session
}

/// Зламаний UI перемикає акаунти без упину: закриття бази не мусить чекати за кожним
/// (`AUDIT.md` S166).
fn flooded(core: &Core, mut session: Stub) -> Stub {
    // Відповіді читаємо: інакше спинився б сам UI, а не черга.
    let mut answers = session.to.try_clone().unwrap();
    std::thread::spawn(move || std::io::copy(&mut answers, &mut std::io::sink()));
    for _ in 0..5_000 {
        session.say("switch 1");
        session.say("switch 2");
    }
    let asked = Instant::now();
    let screen = lock(core, session);
    let took = asked.elapsed();
    println!("the lock took {took:.1?}");
    assert!(took < Duration::from_secs(5), "the lock waited {took:?}");
    let mut session = unlock(core, screen, 0);
    session.wait_for(&["account "], LIMIT);
    switch(&mut session, 1, "Перевірка");
    session
}

/// Останнє повідомлення відкритого чату — з цим текстом: щойно прийшло або вже є.
fn wait_text(session: &mut Stub, text: &str) {
    session.say(&format!("open {PERSON} 0"));
    loop {
        let line = session.wait_for(&["message "], LIMIT);
        if chats::message(&line).3 == text {
            return;
        }
    }
}

fn hidden(core: &Core, session: Stub) -> Stub {
    let ask = format!("create-hidden {PASSWORD}/{HIDDEN}");
    let session = deed(core, session, &ask, "done HiddenCreated false");
    let mut screen = lock_online(core, session);
    screen.say(&format!("unlock {HIDDEN}"));
    let mut session = core.ui();
    session.expect("session");
    // Номери — з одиниці, як у щойно встановленому.
    let all = list(&mut session, &["Own"]);
    assert_eq!(all, "accounts 1 Own false: ");
    session.wait_for(&["login phone"], LIMIT);
    let screen = lock(core, session);
    let mut session = unlock(core, screen, 0);
    let all = list(&mut session, &["Перевірка", "Друга"]);
    assert_eq!(all.matches(", ").count(), 1, "{all}");
    session
}

/// Починає вхід у резервний акаунт; повертає й список акаунтів, з якого він видно.
fn enter_reserve(core: &Core, mut session: Stub) -> (Stub, String) {
    session.say(&format!("reserve {PASSWORD}"));
    let mut fresh = core.ui();
    session.assert_dead();
    let all = list(&mut fresh, &["Reserve"]);
    // Крок входу каже мережа, коли схоче: до відповіді ядра чи після неї.
    let mut waits = vec!["done ReserveReady", "login phone"];
    while !waits.is_empty() {
        let line = fresh.wait_for(&waits, LIMIT);
        waits.retain(|word| !line.starts_with(word));
    }
    (fresh, all)
}

fn reserve(server: &mut Server, core: &Core, mut session: Stub) -> Stub {
    session.say("reserve wrong password");
    session.wait_for(&["guard-refused WrongPassword"], LIMIT);
    let (mut session, all) = enter_reserve(core, session);
    assert!(all.starts_with("accounts 3 Reserve false: "), "{all}");
    // Того, хто вже є в основному, у резервний не пускає.
    type_number(&mut session, 1);
    session.wait_for(&["notice Same"], LIMIT);
    let (mut session, _) = enter_reserve(core, session);
    type_number(&mut session, 2);
    session.wait_for(&["account Запасна"], LIMIT);
    session.wait_for(&["reserve Запасна"], LIMIT);
    session.say(&format!("reserve {PASSWORD}"));
    session.wait_for(&["guard-refused Unavailable"], LIMIT);
    session.say("chats 0 20");
    session.wait_for(&["chats 2 "], LIMIT);
    open_chat(&mut session, PERSON, 5);
    server.say(&format!("@2 say {PERSON} запасній"));
    assert_eq!(next_message(&mut session).3, "запасній");
    session
}

/// Сеанс завершили з телефона, поки на екрані інший акаунт.
fn lost(server: &mut Server, mut session: Stub) -> Stub {
    server.say("@1 revoke");
    server.say("@1 drop");
    session.wait_for(&["notice Lost Друга"], LIMIT);
    let all = list(&mut session, &["Запасна"]);
    assert!(!all.contains("Друга"), "{all}");

    // Те саме з тим, хто на екрані, а людина саме тисне: надіслати, вийти. Поки UI не сказав, що
    // бачить інший акаунт, це не про нього (`AUDIT.md` S163).
    switch(&mut session, 1, "Перевірка");
    session.say("late");
    server.say("revoke");
    server.say("drop");
    session.wait_for(&["switched"], LIMIT);
    let all = session.wait_for(&["accounts "], LIMIT);
    assert!(all.contains("Запасна"), "{all}");
    assert_eq!(all.matches(", ").count(), 0, "{all}");
    session.wait_for(&["notice Lost Перевірка"], LIMIT);
    session.say(&format!("send {PERSON} 0 не туди"));
    session.say("log-out");
    session.say("arrived");
    session.say(&format!("send {PERSON} 0 туди"));
    assert!(server.expect("sent ").ends_with(" туди"));
    let said = server.said();
    assert!(!said.iter().any(|line| line == "log-out"), "{said:?}");
    session
}

fn duress(server: &mut Server, core: &Core, session: Stub, base: &Path) {
    let ask = format!("add-duress {PASSWORD}/{DURESS}");
    let session = deed(core, session, &ask, "done DuressAdded false");
    let mut screen = lock_online(core, session);
    server.said();
    screen.say(&format!("unlock {DURESS}"));
    let mut session = core.ui();
    session.expect("session");
    let all = list(&mut session, &["Запасна"]);
    assert_eq!(all.matches(", ").count(), 0, "{all}");
    assert!(all.starts_with("accounts 1 Nobody false: 1 "), "{all}");
    // Своїм профілем він про себе не каже нічого: резервного тут немає.
    let own = session.wait_for(&["reserve "], LIMIT);
    assert_eq!(own, "reserve -");
    open_chat(&mut session, PERSON, 5);
    server.say(&format!("@2 say {PERSON} після примусу"));
    assert_eq!(next_message(&mut session).3, "після примусу");
    for secret in [LETTER, "Перевірка", PASSWORD] {
        let hits = core.memory(secret);
        assert!(hits.is_empty(), "{secret} is in memory: {hits:?}");
    }
    assert!(files(base).len() > 1);
    // Старого пароля більше немає, а цей — звичайний.
    let mut screen = lock_online(core, session);
    screen.say(&format!("unlock {PASSWORD}"));
    screen.wait_for(&["refused"], LIMIT);
    std::thread::sleep(Duration::from_secs(2));
    screen.say(&format!("unlock {DURESS}"));
    core.ui().expect("session");
}
