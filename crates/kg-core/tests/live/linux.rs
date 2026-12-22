#[path = "../../../kg-platform-linux/tests/support/fake_logind.rs"]
mod fake_logind;

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufRead, BufReader, ErrorKind, Read, Seek, SeekFrom, Write};
use std::os::fd::AsFd;
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use kg_crypto::{Argon2Params, MIN_M_KIB};
use kg_platform::PepperKind;
use kg_platform_linux::DataDir;
use kg_secmem::Arena;
use kg_vault::{ARENA_CAPACITY, LinuxHost, NewPassword, Password, ServerActions, Vault};

use fake_logind::{Bus, FakeLogind, STEP, lock_signal, sleep_signal, wait_readable};

const CORE: &str = env!("CARGO_BIN_EXE_kilogram");
const STUB: &str = env!("CARGO_BIN_EXE_kilogram-ui-stub");
const PASSWORD: &str = "KG-PASSWORD-7c41 пароль";
const CANARY: &str = "KG-CANARY-9f2e6b";
/// Є на стеку кожного запущеного ядра: доказ, що пошук у пам'яті справді щось бачить.
const CONTROL: &str = "KG_DEV_STUB=";
const LIMIT: Duration = Duration::from_secs(20);
/// Скільки чекати на створене сховище: сценарії разом пишуть по гігабайту, і на диску раннера CI
/// це тривало й 27 с (`AUDIT.md` W13).
const CREATION: Duration = Duration::from_secs(120);

/// Довга нотатка: 48 КіБ міток. Одну коротку glibc псує й сам — перші 16 байтів звільненого
/// блоку займають його вказівники, — і без стирання в алокаторі тест лишався зеленим.
fn long_note() -> String {
    [CANARY].repeat(48 * 1024 / (CANARY.len() + 1)).join(" ")
}

struct Core {
    process: Child,
    listener: UnixListener,
    base: PathBuf,
}

impl Drop for Core {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

struct Stub {
    pid: u32,
    from: BufReader<UnixStream>,
    to: UnixStream,
}

/// Нове абстрактне ім'я сокета заглушки: шлях у глибокому worktree не вліз би в `sockaddr_un`.
fn stub_name() -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let next = NEXT.fetch_add(1, Ordering::Relaxed);
    format!("kg-live-{}-{next}", std::process::id())
}

fn command(base: &Path) -> Command {
    let mut command = Command::new(CORE);
    command
        .env_clear()
        .env("XDG_DATA_HOME", base.join("data"))
        .env("KG_DEV_DUMPABLE", "1")
        .env("KG_DEV_FAST", "1")
        .env("KG_DEV_UI", STUB)
        // Не справжній logind: власник, що заблокує екран посеред тесту, зламав би сценарій.
        .env("KG_DEV_BUS", base.join("no-bus"))
        // Їх у процесі ядра бути не мусить: `AUDIT.md` D36.
        .env("OPENSSL_CONF", "/nonexistent")
        .env("LD_PRELOAD", "")
        .stdin(Stdio::null());
    command
}

impl Core {
    fn start(base: &Path) -> Self {
        Self::start_as(base, command(base))
    }

    fn start_as(base: &Path, mut command: Command) -> Self {
        let name = stub_name();
        command.env("KG_DEV_STUB", &name);
        let name = SocketAddr::from_abstract_name(name).unwrap();
        let listener = UnixListener::bind_addr(&name).unwrap();
        listener.set_nonblocking(true).unwrap();
        Self {
            process: command.spawn().unwrap(),
            listener,
            base: base.to_owned(),
        }
    }

    fn pid(&self) -> u32 {
        self.process.id()
    }

    /// Чекає на новий процес UI.
    fn ui(&self) -> Stub {
        self.ui_from("hello", LIMIT)
    }

    /// `build` — що заглушка скаже ядру про свою збірку: «hello» — та сама.
    fn ui_from(&self, build: &str, limit: Duration) -> Stub {
        let begin = Instant::now();
        let stream = loop {
            match self.listener.accept() {
                Ok((stream, _)) => break stream,
                Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                Err(e) => panic!("accept: {e}"),
            }
            assert!(begin.elapsed() < limit, "no UI process");
            std::thread::sleep(Duration::from_millis(5));
        };
        stream.set_nonblocking(false).unwrap();
        stream.set_read_timeout(Some(LIMIT)).unwrap();
        let mut stub = Stub {
            pid: 0,
            to: stream.try_clone().unwrap(),
            from: BufReader::new(stream),
        };
        stub.pid = stub.expect("ui").parse().unwrap();
        stub.say(build);
        stub
    }

