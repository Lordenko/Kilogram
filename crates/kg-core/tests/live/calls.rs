//! Дзвінки ядра. Співрозмовник — автомат у самому тесті, а сервер лише носить між ними байти.
//!
//! Без рушія ([`run`]) дзвінок доходить до ключа; з рушієм ([`talk`], `tests/calls.rs`) — до
//! розмови, яка триває й за екраном блокування.

use std::collections::VecDeque;

use grammers_tl_types as tl;
use kg_calls::machine::{Ask, Calls, Do, End, Shown, Stage};
use kg_core::{CallTrial, TrialHeard};
use kg_crypto::OsEntropy;
use kg_platform_linux::Picture;
use tl::{Identifiable, Serializable, functions};

use super::chats::{PERSON, Server, wait_chats};
use super::exchange::Exchange;
use super::*;

/// Власник акаунта у вигаданому світі.
const ME: i64 = 7;

/// Співрозмовник.
struct Peer {
    calls: Calls,
    arena: Arena,
    asked: VecDeque<(Ask, Vec<u8>)>,
    shown: Vec<Shown>,
    exchange: Exchange,
    /// Його рушій; без програми розмови не буде.
    program: Option<PathBuf>,
    engine: Option<CallTrial>,
    filming: bool,
    filmed: Instant,
}

impl Peer {
    fn new(program: Option<PathBuf>) -> Self {
        Self {
            calls: Calls::new(true),
            arena: Arena::new(64 * 1024).unwrap(),
            asked: VecDeque::new(),
            shown: Vec::new(),
            exchange: Exchange {
                id: (1000, 1),
                caller: ME,
                callee: PERSON,
            },
            program,
            engine: None,
            filming: false,
            filmed: Instant::now(),
        }
    }

    /// Кадр 640x480, 25 разів на секунду: згори рівний світлий, а внизу — червона, зелена й синя
    /// смуги, щоб очима було видно кольори й де верх.
    fn film(&mut self) {
        const WIDTH: usize = 640;
        const HEIGHT: usize = 480;
        let picture = Picture {
            width: WIDTH as u32,
            height: HEIGHT as u32,
            turn: 0,
        };
        let mut frame = picture.head().to_vec();
        for [first, red, green, blue] in
            [[150, 81, 145, 41], [128, 90, 54, 240], [128, 240, 34, 110]]
        {
            let half = if frame.len() < WIDTH * HEIGHT { 1 } else { 2 };
            for row in 0..HEIGHT / half {
                let striped = row * half >= HEIGHT * 3 / 4;
                frame.extend((0..WIDTH / half).map(|column| {
                    if striped {
                        [red, green, blue][column * half * 3 / WIDTH]
                    } else {
                        first
                    }
                }));
            }
        }
        if self.filmed.elapsed() > Duration::from_millis(40) {
            self.filmed = Instant::now();
            self.engine.as_mut().unwrap().film(&frame);
        }
    }

    /// Наступний дзвінок — від нього (`true`) чи до нього.
    fn next(&mut self, ours: bool) {
        self.exchange.id.0 += 1;
        let (caller, callee) = if ours { (PERSON, ME) } else { (ME, PERSON) };
        (self.exchange.caller, self.exchange.callee) = (caller, callee);
        self.shown.clear();
    }

    fn stage(&self) -> Option<Stage> {
        self.shown.last().map(|shown| shown.stage)
    }

    fn hear(&mut self, update: tl::enums::Update) {
        match update {
            tl::enums::Update::PhoneCall(u) => {
                self.calls.update(u.phone_call, &self.arena, Instant::now());
                self.calls.known(ME, true);
            }
            tl::enums::Update::PhoneCallSignalingData(u) => {
                self.calls.signal(u.phone_call_id, u.data);
            }
            _ => panic!("not about a call"),
        }
    }
}

