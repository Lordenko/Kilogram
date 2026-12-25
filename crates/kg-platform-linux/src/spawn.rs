//! Запуск дочірнього процесу ядра — UI, а згодом рушія дзвінків і хоста плагінів
//! (`ARCHITECTURE.md` §2, §1.5; інваріант 17).
//!
//! Що отримує дочірній процес:
//! - лише змінні середовища, які передав викликач (для UI — [`ui_environment`]), і `KG_IPC_FD`;
//! - лише stdin/stdout/stderr, свій кінець [`crate::ipc_pair`] і те, що віддано поіменно
//!   ([`ChildCommand::give`]): решта дескрипторів ядра — `CLOEXEC` ще до `execve`, навіть ті, які
//!   бібліотеки відкрили без нього;
//! - `PR_SET_PDEATHSIG(SIGKILL)`: UI не переживає ядро. Прапорець переживає `execve`
//!   (крім setuid-бінарників), тож ставить його ядро між `fork` і `execve`, а не runner;
//! - пісочницю Landlock, якщо її задано ([`Sandbox`]).
//!
//! `PR_SET_PDEATHSIG` прив'язаний не до процесу, а до *потоку*, що створив дочірній: потік
//! завершився — дочірній отримує сигнал, хоч ядро й живе. Тому запуск — лише з головного
//! потоку, що живе до кінця процесу ([`SpawnError::NotMainThread`]).

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::io;
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd, RawFd};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::PathBuf;
use std::process::{self, Command, ExitStatus, Stdio};

use rustix::io::Errno;
use rustix::process::{
    Pid, PidfdFlags, Signal, WaitId, WaitIdOptions, getpid, getppid, pidfd_open, pidfd_send_signal,
    set_parent_process_death_signal, waitid,
};

use seccompiler::sock_filter;

use crate::sandbox::Sandbox;

/// Змінна, з якої дочірній процес дізнається номер свого дескриптора IPC.
pub const IPC_FD_ENV: &str = "KG_IPC_FD";

/// Скільки дескрипторів дістає дочірній: канал і чотири кільця рушія дзвінків.
const KEPT_MAX: usize = 5;

/// Канал UI-процесу до тримача вікна ([`crate::hold_window`]): так його шукає сама libwayland.
pub const WAYLAND_FD_ENV: &str = "WAYLAND_SOCKET";

/// Змінні, які UI-процес отримує з середовища ядра як є. Решти UI не бачить: ні адреси композитора
/// (з ним говорить тримач вікна, `AUDIT.md` S200), ні `LD_*`, ні
/// `PATH` (бінарники запускаються за абсолютним шляхом, інваріант 12), ні `XDG_DATA_DIRS` з
/// `XDG_CONFIG_DIRS` (без них бібліотеки беруть системні каталоги), ні `DISPLAY` (лише
/// нативний Wayland, без XWayland), ні змінних методу вводу на D-Bus — fcitx5 приходить через
/// протокол Wayland `text-input`.
pub const UI_ENV_ALLOWED: &[&str] = &[
    "XDG_RUNTIME_DIR",
    "XDG_SESSION_TYPE",
    "XDG_CURRENT_DESKTOP",
    "HOME",
    "LANG",
    "LANGUAGE",
    "LC_ALL",
    "LC_CTYPE",
    "LC_MESSAGES",
    "LC_NUMERIC",
    "LC_TIME",
    "LC_COLLATE",
    "LC_MONETARY",
    "TZ",
    "XCURSOR_THEME",
    "XCURSOR_SIZE",
];

