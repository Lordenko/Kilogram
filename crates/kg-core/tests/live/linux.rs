mod accounts;
mod acts;
#[path = "../../../kg-platform-linux/tests/support/bus.rs"]
mod bus;
pub mod calls;
mod chats;
mod chip;
mod duty;
pub mod exchange;
mod faces;
#[path = "../../../kg-platform-linux/tests/support/fake_logind.rs"]
mod fake_logind;
#[path = "../../../kg-platform-linux/tests/support/fake_notify.rs"]
mod fake_notify;
#[path = "../../../kg-platform-linux/tests/support/fake_portal.rs"]
mod fake_portal;
mod files;
mod guard;
mod notes;
mod pictures;
mod pipewire;
mod play;
mod proxy;
mod reach;
mod scene;
mod secret;
mod stock;
mod talk;
mod warm;

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::os::fd::AsFd;
use std::os::linux::net::SocketAddrExt;
use std::os::unix::fs::FileExt;
use std::os::unix::net::{SocketAddr, UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use kg_crypto::{Argon2Params, HEADER_LEN, MIN_M_KIB};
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
/// Скільки чекати на нове вікно, зокрема після створення сховища: сценарії разом пишуть по гігабайту,
/// і на диску раннера CI це тривало й 27 с (`AUDIT.md` W13, W162).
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
    /// Що ядро востаннє сказало про зв'язок: «на зв'язку» приходить і раніше за акаунт.
    link: String,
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
        // І не справжня сесійна шина: сповіщення з тесту побачив би власник.
        .env("KG_DEV_SESSION_BUS", base.join("no-session-bus"))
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
        self.ui_from("hello", CREATION)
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
            link: String::new(),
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
        self.memory_of(needle.as_bytes())
    }

    fn memory_of(&self, needle: &[u8]) -> BTreeMap<String, usize> {
        let maps = std::fs::read_to_string(format!("/proc/{}/maps", self.pid())).unwrap();
        let memory = File::open(format!("/proc/{}/mem", self.pid())).unwrap();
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
            let count = count(Region(&memory, start, end), needle, &mut buffer);
            if count > 0 {
                *hits.entry(name.to_owned()).or_default() += count;
            }
        }
        hits
    }

    /// Де саме лежить знайдене: ділянка, місце в ній, скільки байтів поспіль схожі на вміст файла, і
    /// чий це стек.
    fn places(&self, needle: &str) -> Vec<String> {
        let pid = self.pid();
        let maps = std::fs::read_to_string(format!("/proc/{pid}/maps")).unwrap();
        let memory = File::open(format!("/proc/{pid}/mem")).unwrap();
        let mut stacks = Vec::new();
        for task in std::fs::read_dir(format!("/proc/{pid}/task")).unwrap() {
            let task = task.unwrap().path();
            let name = std::fs::read_to_string(task.join("comm")).unwrap_or_default();
            let call = std::fs::read_to_string(task.join("syscall")).unwrap_or_default();
            let sp = call.split_whitespace().rev().nth(1).unwrap_or_default();
            let sp = u64::from_str_radix(sp.trim_start_matches("0x"), 16).unwrap_or(0);
            stacks.push((sp, name.trim().to_owned()));
        }
        let mut found = Vec::new();
        for line in maps.lines() {
            let (range, rest) = line.split_once(' ').unwrap();
            let (start, end) = range.split_once('-').unwrap();
            let start = u64::from_str_radix(start, 16).unwrap();
            let end = u64::from_str_radix(end, 16).unwrap();
            if !rest.starts_with('r') || end - start > 1 << 30 {
                continue;
            }
            let mut bytes = Vec::new();
            Region(&memory, start, end).read_to_end(&mut bytes).unwrap();
            let hits = bytes.windows(needle.len()).enumerate();
            for (at, _) in hits.filter(|(_, w)| *w == needle.as_bytes()).take(20) {
                let near = &bytes[at.saturating_sub(48)..bytes.len().min(at + 80)];
                let near: String = near.escape_ascii().to_string();
                let place = start + at as u64;
                let whose = stacks.iter().filter(|(sp, _)| (start..end).contains(sp));
                let whose: Vec<_> = whose
                    .map(|(sp, name)| {
                        format!("{name} sp{:+}", place.cast_signed() - sp.cast_signed())
                    })
                    .collect();
                found.push(format!("{line} +{at:#x} {whose:?} {near}"));
            }
        }
        found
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
/// Ділянка пам'яті процесу від і до. Недоступну сторінку (`memfd_secret`, `[vvar]`) читає нулями й
/// іде далі: захисна сторінка стека лежить у тій самій ділянці, і першою (`AUDIT.md` W261).
struct Region<'a>(&'a File, u64, u64);

