//! Landlock для дочірніх процесів: чого йому не можна, навіть якщо код у ньому чужий —
//! плагін Flutter, драйвер GPU, GTK (інваріанти 1, 9 і 17; `AUDIT.md` D29, D30).
//!
//! UI не пише у файли (кеш Mesa, `dconf`, `recently-used.xbel` бібліотеки завели б самі), не
//! ходить у мережу, не шле сигналів нікому, крім себе (`SIGSTOP` ядру лишив би профіль
//! відкритим) і сокетів не бачить: через `$XDG_RUNTIME_DIR/bus` чи сокет Hyprland чужа програма
//! запустила б за нього процес уже без обмежень, а з композитором за нього говорить тримач вікна
//! ([`Sandbox::window`], `AUDIT.md` S200). Діє до першого коду UI, успадковується й не знімається.
//!
//! Чого тут немає: читання файлів — Landlock знає лише перелік дозволеного, а GTK читає всю
//! систему. Старіше ядро ОС вміє менше (сокети закриває лише Landlock ABI 9), без Landlock —
//! нічого: це друга лінія, перша — те, що ключів в UI немає.
//!
//! Процесові діалогу вибору файла ([`Sandbox::dialog`]) можна ще менше: замість композитора й
//! пристроїв — лише сесійна шина.
//!
//! Процеси дзвінка (`ARCHITECTURE.md` §1.10) і читають лише те, без чого не запустяться, — системні
//! бібліотеки й себе: [`Sandbox::engine`] — рушій, [`Sandbox::sound`] — посередник до PipeWire,
//! [`Sandbox::camera`] — до камери. Після старту рушій ще й сам ставить фільтр syscalls. Декодер
//! голосових і відео ([`Sandbox::decoder`]) — чужа програма, тож фільтр діє ще до неї.

use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::{Path, PathBuf};

use rustix::fs::{Mode, OFlags, open};
use rustix::io::Errno;

use crate::SpawnError;

/// Запис, створення, видалення: `linux/landlock.h`. `REFER` (ABI 2) і `TRUNCATE` (ABI 3) — окремо.
const FS_WRITE: u64 = (1 << 1) | (0b1_1111_1111 << 4);
const FS_REFER: u64 = 1 << 13;
const FS_TRUNCATE: u64 = 1 << 14;
const FS_WRITE_FILE: u64 = 1 << 1;
const FS_EXECUTE: u64 = 1 << 0;
const FS_READ_FILE: u64 = 1 << 2;
const FS_READ_DIR: u64 = 1 << 3;
/// Команди пристроям (ABI 5) і підключення до сокетів із шляхом (ABI 9).
const FS_IOCTL_DEV: u64 = 1 << 15;
const FS_RESOLVE_UNIX: u64 = 1 << 16;
/// `BIND_TCP`, `CONNECT_TCP` (ABI 4); `BIND_UDP`, `CONNECT_SEND_UDP` (ABI 10).
const NET_TCP: u64 = 0b11;
const NET_UDP: u64 = 0b1100;
const SCOPE_ABSTRACT_SOCKET: u64 = 1 << 0;
const SCOPE_SIGNAL: u64 = 1 << 1;

/// З цієї версії Landlock пісочниця має все, що описують [`Sandbox::ui`] та інші. На старішій UI
/// каже про це власникові (`AUDIT.md` S50).
pub const FULL_SANDBOX_ABI: u32 = 10;

const CREATE_VERSION: libc::c_uint = 1 << 0;
const RULE_PATH_BENEATH: libc::c_int = 1;

#[repr(C)]
struct RulesetAttr {
    handled_access_fs: u64,
    handled_access_net: u64,
    scoped: u64,
}

#[repr(C, packed)]
struct PathBeneathAttr {
    allowed_access: u64,
    parent_fd: i32,
}

/// Готовий набір обмежень: зроблений у батьку, застосовується в дочірньому ([`enter`]).
#[derive(Debug)]
pub struct Sandbox(Option<Ruleset>);

#[derive(Debug)]
struct Ruleset {
    fd: OwnedFd,
    /// Читати не можна нічого, крім переліченого, — тож і власного `/proc/self`.
    blind: bool,
}

impl From<OwnedFd> for Sandbox {
    fn from(fd: OwnedFd) -> Self {
        Self(Some(Ruleset { fd, blind: false }))
    }
}

/// Те, що треба дочірньому між `fork` і `execve`.
#[derive(Clone, Copy)]
pub(crate) struct Raw {
    ruleset: RawFd,
    blind: bool,
}

