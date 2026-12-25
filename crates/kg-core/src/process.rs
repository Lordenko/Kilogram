//! Старт і кінець процесу ядра.

use std::ffi::OsString;
use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use kg_ipc::Status;
use kg_platform_linux::hyprland::Workspace;
use kg_platform_linux::{
    Ancestors, DataDir, DataDirError, FULL_SANDBOX_ABI, HardenError, InstallStatus, Signals,
    UI_ENV_ALLOWED, bundle_install_status, harden_process, install_status, is_traced, landlock_abi,
    reexec, send_panic, send_show,
};
use kg_secmem::{Arena, Backing, SecMemError};
use kg_vault::{ARENA_CAPACITY, Leftover, LinuxHost, Vault};

use crate::daemon::{Daemon, End, Ended, Start};
use crate::phone::{camera, sound};
use crate::{dialog, net, scheme};

/// Арена: операції сховища й тіла кадрів із паролем.
const ARENA: usize = ARENA_CAPACITY + 32 * 1024;

/// Змінні, які ядро лишає собі, крім тих, що йдуть UI. Решти не бачить ніхто в процесі: OpenSSL
/// бере з оточення конфіг, а з ним і чужу бібліотеку (`AUDIT.md` D36).
const OWN_ENV: &[&str] = &[
    "DBUS_SESSION_BUS_ADDRESS",
    // Де сокет композитора: вікно повертається на свій стіл (`AUDIT.md` D87).
    kg_platform_linux::hyprland::SIGNATURE,
    "XDG_DATA_HOME",
];

/// Що стирання лишило: новому образу від старого (`AUDIT.md` D62). На диск не записати — саме він
/// і відмовив.
const LEFTOVER: &str = "KG_LEFTOVER";
/// Стіл, на якому стояло вікно: новий образ ядра його не пам'ятає (`AUDIT.md` D87).
const PLACE: &str = "KG_PLACE";
const LEFT_STORE: &str = "store";
const LEFT_HEADER: &str = "header";

/// Чому ядро не запрацювало чи зупинилось.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fatal {
    Harden(HardenError),
    /// Процес уже трасують: хтось встиг між `execve` і загартуванням.
    Traced,
    Memory(SecMemError),
    Data(DataDirError),
    /// UI не запускається чи гине раз за разом.
    Ui,
    /// UI зібрано з іншої схеми IPC.
    UiBuild,
    /// Потік сховища зник.
    Keeper,
    /// Потік мережі зник.
    Net,
    /// Потік файлів людини зник.
    Outside,
    /// Помилка ОС; код `errno`.
    Os(i32),
}

impl fmt::Display for Fatal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Harden(e) => e.fmt(f),
            Self::Traced => f.write_str("the process is being traced"),
            Self::Memory(e) => e.fmt(f),
            Self::Data(e) => e.fmt(f),
            Self::Ui => f.write_str("the UI process does not start"),
            Self::UiBuild => f.write_str("the UI process is from another build"),
            Self::Keeper => f.write_str("the vault thread stopped"),
            Self::Net => f.write_str("the network thread stopped"),
            Self::Outside => f.write_str("the file thread stopped"),
            Self::Os(code) => write!(f, "system error (errno {code})"),
        }
    }
}

impl From<std::io::Error> for Fatal {
    fn from(e: std::io::Error) -> Self {
        Self::Os(e.raw_os_error().unwrap_or(0))
    }
}

impl From<rustix::io::Errno> for Fatal {
    fn from(e: rustix::io::Errno) -> Self {
        Self::Os(e.raw_os_error())
    }
}

/// Уся робота процесу ядра: повертається, коли час виходити.
pub fn run() -> ExitCode {
    let mut arguments = std::env::args_os().skip(1);
    if let Some(argument) = arguments.next() {
        // Незнайоме — помилка, а не звичайний запуск: описка в `bind` паніки мусить бути видна.
        if argument == "--panic" && arguments.next().is_none() {
            return panic_now();
        }
        // Не для людини, тож і в підказці його немає.
        if argument == dialog::ARGUMENT && arguments.next().is_none() {
            return dialog::serve();
        }
        if argument == scheme::ARGUMENT && arguments.next().is_none() {
            return scheme::serve();
        }
        if argument == sound::ARGUMENT && arguments.next().is_none() {
            return sound::serve();
        }
        if argument == camera::ARGUMENT && arguments.next().is_none() {
            return camera::serve();
        }
        let _ = writeln!(std::io::stderr(), "usage: kilogram [--panic]");
        return ExitCode::from(2);
    }
    let error = match start() {
        Ok(Ended { end: End::Exit, .. }) => return ExitCode::SUCCESS,
        // Усе, що ядро тримало, вже стерто; решту — стеки, буфери бібліотек — лишає старий образ.
        Ok(Ended {
            end: End::Restart(left),
            place,
            killed: _killed,
        }) => {
            let mut environment = clean_environment();
            environment.extend(left.map(|left| (LEFTOVER.into(), leftover_name(left).into())));
            environment.extend(place.map(|place| (PLACE.into(), place.name().into())));
            reexec(environment).into()
        }
        // Уже працює, можливо у фоні: другий запуск — прохання показати вікно.
        Err(Fatal::Data(DataDirError::AlreadyRunning)) if matches!(send_show(), Ok(true)) => {
            return ExitCode::SUCCESS;
        }
        Err(e) => e,
    };
    // Журналу ще немає, а користувач мусить дізнатись, чому вікна не буде. Тексту ОС, шляхів і
    // імен у помилках немає (інваріант 8).
    let _ = writeln!(std::io::stderr(), "kilogram: {error}");
    ExitCode::FAILURE
}