/// Ядро, сервер і співрозмовник за одним столом.
struct Table {
    server: Server,
    peer: Peer,
    /// Недочитаний рядок заглушки.
    partial: String,
    /// Замість сказати ядру одразу — у різницю.
    later: bool,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(hex: &str) -> Vec<u8> {
    let digits = hex.as_bytes().chunks(2);
    digits
        .map(|two| u8::from_str_radix(str::from_utf8(two).unwrap(), 16).unwrap())
        .collect()
}

impl Table {
    fn new(server: Server, program: Option<PathBuf>) -> Self {
        Self {
            server,
            peer: Peer::new(program),
            partial: String::new(),
            later: false,
        }
    }

    /// Переносить усе, що є, в обидва боки. Повертає, що сервер сказав не про дзвінок.
    fn turn(&mut self) -> Vec<String> {
        let mut other = Vec::new();
        for line in self.server.said() {
            let Some(asked) = line.strip_prefix("phone ") else {
                other.push(line);
                continue;
            };
            let (id, body) = asked.split_once(' ').unwrap();
            let (answer, update) = self.peer.exchange.answer(&unhex(body)).unwrap();
            self.server.say(&format!("reply {id} {}", hex(&answer)));
            if let Some(update) = update {
                self.peer.hear(update);
            }
        }
        while let Some(what) = self.peer.calls.pop() {
            match what {
                Do::Ask(ask, body) => self.peer.asked.push_back((ask, body)),
                Do::Engine(start) => {
                    let program = self.peer.program.as_ref();
                    self.peer.engine = program.map(|p| CallTrial::start(p, start).unwrap());
                }
                Do::Signal(data) => {
                    if let Some(engine) = &mut self.peer.engine {
                        assert!(engine.signal(&data));
                    }
                }
                Do::Stop => {
                    let _ = self.peer.engine.take().map(CallTrial::hang_up);
                }
                Do::Show(shown) => self.peer.shown.push(shown),
            }
        }
        while let Some((ask, body)) = self.peer.asked.pop_front() {
            let (answer, update) = self.peer.exchange.answer(&body).unwrap();
            let Peer { calls, arena, .. } = &mut self.peer;
            calls.answered(ask, &answer, arena, &mut OsEntropy, Instant::now());
            if let Some(update) = update {
                let how = if self.later { "later" } else { "update" };
                self.server
                    .say(&format!("{how} {}", hex(&update.to_bytes())));
            }
        }
        if self.peer.filming && self.peer.engine.is_some() {
            self.peer.film();
        }
        let heard = self.peer.engine.as_mut().map(CallTrial::turn);
        for heard in heard.unwrap_or_default() {
            match heard {
                TrialHeard::Signal(data) => self.peer.calls.engine_signal(data),
                TrialHeard::Link(link) => self.peer.calls.engine_link(link, Instant::now()),
                TrialHeard::EngineLost => panic!("the peer has lost its engine"),
                _ => {}
            }
        }
        other
    }

    /// Співрозмовник вмикає камеру.
    fn film(&mut self) {
        let engine = self.peer.engine.as_mut().unwrap();
        assert!(engine.camera(true));
        self.peer.filming = true;
    }

    /// Вмикає камеру відкритого профілю й лишає стільки «хвилин» до автоблокування.
    fn go_live(&mut self, session: &mut Stub, minutes: u8) {
        session.say("set 60");
        self.until(session, "settings false false false 60");
        session.say("camera on");
        self.until(session, "frame ours");
        session.say(&format!("set {minutes}"));
        self.until(session, &format!("settings false false false {minutes}"));
    }

    /// Вікно раз у раз каже «знімаю». За скільки ядро його вбило; `None` — за `limit` ні.
    fn filming(&mut self, session: &mut Stub, limit: Duration) -> Option<Duration> {
        let mut to = session.to.try_clone().unwrap();
        self.watch(session, limit, || {
            // Вбити могли саме зараз.
            let _ = writeln!(to, "filming");
        })
    }