impl Sandbox {
    /// Для UI. Сокетів, до яких він підключиться сам, немає: вікно йому дає [`crate::hold_window`].
    /// `relaxed` — збірка розробника: `flutter attach` ходить по TCP і пише в `/tmp`.
    ///
    /// # Errors
    /// [`SpawnError::Os`]: Landlock є, а набір не склався. Відсутній Landlock — не помилка.
    pub fn ui(relaxed: bool) -> Result<Self, SpawnError> {
        let Some(abi) = landlock_abi() else {
            return Ok(Self(None));
        };
        let ruleset = closed(abi, None, 0, if relaxed { Net::Any } else { Net::None })?;
        // Не весь `/dev`: там ще `/dev/shm` із чужими файлами, термінали й `uinput`, яким можна
        // набрати команду в сусідньому вікні.
        allow(&ruleset, Path::new("/dev/dri"), device(abi))?;
        for node in nodes("nvidia") {
            allow(&ruleset, &node, device(abi))?;
        }
        if relaxed {
            allow(&ruleset, Path::new("/tmp"), write(abi))?;
        }
        Ok(ruleset.into())
    }

    /// Для тримача вікна: лише композитор за адресою `wayland`. Ні файлів, ні мережі: через нього
    /// йдуть клавіші, і нести їх йому нікуди.
    ///
    /// # Errors
    /// Як у [`Self::ui`].
    pub fn window(wayland: &Path) -> Result<Self, SpawnError> {
        Self::blind(Some(wayland), Net::None, |_| Ok(()))
    }

    /// Для процесу, що просить у порталу діалог вибору файла: єдиний сокет — сесійна шина `bus`,
    /// решти не можна. Але шина — це вже багато: через неї запускають служби без пісочниці. Тож це
    /// огорожа від випадкового (бібліотека, що пише кеш), а захист — те, що ключів у процесі немає.
    ///
    /// # Errors
    /// Як у [`Self::ui`].
    pub fn dialog(bus: &Path) -> Result<Self, SpawnError> {
        let Some(abi) = landlock_abi() else {
            return Ok(Self(None));
        };
        Ok(closed(abi, Some(bus), 0, Net::None)?.into())
    }

    /// Для рушія дзвінків `program`: лише UDP. Бібліотека рушія лежить поруч із ним.
    ///
    /// # Errors
    /// Як у [`Self::ui`].
    pub fn engine(program: &Path) -> Result<Self, SpawnError> {
        let beside = program.parent().unwrap_or(program);
        Self::blind(None, Net::Udp, |ruleset| allow(ruleset, beside, READ))
    }

    /// Для посередника звуку: сокет PipeWire `server` і програма `player`, яка ним говорить. Мережі
    /// немає. Чого це не закриває: через сокет PipeWire видно звук усіх програм, тож байтів
    /// співрозмовника цей процес не розбирає — лише переносить готовий звук.
    ///
    /// # Errors
    /// Як у [`Self::ui`].
    pub fn sound(server: &Path, player: &Path) -> Result<Self, SpawnError> {
        Self::blind(Some(server), Net::None, |ruleset| {
            allow(ruleset, player, READ & !FS_READ_DIR)?;
            // Налаштування PipeWire; власні з домівки не беремо.
            allow(ruleset, Path::new("/etc/pipewire"), READ)
        })
    }

    /// Для декодера чужих звуку й відео `program` ([`decode`](crate::decode)): системні бібліотеки
    /// й він сам. Ні мережі, ні сокетів, ні пристроїв, і писати нікуди.
    ///
    /// # Errors
    /// Як у [`Self::ui`].
    pub fn decoder(program: &Path) -> Result<Self, SpawnError> {
        Self::blind(None, Net::None, |ruleset| {
            allow(ruleset, program, READ & !FS_READ_DIR)
        })
    }

    /// Для посередника камери: лише вузли `/dev/video*`.
    ///
    /// # Errors
    /// Як у [`Self::ui`].
    pub fn camera() -> Result<Self, SpawnError> {
        Self::blind(None, Net::None, |ruleset| {
            let abi = landlock_abi().unwrap_or(1);
            for node in nodes("video") {
                allow(ruleset, &node, FS_READ_FILE | device(abi))?;
            }
            Ok(())
        })
    }

