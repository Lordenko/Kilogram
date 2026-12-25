//! Чати з підставним сервером: пропуски, обриви, відмови — усе, чого від справжнього не попросиш.

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, channel};

use super::*;

const SERVER: &str = env!("CARGO_BIN_EXE_kilogram-fake-telegram");
pub const PERSON: i64 = 5;
pub const GROUP: i64 = -1_000_000_000_003;
/// Чатів у вигаданому акаунті.
const CHATS: usize = 134;

pub struct Server {
    process: Child,
    lines: Receiver<String>,
    /// Почуте, поки чекали на `done`.
    early: VecDeque<String>,
    port: String,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

impl Server {
    pub fn start() -> Self {
        let mut process = Command::new(SERVER)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let from = BufReader::new(process.stdout.take().unwrap());
        let (said, lines) = channel();
        std::thread::spawn(move || {
            for line in from.lines().map_while(Result::ok) {
                let _ = said.send(line);
            }
        });
        let mut server = Self {
            process,
            lines,
            early: VecDeque::new(),
            port: String::new(),
        };
        server.port = server.expect("port ");
        server
    }

    pub fn port(&self) -> &str {
        &self.port
    }

    /// Команда, яку сервер уже виконав: інакше ядро могло б її випередити (`AUDIT.md` W33).
    pub fn say(&mut self, line: &str) {
        assert_eq!(self.ask(line), "done", "{line:?}");
    }

    /// Чим сервер відповів на команду; сказане до того — в `early`.
    fn ask(&mut self, line: &str) -> String {
        writeln!(self.process.stdin.as_mut().unwrap(), "{line}").unwrap();
        loop {
            let said = self.lines.recv_timeout(LIMIT);
            let said = said.unwrap_or_else(|_| panic!("the server has not done {line:?}"));
            if said == "done" || said == "what?" {
                return said;
            }
            self.early.push_back(said);
        }
    }

    /// Чекає на рядок, що починається зі `start`, і повертає його решту.
    pub fn expect(&mut self, start: &str) -> String {
        let begin = Instant::now();
        let mut passed = Vec::new();
        loop {
            let left = LIMIT.saturating_sub(begin.elapsed());
            let early = self.early.pop_front();
            let Some(line) = early.or_else(|| self.lines.recv_timeout(left).ok()) else {
                panic!("the server has not said {start:?}, but {passed:?}");
            };
            if let Some(rest) = line.strip_prefix(start) {
                return rest.to_owned();
            }
            passed.push(line);
        }
    }

    /// Усе, що сервер сказав дотепер. Порожня команда нічого не робить, а відповідь на неї йде після
    /// вже сказаного: без неї останній рядок міг бути ще в дорозі (`AUDIT.md` W262).
    pub fn said(&mut self) -> Vec<String> {
        assert_eq!(self.ask(""), "what?");
        self.early.drain(..).collect()
    }

    fn core(&self, base: &Path) -> Core {
        self.core_with(base, |_| {})
    }