/// Паніка ядру, що працює. Самому цьому процесу стирати нічого: сховища він не відкриває.
fn panic_now() -> ExitCode {
    let message = match send_panic() {
        Ok(true) => return ExitCode::SUCCESS,
        Ok(false) => "is not running".into(),
        Err(e) => Fatal::from(e).to_string(),
    };
    let _ = writeln!(std::io::stderr(), "kilogram: {message}");
    ExitCode::FAILURE
}

fn start() -> Result<Ended, Fatal> {
    harden_process().map_err(Fatal::Harden)?;
    #[cfg(feature = "dev")]
    let watched = std::env::var_os(dev::DUMPABLE).is_some();
    #[cfg(not(feature = "dev"))]
    let watched = false;
    if is_traced() && !watched {
        return Err(Fatal::Traced);
    }
    #[cfg(feature = "dev")]
    if watched {
        use rustix::process::{DumpableBehavior, set_dumpable_behavior};
        set_dumpable_behavior(DumpableBehavior::Dumpable)?;
    }
    let left = std::env::var_os(LEFTOVER).and_then(|name| {
        let known = [Leftover::Store, Leftover::Header];
        known.into_iter().find(|left| name == leftover_name(*left))
    });
    let place = std::env::var(PLACE).ok();
    let place = place.and_then(|name| Workspace::known(&name));
    let foreign = |name: &OsString| !allowed(name) && *name != LEFTOVER && *name != PLACE;
    if std::env::vars_os().any(|(name, _)| foreign(&name)) {
        return Err(reexec(clean_environment()).into());
    }
    // Після `reexec` у списку процесів було б «exe».
    rustix::thread::set_name(c"kilogram")?;
    // Сигнали — до потоків. Арена — теж, і до першої бази (`AUDIT.md` S11, S23).
    let signals = Signals::watch()?;
    let arena = Arena::new(ARENA).map_err(Fatal::Memory)?;
    let keys = Arena::new(net::ARENA).map_err(Fatal::Memory)?;
    let data = DataDir::open().map_err(Fatal::Data)?;
    let ui = ui_program()?;
    let engine = call_program()?;
    let installed = [
        install_status(),
        bundle_install_status(&ui),
        // Підмінений рушій отримав би ключ розмови, мікрофон і мережу.
        bundle_install_status(&engine),
    ];
    let status = Status {
        // Збірка розробника завжди лежить у теці людини: замість цього UI каже, що це вона
        // (`AUDIT.md` D180).
        replaceable: !cfg!(feature = "dev")
            && installed.iter().any(|s| *s != InstallStatus::Protected),
        weaker_memory: [&arena, &keys]
            .iter()
            .any(|arena| arena.backing() != Backing::SecretMem),
        shared_parent: data.ancestors() != Ancestors::Private,
        weaker_sandbox: landlock_abi().is_none_or(|abi| abi < FULL_SANDBOX_ABI),
        // Решту знає лише `Watch`.
        ..Status::default()
    };
    #[cfg(feature = "dev")]
    let host = match std::env::var_os(dev::CHIP) {
        Some(real) if real == "1" => LinuxHost::new(data),
        Some(device) => LinuxHost::with_chip_at(data, device.into()),
        None => LinuxHost::without_chip(data),
    };
    #[cfg(not(feature = "dev"))]
    let host = LinuxHost::new(data);
    // Чипа не чіпає сама збірка: казати, що його немає, — неправда (`AUDIT.md` D180).
    #[cfg(feature = "dev")]
    let chip_unused = std::env::var_os(dev::CHIP).is_none();
    #[cfg(not(feature = "dev"))]
    let chip_unused = false;
    let vault = Vault::new(host, arena.clone());
    let start = Start {
        signals,
        arena,
        keys,
        vault,
        program: ui,
        engine,
        status,
        chip_unused,
        left,
        place,
    };
    Daemon::new(start)?.run()
}

const fn leftover_name(left: Leftover) -> &'static str {
    match left {
        Leftover::Store => LEFT_STORE,
        Leftover::Header => LEFT_HEADER,
    }
}