    /// Не читає нічого, крім системних бібліотек, самої себе, власного `/proc/self` і того, що
    /// додасть `more`.
    fn blind(
        socket: Option<&Path>,
        net: Net,
        more: impl FnOnce(&OwnedFd) -> Result<(), SpawnError>,
    ) -> Result<Self, SpawnError> {
        let Some(abi) = landlock_abi() else {
            return Ok(Self(None));
        };
        let ruleset = closed(abi, socket, READ, net)?;
        // `/proc/self/exe` тут — ядро: посередники запускаються з його ж файла.
        allow(&ruleset, Path::new("/proc/self/exe"), READ & !FS_READ_DIR)?;
        for path in ["/usr/lib", "/usr/lib64", "/usr/share/pipewire"] {
            allow(&ruleset, Path::new(path), READ)?;
        }
        allow(&ruleset, Path::new("/etc/ld.so.cache"), FS_READ_FILE)?;
        allow(&ruleset, Path::new("/dev/null"), FS_READ_FILE | device(abi))?;
        more(&ruleset)?;
        Ok(Self(Some(Ruleset {
            fd: ruleset,
            blind: true,
        })))
    }

    pub(crate) fn as_raw(&self) -> Option<Raw> {
        self.0.as_ref().map(|ruleset| Raw {
            ruleset: ruleset.fd.as_raw_fd(),
            blind: ruleset.blind,
        })
    }
}

/// Права, які знає Landlock цієї версії: про невідомі він каже «помилка».
const fn since(version: u32, abi: u32, rights: u64) -> u64 {
    if abi >= version { rights } else { 0 }
}

const fn write(abi: u32) -> u64 {
    FS_WRITE | since(2, abi, FS_REFER) | since(3, abi, FS_TRUNCATE)
}

const fn device(abi: u32) -> u64 {
    FS_WRITE_FILE | since(5, abi, FS_IOCTL_DEV)
}

/// Яка мережа лишається.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Net {
    None,
    Udp,
    /// Усе, і абстрактні сокети теж.
    Any,
}

/// Читати й запускати.
const READ: u64 = FS_EXECUTE | FS_READ_FILE | FS_READ_DIR;

/// Набір, за яким можна лише писати в `/dev/null` і підключитись до `socket`. `read` — які з прав на
/// читання теж заборонити.
fn closed(abi: u32, socket: Option<&Path>, read: u64, net: Net) -> Result<OwnedFd, SpawnError> {
    let resolve = since(9, abi, FS_RESOLVE_UNIX);
    let mut scoped = since(6, abi, SCOPE_SIGNAL);
    if net != Net::Any {
        scoped |= since(6, abi, SCOPE_ABSTRACT_SOCKET);
    }
    let (tcp, udp) = (
        since(4, abi, NET_TCP),
        since(FULL_SANDBOX_ABI, abi, NET_UDP),
    );
    let ruleset = create(&RulesetAttr {
        handled_access_fs: write(abi) | device(abi) | resolve | read,
        handled_access_net: match net {
            Net::None => tcp | udp,
            Net::Udp => tcp,
            Net::Any => 0,
        },
        scoped,
    })?;
    allow(&ruleset, Path::new("/dev/null"), device(abi))?;
    if let (Some(socket), true) = (socket, resolve != 0) {
        allow(&ruleset, socket, resolve)?;
    }
    Ok(ruleset)
}

/// Сокет композитора, як його шукає libwayland: `WAYLAND_DISPLAY` у `XDG_RUNTIME_DIR` або
/// абсолютний шлях.
#[must_use]
pub fn wayland_socket() -> Option<PathBuf> {
    let display = std::env::var_os("WAYLAND_DISPLAY")?;
    let base = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(PathBuf::new, PathBuf::from);
    // Абсолютне ім'я `join` лишає як є.
    Some(base.join(display)).filter(|path| path.is_absolute())
}

/// Вузли пристроїв із таким початком імені. Драйвер NVIDIA працює не через `/dev/dri`, а через
/// власні: `nvidia0`, `nvidiactl` тощо; камери — `video0` і далі.
fn nodes(prefix: &str) -> Vec<PathBuf> {
    let Ok(nodes) = std::fs::read_dir("/dev") else {
        return Vec::new();
    };
    nodes
        .filter_map(|node| Some(node.ok()?.path()))
        .filter(|path| {
            let name = path.file_name().and_then(|name| name.to_str());
            name.is_some_and(|name| name.starts_with(prefix))
        })
        .collect()
}

/// Сокет PipeWire, як його шукає його бібліотека; `None` — сеансу немає.
#[must_use]
pub fn pipewire_socket() -> Option<PathBuf> {
    let base = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?);
    Some(base.join("pipewire-0")).filter(|path| path.is_absolute())
}