/// Середовище UI-процесу з середовища ядра (рішення власника 10/12/2026 про AT-SPI).
///
/// - Без зчитувача екрана — `NO_AT_BRIDGE=1` і мертва адреса сесійної шини: міст AT-SPI
///   віддавав би текст екрана будь-якому процесу на шині. Самого відсутнього
///   `DBUS_SESSION_BUS_ADDRESS` мало: GLib тоді бере `$XDG_RUNTIME_DIR/bus`.
/// - Зі зчитувачем (опція з попередженням) — справжня адреса шини, якщо вона є, і без
///   `NO_AT_BRIDGE`.
///
/// `GDK_BACKEND=wayland` — завжди: GTK не відкотиться на XWayland. Каталоги налаштувань і даних
/// користувача — неіснуючі: звідти завантажувач Vulkan бере неявні шари, тобто чужий код у
/// процесі, що показує чати, а писати туди може будь-яка програма користувача (інваріант 12).
pub fn ui_environment(
    vars: impl IntoIterator<Item = (OsString, OsString)>,
    screen_reader: bool,
) -> Vec<(OsString, OsString)> {
    let mut env: Vec<(OsString, OsString)> = Vec::new();
    for (key, value) in vars {
        let keep = UI_ENV_ALLOWED.iter().any(|k| OsStr::new(k) == key)
            || (screen_reader && key == "DBUS_SESSION_BUS_ADDRESS");
        if keep {
            env.push((key, value));
        }
    }
    env.push(("GDK_BACKEND".into(), "wayland".into()));
    for dir in ["XDG_CONFIG_HOME", "XDG_DATA_HOME"] {
        env.push((dir.into(), "/nonexistent".into()));
    }
    if !screen_reader {
        env.push(("NO_AT_BRIDGE".into(), "1".into()));
        env.push(("DBUS_SESSION_BUS_ADDRESS".into(), "disabled:".into()));
    }
    env
}

/// Куди дочірній процес пише stdout і stderr. stdin — завжди `/dev/null`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Output {
    /// `/dev/null`: логи бібліотек у релізі вимкнені (інваріант 8).
    #[default]
    Null,
    /// Успадкувати від ядра — лише режим розробки.
    Inherit,
}

/// Чому дочірній процес не запущено.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SpawnError {
    /// Виклик не з головного потоку: `PR_SET_PDEATHSIG` убив би дочірній разом із потоком.
    NotMainThread,
    /// Шлях до програми відносний: пошук за `PATH` дав би підмінити бінарник (інваріант 12).
    RelativeProgram,
    /// Дескриптор для дочірнього — 0, 1 чи 2: його перекрили б stdin, stdout чи stderr.
    IpcFdIsStdio,
    /// Віддано забагато дескрипторів: помилка викликача.
    TooManyFds,
    /// Програма з setuid, setgid чи file capabilities: `execve` такої скидає
    /// `PR_SET_PDEATHSIG`, а сигнал від ядра їй може не дійти — UI пережив би ядро
    /// (`AUDIT.md` P7).
    PrivilegedProgram,
    /// Фільтр syscalls не склався: помилка в його таблицях.
    NoFilter,
    /// Помилка ОС; код `errno`. `ESRCH` — ядро-батько змінилось до `execve`.
    Os(i32),
}

impl fmt::Display for SpawnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotMainThread => f.write_str("child processes start only from the main thread"),
            Self::RelativeProgram => f.write_str("child program path is not absolute"),
            Self::IpcFdIsStdio => f.write_str("child descriptor collides with stdio"),
            Self::TooManyFds => f.write_str("too many descriptors for the child"),
            Self::PrivilegedProgram => {
                f.write_str("child program is setuid, setgid or has file capabilities")
            }
            Self::NoFilter => f.write_str("the syscall filter is broken"),
            Self::Os(code) => write!(f, "cannot start the child process (errno {code})"),
        }
    }
}

impl std::error::Error for SpawnError {}

impl From<io::Error> for SpawnError {
    fn from(e: io::Error) -> Self {
        Self::Os(e.raw_os_error().unwrap_or(0))
    }
}

impl From<Errno> for SpawnError {
    fn from(e: Errno) -> Self {
        Self::Os(crate::os_code(e))
    }
}

/// Що й як запустити. `Debug` — ручний, без шляху, аргументів і значень середовища: у них
/// ім'я користувача й адреса шини (інваріант 8).
pub struct ChildCommand {
    program: PathBuf,
    args: Vec<OsString>,
    env: Vec<(OsString, OsString)>,
    given: Vec<(&'static str, OwnedFd)>,
    output: Output,
    pipes: Option<(OwnedFd, OwnedFd)>,
    sandbox: Option<Sandbox>,
    limits: Option<Limits>,
    filter: Option<&'static [sock_filter]>,
}

/// Межі процесу, який розбирає чуже.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Limits {
    /// Адресного простору, байтів.
    pub(crate) memory: u64,
    /// Часу процесора, секунд.
    pub(crate) cpu: u64,
}