    fn wait_exit(&mut self) -> Option<i32> {
        let begin = Instant::now();
        while begin.elapsed() < LIMIT {
            if let Some(status) = self.process.try_wait().unwrap() {
                return status.code();
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the core did not exit");
    }

    /// Де в пам'яті ядра лежить `needle`: ділянка → скільки разів.
    fn memory(&self, needle: &str) -> BTreeMap<String, usize> {
        let maps = std::fs::read_to_string(format!("/proc/{}/maps", self.pid())).unwrap();
        let mut memory = File::open(format!("/proc/{}/mem", self.pid())).unwrap();
        let mut hits = BTreeMap::new();
        let mut buffer = vec![0; 1 << 20];
        for line in maps.lines() {
            let mut fields = line.split_whitespace();
            let (start, end) = fields.next().unwrap().split_once('-').unwrap();
            let start = u64::from_str_radix(start, 16).unwrap();
            let end = u64::from_str_radix(end, 16).unwrap();
            if !fields.next().unwrap().starts_with('r') {
                continue;
            }
            let name = fields.nth(3).unwrap_or("anonymous");
            // Файл із бінарником ядра й бібліотеки: мітки там немає й бути не може.
            memory.seek(SeekFrom::Start(start)).unwrap();
            let region = (&memory).take(end - start);
            // Недоступне читанню (`memfd_secret`, `[vvar]`) обриває ділянку, а не тест.
            let count = count(region, needle.as_bytes(), &mut buffer);
            if count > 0 {
                *hits.entry(name.to_owned()).or_default() += count;
            }
        }
        hits
    }

    fn assert_clean(&self, what: &str) {
        assert!(!self.memory(CONTROL).is_empty(), "the search sees nothing");
        for needle in [CANARY, PASSWORD] {
            let hits = self.memory(needle);
            assert!(hits.is_empty(), "{what}: {needle} is in memory: {hits:?}");
        }
    }

    fn assert_files_clean(&self) {
        let mut buffer = vec![0; 1 << 20];
        let dir = self.base.join("data/kilogram");
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            for needle in [CANARY, PASSWORD] {
                let file = File::open(&path).unwrap();
                let hits = count(file, needle.as_bytes(), &mut buffer);
                assert_eq!(hits, 0, "{needle} is in {path:?}");
            }
        }
    }
}

/// Скільки разів `needle` є в потоці; збіг на межі шматків теж рахується.
fn count(mut from: impl Read, needle: &[u8], buffer: &mut [u8]) -> usize {
    let (first, keep) = (needle[0], needle.len() - 1);
    let (mut hits, mut have) = (0, 0);
    while let Ok(read) = from.read(&mut buffer[have..]) {
        if read == 0 {
            break;
        }
        have += read;
        let filled = &buffer[..have];
        let starts = filled.iter().enumerate().filter(|(_, b)| **b == first);
        hits += starts
            .filter(|(i, _)| filled[*i..].starts_with(needle))
            .count();
        let tail = have.saturating_sub(keep);
        buffer.copy_within(tail..have, 0);
        have -= tail;
    }
    hits
}

impl Stub {
    fn say(&mut self, line: &str) {
        writeln!(self.to, "{line}").unwrap();
    }

    /// Наступний рядок, крім прогресу й попереджень; мусить починатись із `word`. Повертає решту.
    fn expect(&mut self, word: &str) -> String {
        loop {
            let mut line = String::new();
            assert_ne!(self.from.read_line(&mut line).unwrap(), 0, "UI is gone");
            let line = line.trim_end_matches('\n');
            let (first, rest) = line.split_once(' ').unwrap_or((line, ""));
            // Приходять, коли схочуть.
            if ["progress", "status"].contains(&first) && word != first {
                continue;
            }
            assert_eq!(first, word, "{line}");
            return rest.to_owned();
        }
    }

