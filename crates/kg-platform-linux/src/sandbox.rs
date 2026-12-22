//! Landlock для дочірнього процесу: чого йому не можна, навіть якщо код у ньому чужий —
//! плагін Flutter, драйвер GPU, GTK (інваріанти 1, 9 і 17; `AUDIT.md` D29, D30).
//!
//! UI не пише у файли (кеш Mesa, `dconf`, `recently-used.xbel` бібліотеки завели б самі), не
//! ходить у мережу по TCP і не шле сигналів нікому, крім себе: `SIGSTOP` ядру лишив би профіль
//! відкритим. Обмеження діють до першого коду UI, успадковуються й не знімаються.
//!
//! Чого тут немає: читання файлів — Landlock знає лише перелік дозволеного, а GTK читає всю
//! систему; UDP; сокети з шляхом — ними ходить Wayland. Старіше ядро ОС вміє менше, без Landlock
//! — нічого: це друга лінія, перша — те, що ключів в UI немає.

use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::Path;

use rustix::fs::{Mode, OFlags, open};
use rustix::io::Errno;

use crate::SpawnError;

/// Запис, створення, видалення: `linux/landlock.h`. `REFER` (ABI 2) і `TRUNCATE` (ABI 3) — окремо.
const FS_WRITE: u64 = (1 << 1) | (0b1_1111_1111 << 4);
const FS_REFER: u64 = 1 << 13;
const FS_TRUNCATE: u64 = 1 << 14;
const FS_WRITE_FILE: u64 = 1 << 1;
/// `BIND_TCP`, `CONNECT_TCP` (ABI 4).
const NET_TCP: u64 = 0b11;
const SCOPE_ABSTRACT_SOCKET: u64 = 1 << 0;
const SCOPE_SIGNAL: u64 = 1 << 1;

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

/// Готовий набір обмежень: зроблений у батьку, застосовується в дочірньому одним викликом.
#[derive(Debug)]
pub struct Sandbox(Option<OwnedFd>);

impl Sandbox {
    /// Для UI. `relaxed` — збірка розробника: `flutter attach` ходить по TCP і пише в `/tmp`.
    ///
    /// # Errors
    /// [`SpawnError::Os`]: Landlock є, а набір не склався. Відсутній Landlock — не помилка.
    pub fn ui(relaxed: bool) -> Result<Self, SpawnError> {
        let Some(abi) = landlock_abi() else {
            return Ok(Self(None));
        };
        let from = |version: u32, rights: u64| if abi >= version { rights } else { 0 };
        let write = FS_WRITE | from(2, FS_REFER) | from(3, FS_TRUNCATE);
        let mut scoped = from(6, SCOPE_SIGNAL);
        let mut tcp = 0;
        if !relaxed {
            scoped |= from(6, SCOPE_ABSTRACT_SOCKET);
            tcp = from(4, NET_TCP);
        }
        let ruleset = create(&RulesetAttr {
            handled_access_fs: write,
            handled_access_net: tcp,
            scoped,
        })?;
        // Вузли пристроїв — GPU, `/dev/null` — відкривають на запис; нових файлів там не завести.
        allow(&ruleset, Path::new("/dev"), FS_WRITE_FILE)?;
        if relaxed {
            allow(&ruleset, Path::new("/tmp"), write)?;
        }
        Ok(Self(Some(ruleset)))
    }

    pub(crate) fn as_raw(&self) -> Option<RawFd> {
        self.0.as_ref().map(AsRawFd::as_raw_fd)
    }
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
    // структуру, якщо невідомі йому поля нульові: про це дбає `Sandbox::ui`.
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

/// Немає такого каталогу — немає й дозволу.
fn allow(ruleset: &OwnedFd, dir: &Path, rights: u64) -> Result<(), SpawnError> {
    let flags = OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC;
    let parent = match open(dir, flags, Mode::empty()) {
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
pub(crate) fn enter(ruleset: RawFd) -> io::Result<()> {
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