fn allowed(name: &std::ffi::OsStr) -> bool {
    #[cfg(feature = "dev")]
    if dev::VARIABLES.iter().any(|v| *v == name) {
        return true;
    }
    UI_ENV_ALLOWED.iter().chain(OWN_ENV).any(|v| *v == name)
}

/// Без [`LEFTOVER`] і [`PLACE`]: про них каже лише образ, що щойно замінив себе.
fn clean_environment() -> Vec<(OsString, OsString)> {
    std::env::vars_os()
        .filter(|(name, _)| allowed(name))
        .collect()
}

/// UI лежить поруч із ядром, у власному каталозі: разом із бібліотеками й даними бандла.
fn ui_program() -> Result<PathBuf, Fatal> {
    #[cfg(feature = "dev")]
    if let Some(path) = std::env::var_os(dev::UI) {
        return Ok(path.into());
    }
    let me = std::env::current_exe()?;
    Ok(me.parent().unwrap_or(Path::new("/")).join("ui/kilogram-ui"))
}

/// Рушій дзвінків — так само поруч, зі своєю бібліотекою.
fn call_program() -> Result<PathBuf, Fatal> {
    #[cfg(feature = "dev")]
    if let Some(path) = std::env::var_os(dev::CALL) {
        return Ok(path.into());
    }
    let me = std::env::current_exe()?;
    let here = me.parent().unwrap_or(Path::new("/"));
    Ok(here.join("call/kilogram-call"))
}

/// Послаблення для розробки. Усі імена починаються однаково: за цим `tests/release.rs` бачить,
/// що в релізний бінарник вони не потрапили.
#[cfg(feature = "dev")]
pub(crate) mod dev {
    /// Лишити процес видимим для `/proc/<pid>/mem` предка: перевірка шукає в пам'яті мітку.
    pub(crate) const DUMPABLE: &str = "KG_DEV_DUMPABLE";
    /// Шлях до UI.
    pub(crate) const UI: &str = "KG_DEV_UI";
    /// Сокет, через який заглушка UI отримує команди. Ядро лише передає його далі.
    pub(crate) const STUB: &str = "KG_DEV_STUB";
    /// Найменші параметри Argon2id і контейнер від 1 ГіБ.
    pub(crate) const FAST: &str = "KG_DEV_FAST";

    /// Сокет шини з підставним logind замість системної.
    pub(crate) const BUS: &str = "KG_DEV_BUS";
    /// Хвилини бездіяльності — секундами.
    pub(crate) const HASTE: &str = "KG_DEV_HASTE";
    /// Входити на тестові сервери Telegram.
    pub(crate) const TEST_DC: &str = "KG_DEV_TEST_DC";
    /// Порт підставного сервера на петлі замість Telegram: `kilogram-fake-telegram`.
    pub(crate) const SERVER: &str = "KG_DEV_SERVER";

    /// Сокет шини з підставним порталом замість сесійної.
    pub(crate) const SESSION_BUS: &str = "KG_DEV_SESSION_BUS";
    /// `1` — займати місце в справжньому TPM; шлях — пристрій емулятора. Без неї збірка розробника
    /// чипа не чіпає: сховища перевірок видаляють руками, а місця в ньому буває на одне.
    pub(crate) const CHIP: &str = "KG_DEV_CHIP";

    /// Шлях до рушія дзвінків.
    pub(crate) const CALL: &str = "KG_DEV_CALL";
    /// Дозвіл на справжню камеру. Без нього збірка розробника її не відкриває: перевірка, що
    /// схибила на одну кнопку, знімала б людину за комп'ютером (`AUDIT.md` W30).
    pub(crate) const CAMERA: &str = "KG_DEV_CAMERA";
    /// Намальована камера замість справжньої, яку тоді не відкривають зовсім, хоч би й був дозвіл.
    pub(crate) const DRAWN_CAMERA: &str = "KG_DEV_DRAWN_CAMERA";

    pub(crate) const VARIABLES: [&str; 13] = [
        DUMPABLE,
        UI,
        CALL,
        CAMERA,
        DRAWN_CAMERA,
        STUB,
        FAST,
        BUS,
        HASTE,
        TEST_DC,
        SERVER,
        SESSION_BUS,
        CHIP,
    ];
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::*;

    #[test]
    fn libraries_do_not_get_their_variables() {
        for name in [
            "OPENSSL_CONF",
            "OPENSSL_MODULES",
            "OPENSSL_ENGINES",
            "LD_PRELOAD",
            "RUST_LOG",
            "PATH",
        ] {
            assert!(!allowed(OsStr::new(name)), "{name}");
        }
        for name in ["HOME", "WAYLAND_DISPLAY", "XDG_DATA_HOME"] {
            assert!(allowed(OsStr::new(name)), "{name}");
        }
    }
}