    fn assert_dead(&self) {
        let begin = Instant::now();
        while alive(self.pid) {
            assert!(begin.elapsed() < Duration::from_secs(5), "UI outlived");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

fn alive(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        let state = stat.rsplit_once(')').map(|(_, rest)| rest.trim_start());
        state.is_some_and(|s| !s.starts_with('Z'))
    })
}

fn kill(pid: u32, signal: rustix::process::Signal) {
    let pid = rustix::process::Pid::from_raw(pid.try_into().unwrap()).unwrap();
    rustix::process::kill_process(pid, signal).unwrap();
}

/// Адреса образу: ASLR дає кожному `execve` свою.
fn image(pid: u32) -> String {
    let maps = std::fs::read_to_string(format!("/proc/{pid}/maps")).unwrap();
    maps.lines().next().unwrap().to_owned()
}

fn unlock(core: &Core, mut lock: Stub, failed: u32) -> Stub {
    lock.say(&format!("unlock {PASSWORD}"));
    let mut session = core.ui();
    let greeting = session.expect("session");
    assert_eq!(greeting.split(' ').next().unwrap(), failed.to_string());
    lock.assert_dead();
    session
}

/// Онлайн-блокування: образ ядра той самий, тобто в арені не лишилось жодного секрету — інакше
/// ядро перезапустилось би.
fn lock_online(core: &Core, session: Stub) -> Stub {
    let before = image(core.pid());
    let screen = lock(core, session);
    assert_eq!(image(core.pid()), before, "a secret was left in the arena");
    screen
}

/// Блокує й чекає на новий екран блокування.
fn lock(core: &Core, mut session: Stub) -> Stub {
    session.say("lock");
    let mut lock = core.ui();
    lock.expect("locked");
    session.assert_dead();
    lock
}

type Scenario = fn(&Path);

pub fn main() {
    let scenarios: [(&str, Scenario); 7] = [
        ("session", session),
        ("duress", duress),
        ("crashes", crashes),
        ("broken", broken),
        ("damaged", damaged),
        ("other-build", other_build),
        ("triggers", triggers),
    ];
    // Разом: кожен сценарій має своє ядро, каталог і сокет.
    let running = scenarios.map(|(name, scenario)| {
        std::thread::spawn(move || {
            let base = format!("live-{name}-{}", std::process::id());
            let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join(base);
            std::fs::create_dir_all(&base).unwrap();
            let result = std::panic::catch_unwind(|| scenario(&base));
            std::fs::remove_dir_all(&base).unwrap();
            result.is_ok()
        })
    });
    let passed = running.map(|thread| thread.join().unwrap());
    assert_eq!(passed, [true; 7]);
}

/// Сховище з паролем-примусом і без резервного профілю.
fn vault_with_duress(base: &Path) {
    {
        let host = LinuxHost::new(DataDir::open_in(&base.join("data")).unwrap());
        let arena = Arena::new(ARENA_CAPACITY).unwrap();
        let mut vault = Vault::new(host, arena.clone());
        let new = |text| NewPassword::new(&arena, text, PepperKind::None).unwrap();
        let params = Argon2Params::new(MIN_M_KIB, 2, 1).unwrap();
        let first = new(PASSWORD);
        let mut open = vault.create(&first, params, 1, &mut |_| ()).unwrap();
        let current = Password::new(&arena, PASSWORD).unwrap();
        let actions = ServerActions::NONE;
        vault
            .add_duress(&mut open, &current, &new("duress password"), actions)
            .unwrap();
        open.lock().unwrap();
    }
}

fn files(base: &Path) -> Vec<std::ffi::OsString> {
    let left = std::fs::read_dir(base.join("data/kilogram")).unwrap();
    left.map(|e| e.unwrap().file_name()).collect()
}

/// Пароль-примус без резервного профілю: усе стерто, а ядро починає з нового образу й екрана
/// створення, як щойно встановлене.
fn duress(base: &Path) {
    let begin = Instant::now();
    vault_with_duress(base);
    let core = Core::start(base);
    let mut screen = core.ui();
    screen.expect("locked");
    // Перше падіння — без паузи: новий екран не мусить з'явитись раніше, ніж закриється профіль.
    screen.say(&format!("unlock {PASSWORD}"));
    screen.say("crash");
    let mut screen = core.ui();
    screen.expect("locked");
    let mut screen = lock_online(&core, unlock(&core, screen, 0));
    println!(
        "{:>7.2?}  the first crash shows one screen",
        begin.elapsed()
    );
    let before = image(core.pid());
    screen.say("unlock duress password");
    let mut setup = core.ui();
    setup.expect("setup");
    screen.assert_dead();
    assert_ne!(image(core.pid()), before, "the core kept its image");
    assert_eq!(files(base), [".lock"], "duress left files");
    println!("{:>7.2?}  duress erases and starts over", begin.elapsed());
}

/// UI падає раз за разом, і останній раз — поки перевіряється пароль-примус. Ядро здається, але
/// спершу стирає.
fn crashes(base: &Path) {
    let begin = Instant::now();
    vault_with_duress(base);
    let mut core = Core::start(base);
    for _ in 0..5 {
        let mut screen = core.ui();
        screen.expect("locked");
        screen.say("crash");
    }
    let mut screen = core.ui();
    screen.expect("locked");
    screen.say("unlock duress password");
    screen.say("crash");
    assert_eq!(core.wait_exit(), Some(1));
    assert_eq!(files(base), [".lock"], "duress left files");
    println!("{:>7.2?}  giving up does not stop duress", begin.elapsed());
}

/// UI, що не запускається, ядро кидає після кількох спроб і каже чому.
fn broken(base: &Path) {
    let begin = Instant::now();
    let mut command = command(base);
    command.env("KG_DEV_UI", "/usr/bin/false");
    let failed = command.stderr(Stdio::piped()).output().unwrap();
    assert_eq!(failed.status.code(), Some(1));
    let message = String::from_utf8(failed.stderr).unwrap();
    assert_eq!(message, "kilogram: the UI process does not start\n");
    println!("{:>7.2?}  a broken UI stops the core", begin.elapsed());
}

/// Сховище є, але заголовок непридатний: про це каже екран, а не код виходу.
fn damaged(base: &Path) {
    let begin = Instant::now();
    let core = Core::start(base);
    let mut setup = core.ui();
    setup.expect("setup");
    // Заголовок з'явився, поки екран створення показували: як після збою наприкінці створення.
    let header = base.join("data/kilogram/header");
    std::fs::write(header, "short").unwrap();
    setup.say(&format!("create 1 {PASSWORD}"));
    let mut screen = core.ui();
    screen.expect("locked");
    screen.say(&format!("unlock {PASSWORD}"));
    // Поруч із заголовком немає лічильника спроб — це теж затримка.
    let answer = screen.expect("refused");
    assert!(answer.starts_with("Damaged "), "{answer}");
    println!("{:>7.2?}  a damaged vault says so", begin.elapsed());
}

/// Застосунок оновили, поки ядро працювало: UI відкритого профілю — уже з іншої збірки.
fn other_build(base: &Path) {
    let begin = Instant::now();
    vault_with_duress(base);
    let mut command = command(base);
    command.stderr(Stdio::piped());
    let mut core = Core::start_as(base, command);
    let mut screen = core.ui();
    screen.expect("locked");
    screen.say(&format!("unlock {PASSWORD}"));
    core.ui_from("another build", LIMIT);
    assert_eq!(core.wait_exit(), Some(1));
    let mut message = String::new();
    let mut stderr = core.process.stderr.take().unwrap();
    stderr.read_to_string(&mut message).unwrap();
    assert_eq!(message, "kilogram: the UI process is from another build\n");
    drop(core);
    let core = Core::start(base);
    let mut screen = core.ui();
    screen.expect("locked");
    unlock(&core, screen, 0);
    println!(
        "{:>7.2?}  a UI from another build is refused",
        begin.elapsed()
    );
}

/// `kilogram --panic` із тим самим каталогом даних: код виходу й stderr.
fn panic_command(base: &Path, argument: &str) -> (Option<i32>, String) {
    let output = command(base).arg(argument).output().unwrap();
    let message = String::from_utf8(output.stderr).unwrap();
    (output.status.code(), message)
}

/// Усе, що блокує профіль без участі UI. Хвилини тут — секунди.
fn triggers(base: &Path) {
    let begin = Instant::now();
    let done = |what: &str| println!("{:>7.2?}  {what}", begin.elapsed());
    vault_with_duress(base);
    assert_eq!(
        panic_command(base, "--panic"),
        (Some(1), "kilogram: is not running\n".into())
    );
    assert_eq!(panic_command(base, "--panik").0, Some(2));

    let bus = Bus::start("core");
    let mut logind = FakeLogind::start(&bus.socket);
    let mut command = command(base);
    command
        .env("KG_DEV_BUS", &bus.socket)
        .env("KG_DEV_HASTE", "1");
    let core = Core::start_as(base, command);
    let locked = || {
        let mut screen = core.ui();
        screen.expect("locked");
        screen
    };
    let inhibitor = logind.inhibitors.recv_timeout(STEP).unwrap();

    let mut session = unlock(&core, locked(), 0);
    while session.expect("status") != "false false" {}
    session.expect("note");
    session.say("set 2");
    assert_eq!(session.expect("settings"), "false false false 2");
    for _ in 0..8 {
        std::thread::sleep(Duration::from_millis(500));
        session.say("active");
    }
    let quiet = Instant::now();
    session.say("note still open");
    assert_eq!(session.expect("note"), "still open");
    let screen = locked();
    let took = quiet.elapsed();
    assert!(
        took > Duration::from_millis(1900) && took < Duration::from_secs(6),
        "{took:?}"
    );
    session.assert_dead();
    done("an idle UI is locked, an active one is not");

    let mut session = unlock(&core, screen, 0);
    session.expect("note");
    session.say("blurred");
    session.say("set blur 60");
    assert_eq!(session.expect("settings"), "false false true 60");
    // Довший час діє одразу, а не після наступної дії: зі старим «2» профіль уже закрився б.
    std::thread::sleep(Duration::from_millis(2600));
    session.say("set 60");
    assert_eq!(session.expect("settings"), "false false false 60");
    // Увімкнув і одразу пішов: відповіді сховища ще немає.
    session.say("set blur 60");
    session.say("blurred");
    let screen = locked();
    session.assert_dead();
    done("losing focus locks only when asked to");

    let session = unlock(&core, screen, 0);
    logind.emit(lock_signal());
    let screen = locked();
    session.assert_dead();
    done("a locked system session locks");

    let mut session = unlock(&core, screen, 0);
    session.expect("note");
    session.say(&format!("note {}", long_note()));
    session.expect("note");
    logind.emit(sleep_signal(true));
    assert!(wait_readable(inhibitor.as_fd(), STEP), "sleep is held");
    // Саме в цю мить система має право заснути разом із пам'яттю.
    core.assert_clean("falling asleep");
    let mut screen = locked();
    session.assert_dead();
    // Сон ще попереду, і гальма вже немає: відкритий тепер профіль заснув би разом із ключами.
    screen.say(&format!("unlock {PASSWORD}"));
    assert_eq!(screen.expect("refused"), "Failed 0");
    logind.emit(sleep_signal(false));
    logind.inhibitors.recv_timeout(STEP).unwrap();
    done("sleep waits until the profile is closed, and no one opens it meanwhile");

    let session = unlock(&core, screen, 0);
    logind.stop();
    let screen = locked();
    session.assert_dead();
    let mut session = unlock(&core, screen, 0);
    assert_eq!(session.expect("status"), "true true");
    session.expect("note");
    let _again = FakeLogind::start(&bus.socket);
    while session.expect("status") != "false false" {}
    done("losing logind locks, warns and reconnects");

    let before = image(core.pid());
    assert_eq!(panic_command(base, "--panic"), (Some(0), String::new()));
    let screen = locked();
    session.assert_dead();
    assert_ne!(image(core.pid()), before, "the core kept its image");
    let mut session = unlock(&core, screen, 0);
    session.say("set panic-erases");
    assert_eq!(session.expect("note"), long_note());
    session.expect("settings");
    assert_eq!(panic_command(base, "--panic").0, Some(0));
    core.ui().expect("setup");
    session.assert_dead();
    assert_eq!(files(base), [".lock"], "panic left files");
    done("panic locks strictly, or erases when asked to");
}

fn session(base: &Path) {
    let begin = Instant::now();
    let done = |what: &str| println!("{:>7.2?}  {what}", begin.elapsed());

    let core = Core::start(base);
    let mut setup = core.ui();
    let offered = setup.expect("setup");
    assert!(offered.contains("[1, 2"), "{offered}");
    let environment = std::fs::read(format!("/proc/{}/environ", core.pid())).unwrap();
    for gone in ["OPENSSL_CONF", "LD_PRELOAD"] {
        assert_eq!(count(&environment[..], gone.as_bytes(), &mut [0; 4096]), 0);
    }
    setup.say("create 1 short");
    assert_eq!(setup.expect("refused"), "TooShort 0");
    setup.say(&format!("create 1 {PASSWORD}"));
    let mut session = core.ui_from("hello", CREATION);
    assert_eq!(session.expect("session"), "0 false");
    setup.assert_dead();
    session.expect("note");
    done("created, the session has its own process");

    session.say(&format!("note {}", long_note()));
    assert_eq!(session.expect("note"), long_note());
    let second = command(base).stderr(Stdio::piped()).output().unwrap();
    assert!(!second.status.success());
    let message = String::from_utf8(second.stderr).unwrap();
    assert!(message.contains("another instance"), "{message}");
    done("the second core refuses to start");

    let mut screen = lock_online(&core, session);
    core.assert_clean("online lock");
    core.assert_files_clean();
    done("locked: neither memory nor files have the text");

    screen.say("unlock wrong password");
    assert_eq!(screen.expect("refused"), "WrongPassword 0");
    let mut session = unlock(&core, screen, 1);
    assert_eq!(session.expect("note"), long_note());
    // UI ще не сказав, що показав невдалі спроби: наступний вхід каже про них знову.
    let mut session = unlock(&core, lock_online(&core, session), 1);
    session.say("seen");
    let mut session = unlock(&core, lock_online(&core, session), 0);
    session.expect("note");
    done("a wrong password is refused, counted and shown");

    kill(session.pid, rustix::process::Signal::KILL);
    let mut screen = core.ui();
    screen.expect("locked");
    core.assert_clean("UI killed");
    done("a killed UI locks the profile");

    screen.say("garbage");
    let mut screen = core.ui();
    screen.expect("locked");
    done("garbage from the UI replaces the UI");

    // Вікно закрили чи UI впав, поки йде Argon2id: відкрите одразу блокується.
    screen.say(&format!("unlock {PASSWORD}"));
    screen.say("crash");
    let mut screen = core.ui();
    screen.expect("locked");
    core.assert_clean("UI lost during the check");
    done("a UI lost during the check does not leave the profile open");

    if let Some(cycles) = std::env::var_os("KG_CYCLES") {
        screen = spike(&core, screen, cycles.to_str().unwrap().parse().unwrap());
        done("S8 cycles");
    }

    let mut session = unlock(&core, screen, 0);
    session.expect("note");
    session.say(&format!("note {}", long_note()));
    session.expect("note");
    // Два перемикачі поспіль: відповідь каже про останній вибір, хоч би скільки їх було.
    session.say("set strict");
    session.say("set strict panic-erases 30");
    while session.expect("settings") != "true true false 30" {}
    // Зламаний UI сипле завданнями: блокування не мусить чекати за ними в черзі.
    for _ in 0..20_000 {
        session.say("set strict");
    }
    let before = image(core.pid());
    let asked = Instant::now();
    let screen = lock(&core, session);
    let took = asked.elapsed();
    assert!(took < Duration::from_secs(10), "the lock waited {took:?}");
    assert_ne!(image(core.pid()), before, "the core kept its image");
    core.assert_clean("strict lock");
    done("the strict lock replaces the core image");

    let mut session = unlock(&core, screen, 0);
    session.say("bye");
    let mut core = core;
    assert_eq!(core.wait_exit(), Some(0));
    session.assert_dead();
    core.assert_files_clean();
    done("closing the window locks and exits");

    let mut core = Core::start(base);
    let mut screen = core.ui();
    screen.expect("locked");
    let session = unlock(&core, screen, 0);
    kill(core.pid(), rustix::process::Signal::TERM);
    assert_eq!(core.wait_exit(), Some(0));
    session.assert_dead();
    done("SIGTERM locks and exits");

    let core = Core::start(base);
    let mut screen = core.ui();
    screen.expect("locked");
    let session = unlock(&core, screen, 0);
    kill(core.pid(), rustix::process::Signal::KILL);
    session.assert_dead();
    done("the UI dies with a killed core");
}

/// Спайк S8: скільки тексту лишає в пам'яті ядра онлайн-блокування, за ділянками.
fn spike(core: &Core, mut screen: Stub, cycles: u32) -> Stub {
    let mut total: BTreeMap<String, usize> = BTreeMap::new();
    let mut dirty = 0;
    for cycle in 0..cycles {
        let mut session = unlock(core, screen, 0);
        session.expect("note");
        let text = if cycle % 2 == 0 {
            CANARY.to_owned()
        } else {
            long_note()
        };
        session.say(&format!("note {text}"));
        assert_eq!(session.expect("note"), text);
        screen = lock_online(core, session);
        let mut found = false;
        for needle in [CANARY, PASSWORD] {
            for (region, hits) in core.memory(needle) {
                found = true;
                *total.entry(format!("{needle} in {region}")).or_default() += hits;
            }
        }
        dirty += u32::from(found);
    }
    println!("S8: {dirty} of {cycles} cycles left text: {total:?}");
    screen
}