    fn watch(
        &mut self,
        session: &Stub,
        limit: Duration,
        mut say: impl FnMut(),
    ) -> Option<Duration> {
        let begin = Instant::now();
        let mut said = 0;
        while begin.elapsed() < limit {
            if !alive(session.pid) {
                return Some(begin.elapsed());
            }
            if begin.elapsed().as_millis() / 300 >= said {
                said += 1;
                say();
            }
            self.turn();
            std::thread::sleep(Duration::from_millis(2));
        }
        None
    }

    /// Рядок заглушки, що починається зі `start`; решту минає.
    fn until(&mut self, stub: &mut Stub, start: &str) -> String {
        self.until_like(stub, start, |_| true)
    }

    fn until_like(&mut self, stub: &mut Stub, start: &str, fits: impl Fn(&str) -> bool) -> String {
        let tick = Some(Duration::from_millis(2));
        stub.from.get_ref().set_read_timeout(tick).unwrap();
        let begin = Instant::now();
        let mut passed = Vec::new();
        loop {
            self.turn();
            match stub.from.read_line(&mut self.partial) {
                Ok(read) => assert_ne!(read, 0, "UI is gone"),
                Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                Err(e) => panic!("UI: {e}"),
            }
            if self.partial.ends_with('\n') {
                let line = std::mem::take(&mut self.partial);
                let line = line.trim_end();
                if line.starts_with(start) && fits(line) {
                    stub.from.get_ref().set_read_timeout(Some(LIMIT)).unwrap();
                    return line.to_owned();
                }
                passed.push(line.chars().take(100).collect::<String>());
            }
            let peer = self.peer.stage();
            assert!(
                begin.elapsed() < LIMIT,
                "no {start:?} (the peer is at {peer:?}): {passed:#?}"
            );
        }
    }