    pub fn core_with(&self, base: &Path, more: impl FnOnce(&mut Command)) -> Core {
        let mut command = command(base);
        more(&mut command);
        command.env("KG_DEV_SERVER", &self.port);
        Core::start_as(base, command)
    }
}

/// Показане повідомлення: номер, попередній номер, стан, текст.
pub fn message(line: &str) -> (i64, i64, String, String) {
    let mut parts = line.splitn(6, ' ').skip(1);
    let mut next = || parts.next().unwrap().to_owned();
    let (id, was, delivery, _edited) = (next(), next(), next(), next());
    (id.parse().unwrap(), was.parse().unwrap(), delivery, next())
}

pub fn next_message(session: &mut Stub) -> (i64, i64, String, String) {
    message(&session.wait_for(&["message "], LIMIT))
}

/// Номери з наступної частини історії чату й чи це вже його початок. Чат, відкритий перед цим, ще
/// може договорювати: його частину минаємо, а з рядків перед своєю беремо лише її.
fn part(session: &mut Stub, chat: i64) -> (Vec<i64>, bool) {
    let mut ids = Vec::new();
    loop {
        let line = session.wait_for(&["message ", "history ", "chat-refused"], LIMIT);
        assert!(!line.starts_with("chat-refused"), "{line}");
        let Some(what) = line.strip_prefix("history ") else {
            ids.push(message(&line).0);
            continue;
        };
        let words: Vec<&str> = what.split(' ').collect();
        let [of, _part, start, _end, count] = words[..] else {
            panic!("{line}");
        };
        let own = ids.split_off(ids.len() - count.parse::<usize>().unwrap());
        if of.parse() == Ok(chat) {
            return (own, start == "true");
        }
        ids.clear();
    }
}

/// Вхід вигаданим акаунтом.
pub fn log_in(session: &mut Stub) {
    type_in(session, 0);
    session.wait_for(&["account Перевірка"], LIMIT);
}

/// Номер і код акаунта `number`.
pub fn type_in(session: &mut Stub, number: u8) {
    session.wait_for(&["login phone"], LIMIT);
    type_number(session, number);
}

/// Те саме, коли номер уже питають.
pub fn type_number(session: &mut Stub, number: u8) {
    session.say(&format!("phone +380 00 000 00 0{number}"));
    session.wait_for(&["login code"], LIMIT);
    session.say("code 12345");
}

pub fn wait_chats(session: &mut Stub) {
    wait_more_chats(session, 0);
}

/// Те саме, коли до чатів сервера додались ще й `more` секретних.
pub fn wait_more_chats(session: &mut Stub, more: usize) {
    session.say("chats 0 20");
    let all = format!("chats {} 20 false", CHATS + more);
    while session.wait_for(&["chats "], LIMIT) != all {}
}

/// Відкриває чат і гортає вгору, доки не набереться `count`.
pub fn open_chat(session: &mut Stub, chat: i64, count: usize) -> Vec<i64> {
    session.say(&format!("open {chat} 0"));
    let mut ids: Vec<i64> = Vec::new();
    while ids.len() < count {
        let (older, start) = part(session, chat);
        ids.splice(0..0, older);
        if ids.len() < count {
            // Питати старіше за початок можна без кінця, аж до автоблокування.
            assert!(!start, "{chat} has only {ids:?}");
            session.say(&format!("older {chat} {}", ids[0]));
        }
    }
    // Ще не надіслані — з від'ємними номерами, у кінці: що менший, то новіше.
    assert!(ids.is_sorted_by_key(|id| (*id < 0, id.abs())), "{ids:?}");
    ids
}

pub fn run(base: &Path) {
    vault_with_duress(base);
    let mut server = Server::start();
    let core = server.core(base);
    let mut screen = core.ui();
    screen.expect("locked");
    let mut session = unlock(&core, screen, 0);
    session.wait_for(&["login phone"], LIMIT);
    session.say("phone +380 00 000 00 00");
    session.wait_for(&["login code"], LIMIT);
    session.say("code 11111");
    session.wait_for(&["login-refused Code"], LIMIT);
    // Поки сервер відповідав, людина перейшла в інше вікно.
    session.say("set 5");
    session.wait_for(&["settings"], LIMIT);
    session.say("blurred");
    session.say("code 12345");
    session.wait_for(&["account Перевірка"], LIMIT);

    // Список більший за одну сторінку; закріплений — перший.
    wait_chats(&mut session);
    assert!(!server.said().iter().any(|line| line == "online"));
    session.say("active");
    server.expect("online");
    session.say("chats 0 1");
    let first = session.wait_for(&["row "], LIMIT);
    assert!(first.contains("Новини"), "{first}");
    let ids = open_chat(&mut session, PERSON, 120);
    // Пропусків між частинами немає.
    assert!(ids.windows(2).all(|pair| pair[0] + 1 == pair[1]));

    gaps(&mut server, &mut session);
    let session = sending(&mut server, session);
    let session = locking(&mut server, &core, session);
    let session = waiting(&mut server, &core, session);
    offline(&mut server, base, core, session);
}

/// Нове доходить одразу, а пропущене — разом із наступним і по порядку.
fn gaps(server: &mut Server, session: &mut Stub) {
    server.say(&format!("say {PERSON} нове"));
    let (last, was, _, text) = next_message(session);
    assert_eq!((was, text.as_str()), (0, "нове"));
    server.say(&format!("miss {PERSON} раз"));
    server.say(&format!("miss {PERSON} два"));
    server.say(&format!("say {PERSON} три"));
    for (step, text) in (1..).zip(["раз", "два", "три"]) {
        let new = next_message(session);
        assert_eq!((new.0, new.3.as_str()), (last + step, text));
    }
    server.say(&format!("edit {PERSON} {last} інше"));
    let (id, _, _, text) = next_message(session);
    assert_eq!((id, text.as_str()), (last, "інше"));
    server.say(&format!("remove {PERSON} {last}"));
    let gone = session.wait_for(&["gone "], LIMIT);
    assert_eq!(gone, format!("gone {PERSON} [{last}]"));

    // Те саме в каналі: у нього свій потік, і різниця йде частинами.
    open_chat(session, GROUP, 60);
    for text in ["один", "два", "три", "чотири"] {
        server.say(&format!("miss {GROUP} {text}"));
    }
    server.say(&format!("say {GROUP} п'ять"));
    for expected in ["один", "два", "три", "чотири", "п'ять"] {
        assert_eq!(next_message(session).3, expected);
    }

    // Поки зв'язку не було, про канал сервер каже лише, що він попереду.
    server.say("drop");
    server.say(&format!("miss {GROUP} без зв'язку"));
    assert_eq!(next_message(session).3, "без зв'язку");
    session.wait_online();
}

fn sending(server: &mut Server, mut session: Stub) -> Stub {
    let send = |session: &mut Stub, chat: i64, text: &str| {
        session.say(&format!("send {chat} 0 {text}"));
        let (queued, _, delivery, shown) = next_message(session);
        assert_eq!((delivery.as_str(), shown.as_str()), ("Pending", text));
        assert!(queued < 0);
        queued
    };
    let queued = send(&mut session, GROUP, "у групу");
    let (id, was, delivery, _) = next_message(&mut session);
    assert!(id > 0 && was == queued && delivery == "Sent");
    session.say(&format!("edit {GROUP} {id} у групу, але інакше"));
    server.expect("edited ");
    assert_eq!(next_message(&mut session).3, "у групу, але інакше");
    // Лише в себе у великій групі не видалити: сервер видалив би в усіх.
    server.said();
    session.say(&format!("delete {GROUP} {id}"));
    let refused = session.wait_for(&["chat-refused"], LIMIT);
    assert_eq!(refused, format!("chat-refused {GROUP} Forbidden 0"));
    session.say(&format!("revoke {GROUP} {id}"));
    assert_eq!(server.expect("deleted "), format!("{GROUP} {id} true"));
    session.wait_for(&["gone "], LIMIT);

    // Сервер прийняв, а відповісти не встиг: повтор не робить другого повідомлення.
    open_chat(&mut session, PERSON, 60);
    server.say("mute on");
    let queued = send(&mut session, PERSON, "крізь обрив");
    server.expect("sent ");
    server.say("mute off");
    server.say("drop");
    let (id, was, _, _) = next_message(&mut session);
    assert!(id > 0 && was == queued);
    server.said();

    // Сервер просить зачекати: людина це бачить, а повідомлення йде саме.
    server.say("refuse send 420 FLOOD_WAIT_2");
    let queued = send(&mut session, PERSON, "після паузи");
    let refused = session.wait_for(&["chat-refused"], LIMIT);
    assert_eq!(refused, format!("chat-refused {PERSON} TooMany 2"));
    let begin = Instant::now();
    let (_, was, _, _) = next_message(&mut session);
    assert!(was == queued && begin.elapsed() > Duration::from_millis(1500));

    // А тут чекати нема чого: повторює людина.
    server.say("refuse send 403 CHAT_WRITE_FORBIDDEN");
    let queued = send(&mut session, PERSON, "не зараз");
    let failed = next_message(&mut session);
    assert_eq!((failed.0, failed.2.as_str()), (queued, "Failed"));
    session.say(&format!("retry {PERSON} {queued}"));
    assert_eq!(next_message(&mut session).2, "Pending");
    assert_eq!(next_message(&mut session).1, queued);

    server.say(&format!("say {PERSON} прочитай"));
    let (id, _, _, _) = next_message(&mut session);
    session.say(&format!("read {PERSON} {id}"));
    assert_eq!(server.expect("read "), format!("{PERSON} {id}"));
    session.say(&format!("typing {PERSON}"));
    session.say(&format!("typing {PERSON}"));
    assert_eq!(server.expect("typing "), PERSON.to_string());
    std::thread::sleep(Duration::from_millis(300));
    assert!(!server.said().iter().any(|line| line.starts_with("typing")));
    session
}

/// Після блокування в ядрі немає тексту — ні показаного, ні недісланого, ні того, що прийшло вже
/// заблокованому. А зв'язок є, і після розблокування не бракує нічого.
fn locking(server: &mut Server, core: &Core, mut session: Stub) -> Stub {
    // Довжина — межа повідомлення: коротку мітку glibc псує й сам.
    let long = [CANARY].repeat(3900 / (CANARY.len() + 1)).join(" ");
    for _ in 0..8 {
        server.say(&format!("say {PERSON} {long}"));
        assert_eq!(next_message(&mut session).3, long);
    }
    assert!(!core.memory(CANARY).is_empty(), "the search sees nothing");
    server.say("mute on");
    server.said();
    session.say(&format!("send {PERSON} 0 {long} недіслане"));
    server.expect("sent ");
    let screen = lock_online(core, session);
    core.assert_clean("a letter in flight");
    server.expect("offline");
    server.say("mute off");
    server.said();
    for _ in 0..8 {
        server.say(&format!("say {PERSON} {long} при блокуванні"));
        server.expect("said ");
    }
    server.say("drop");
    std::thread::sleep(Duration::from_secs(2));
    server.say(&format!("say {PERSON} {long} при блокуванні"));
    std::thread::sleep(Duration::from_millis(200));
    core.assert_clean("letters to a locked core");
    core.assert_files_clean();
    let asked = server.said();
    // Станом починається кожне з'єднання: у відповіді — лише числа.
    let content = |line: &&String| line.starts_with("asked") && *line != "asked state";
    let asked: Vec<_> = asked.iter().filter(content).collect();
    assert!(asked.is_empty(), "a locked core asks: {asked:?}");

    let mut session = unlock(core, screen, 0);
    session.wait_for(&["account"], LIMIT);
    wait_chats(&mut session);
    server.expect("online");
    session.say(&format!("open {PERSON} 0"));
    let mut late = 0;
    let mut own = 0;
    while late < 9 || own < 1 {
        let line = session.wait_for(&["message "], LIMIT);
        let (id, _, _, text) = message(&line);
        late += u32::from(text.ends_with("при блокуванні"));
        own += u32::from(text.ends_with("недіслане") && id > 0);
    }
    session
}

/// Блокування не скасовує паузи, про яку просив сервер.
fn waiting(server: &mut Server, core: &Core, mut session: Stub) -> Stub {
    // Запас на повільний диск: доки пауза триває, профіль ще мусить закритись і відкритись.
    const PAUSE: u64 = 15;
    server.said();
    server.say(&format!("refuse send 420 FLOOD_WAIT_{PAUSE}"));
    session.say(&format!("send {PERSON} 0 потім"));
    session.wait_for(&["chat-refused"], LIMIT);
    let begin = Instant::now();
    let screen = lock_online(core, session);
    let mut session = unlock(core, screen, 0);
    session.wait_online();
    assert!(begin.elapsed().as_secs() < PAUSE - 1, "too slow to tell");
    assert!(server.expect("sent ").ends_with(" потім"));
    assert!(begin.elapsed().as_secs() >= PAUSE - 1);
    // Далі чати читатимуться без сервера: у черзі не мусить лишитись нічого.
    session.say(&format!("open {PERSON} 0"));
    loop {
        let (id, _, _, text) = next_message(&mut session);
        if id > 0 && text == "потім" {
            return session;
        }
    }
}

/// Без сервера чати читаються з бази, а вихід з акаунта їх стирає.
fn offline(server: &mut Server, base: &Path, mut core: Core, session: Stub) {
    let screen = lock(&core, session);
    drop(screen);
    core.process.kill().unwrap();
    core.process.wait().unwrap();
    let mut nowhere = command(base);
    // Порт, який ніхто не слухає.
    nowhere.env("KG_DEV_SERVER", "1");
    let lonely = Core::start_as(base, nowhere);
    let mut screen = lonely.ui();
    screen.expect("locked");
    let mut session = unlock(&lonely, screen, 0);
    wait_chats(&mut session);
    open_chat(&mut session, PERSON, 60);
    session.say(&format!("send {PERSON} 0 колись"));
    assert_eq!(next_message(&mut session).2, "Pending");
    drop(lonely);

    server.said();
    let core = server.core(base);
    let mut screen = core.ui();
    screen.expect("locked");
    let mut session = unlock(&core, screen, 0);
    assert!(server.expect("sent ").ends_with(" колись"));
    session.wait_online();

    // Зв'язок обірвався, людина вийшла й одразу заблокувала: сервер однаково мусить дізнатись.
    session.say("set strict 5");
    session.wait_for(&["settings true"], LIMIT);
    server.say("drop");
    // І ще раз — уже на самому виході: ядро дізнається про обрив лише з запиту.
    server.say("refuse log-out 0 CUT");
    session.say("log-out");
    let screen = lock(&core, session);
    server.expect("refused log-out");
    server.expect("log-out");
    core_has_no_chats(unlock(&core, screen, 0));
}

fn core_has_no_chats(mut session: Stub) {
    session.wait_for(&["login phone"], LIMIT);
    session.say("chats 0 20");
    session.say(&format!("open {PERSON} 0"));
    session.say("phone 1");
    let next = session.wait_for(&["chats", "history", "login code"], LIMIT);
    assert!(next.starts_with("login code"), "{next}");
}