impl Read for Region<'_> {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        const PAGE: u64 = 4096;

        let Self(memory, at, end) = self;
        let left = usize::try_from(*end - *at).unwrap().min(into.len());
        let read = memory.read_at(&mut into[..left], *at).unwrap_or_else(|_| {
            let page = usize::try_from(PAGE - *at % PAGE).unwrap().min(left);
            into[..page].fill(0);
            page
        });
        *at += read as u64;
        Ok(read)
    }
}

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

/// Рядки, які приходять, коли схочуть: `expect` їх минає.
const FREE: [&str; 21] = [
    "progress",
    "autoload",
    "loads",
    "status",
    "link",
    "login",
    "direct",
    "theme",
    "motion",
    "design",
    "erases-after",
    "device",
    "devices",
    "two-factor",
    "accounts",
    "switched",
    "reserve",
    "notice",
    "proxy",
    "notify",
    "chip",
];

impl Stub {
    fn say(&mut self, line: &str) {
        writeln!(self.to, "{line}").unwrap();
    }

    /// Наступний рядок; `None` — за `limit` його не було.
    fn next_line(&mut self, limit: Duration) -> Option<String> {
        let begin = Instant::now();
        let mut line = String::new();
        loop {
            match self.from.read_line(&mut line) {
                Ok(read) => assert_ne!(read, 0, "UI is gone"),
                // Сокет віддає тишу помилкою; прочитане лишається в `line`.
                Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                Err(e) => panic!("UI: {e}"),
            }
            if line.ends_with('\n') {
                break;
            }
            if begin.elapsed() >= limit {
                return None;
            }
        }
        line.pop();
        if let Some(link) = line.strip_prefix("link ") {
            link.clone_into(&mut self.link);
        }
        Some(line)
    }

    #[track_caller]
    fn line(&mut self, limit: Duration) -> String {
        self.next_line(limit).expect("the core is silent")
    }

    /// Наступний рядок, крім прогресу й попереджень; мусить починатись із `word`. Повертає решту.
    #[track_caller]
    fn expect(&mut self, word: &str) -> String {
        loop {
            let line = self.line(LIMIT);
            let (first, rest) = line.split_once(' ').unwrap_or((&line, ""));
            if FREE.contains(&first) && word != first {
                continue;
            }
            assert_eq!(first, word, "{line}");
            return rest.to_owned();
        }
    }

    /// Перший рядок, що починається з одного зі слів; решту минає.
    #[track_caller]
    fn wait_for(&mut self, words: &[&str], limit: Duration) -> String {
        let begin = Instant::now();
        let mut passed = Vec::new();
        loop {
            let Some(line) = self.next_line(limit.saturating_sub(begin.elapsed())) else {
                let last = passed.split_off(passed.len().saturating_sub(20));
                panic!("the core has not said {words:?}, but {last:#?}");
            };
            if words.iter().any(|word| line.starts_with(word)) {
                return line;
            }
            passed.push(line);
        }
    }