impl fmt::Debug for ChildCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChildCommand")
            .field("args", &self.args.len())
            .field("env", &self.env.len())
            .field("output", &self.output)
            .finish_non_exhaustive()
    }
}

impl ChildCommand {
    /// Програма за абсолютним шляхом; без змінних середовища, поки їх не задано [`Self::env`].
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            env: Vec::new(),
            given: Vec::new(),
            output: Output::Null,
            pipes: None,
            sandbox: None,
            limits: None,
            filter: None,
        }
    }

    /// Додає аргумент.
    #[must_use]
    pub fn arg(mut self, arg: impl Into<OsString>) -> Self {
        self.args.push(arg.into());
        self
    }

    /// Повне середовище дочірнього процесу, крім `KG_IPC_FD`; для UI — [`ui_environment`].
    #[must_use]
    pub fn env(mut self, env: Vec<(OsString, OsString)>) -> Self {
        self.env = env;
        self
    }

    /// Віддає дочірньому ще один дескриптор; номер він прочитає зі змінної `name`. Копія ядра
    /// закривається після запуску.
    #[must_use]
    pub fn give(mut self, name: &'static str, fd: OwnedFd) -> Self {
        self.given.push((name, fd));
        self
    }

    /// Куди йдуть stdout і stderr.
    #[must_use]
    pub fn output(mut self, output: Output) -> Self {
        self.output = output;
        self
    }

    /// Звідки процес читає і куди пише: для програм, які знають лише stdin і stdout. Помилок однаково
    /// не чути. Копії ядра закриваються після запуску.
    #[must_use]
    pub fn pipes(mut self, stdin: OwnedFd, stdout: OwnedFd) -> Self {
        self.pipes = Some((stdin, stdout));
        self
    }

    /// Межі й фільтр syscalls, що діють ще до `execve`.
    #[must_use]
    pub(crate) fn confine(mut self, limits: Limits, filter: &'static [sock_filter]) -> Self {
        self.limits = Some(limits);
        self.filter = Some(filter);
        self
    }

    /// Обмеження, що діють ще до `execve`.
    #[must_use]
    pub fn sandbox(mut self, sandbox: Sandbox) -> Self {
        self.sandbox = Some(sandbox);
        self
    }

    /// Запускає процес, віддаючи йому `ipc` — дочірній кінець [`crate::ipc_pair`]. Копія ядра
    /// закривається одразу після запуску: інакше ядро не побачило б EOF, коли дочірній гине.
    ///
    /// Номер дескриптора в дочірньому той самий, що в ядрі, і приходить у `KG_IPC_FD`. Його не
    /// переносять `dup2` на фіксований номер: на тому номері між `fork` і `execve` може
    /// лежати службовий pipe `std::process`, яким він повідомляє про збій `execve`.
    pub fn spawn(mut self, ipc: OwnedFd) -> Result<Child, SpawnError> {
        self.given.insert(0, (IPC_FD_ENV, ipc));
        self.launch()
    }

    /// Запускає програму, яка про канал до ядра нічого не знає.
    pub fn launch(self) -> Result<Child, SpawnError> {
        if rustix::thread::gettid() != getpid() {
            return Err(SpawnError::NotMainThread);
        }
        if !self.program.is_absolute() {
            return Err(SpawnError::RelativeProgram);
        }
        if privileged(&self.program)? {
            return Err(SpawnError::PrivilegedProgram);
        }
        // Масив, а не `Vec`: замикання нижче сміє захопити лише `Copy`.
        let mut kept = [None; KEPT_MAX];
        let mut numbers = Vec::new();
        for (at, (name, fd)) in self.given.iter().enumerate() {
            let number = fd.as_raw_fd();
            if number <= 2 {
                return Err(SpawnError::IpcFdIsStdio);
            }
            *kept.get_mut(at).ok_or(SpawnError::TooManyFds)? = Some(number);
            numbers.push((*name, number.to_string()));
        }
        let parent = getpid();
        let ruleset = self.sandbox.as_ref().and_then(Sandbox::as_raw);

        let mut cmd = Command::new(&self.program);
        cmd.args(&self.args)
            .env_clear()
            .envs(self.env.iter().map(|(k, v)| (k, v)))
            .envs(numbers)
            .stdin(Stdio::null());
        match self.output {
            Output::Null => cmd.stdout(Stdio::null()).stderr(Stdio::null()),
            Output::Inherit => cmd.stdout(Stdio::inherit()).stderr(Stdio::inherit()),
        };
        if let Some((stdin, stdout)) = self.pipes {
            cmd.stdin(stdin).stdout(stdout);
        }
        let (limits, filter) = (self.limits, self.filter);
        // SAFETY: замикання виконується в дочірньому процесі між `fork` і `execve`, де в
        // багатопотоковому батьку дозволені лише async-signal-safe виклики. Тут лише прямі
        // syscalls (`rustix` на linux_raw, `fcntl`, `close_range`, `prctl`, Landlock) і `io::Error`
        // з коду `errno` — без алокацій, блокувань і доступу до стану інших потоків. Захоплене —
        // лише `Copy`: pid батька, номери дескрипторів і номер набору Landlock — усі вони відкриті
        // до кінця функції (`self`), — межі й фільтр, що живе, доки живе ядро.
        unsafe {
            cmd.pre_exec(move || {
                child_setup(parent, kept)?;
                ruleset.map_or(Ok(()), crate::sandbox::enter)?;
                // Після Landlock: він відкриває власний `/proc`, а дескриптори батька тут іще
                // відкриті, і їх більше, ніж дозволено дочірньому.
                limits.map_or(Ok(()), limit)?;
                // Останнім: Landlock і межі фільтр уже не пропустив би.
                filter.map_or(Ok(()), install)
            });
        }
        let inner = cmd.spawn()?;
        // Копії дочірнього: доки відкриті в нас, він не побачив би кінця входу, а ми — його кінця.
        drop((cmd, self.given));

        // pid не перевикористається, поки процес не зібрано `wait`: pidfd вказує саме на нього.
        // Припущення: ядро не ставить `SIGCHLD` у `SIG_IGN` чи `SA_NOCLDWAIT` і не кличе
        // `waitpid(-1)` — інакше дочірній зібрали б без нас (правило 8 зони).
        let pid = Pid::from_child(&inner);
        match pidfd_open(pid, PidfdFlags::empty()) {
            Ok(pidfd) => Ok(Child {
                inner: Inner::Ours(inner),
                pidfd,
                reaped: false,
            }),
            Err(e) => {
                let mut inner = inner;
                let _ = inner.kill();
                let _ = inner.wait();
                Err(e.into())
            }
        }
    }
}