/// Версія Landlock у ядрі ОС; `None` — немає чи вимкнено при завантаженні.
#[must_use]
pub fn landlock_abi() -> Option<u32> {
    // SAFETY: з прапорцем VERSION вказівник мусить бути нульовим, а розмір — 0: пам'яті виклик не
    // чіпає й дескриптора не створює.
    let version = unsafe {
        libc::syscall(
            libc::SYS_landlock_create_ruleset,
            std::ptr::null::<RulesetAttr>(),
            0_usize,
            CREATE_VERSION,
        )
    };
    u32::try_from(version).ok().filter(|v| *v > 0)
}

fn create(attr: &RulesetAttr) -> Result<OwnedFd, SpawnError> {
    // SAFETY: `attr` живе протягом виклику, розмір — саме його. Старіше ядро приймає довшу
    // структуру, якщо невідомі йому поля нульові: про це дбає `closed`.
    let fd = unsafe {
        libc::syscall(
            libc::SYS_landlock_create_ruleset,
            std::ptr::from_ref(attr),
            size_of::<RulesetAttr>(),
            0 as libc::c_uint,
        )
    };
    match RawFd::try_from(fd) {
        // SAFETY: свіжий дескриптор від ядра ОС, ще нічий; `CLOEXEC` воно ставить саме.
        Ok(fd) if fd >= 0 => Ok(unsafe { OwnedFd::from_raw_fd(fd) }),
        _ => Err(io::Error::last_os_error().into()),
    }
}

/// Дозвіл на файл чи на все в каталозі. Немає такого шляху — немає й дозволу.
fn allow(ruleset: &OwnedFd, path: &Path, rights: u64) -> Result<(), SpawnError> {
    let flags = OFlags::PATH | OFlags::CLOEXEC;
    let parent = match open(path, flags, Mode::empty()) {
        Ok(fd) => fd,
        Err(Errno::NOENT) => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    let attr = PathBeneathAttr {
        allowed_access: rights,
        parent_fd: parent.as_raw_fd(),
    };
    // SAFETY: обидва дескриптори й `attr` живуть протягом виклику; тип правила відповідає
    // структурі, прапорців у виклику немає.
    let done = unsafe {
        libc::syscall(
            libc::SYS_landlock_add_rule,
            ruleset.as_raw_fd(),
            RULE_PATH_BENEATH,
            std::ptr::from_ref(&attr),
            0 as libc::c_uint,
        )
    };
    if done == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error().into())
    }
}

/// Обмежує поточний процес. Лише в дочірньому між `fork` і `execve`: прямі syscalls, без
/// алокацій (правило 8 зони).
pub(crate) fn enter(raw: Raw) -> io::Result<()> {
    let ruleset = raw.ruleset;
    if raw.blind {
        allow_own_proc(ruleset)?;
    }
    // Без цього Landlock вимагає прав адміністратора. Заразом і `execve` нових прав не дасть.
    // SAFETY: прапорець процесу, пам'яті виклик не чіпає.
    if unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) } == -1 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: дескриптор набору батько тримав відкритим під час `fork`; виклик лише звужує права
    // цього процесу.
    let done =
        unsafe { libc::syscall(libc::SYS_landlock_restrict_self, ruleset, 0 as libc::c_uint) };
    if done == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Дозволяє читати власний `/proc/self`: звідти процес знає, чи його не трасують. Зробити це може
/// лише дочірній — каталог у кожного процесу свій, а весь `/proc` показав би імена й аргументи
/// чужих програм. Прямі syscalls, як і [`enter`].
fn allow_own_proc(ruleset: RawFd) -> io::Result<()> {
    // SAFETY: шлях — статичний рядок із нулем наприкінці; свіжий дескриптор закриється з `execve`.
    let own = unsafe { libc::open(c"/proc/self".as_ptr(), libc::O_PATH | libc::O_CLOEXEC) };
    if own == -1 {
        return Err(io::Error::last_os_error());
    }
    let attr = PathBeneathAttr {
        allowed_access: FS_READ_FILE | FS_READ_DIR,
        parent_fd: own,
    };
    // SAFETY: `own` щойно відкрито, набір батько тримав відкритим під час `fork`, `attr` живе
    // протягом виклику; тип правила відповідає структурі, прапорців у виклику немає.
    let done = unsafe {
        libc::syscall(
            libc::SYS_landlock_add_rule,
            ruleset,
            RULE_PATH_BENEATH,
            std::ptr::from_ref(&attr),
            0 as libc::c_uint,
        )
    };
    if done == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}