    fn wait_online(&mut self) {
        while self.link != "Online" {
            self.wait_for(&["link"], LIMIT);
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
    if std::env::var_os("KG_LIVE_LOGIN").is_some() {
        let base = format!("live-network-{}", std::process::id());
        let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join(base);
        std::fs::create_dir_all(&base).unwrap();
        let result = std::panic::catch_unwind(|| network(&base));
        if result.is_err() && std::panic::catch_unwind(|| leave(&base)).is_err() {
            println!("Не вийшло вийти з акаунта. Завершіть сеанс Kilogram у телефоні:");
            println!("Telegram → Налаштування → Пристрої");
        }
        std::fs::remove_dir_all(&base).unwrap();
        assert!(result.is_ok());
        return;
    }
    let scenarios: [(&str, Scenario); 28] = [
        ("session", session),
        ("chats", chats::run),
        ("talk", talk::run),
        ("acts", acts::run),
        ("duty", duty::run),
        ("reach", reach::run),
        ("secret", secret::run),
        ("stock", stock::run),
        ("warm", warm::run),
        ("files", files::run),
        ("pictures", pictures::run),
        ("faces", faces::run),
        ("scene", scene::run),
        ("play", play::run),
        ("awake", play::awake),
        ("calls", calls::run),
        ("guard", guard::run),
        ("accounts", accounts::run),
        ("proxy", proxy::run),
        ("notes", notes::run),
        ("chip", chip::run),
        ("duress", duress),
        ("triggers", triggers),
        ("leftover", leftover),
        ("crashes", crashes),
        ("other-build", other_build),
        ("broken", broken),
        ("damaged", damaged),
    ];
    // Один сценарій — поки його правиш: `KG_LIVE_ONLY=chats`.
    let only = std::env::var("KG_LIVE_ONLY").ok();
    let wanted = |name: &str| only.as_ref().is_none_or(|only| only == name);
    let queue = Mutex::new(scenarios.into_iter().filter(|(name, _)| wanted(name)));
    let failed = Mutex::new(Vec::new());
    let run = || {
        loop {
            let Some((name, scenario)) = queue.lock().unwrap().next() else {
                return;
            };
            let base = format!("live-{name}-{}", std::process::id());
            let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join(base);
            std::fs::create_dir_all(&base).unwrap();
            let result = std::panic::catch_unwind(|| scenario(&base));
            std::fs::remove_dir_all(&base).unwrap();
            if result.is_err() {
                failed.lock().unwrap().push(name);
            }
        }
    };
    // Кожен сценарій має своє ядро, каталог і сокет, але й сховище на гігабайт: усі разом чекали б
    // на диск, а не на ядро.
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(run);
        }
    });
    let failed = failed.into_inner().unwrap();
    assert!(failed.is_empty(), "{failed:?}");
}

