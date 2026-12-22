//! Дзвінок наживо: два автомати домовляються про ключ через підставний сервер, а ядро запускає для
//! кожного справжній рушій — у пісочниці, під фільтром, із ключем лише після нього. Мережа — окремий
//! простір без виходу назовні (`third_party/calls/test/netns.sh`).
//!
//! Без libtest: рушій запускає лише головний потік. Потрібна збірка `target/calls`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout
)]

#[cfg(target_os = "linux")]
mod linux {
    use std::collections::VecDeque;
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;
    use std::os::unix::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, Instant};

    use grammers_tl_types as tl;
    use kg_calls::engine::{Link, Start};
    use kg_calls::machine::{Ask, Calls, Do, Peer, Shown, Stage};
    use kg_core::{CallTrial, TrialHeard};
    use kg_crypto::OsEntropy;
    use kg_platform_linux::{Picture, RingKind, SOUND_SLOT, enter_child};
    use kg_secmem::Arena;
    use tl::enums::PhoneCall;
    use tl::functions::{messages, phone};
    use tl::{Deserializable, Identifiable, Serializable};

    const INSIDE: &str = "--inside";
    const CALL: (i64, i64) = (77, 88);
    const CALLER: i64 = 10;
    const CALLEE: i64 = 20;
    /// Увесь дзвінок — секунди; довше — він не відбудеться.
    const LIMIT: Duration = Duration::from_secs(25);

    pub fn main() {
        let name = std::env::args_os().next().map(PathBuf::from);
        let name = name.as_deref().and_then(Path::file_name);
        if let Some(code) = name.and_then(|name| pretend(name.to_str()?)) {
            std::process::exit(code);
        }
        if std::env::args().nth(1).as_deref() != Some(INSIDE) {
            let script = root().join("third_party/calls/test/netns.sh");
            let me = std::env::current_exe().unwrap();
            // Сеанс теж свій: PipeWire людини цей тест не бачить.
            let session = format!("/tmp/kg-pipewire-{}", std::process::id());
            // Повертається, лише якщо не вийшло.
            let error = Command::new(script)
                .arg(me)
                .arg(INSIDE)
                .env("XDG_RUNTIME_DIR", session)
                .exec();
            panic!("no network namespace: {error}");
        }
        // Як і в `tests/live.rs`: без змінної — усе, з нею — одна частина.
        let only = std::env::var("KG_LIVE_ONLY").ok();
        for (name, part) in PARTS {
            if only.as_deref().is_none_or(|only| only == name) {
                part();
                println!("ok  {name}");
            }
        }
    }

    /// Дзвінок між двома рушіями; рушії-самозванці; звук через PipeWire.
    const PARTS: [(&str, fn()); 3] = [
        ("engines", call),
        ("pretenders", broken_engines),
        ("sound", sound_card),
    ];

    fn root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    fn engine() -> PathBuf {
        let built = std::env::var_os("KG_CALL_ENGINE")
            .map_or_else(|| root().join("target/calls/kilogram-call"), PathBuf::from);
        built.canonicalize().expect("the engine is not built")
    }

    struct Side {
        calls: Calls,
        arena: Arena,
        asked: VecDeque<(Ask, Vec<u8>)>,
        engine: Option<CallTrial>,
        shown: Vec<Shown>,
        starts: Option<Box<Start>>,
        links: Vec<Link>,
        remote: Option<(bool, bool)>,
        /// Кого чути й видно.
        heard: usize,
        seen: usize,
    }

    impl Side {
        fn new() -> Self {
            Self {
                calls: Calls::new(true),
                arena: Arena::new(64 * 1024).unwrap(),
                asked: VecDeque::new(),
                engine: None,
                shown: Vec::new(),
                starts: None,
                links: Vec::new(),
                remote: None,
                heard: 0,
                seen: 0,
            }
        }

        fn run(&mut self, program: &Path) {
            while let Some(what) = self.calls.pop() {
                match what {
                    Do::Ask(ask, body) => self.asked.push_back((ask, body)),
                    Do::Engine(start) => {
                        self.engine = Some(CallTrial::start(program, start).expect("no engine"));
                    }
                    Do::Signal(data) => {
                        assert!(self.engine.as_mut().unwrap().signal(&data));
                    }
                    Do::Stop => assert_eq!(self.engine.take().unwrap().hang_up(), 1),
                    Do::Show(shown) => self.shown.push(shown),
                }
            }
        }

        fn update(&mut self, call: PhoneCall) {
            self.calls
                .update(call, |_| true, &self.arena, Instant::now());
        }

        fn stage(&self) -> Stage {
            self.shown.last().unwrap().stage
        }

        fn turn(&mut self) {
            for heard in self
                .engine
                .as_mut()
                .map(CallTrial::turn)
                .unwrap_or_default()
            {
                match heard {
                    TrialHeard::Signal(data) => self.calls.engine_signal(data),
                    TrialHeard::Link(link) => {
                        self.links.push(link);
                        self.calls.engine_link(link, Instant::now());
                    }
                    TrialHeard::Remote { microphone, camera } => {
                        self.remote = Some((microphone, camera));
                    }
                    TrialHeard::Speaker(_) | TrialHeard::Microphone(_) => {}
                    TrialHeard::EngineLost => panic!("the engine is gone: {:?}", self.links),
                }
            }
        }
    }

    fn protocol() -> tl::enums::PhoneCallProtocol {
        tl::types::PhoneCallProtocol {
            udp_p2p: true,
            udp_reflector: true,
            min_layer: 65,
            max_layer: 92,
            library_versions: vec!["11.0.0".to_owned()],
        }
        .into()
    }

    /// Сервер: відповідає `who` і переказує `other`.
    fn serve(who: &mut Side, other: &mut Side) {
        while let Some((ask, body)) = who.asked.pop_front() {
            let (id, rest) = body.split_first_chunk::<4>().unwrap();
            let id = u32::from_le_bytes(*id);
            let mut reply = |body: &[u8]| {
                let now = Instant::now();
                who.calls
                    .answered(ask, body, &who.arena, &mut OsEntropy, now);
            };
            let call = |call: PhoneCall| {
                let users = Vec::new();
                let phone_call = call;
                tl::enums::phone::PhoneCall::Call(tl::types::phone::PhoneCall { phone_call, users })
                    .to_bytes()
            };
            let waiting = || {
                PhoneCall::Waiting(tl::types::PhoneCallWaiting {
                    video: true,
                    id: CALL.0,
                    access_hash: CALL.1,
                    date: 0,
                    admin_id: CALLER,
                    participant_id: CALLEE,
                    protocol: protocol(),
                    receive_date: Some(1),
                })
            };
            if id == messages::GetDhConfig::CONSTRUCTOR_ID {
                let config = tl::types::messages::DhConfig {
                    g: 3,
                    p: grammers_crypto::dh::TELEGRAM_PRIME.to_vec(),
                    version: 3,
                    random: vec![7; 256],
                };
                reply(&tl::enums::messages::DhConfig::Config(config).to_bytes());
            } else if id == phone::RequestCall::CONSTRUCTOR_ID {
                let request = phone::RequestCall::from_bytes(rest).unwrap();
                reply(&call(waiting()));
                other.update(PhoneCall::Requested(tl::types::PhoneCallRequested {
                    video: request.video,
                    id: CALL.0,
                    access_hash: CALL.1,
                    date: 0,
                    admin_id: CALLER,
                    participant_id: CALLEE,
                    g_a_hash: request.g_a_hash,
                    protocol: protocol(),
                }));
            } else if id == phone::AcceptCall::CONSTRUCTOR_ID {
                let request = phone::AcceptCall::from_bytes(rest).unwrap();
                reply(&call(waiting()));
                other.update(PhoneCall::Accepted(tl::types::PhoneCallAccepted {
                    video: true,
                    id: CALL.0,
                    access_hash: CALL.1,
                    date: 0,
                    admin_id: CALLER,
                    participant_id: CALLEE,
                    g_b: request.g_b,
                    protocol: protocol(),
                }));
            } else if id == phone::ConfirmCall::CONSTRUCTOR_ID {
                let request = phone::ConfirmCall::from_bytes(rest).unwrap();
                let ready = PhoneCall::Call(tl::types::PhoneCall {
                    p2p_allowed: true,
                    video: true,
                    conference_supported: false,
                    id: CALL.0,
                    access_hash: CALL.1,
                    date: 0,
                    admin_id: CALLER,
                    participant_id: CALLEE,
                    g_a_or_b: request.g_a,
                    key_fingerprint: request.key_fingerprint,
                    protocol: protocol(),
                    connections: Vec::new(),
                    start_date: 0,
                    custom_parameters: None,
                });
                reply(&call(ready.clone()));
                other.update(ready);
            } else if id == phone::SendSignalingData::CONSTRUCTOR_ID {
                let request = phone::SendSignalingData::from_bytes(rest).unwrap();
                other.calls.signal(CALL.0, request.data);
            }
        }
    }

    /// Меандр 500 Гц уривками: рівний тон шумозаглушувач прибрав би.
    fn sound(slot: usize) -> Vec<u8> {
        let on = (slot / 25).is_multiple_of(2);
        (0..SOUND_SLOT / 2)
            .flat_map(|sample| {
                let up = ((slot * SOUND_SLOT / 2 + sample) / 48).is_multiple_of(2);
                let level = if up { 6000_i16 } else { -6000 };
                (if on { level } else { 0 }).to_le_bytes()
            })
            .collect()
    }

    fn call() {
        let engine = &engine();
        let (mut a, mut b) = (Side::new(), Side::new());
        let peer = Peer {
            user: CALLEE,
            contact: true,
        };
        let to = tl::enums::InputUser::UserSelf;
        assert!(a.calls.dial(to, peer, true, Instant::now()));
        let picture = Picture {
            width: 640,
            height: 480,
            turn: 0,
        };
        let mut frame = picture.head().to_vec();
        // Сірий кадр, різний у двох: 60 % і 30 % яскравості.
        frame.resize(frame.len() + 640 * 480 * 3 / 2, 128);
        let mut frames = [frame.clone(), frame];
        for (frame, luma) in frames.iter_mut().zip([150, 75]) {
            frame[16..16 + 640 * 480].fill(luma);
        }
        let mut cell = vec![0; RingKind::Video.slot()];
        let started = Instant::now();
        let mut slot = 0;
        while a.heard < 50 || b.heard < 50 || a.seen < 30 || b.seen < 30 {
            assert!(
                started.elapsed() < LIMIT,
                "heard {} {}, seen {} {}, links {:?} {:?}",
                a.heard,
                b.heard,
                a.seen,
                b.seen,
                a.links,
                b.links
            );
            a.run(engine);
            b.run(engine);
            if b.shown
                .last()
                .is_some_and(|shown| shown.stage == Stage::Incoming)
            {
                b.calls.answer(Instant::now());
            }
            serve(&mut a, &mut b);
            serve(&mut b, &mut a);
            a.turn();
            b.turn();
            if started.elapsed().as_millis() / 10 > slot as u128 {
                slot += 1;
                for ((side, frame), other) in
                    [&mut a, &mut b].into_iter().zip(&frames).zip([75, 150])
                {
                    let Some(engine) = &mut side.engine else {
                        continue;
                    };
                    engine.speak(&sound(slot));
                    if slot.is_multiple_of(4) {
                        engine.film(frame);
                    }
                    if engine.hear(&mut cell) {
                        let samples = cell[..SOUND_SLOT].as_chunks::<2>().0.iter();
                        let loud =
                            samples.filter(|s| i16::from_le_bytes(**s).unsigned_abs() > 1500);
                        side.heard += usize::from(loud.count() > 200);
                    }
                    if engine.watch(&mut cell) {
                        let (_, [luma, ..]) = Picture::read(&cell).expect("a broken picture");
                        let middle = luma[luma.len() / 2];
                        assert!(middle.abs_diff(other) < 12, "{middle} instead of {other}");
                        side.seen += 1;
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        println!(
            "    {} ms, links {:?}",
            started.elapsed().as_millis(),
            a.links
        );
        for side in [&a, &b] {
            assert_eq!(side.stage(), Stage::Talking);
            assert_eq!(side.remote, Some((true, true)));
            assert_eq!(
                side.shown.last().unwrap().emoji,
                a.shown.last().unwrap().emoji
            );
            confined(side.engine.as_ref().unwrap().pid().unwrap());
        }
        // Слухавку кладе один, а рушіїв не лишається в обох.
        a.calls.hang_up(Instant::now());
        let pids = [&a, &b].map(|side| side.engine.as_ref().unwrap().pid().unwrap());
        a.run(engine);
        assert!(a.engine.is_none());
        assert_eq!(b.engine.take().unwrap().hang_up(), 1);
        for pid in pids {
            assert!(!Path::new(&format!("/proc/{pid}")).exists());
        }
    }

    /// Що про рушій каже ядро ОС: фільтр на кожному потоці, привілеїв не додати.
    fn confined(pid: u32) {
        let mut threads = 0;
        for task in std::fs::read_dir(format!("/proc/{pid}/task")).unwrap() {
            let status = std::fs::read_to_string(task.unwrap().path().join("status")).unwrap();
            for line in ["Seccomp:\t2", "NoNewPrivs:\t1"] {
                assert!(status.lines().any(|have| have == line), "{line}: {status}");
            }
            threads += 1;
        }
        assert!(threads > 3, "{threads}");
    }

    /// Програми, які лише вдають рушій: копії цього файла з такими іменами. Скрипт не підійшов би —
    /// пісочниця не дає рушієві запустити навіть `bash`.
    const PRETENDERS: [(&str, &[u8]); 3] = [
        ("silent", b""),
        // Каже «готовий», а фільтра немає.
        ("liar", b"\x01\0\0\0\x01\0x"),
        // «З'єднано» — ще до ключа.
        ("babbler", b"\x01\0\0\0\x03\0\x02"),
    ];

    /// Роль рушія-самозванця: каже своє й чекає на ключ. Дочекався — виходить із кодом 0.
    pub fn pretend(name: &str) -> Option<i32> {
        let (_, words) = PRETENDERS
            .iter()
            .find(|(pretender, _)| *pretender == name)?;
        let mut core = UnixStream::from(enter_child().ok()?);
        core.write_all(words).ok()?;
        if words.is_empty() {
            return Some(1);
        }
        // Довжина й вид кадру фільтра, сам фільтр, а далі — нічого.
        let mut head = [0; 6];
        core.read_exact(&mut head).ok()?;
        let size = u32::from_le_bytes(head[..4].try_into().unwrap());
        core.read_exact(&mut vec![0; size as usize]).ok()?;
        // Якщо прийшов і `Config`, тест про це почує: замість кінця рушія — «з'єднано».
        core.read_exact(&mut head).ok()?;
        core.write_all(b"\x01\0\0\0\x03\0\x02").ok()?;
        core.read_exact(&mut vec![0; 256]).ok()?;
        Some(0)
    }

    /// Програма, що не поставила фільтра, ключа не дістає: дзвінок закінчується.
    fn broken_engines() {
        let dir = PathBuf::from(format!("/tmp/kg-calls-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        for (name, _) in PRETENDERS {
            let program = dir.join(name);
            std::fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
            let mut trial = CallTrial::start(&program, key()).expect("not started");
            let started = Instant::now();
            loop {
                let heard = trial.turn();
                if !heard.is_empty() {
                    assert_eq!(heard, [TrialHeard::EngineLost], "{name}");
                    break;
                }
                assert!(started.elapsed() < Duration::from_secs(5), "{name}");
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(trial.hang_up(), 1, "{name}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Приватний PipeWire з однією віртуальною картою: що грають у неї, те вона й записує.
    /// `WirePlumber` тут — лише правила з'єднання: справжніх карт і камер він не бачить.
    struct PipeWire {
        dir: PathBuf,
        server: Child,
        manager: Child,
    }

    const SERVER: &str = r#"
context.properties = { core.daemon = true core.name = pipewire-0 support.dbus = false log.level = 0 }
context.spa-libs = { audio.convert.* = audioconvert/libspa-audioconvert support.* = support/libspa-support }
context.modules = [
  { name = libpipewire-module-protocol-native }
  { name = libpipewire-module-access }
  { name = libpipewire-module-spa-node-factory }
  { name = libpipewire-module-client-node }
  { name = libpipewire-module-adapter }
  { name = libpipewire-module-link-factory }
  { name = libpipewire-module-metadata }
]
context.objects = [
  { factory = spa-node-factory args = {
      factory.name = support.node.driver node.name = clock priority.driver = 20000 } }
  { factory = adapter args = {
      factory.name = support.null-audio-sink node.name = card media.class = Audio/Duplex
      audio.position = [ MONO ] object.linger = true } }
]
"#;

    impl PipeWire {
        fn start() -> Self {
            let dir = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap());
            std::fs::create_dir(&dir).unwrap();
            let config = dir.join("server.conf");
            std::fs::write(&config, SERVER).unwrap();
            let server = Command::new("/usr/bin/pipewire")
                .arg("-c")
                .arg(&config)
                .spawn()
                .expect("no pipewire");
            within("no pipewire socket", || dir.join("pipewire-0").exists());
            let manager = Command::new("/usr/bin/wireplumber")
                .args(["-p", "policy"])
                .env("DBUS_SESSION_BUS_ADDRESS", "disabled:")
                .env("XDG_STATE_HOME", dir.join("state"))
                .env("XDG_CONFIG_HOME", dir.join("config"))
                .stderr(Stdio::null())
                .spawn()
                .expect("no wireplumber");
            let pipewire = Self {
                dir,
                server,
                manager,
            };
            within("no sound card", || Self::links("-o").contains("card:"));
            pipewire
        }

        fn links(what: &str) -> String {
            // Без межі `pw-link` чекає на мертвий сервер вічно.
            let command = Command::new("/usr/bin/timeout")
                .args(["2", "/usr/bin/pw-link", what])
                .output();
            String::from_utf8(command.unwrap().stdout).unwrap()
        }

        /// Скільки потоків застосунку з'єднано з картою: хто грає (`|<-`) чи хто слухає (`|->`).
        fn ours(port: &str, way: &str) -> usize {
            let links = Self::links("-l");
            let mut lines = links.lines().skip_while(|line| *line != port).skip(1);
            let ours = lines.by_ref().take_while(|line| line.starts_with(' '));
            ours.filter(|line| line.contains(way)).count()
        }

        fn players() -> usize {
            Self::ours("card:playback_MONO", "|<-")
        }

        fn listeners() -> usize {
            Self::ours("card:capture_MONO", "|->")
        }
    }

    impl Drop for PipeWire {
        fn drop(&mut self) {
            for child in [&mut self.manager, &mut self.server] {
                let _ = child.kill();
                let _ = child.wait();
            }
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn within(what: &str, mut ready: impl FnMut() -> bool) {
        let started = Instant::now();
        while !ready() {
            assert!(started.elapsed() < Duration::from_secs(10), "{what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn loud(cell: &[u8]) -> bool {
        let samples = cell.as_chunks::<2>().0.iter();
        samples
            .filter(|s| i16::from_le_bytes(**s).unsigned_abs() > 1500)
            .count()
            > 100
    }

    /// Те, що каже співрозмовник, доходить до карти, а почуте картою — у мікрофон. Вимкнений
    /// мікрофон не слухає зовсім.
    fn sound_card() {
        let mut pipewire = PipeWire::start();
        let (mut trial, mut microphone, mut speaker) = CallTrial::sound().unwrap();
        // Дзвонить: грає, але не слухає.
        within("no ringing", || PipeWire::players() == 1);
        assert_eq!(PipeWire::listeners(), 0);
        trial.talk(true);
        within("no microphone", || PipeWire::listeners() == 1);
        within("no speaker", || PipeWire::players() == 1);
        let mut cell = vec![0; SOUND_SLOT];
        let (mut slot, mut cells, mut sounds) = (0, 0, 0);
        let (mut said, mut delays) = (None, Vec::new());
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(4) {
            // Темп задає карта, як і рушієві: тримаємо в кільці три комірки.
            while speaker.queued() < 3 {
                slot += 1;
                // Раз на пів секунди — 50 мс звуку.
                let now = sound_burst(slot);
                if now.is_some() && slot % 50 == 0 {
                    said = Some(Instant::now());
                }
                speaker.push(&now.unwrap_or_else(|| vec![0; SOUND_SLOT]));
            }
            while microphone.pop(&mut cell) {
                cells += 1;
                if loud(&cell) {
                    sounds += 1;
                    delays.extend(said.take().map(|at: Instant| at.elapsed().as_millis()));
                }
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        println!("    {cells} cells in 4 s, {sounds} loud, round trip {delays:?} ms");
        assert!((330..=420).contains(&cells), "{cells}");
        assert!(sounds >= 25 && delays.len() >= 5);
        assert!(delays.iter().all(|ms| *ms < 400), "{delays:?}");
        // Мікрофон вимкнено — у PipeWire його немає; динамік лишився.
        trial.talk(false);
        within("still listening", || PipeWire::listeners() == 0);
        assert_eq!(PipeWire::players(), 1);
        // Звуку не стало — дзвінок про це знає.
        pipewire.server.kill().unwrap();
        pipewire.server.wait().unwrap();
        let mut heard = Vec::new();
        within("nobody noticed", || {
            speaker.push(&cell);
            heard.extend(trial.turn());
            heard.contains(&TrialHeard::Speaker(false))
        });
        assert_eq!(trial.hang_up(), 1);
    }

    fn sound_burst(slot: usize) -> Option<Vec<u8>> {
        (slot % 50 < 5).then(|| {
            (0..SOUND_SLOT / 2)
                .flat_map(|sample| {
                    (if sample / 48 % 2 == 0 {
                        8000_i16
                    } else {
                        -8000
                    })
                    .to_le_bytes()
                })
                .collect()
        })
    }

    /// Ключ і сервери без жодного рушія.
    fn key() -> Box<Start> {
        let (mut a, mut b) = (Side::new(), Side::new());
        let peer = Peer {
            user: CALLEE,
            contact: true,
        };
        a.calls
            .dial(tl::enums::InputUser::UserSelf, peer, false, Instant::now());
        for _ in 0..20 {
            for side in [&mut a, &mut b] {
                while let Some(what) = side.calls.pop() {
                    match what {
                        Do::Ask(ask, body) => side.asked.push_back((ask, body)),
                        Do::Engine(start) => side.starts = Some(start),
                        Do::Show(shown) if shown.stage == Stage::Incoming => {
                            side.calls.answer(Instant::now());
                        }
                        _ => {}
                    }
                }
            }
            serve(&mut a, &mut b);
            serve(&mut b, &mut a);
        }
        a.starts.expect("no key")
    }
}

#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    // Посередник звуку — цей самий файл, як і в справжнього ядра.
    if std::env::args().nth(1).as_deref() == Some("--call-sound") {
        return kg_core::run();
    }
    linux::main();
    std::process::ExitCode::SUCCESS
}

#[cfg(not(target_os = "linux"))]
fn main() {}