/// Збирає процес, який завершився; `None` — ще живий.
fn reap(pidfd: &OwnedFd, options: WaitIdOptions) -> io::Result<Option<ExitStatus>> {
    let Some(ended) = waitid(WaitId::PidFd(pidfd.as_fd()), options)? else {
        return Ok(None);
    };
    // Статус у тому вигляді, який дає `wait`: код — у старшому байті, сигнал — у молодшому.
    let code = ended.exit_status().map(|code| (code & 0xff) << 8);
    let raw = code.or(ended.terminating_signal()).unwrap_or_default();
    Ok(Some(ExitStatus::from_raw(raw)))
}

/// Чи дає `execve` цієї програми нові права. Перевірка до `fork`, за шляхом, як і сам
/// `execve`; від підміни файла між перевіркою й запуском захищає інваріант 12, а не вона.
fn privileged(program: &std::path::Path) -> Result<bool, SpawnError> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::metadata(program)?;
    if meta.mode() & 0o6000 != 0 {
        return Ok(true);
    }
    match rustix::fs::getxattr_query(program, "security.capability") {
        Ok(_) => Ok(true),
        Err(Errno::NODATA | Errno::NOTSUP) => Ok(false),
        Err(e) => Err(e.into()),
    }
}

/// Дочірній бік: між `fork` і `execve`. Лише async-signal-safe виклики (див. `spawn`).
fn child_setup(parent: Pid, kept: [Option<RawFd>; KEPT_MAX]) -> io::Result<()> {
    set_parent_process_death_signal(Some(Signal::KILL))?;
    // Ядро чекає на сигнали через signalfd, тобто тримає їх заблокованими, а маска переживає
    // `execve`: UI не реагував би на SIGTERM.
    clear_signal_mask()?;
    // Батько міг загинути до `prctl`: тоді сигналу вже не буде, а новий батько — init чи
    // subreaper. Перевірка після `prctl` закриває цю гонку.
    if getppid() != Some(parent) {
        return Err(io::Error::from_raw_os_error(libc::ESRCH));
    }
    cloexec_range(3, u32::MAX)?;
    for fd in kept.into_iter().flatten() {
        // SAFETY: `fcntl(F_SETFD)` на номері, який батько тримав відкритим під час `fork`, тож у
        // дочірньому він відкритий; виклик лише міняє прапорці дескриптора й пам'яті не чіпає.
        if unsafe { libc::fcntl(fd, libc::F_SETFD, 0) } == -1 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

/// Межі дочірнього: між `fork` і `execve`.
fn limit(limits: Limits) -> io::Result<()> {
    for (what, most) in [
        (libc::RLIMIT_AS, limits.memory),
        (libc::RLIMIT_CPU, limits.cpu),
        // Бібліотеки відкриває по одній, а своїх у нього — лише вхід і вихід.
        (libc::RLIMIT_NOFILE, 16),
        // Файлів не пише ніяких; на канали це не поширюється.
        (libc::RLIMIT_FSIZE, 0),
        // Дамп пам'яті — той самий вміст, але на диску.
        (libc::RLIMIT_CORE, crate::harden::no_core()),
    ] {
        let limit = libc::rlimit {
            rlim_cur: most,
            rlim_max: most,
        };
        // SAFETY: `limit` живе протягом виклику, який лише читає його. Async-signal-safe.
        if unsafe { libc::setrlimit(what, &raw const limit) } == -1 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

/// Ставить фільтр syscalls на себе: між `fork` і `execve`. Своє, а не `seccompiler::apply_filter`:
/// там помилка — чужий тип, і чи не алокує він, довелося б перевіряти з кожною версією.
fn install(filter: &'static [sock_filter]) -> io::Result<()> {
    let program = libc::sock_fprog {
        len: u16::try_from(filter.len()).unwrap_or(0),
        filter: filter.as_ptr().cast::<libc::sock_filter>().cast_mut(),
    };
    // SAFETY: прапорець процесу, пам'яті виклик не чіпає. Landlock міг його й не поставити.
    if unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) } == -1 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `program` вказує на незмінні інструкції зі `static`, кількість — саме їхня, а
    // `sock_filter` seccompiler і libc — та сама структура ядра ОС (`repr(C)`, 8 байтів). Виклик лише
    // читає їх і звужує права цього процесу.
    let done = unsafe {
        libc::syscall(
            libc::SYS_seccomp,
            libc::SECCOMP_SET_MODE_FILTER,
            0 as libc::c_uint,
            std::ptr::from_ref(&program),
        )
    };
    if done == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

const _: () = assert!(size_of::<sock_filter>() == size_of::<libc::sock_filter>());

fn clear_signal_mask() -> io::Result<()> {
    let mut empty = MaybeUninit::<libc::sigset_t>::uninit();
    // SAFETY: вказівник на місце під `sigset_t`; функція його ініціалізує. Async-signal-safe.
    unsafe { libc::sigemptyset(empty.as_mut_ptr()) };
    // SAFETY: набір ініціалізовано рядком вище; старої маски не просимо. Async-signal-safe.
    if unsafe { libc::sigprocmask(libc::SIG_SETMASK, empty.as_ptr(), std::ptr::null_mut()) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Позначає `CLOEXEC` усі дескриптори в `[first, last]`. Не закриває: службовий pipe
/// `std::process` має дожити до `execve`. Без `CLOSE_RANGE_CLOEXEC` (ядро до 5.11) — помилка,
/// а не тихий запуск із успадкованими дескрипторами.
pub(crate) fn cloexec_range(first: u32, last: u32) -> io::Result<()> {
    let flags = libc::c_int::try_from(libc::CLOSE_RANGE_CLOEXEC)
        .map_err(|_| io::Error::from_raw_os_error(libc::EINVAL))?;
    // SAFETY: `close_range` із `CLOSE_RANGE_CLOEXEC` лише ставить прапорець дескрипторам
    // діапазону й нічого не закриває, тож чужі `OwnedFd` у процесі лишаються дійсними.
    if unsafe { libc::close_range(first, last, flags) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Запущений дочірній процес. Сигнали йдуть через pidfd, а не за pid: pid, який уже зібрано
/// й перевикористано, не вб'є чужого процесу.
///
/// `Drop` убиває процес і збирає його: UI з показаним текстом не повинен пережити свій
/// дескриптор (інваріант 17).
#[derive(Debug)]
pub struct Child {
    inner: Inner,
    pidfd: OwnedFd,
    reaped: bool,
}

/// Хто запустив процес.
#[derive(Debug)]
enum Inner {
    Ours(process::Child),
    /// Попередній образ того самого ядра: pid і батьківство `execve` лишає, а `process::Child` — ні.
    Inherited(Pid),
}

impl Child {
    /// Дочірній, якого запустив попередній образ цього процесу ([`crate::reexec`]).
    ///
    /// # Errors
    /// [`SpawnError::Os`]: такого процесу немає, або він не наш: чужого так не вб'ють.
    pub fn inherit(pid: u32) -> Result<Self, SpawnError> {
        let pid = i32::try_from(pid).ok().and_then(Pid::from_raw);
        let pid = pid.ok_or(SpawnError::Os(libc::ESRCH))?;
        let pidfd = pidfd_open(pid, PidfdFlags::empty())?;
        // `NOWAIT` — лише подивитись: про чужого ядро ОС відповість `ECHILD`.
        let look = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
        waitid(WaitId::PidFd(pidfd.as_fd()), look)?;
        Ok(Self {
            inner: Inner::Inherited(pid),
            pidfd,
            reaped: false,
        })
    }

    /// pidfd процесу: стає читабельним, коли процес завершився, — для `poll` у циклі ядра.
    pub fn pidfd(&self) -> BorrowedFd<'_> {
        self.pidfd.as_fd()
    }

    /// pid процесу — лише для журналу розробника й тестів; сигнали — через [`Self::pidfd`].
    pub fn id(&self) -> u32 {
        match &self.inner {
            Inner::Ours(child) => child.id(),
            Inner::Inherited(pid) => pid.as_raw_nonzero().get().unsigned_abs(),
        }
    }

    /// Чи поставив собі процес фільтр syscalls — на кожному потоці. Каже це ядро ОС, а не сам
    /// процес.
    #[must_use]
    pub fn is_filtered(&self) -> bool {
        let Ok(tasks) = std::fs::read_dir(format!("/proc/{}/task", self.id())) else {
            return false;
        };
        let mut threads = 0_u32;
        for task in tasks {
            let status = task.and_then(|task| std::fs::read_to_string(task.path().join("status")));
            match status {
                Ok(status) if status.lines().any(|line| line == "Seccomp:\t2") => threads += 1,
                // Потік міг завершитись, поки ми читали.
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) if e.raw_os_error() == Some(libc::ESRCH) => {}
                _ => return false,
            }
        }
        threads > 0
    }

    /// `SIGKILL` і збір. Процес, що вже завершився, — не помилка.
    pub fn kill(&mut self) -> io::Result<ExitStatus> {
        self.signal_kill()?;
        self.wait()
    }

    /// `SIGKILL` без очікування: процес у стані D (завислий диск, драйвер GPU) не затримає
    /// стирання ключів (`AUDIT.md` D30). Зібрати — коли [`Self::pidfd`] стане читабельним.
    pub fn signal_kill(&self) -> io::Result<()> {
        match pidfd_send_signal(&self.pidfd, Signal::KILL) {
            Ok(()) | Err(Errno::SRCH) => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    /// Чекає на завершення.
    pub fn wait(&mut self) -> io::Result<ExitStatus> {
        let status = match &mut self.inner {
            Inner::Ours(child) => child.wait()?,
            Inner::Inherited(_) => reap(&self.pidfd, WaitIdOptions::EXITED)?
                .ok_or_else(|| io::Error::from_raw_os_error(libc::ECHILD))?,
        };
        self.reaped = true;
        Ok(status)
    }

    /// Статус, якщо процес уже завершився.
    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        let status = match &mut self.inner {
            Inner::Ours(child) => child.try_wait()?,
            Inner::Inherited(_) if self.reaped => Some(ExitStatus::default()),
            Inner::Inherited(_) => {
                reap(&self.pidfd, WaitIdOptions::EXITED | WaitIdOptions::NOHANG)?
            }
        };
        if status.is_some() {
            self.reaped = true;
        }
        Ok(status)
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        if !self.reaped {
            let _ = self.kill();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(list: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
        list.iter()
            .map(|(k, v)| ((*k).into(), (*v).into()))
            .collect()
    }

    fn get<'a>(env: &'a [(OsString, OsString)], key: &str) -> Option<&'a OsStr> {
        env.iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_os_str())
    }

    #[test]
    fn ui_environment_keeps_only_the_allow_list() {
        let src = vars(&[
            ("WAYLAND_DISPLAY", "wayland-1"),
            ("LANG", "uk_UA.UTF-8"),
            ("LD_PRELOAD", "/tmp/evil.so"),
            ("PATH", "/usr/bin"),
            ("DISPLAY", ":0"),
            ("GTK_IM_MODULE", "fcitx"),
            ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1000/bus"),
            ("KG_IPC_FD", "9"),
            ("XDG_CONFIG_HOME", "/home/user/.config"),
            ("XDG_DATA_DIRS", "/home/user/share"),
        ]);
        let env = ui_environment(src, false);
        assert_eq!(get(&env, "LANG"), Some(OsStr::new("uk_UA.UTF-8")));
        for gone in [
            "LD_PRELOAD",
            "PATH",
            "DISPLAY",
            "WAYLAND_DISPLAY",
            "GTK_IM_MODULE",
            "KG_IPC_FD",
            "XDG_DATA_DIRS",
        ] {
            assert_eq!(get(&env, gone), None, "{gone}");
        }
        for dir in ["XDG_CONFIG_HOME", "XDG_DATA_HOME"] {
            assert_eq!(get(&env, dir), Some(OsStr::new("/nonexistent")), "{dir}");
        }
        assert_eq!(get(&env, "GDK_BACKEND"), Some(OsStr::new("wayland")));
        assert_eq!(get(&env, "NO_AT_BRIDGE"), Some(OsStr::new("1")));
        // Справжня адреса шини не пройшла, а мертва закриває запасний $XDG_RUNTIME_DIR/bus.
        assert_eq!(
            get(&env, "DBUS_SESSION_BUS_ADDRESS"),
            Some(OsStr::new("disabled:"))
        );
        assert_eq!(
            env.iter()
                .filter(|(k, _)| k == "DBUS_SESSION_BUS_ADDRESS")
                .count(),
            1
        );
    }

    #[test]
    fn screen_reader_gets_the_real_bus_and_the_bridge() {
        let src = vars(&[("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1000/bus")]);
        let env = ui_environment(src, true);
        assert_eq!(
            get(&env, "DBUS_SESSION_BUS_ADDRESS"),
            Some(OsStr::new("unix:path=/run/user/1000/bus"))
        );
        assert_eq!(get(&env, "NO_AT_BRIDGE"), None);
    }

    #[test]
    fn debug_hides_paths_and_environment() {
        let cmd = ChildCommand::new("/home/someone/kilogram-ui")
            .arg("--user=someone")
            .env(vars(&[("HOME", "/home/someone")]));
        let shown = format!("{cmd:?}");
        assert!(!shown.contains("someone"), "{shown}");
    }

    #[test]
    fn setuid_binary_is_privileged() {
        // passwd — setuid root і на Arch, і в образі CI (ubuntu-24.04).
        assert!(privileged(std::path::Path::new("/usr/bin/passwd")).unwrap());
    }

    #[test]
    fn regular_binary_is_not_privileged() {
        assert!(!privileged(std::path::Path::new("/bin/sh")).unwrap());
    }

    #[test]
    fn spawn_refuses_off_main_thread() {
        // Тести libtest ідуть не в головному потоці — саме той випадок, від якого захищає
        // перевірка. Решта перевірок запуску — у tests/spawn.rs без libtest.
        let (_core, ui) = crate::ipc_pair().unwrap();
        let err = ChildCommand::new("/bin/true").spawn(ui).unwrap_err();
        assert_eq!(err, SpawnError::NotMainThread);
    }
}