/// Сховище з паролем-примусом і без резервного профілю.
fn vault_with_duress(base: &Path) {
    {
        let host = LinuxHost::without_chip(DataDir::open_in(&base.join("data")).unwrap());
        let arena = Arena::new(ARENA_CAPACITY).unwrap();
        let mut vault = Vault::new(host, arena.clone());
        let new = |text| NewPassword::new(&arena, text, PepperKind::None).unwrap();
        let params = Argon2Params::new(MIN_M_KIB, 2, 1).unwrap();
        let first = new(PASSWORD);
        let mut open = vault.create(&first, params, 1, false, &mut |_| ()).unwrap();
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

/// Минуле стирання не вдалось, і екран про це каже. Після примусу — вже ні: напис видав би його.
fn leftover(base: &Path) {
    let begin = Instant::now();
    vault_with_duress(base);
    let mut command = command(base);
    // Так старий образ каже новому. Зайві змінні прибрав би перезапуск, а з ними й цю.
    command
        .env_remove("OPENSSL_CONF")
        .env_remove("LD_PRELOAD")
        .env("KG_LEFTOVER", "store");
    let core = Core::start_as(base, command);
    let mut screen = core.ui();
    screen.expect("locked");
    screen.expect("left");
    screen.say("unlock duress password");
    let mut setup = core.ui();
    setup.expect("setup");
    // Якби про залишок сказали, рядок стояв би перед відмовою.
    setup.say("create 1 short");
    setup.expect("refused");
    assert_eq!(files(base), [".lock"], "duress left files");
    println!(
        "{:>7.2?}  an old leftover is not told after duress",
        begin.elapsed()
    );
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
    assert!(screen.expect("locked").ends_with(" dead"));
    screen.say(&format!("unlock {PASSWORD}"));
    // Поруч із заголовком немає лічильника спроб — це теж затримка.
    let answer = screen.expect("refused");
    assert!(answer.starts_with("Damaged "), "{answer}");
    // Заголовок повернули, поки екран був відкритий: стирати без пароля вже не можна.
    let header = base.join("data/kilogram/header");
    std::fs::write(&header, [2; HEADER_LEN]).unwrap();
    screen.say("start-over");
    let mut screen = core.ui();
    assert!(!screen.expect("locked").ends_with(" dead"));
    assert!(
        header.exists(),
        "a live vault was erased without a password"
    );
    std::fs::write(&header, "short").unwrap();
    drop((screen, core));
    let core = Core::start(base);
    let mut screen = core.ui();
    assert!(screen.expect("locked").ends_with(" dead"));
    screen.say("start-over");
    core.ui().expect("setup");
    screen.assert_dead();
    assert_eq!(files(base), [".lock"], "a dead vault left files");
    println!(
        "{:>7.2?}  a damaged vault says so and can be thrown away",
        begin.elapsed()
    );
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
    // Слова «знімаю» без камери, що знімає, нічого не варті.
    while alive(session.pid) {
        assert!(quiet.elapsed() < Duration::from_secs(6), "held by words");
        let _ = writeln!(session.to, "filming");
        std::thread::sleep(Duration::from_millis(300));
    }
    let took = quiet.elapsed();
    let screen = locked();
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

/// Проба — лише до блокування, а лишене діє й після нього, і раніше за екран. Тексту дизайну в
/// заблокованому ядрі теж немає: він каже, чий це профіль.
fn keeps_a_design(core: &Core, mut session: Stub) -> Stub {
    session.say(&format!("try {}", long_note()));
    assert!(session.expect("design").starts_with("Trial "));
    let screen = lock_online(core, session);
    core.assert_clean("a trial of a design");
    let mut session = unlock(core, screen, 0);
    session.expect("note");
    // Проби вже немає: лишати нічого.
    session.say("keep");
    session.say("try first");
    assert_eq!(session.expect("design"), "Trial first");
    let asked = Instant::now();
    session.say("previous");
    assert_eq!(session.expect("design"), "Kept ");
    // Інакше це міг бути й кінець самої проби.
    assert!(asked.elapsed() < Duration::from_secs(8));
    session.say("try first");
    assert_eq!(session.expect("design"), "Trial first");
    session.say("keep");
    assert_eq!(session.expect("design"), "Kept first");
    let mut screen = lock_online(core, session);
    screen.say(&format!("unlock {PASSWORD}"));
    let mut session = core.ui();
    assert_eq!(session.expect("design"), "Kept first");
    session.expect("session");
    session.expect("note");
    session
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
    assert_eq!(
        (second.status.code(), &second.stderr[..]),
        (Some(0), &b""[..])
    );
    session.say("note still the same window");
    assert_eq!(session.expect("note"), "still the same window");
    session.say(&format!("note {}", long_note()));
    assert_eq!(session.expect("note"), long_note());
    done("the second core only asks the first one to show itself");

    let mut screen = lock_online(&core, session);
    // Живе сховище без пароля не стерти.
    screen.say("start-over");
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

    session.say("theme dark");
    assert_eq!(session.expect("theme"), "Dark");
    let mut screen = lock_online(&core, session);
    screen.say(&format!("unlock {PASSWORD}"));
    let mut session = core.ui();
    // Тема — раніше за екран: інакше темне вікно спершу блимнуло б світлим.
    assert_eq!(session.expect("theme"), "Dark");
    session.expect("session");
    session.expect("note");
    done("the chosen theme outlives the lock");

    let mut session = keeps_a_design(&core, session);
    done("a kept design outlives the lock, a trial does not");

    kill(session.pid, rustix::process::Signal::KILL);
    let mut screen = core.ui();
    screen.expect("locked");
    core.assert_clean("UI killed");
    done("a killed UI locks the profile");

    // Вікно впало з вибраним дизайном — отже, наступне починає зі стандартного.
    screen.say(&format!("unlock {PASSWORD}"));
    session = core.ui();
    assert_eq!(session.expect("design"), "Paused first");
    // І так — доки людина не вирішить, хоч би скільки разів профіль блокували.
    let mut screen = lock_online(&core, session);
    screen.say(&format!("unlock {PASSWORD}"));
    session = core.ui();
    assert_eq!(session.expect("design"), "Paused first");
    session.expect("session");
    session.expect("note");
    session.say("standard");
    assert_eq!(session.expect("design"), "Kept ");
    let mut screen = lock_online(&core, session);
    done("a design the window fell with waits for a decision");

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
    session.expect("note");
    session.say("use first");
    assert_eq!(session.expect("design"), "Kept first");
    kill(session.pid, rustix::process::Signal::KILL);
    let mut screen = core.ui();
    screen.expect("locked");
    screen.say(&format!("unlock {PASSWORD}"));
    let mut session = core.ui();
    assert_eq!(session.expect("design"), "Paused first");
    session.expect("session");
    done("a new core image remembers the design the window fell with");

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

/// Вхід на тестовому датацентрі Telegram і 48 годин заблокованого ядра за півтори хвилини
/// (`KG_DEV_HASTE`). Потрібна збірка з `api_id`: `scripts/live-login.py`.
/// Справжні сервери — лише для входу за QR-кодом: його сканує людина.
fn on_test_dc() -> bool {
    std::env::var("KG_LIVE_LOGIN").is_ok_and(|how| how != "qr")
}

/// Ядро, у якому 48 годин — півтори хвилини, і його екран блокування.
fn start_hasty(base: &Path) -> (Core, Stub) {
    let mut command = command(base);
    command.env("KG_DEV_HASTE", "1");
    if on_test_dc() {
        command.env("KG_DEV_TEST_DC", "1");
    }
    let core = Core::start_as(base, command);
    let mut screen = core.ui();
    screen.expect("locked");
    (core, screen)
}

fn open(core: &Core, screen: Stub) -> Stub {
    let mut session = unlock(core, screen, 0);
    // Хвилини автоблокування тут — секунди.
    session.say("set 60");
    session
}

/// Після збою: сесія на сервері не мусить лишитись. Паніка — вийти не вдалось.
fn leave(base: &Path) {
    let (core, screen) = start_hasty(base);
    let mut session = open(&core, screen);
    // Входу немає в профілі — але сервер міг його вже прийняти.
    session.wait_for(&["account"], LIMIT);
    log_out(&mut session);
    println!("З акаунта вийшли.");
}

fn log_out(session: &mut Stub) {
    session.wait_online();
    session.say("log-out");
    session.wait_for(&["login phone"], LIMIT);
}

fn network(base: &Path) {
    let begin = Instant::now();
    let done = |what: &str| println!("{:>7.2?}  {what}", begin.elapsed());
    vault_with_duress(base);
    let (mut core, screen) = start_hasty(base);
    let mut session = open(&core, screen);
    if on_test_dc() {
        log_in(&mut session);
    } else {
        log_in_by_qr(&mut session);
    }
    session.wait_online();
    done("logged in");

    // Запасний ключ ядро бере вже після входу; заблоковане без нього жило б на самому робочому.
    session.say("active");
    std::thread::sleep(Duration::from_secs(10));

    let screen = lock_online(&core, session);
    let key = permanent_key(base);
    let assert_forgotten = |core: &Core, what: &str| {
        assert!(!core.memory(CONTROL).is_empty(), "the search sees nothing");
        for part in key.chunks(32) {
            let hits = core.memory_of(part);
            assert!(hits.is_empty(), "{what}: the key is in memory: {hits:?}");
        }
    };
    assert_forgotten(&core, "online lock");
    let first = connection(core.pid()).expect("the locked core is offline");
    done("the locked core is online and has no permanent key");

    let limit = Instant::now() + Duration::from_secs(60);
    while connection(core.pid()).is_none_or(|port| port == first) {
        assert!(Instant::now() < limit, "the spare key was not used");
        std::thread::sleep(Duration::from_millis(200));
    }
    std::thread::sleep(Duration::from_secs(5));
    assert!(connection(core.pid()).is_some(), "the spare key is refused");
    done("the spare key took over without the permanent one");

    let mut session = open(&core, screen);
    session.wait_for(&["account"], LIMIT);
    session.wait_online();
    done("unlocking keeps the account");

    session.say("bye");
    session.assert_dead();
    std::thread::sleep(Duration::from_secs(1));
    assert!(
        connection(core.pid()).is_some(),
        "closing the window went offline"
    );
    assert_forgotten(&core, "closed window");
    let again = command(base).output().unwrap();
    assert_eq!(again.status.code(), Some(0));
    let mut screen = core.ui();
    screen.expect("locked");
    done("a closed window leaves the core online, another start brings it back");

    screen.say("bye");
    screen.assert_dead();
    let limit = Instant::now() + Duration::from_secs(150);
    while core.process.try_wait().unwrap().is_none() {
        assert!(Instant::now() < limit, "the core outlived its keys");
        std::thread::sleep(Duration::from_millis(200));
    }
    assert_eq!(core.wait_exit(), Some(0));
    done("without a window the core leaves when its keys expire");

    let (core, screen) = start_hasty(base);
    let mut session = open(&core, screen);
    session.wait_for(&["account"], LIMIT);
    log_out(&mut session);
    let mut session = open(&core, lock(&core, session));
    let next = session.wait_for(&["login phone", "account"], LIMIT);
    assert_eq!(next, "login phone");
    done("logging out erases the account");
}

/// Код малюється в терміналі: відсканувати його офіційним застосунком другого акаунта. Імені
/// акаунта сценарій не друкує: вивід часто копіюють.
fn log_in_by_qr(session: &mut Stub) {
    session.wait_for(&["login phone"], LIMIT);
    session.say("qr");
    let limit = Instant::now() + Duration::from_secs(300);
    loop {
        assert!(Instant::now() < limit, "no one scanned the code");
        let words = ["login qr", "login password", "login-refused", "account"];
        let step = session.wait_for(&words, Duration::from_secs(120));
        // Код живе пів хвилини, а бездіяльність блокує за хвилину.
        session.say("active");
        match step.split(' ').collect::<Vec<_>>()[..] {
            ["login", "qr", side, hex] => {
                println!("{}", drawn(side.parse().unwrap(), hex));
                println!("Telegram → Налаштування → Пристрої → під'єднати пристрій");
            }
            // Після невдалого пароля крок лишається тим самим, і ядро про нього не нагадує.
            ["login", "password", ..] | ["login-refused", "Password", ..] => {
                if step.starts_with("login-refused") {
                    println!("Telegram не прийняв пароля.");
                }
                let typed = hidden_line(session);
                session.say(&format!("cloud-password {typed}"));
            }
            ["account", ..] => return,
            _ => panic!("{step}"),
        }
    }
}

/// QR-код половинками рядка, чорним по білому за будь-якої теми термінала, з полями.
fn drawn(side: usize, hex: &str) -> String {
    const MARGIN: usize = 3;
    let byte = |at: usize| u8::from_str_radix(&hex[at * 2..at * 2 + 2], 16).unwrap();
    let dark = |x: usize, y: usize| {
        let inside = |v: usize| v.checked_sub(MARGIN).filter(|v| *v < side);
        let (Some(x), Some(y)) = (inside(x), inside(y)) else {
            return false;
        };
        let bit = y * side + x;
        byte(bit / 8) >> (7 - bit % 8) & 1 == 1
    };
    let color = |dark| if dark { 16 } else { 231 };
    let mut out = String::new();
    for y in (0..side + 2 * MARGIN).step_by(2) {
        for x in 0..side + 2 * MARGIN {
            let (top, bottom) = (color(dark(x, y)), color(dark(x, y + 1)));
            out += &format!("\x1b[38;5;{top}m\x1b[48;5;{bottom}m▀");
        }
        out += "\x1b[0m\n";
    }
    out
}

/// Пароль другого акаунта, якщо він є: з термінала й без відлуння. Поки людина вводить, сесія
/// мусить жити, а бездіяльність тут блокує за хвилину.
fn hidden_line(session: &mut Stub) -> String {
    let echo = |on: &str| Command::new("stty").arg(on).status().unwrap();
    println!("Хмарний пароль другого акаунта (не видно, що вводите):");
    echo("-echo");
    let (typed, input) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let read = std::io::stdin().read_line(&mut line);
        let _ = typed.send(read.map(|_| line));
    });
    let line = loop {
        match input.recv_timeout(Duration::from_secs(10)) {
            Ok(line) => break line,
            Err(_) => session.say("active"),
        }
    };
    echo("echo");
    line.unwrap().trim_end_matches('\n').to_owned()
}

/// Тестові номери — `99966XYYYY`, код — `X` п'ять разів. Які з них зареєстровано, знає лише
/// сервер, тож пробуємо кілька. 22/12/2026 сервер відхиляв код кожного (`AUDIT.md` D63).
fn log_in(session: &mut Stub) {
    session.wait_for(&["login phone"], LIMIT);
    let seed = std::process::id();
    for attempt in 0..12 {
        let dc = 1 + (seed + attempt) % 3;
        let phone = format!("99966{dc}{:04}", (seed / 7 + attempt * 611) % 10_000);
        session.say(&format!("phone {phone}"));
        let step = session.wait_for(&["login code", "login-refused"], LIMIT);
        println!("         {phone}: {step}");
        session.say("active");
        if step.starts_with("login-refused") {
            continue;
        }
        session.say(&format!("code {}", dc.to_string().repeat(5)));
        let words = ["account", "login-refused", "login password"];
        let step = session.wait_for(&words, LIMIT);
        if step.starts_with("account") {
            return;
        }
        println!("         {phone}: {step}");
        if !step.starts_with("login-refused NoAccount") {
            session.say("back");
            session.wait_for(&["login phone"], LIMIT);
        }
    }
    panic!("no test account");
}

/// Постійний ключ — з копії сховища: саме його шукати в пам'яті заблокованого ядра.
fn permanent_key(base: &Path) -> Vec<u8> {
    let copy = base.join("copy/data/kilogram");
    std::fs::create_dir_all(&copy).unwrap();
    for name in files(base) {
        std::fs::copy(base.join("data/kilogram").join(&name), copy.join(&name)).unwrap();
    }
    let host = LinuxHost::without_chip(DataDir::open_in(&base.join("copy/data")).unwrap());
    let arena = Arena::new(ARENA_CAPACITY).unwrap();
    let mut vault = Vault::new(host, arena.clone());
    let checked = vault.check(&Password::new(&arena, PASSWORD).unwrap());
    let mut profile = vault.open(checked.unwrap()).unwrap().profile.unwrap();
    let ns = profile.accounts().spaces().unwrap()[0];
    let (db, keys) = profile.parts().unwrap();
    let key = db.namespace(ns, &keys).unwrap().get(b"kg/auth-key");
    let key = key.unwrap().unwrap().value().to_vec();
    assert_eq!(key.len(), 256);
    std::fs::remove_dir_all(base.join("copy")).unwrap();
    key
}

/// Місцевий порт з'єднання процесу з Telegram.
fn connection(pid: u32) -> Option<String> {
    let sockets: Vec<String> = std::fs::read_dir(format!("/proc/{pid}/fd"))
        .ok()?
        .filter_map(|fd| std::fs::read_link(fd.ok()?.path()).ok())
        .filter_map(|to| Some(to.to_str()?.strip_prefix("socket:[")?.replace(']', "")))
        .collect();
    ["tcp", "tcp6"].iter().find_map(|table| {
        let table = std::fs::read_to_string(format!("/proc/{pid}/net/{table}")).ok()?;
        table.lines().skip(1).find_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            // 01 — з'єднання встановлено; 01BB — порт 443.
            let ours = fields[3] == "01"
                && fields[2].ends_with(":01BB")
                && sockets.iter().any(|inode| inode == fields[9]);
            ours.then(|| fields[1].to_owned())
        })
    })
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