    /// Доки співрозмовник не побачить `stage`.
    fn peer_until(&mut self, stage: Stage) {
        let begin = Instant::now();
        while self.peer.stage() != Some(stage) {
            self.turn();
            let now = self.peer.stage();
            assert!(begin.elapsed() < LIMIT, "the peer is at {now:?}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Зв'язок повернувся, а в співрозмовника не дзвонить.
    fn assert_silent(&mut self, stub: &mut Stub) {
        self.until(stub, "link Online");
        let begin = Instant::now();
        while begin.elapsed() < Duration::from_secs(1) {
            self.turn();
            assert_eq!(self.peer.stage(), None);
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Співрозмовник дзвонить.
    fn ring(&mut self) {
        self.peer.next(true);
        let calls = &mut self.peer.calls;
        assert!(calls.dial(ME, false, Instant::now()));
        let to = tl::enums::InputUser::UserSelf;
        calls.reach(calls.number(), Some(to), Instant::now());
        self.peer.calls.known(ME, true);
    }
}

fn enter(core: &Core, table: &mut Table) -> Stub {
    let mut screen = core.ui();
    screen.expect("locked");
    let mut session = unlock(core, screen, 0);
    // Де хвилини — секунди, вхід мусить устигнути до автоблокування.
    session.say("set 60");
    session.wait_for(&["login phone"], LIMIT);
    session.say("phone +380 00 000 00 00");
    session.wait_for(&["login code"], LIMIT);
    session.say("code 12345");
    session.wait_for(&["account Перевірка"], LIMIT);
    wait_chats(&mut session);
    table.server.said();
    session
}

/// Чотири емодзі з рядка `call`.
fn emoji(line: &str) -> &str {
    let (_, rest) = line.split_once('[').unwrap();
    rest.split_once(']').unwrap().0
}

pub fn run(base: &Path) {
    vault_with_duress(base);
    let server = Server::start();
    // Рушія немає: дзвінок доходить до ключа, і ядро про це чесно каже.
    let core = server.core_with(base, |command| {
        command.env("KG_DEV_CALL", base.join("no-engine"));
    });
    let mut table = Table::new(server, None);
    let mut session = enter(&core, &mut table);

    declined(&mut table, &mut session);
    without_engine(&mut table, &mut session);
    refused(&mut table, &mut session);
    given_up(&mut table, &mut session);
    late(&mut table, &mut session);
    let session = covered(&mut table, &core, session);
    let session = settings(&mut table, &core, session);
    strict(&mut table, &core, session);
    core.assert_files_clean();
}

/// Дзвонять нам: хто це, видно, і слухавку можна не брати.
fn declined(table: &mut Table, session: &mut Stub) {
    table.ring();
    let line = table.until_like(session, "call 5 Incoming", |line| line.ends_with("Оля"));
    assert_eq!(emoji(&line), "", "{line}");
    table.peer_until(Stage::Ringing);
    session.say("hang-up");
    table.until(session, "call 5 Ended(HungUp)");
    table.peer_until(Stage::Ended(End::Busy));
}

/// Дзвонимо ми: ключ в обох той самий, а рушія немає.
fn without_engine(table: &mut Table, session: &mut Stub) {
    table.peer.next(false);
    session.say(&format!("dial {PERSON}"));
    // Друге натискання — той самий дзвінок.
    session.say(&format!("dial {PERSON}"));
    table.until(session, "call 5 Ringing");
    table.peer_until(Stage::Incoming);
    table.peer.calls.answer(Instant::now());
    let end = table.until(session, "call 5 Ended");
    assert!(end.starts_with("call 5 Ended(Lost)"), "{end}");
    table.peer_until(Stage::Ended(End::Lost));
    let theirs = table.peer.shown.iter().rev().find_map(|shown| shown.emoji);
    assert_eq!(emoji(&end), theirs.unwrap().concat());
}

/// Сервер відмовив; людини, якої ми не знаємо, немає.
fn refused(table: &mut Table, session: &mut Stub) {
    table.peer.next(false);
    table.server.say("refuse phone 403 USER_PRIVACY_RESTRICTED");
    session.say(&format!("dial {PERSON}"));
    table.until(session, "call 5 Ended(Forbidden)");
    session.say("dial 999999");
    table.until(session, "call 999999 Ended(Failed)");
}

/// Людина передумала, поки зв'язку не було: сам собою дзвінок потім не піде.
fn given_up(table: &mut Table, session: &mut Stub) {
    // Зв'язку немає зовсім.
    table.peer.next(false);
    table.server.say("mute on");
    table.server.say("drop");
    table.until(session, "link Connecting");
    session.say(&format!("dial {PERSON}"));
    table.until(session, "call 5 Dialing");
    session.say("hang-up");
    table.until(session, "call 5 Ended(HungUp)");
    table.server.say("mute off");
    table.assert_silent(session);

    // Зв'язок зник, коли запит уже пішов.
    session.say(&format!("dial {PERSON}"));
    let request = functions::phone::RequestCall::CONSTRUCTOR_ID.to_le_bytes();
    let begin = Instant::now();
    'sent: loop {
        for line in table.server.said() {
            let Some(asked) = line.strip_prefix("phone ") else {
                continue;
            };
            let (id, body) = asked.split_once(' ').unwrap();
            let body = unhex(body);
            if body.starts_with(&request) {
                break 'sent;
            }
            let (answer, _) = table.peer.exchange.answer(&body).unwrap();
            table.server.say(&format!("reply {id} {}", hex(&answer)));
        }
        assert!(begin.elapsed() < LIMIT, "no request");
        std::thread::sleep(Duration::from_millis(2));
    }
    session.say("hang-up");
    table.until(session, "call 5 Ended(HungUp)");
    table.server.say("drop");
    table.until(session, "link Connecting");
    table.assert_silent(session);
}

/// Подзвонили, поки не було зв'язку: про це каже різниця, а не саме з'єднання.
fn late(table: &mut Table, session: &mut Stub) {
    table.later = true;
    table.ring();
    for _ in 0..5 {
        table.turn();
    }
    table.later = false;
    table.server.say("drop");
    table.until(session, "call 5 Incoming");
    session.say("hang-up");
    table.until(session, "call 5 Ended(HungUp)");
    table.peer_until(Stage::Ended(End::Busy));
}

/// Заблоковане ядро дзвонить, але з ким — не знає й воно саме.
fn covered(table: &mut Table, core: &Core, mut session: Stub) -> Stub {
    let long = [CANARY].repeat(240 / (CANARY.len() + 1)).join(" ");
    table.server.say(&format!("rename {PERSON} {long}"));
    table.ring();
    table.until_like(&mut session, "call 5 Incoming", |line| {
        line.ends_with(&long)
    });
    assert!(!core.memory(CANARY).is_empty(), "the search sees nothing");
    let mut screen = lock_online(core, session);
    let line = table.until(&mut screen, "covered");
    assert_eq!(line, "covered Incoming");
    core.assert_clean("a caller of a locked core");
    // Відповісти звідси не можна, а відхилити — так.
    screen.say("answer");
    screen.say("hang-up");
    assert_eq!(table.until(&mut screen, "covered"), "covered Nothing");
    table.peer_until(Stage::Ended(End::Busy));

    // Подзвонили вже заблокованому: ім'я — лише після пароля.
    table.ring();
    assert_eq!(table.until(&mut screen, "covered"), "covered Incoming");
    core.assert_clean("a call to a locked core");
    let mut session = unlock(core, screen, 0);
    table.until_like(&mut session, "call 5 Incoming", |line| {
        line.ends_with(&long)
    });
    session.say("hang-up");
    table.until(&mut session, "call 5 Ended(HungUp)");
    table.peer_until(Stage::Ended(End::Busy));
    session
}

/// Заборона з'єднуватись напряму переживає блокування.
fn settings(table: &mut Table, core: &Core, mut session: Stub) -> Stub {
    // Два налаштування поспіль: відповідь мусить бути на кожне.
    session.say("direct on");
    session.say("set 7");
    assert_eq!(table.until(&mut session, "direct"), "direct true");
    table.until(&mut session, "settings false");
    session.say("set 5");
    session.say("direct off");
    table.until(&mut session, "settings false");
    assert_eq!(table.until(&mut session, "direct"), "direct false");
    let screen = lock_online(core, session);
    let mut session = unlock(core, screen, 0);
    assert_eq!(table.until(&mut session, "direct"), "direct false");
    session.wait_for(&["account"], LIMIT);
    session
}

/// Суворе блокування: ні дзвінка, ні з'єднання.
fn strict(table: &mut Table, core: &Core, mut session: Stub) {
    session.say("set strict 5");
    session.wait_for(&["settings true"], LIMIT);
    table.ring();
    table.until(&mut session, "call 5 Incoming");
    table.server.said();
    session.say("lock");
    let mut screen = core.ui();
    screen.expect("locked");
    session.assert_dead();
    table.server.expect("gone");
    core.assert_clean("strict locking during a call");
}

/// Процеси ядра, чиє ім'я — `name`.
fn children(core: &Core, name: &str) -> Vec<u32> {
    let tasks = std::fs::read_dir(format!("/proc/{}/task", core.pid())).unwrap();
    let children = tasks.flat_map(|task| {
        let list = std::fs::read_to_string(task.unwrap().path().join("children"));
        let list = list.unwrap_or_default();
        list.split_whitespace()
            .map(|pid| pid.parse().unwrap())
            .collect::<Vec<u32>>()
    });
    children
        .filter(|pid| {
            std::fs::read_to_string(format!("/proc/{pid}/comm"))
                .is_ok_and(|comm| comm.trim_end() == name)
        })
        .collect()
}

/// Справжні рушії з обох боків. Лише з головного потоку: рушій співрозмовника запускає тест.
#[allow(dead_code)]
pub fn talk(base: &Path, engine: &Path) {
    vault_with_duress(base);
    let server = Server::start();
    let core = server.core_with(base, |command| {
        command.env("KG_DEV_CALL", engine);
    });
    let mut table = Table::new(server, Some(engine.to_owned()));
    let mut session = enter(&core, &mut table);

    table.ring();
    table.until(&mut session, "call 5 Incoming");
    assert!(children(&core, "kilogram-call").is_empty());
    session.say("answer");
    let line = table.until(&mut session, "call 5 Talking");
    table.peer_until(Stage::Talking);
    let theirs = table.peer.shown.last().unwrap();
    assert!(theirs.direct && line.contains(") true ["), "{line}");
    assert_eq!(emoji(&line), theirs.emoji.unwrap().concat());
    // PipeWire тут немає. Динамік зламався ще тоді, коли дзвонило, а процес звуку каже про це раз:
    // забути не можна ні з відповіддю, ні з наступним натисканням.
    table.until(&mut session, "call 5 Talking (Broken, Off, false)");
    session.say("microphone off");
    table.until(&mut session, "call 5 Talking (Off, Off, false)");
    session.say("microphone on");
    table.until(&mut session, "call 5 Talking (Broken, Off, false)");
    // Камеру людини збірка розробника не відкриває, хоч би хто натиснув кнопку.
    session.say("camera on");
    table.until(&mut session, "call 5 Talking (Broken, Broken, false)");
    session.say("camera off");
    table.until(&mut session, "call 5 Talking (Broken, Off, false)");
    // Кадр співрозмовника доходить від його рушія через наш до вікна.
    table.film();
    let frame = table.until(&mut session, "frame theirs");
    table.peer.filming = false;
    let luma: u8 = frame.rsplit(' ').next().unwrap().parse().unwrap();
    // Розмір обирає рушій: доки не знає швидкості мережі, він зменшує кадр.
    let sizes = ["640x480", "480x360", "320x240"];
    let whole = sizes.iter().any(|size| frame.contains(size));
    assert!(whole && luma.abs_diff(150) < 12, "{frame}");
    let [running] = children(&core, "kilogram-call")[..] else {
        panic!("not one engine");
    };

    // Екран блокування: розмова триває, а рушій — той самий процес.
    let mut screen = lock_online(&core, session);
    assert_eq!(table.until(&mut screen, "covered"), "covered Going");
    let begin = Instant::now();
    while begin.elapsed() < Duration::from_secs(3) {
        table.turn();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(table.peer.stage(), Some(Stage::Talking));
    assert_eq!(children(&core, "kilogram-call"), [running]);
    let mut session = unlock(&core, screen, 0);
    let again = table.until(&mut session, "call 5 Talking");
    assert_eq!(emoji(&again), emoji(&line));
    let screen = lock_online(&core, session);

    // Покласти слухавку можна й звідси.
    let mut screen = screen;
    screen.say("hang-up");
    assert_eq!(
        table.until_like(&mut screen, "covered", |line| line != "covered Going"),
        "covered Nothing"
    );
    table.peer_until(Stage::Ended(End::HungUp));
    gone(running);

    // Суворе блокування вбиває рушій одразу, не прощаючись.
    let mut session = unlock(&core, screen, 0);
    session.say("set strict 5");
    session.wait_for(&["settings true"], LIMIT);
    table.peer.next(false);
    session.say(&format!("dial {PERSON}"));
    table.peer_until(Stage::Incoming);
    table.peer.calls.answer(Instant::now());
    table.until(&mut session, "call 5 Talking");
    let running = children(&core, "kilogram-call");
    assert_eq!(running.len(), 1);
    session.say("lock");
    core.ui().expect("locked");
    gone(running[0]);
    let _ = table.peer.engine.take().map(CallTrial::hang_up);
}

/// Камера знімає — профіль не блокується, хоч людина нічого не чіпає. Лише своя, лише поки вікно
/// живе й лише коли видно блокування екрана. Камера тут намальована, а хвилини — секунди.
#[allow(dead_code)]
pub fn film(base: &Path, engine: &Path) {
    // Дві секунди без проміжку між словами: останнє «знімаю» могло бути раніше за початок заміру.
    const IDLE: Duration = Duration::from_millis(1500);
    const LONG: Duration = Duration::from_secs(8);
    vault_with_duress(base);
    let bus = Bus::start("film");
    let server = Server::start();
    let core = server.core_with(base, |command| {
        command
            .env("KG_DEV_CALL", engine)
            .env("KG_DEV_BUS", &bus.socket)
            .env("KG_DEV_DRAWN_CAMERA", "1")
            .env("KG_DEV_HASTE", "1");
    });
    let mut table = Table::new(server, Some(engine.to_owned()));
    let mut session = enter(&core, &mut table);
    let again = |session: Stub| {
        let mut screen = core.ui();
        screen.expect("locked");
        session.assert_dead();
        unlock(&core, screen, 0)
    };
    table.ring();
    table.until(&mut session, "call 5 Incoming");
    session.say("answer");
    table.until(&mut session, "call 5 Talking");

    table.go_live(&mut session, 2);
    let took = table.filming(&mut session, LONG);
    assert!(took.is_some_and(|t| t > IDLE), "no one watches: {took:?}");

    let logind = FakeLogind::start(&bus.socket);
    let mut session = again(session);
    session.say("set 60");
    table.until(&mut session, "status false false");
    table.go_live(&mut session, 2);
    let took = table.filming(&mut session, Duration::from_secs(6));
    assert_eq!(took, None, "locked in front of the camera");
    assert_eq!(table.peer.stage(), Some(Stage::Talking));

    // Камера знімає далі, а вікно зависло.
    let took = table.watch(&session, LONG, || {});
    assert!(took.is_some_and(|t| t > IDLE), "a hung window: {took:?}");

    // Знімає лише співрозмовник, а вікно бреше.
    let mut session = again(session);
    table.go_live(&mut session, 2);
    table.film();
    table.until(&mut session, "frame theirs");
    session.say("camera off");
    let took = table.filming(&mut session, LONG);
    assert!(took.is_some_and(|t| t > IDLE), "their camera: {took:?}");
    table.peer.filming = false;

    let mut session = again(session);
    table.go_live(&mut session, 60);
    logind.emit(lock_signal());
    let took = table.filming(&mut session, LONG);
    assert!(took.is_some(), "a locked system session");

    let mut screen = core.ui();
    assert_eq!(table.until(&mut screen, "covered"), "covered Going");
    screen.say("hang-up");
    table.peer_until(Stage::Ended(End::HungUp));
}

/// Стіл для справжнього вікна (`scripts/live-app.py --calls`): решту команд і відповідей переказує
/// підставному серверу, а про співрозмовника каже рядком `peer <стадія>`. Мережа — петля й адреси
/// самого комп'ютера: сервера, через який рушій пішов би назовні, йому не дають.
#[allow(dead_code)]
pub fn table(engine: &Path) {
    let (said, lines) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(Result::ok) {
            let _ = said.send(line);
        }
    });
    let server = Server::start();
    println!("port {}", server.port());
    let mut table = Table::new(server, Some(engine.to_owned()));
    let (mut stage, mut answers) = (None, false);
    loop {
        for line in table.turn() {
            println!("{line}");
        }
        let now = table.peer.stage();
        if now != stage {
            stage = now;
            if let Some(stage) = stage {
                println!("peer {stage:?}");
            }
        }
        if answers && stage == Some(Stage::Incoming) {
            answers = false;
            table.peer.calls.answer(Instant::now());
        }
        match lines.recv_timeout(Duration::from_millis(2)) {
            Ok(line) => match line.as_str() {
                "ring" => table.ring(),
                "film" => table.film(),
                "pick up" => {
                    table.peer.filming = false;
                    table.peer.next(false);
                    answers = true;
                }
                other => table.server.say(other),
            },
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
        }
    }
}

fn gone(pid: u32) {
    let begin = Instant::now();
    while alive(pid) {
        assert!(begin.elapsed() < Duration::from_secs(2), "the engine lives");
        std::thread::sleep(Duration::from_millis(5));
    }
}
