//! Каталог даних Kilogram: `$XDG_DATA_HOME/kilogram`, інакше `~/.local/share/kilogram`.
//!
//! Решта коду працює з ним лише через дескриптор і виклики `*at`: шлях перевіряється один раз
//! тут, а підмінити каталог під відкритим дескриптором уже не можна.

use std::ffi::OsString;
use std::fmt;
use std::fs::DirBuilder;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

use rustix::fs::{
    CWD, FileType, FlockOperation, Mode, OFlags, fchmod, flock, fstat, mkdirat, openat,
};
use rustix::io::Errno;
use rustix::process::geteuid;

/// Ім'я каталогу в `XDG_DATA_HOME`. Без «Telegram» у назві (п. 2.2 умов API).
const DIR_NAME: &str = "kilogram";

/// Права каталогу: лише власник.
const DIR_MODE: u32 = 0o700;

/// Файл-замок одного екземпляра. Окремий файл, а не `flock` на самому каталозі: на NFS
/// `flock` емулюється POSIX-блокуванням, а виключне вимагає дескриптора, відкритого на
/// запис, — каталог так не відкрити (`AUDIT.md` P5).
const LOCK_NAME: &str = ".lock";

/// Права файла-замка: лише власник.
const LOCK_MODE: u32 = 0o600;

/// Чому каталог даних не відкрито. Шляху тут немає навмисно: у ньому ім'я користувача
/// (інваріант 8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DataDirError {
    /// Немає ні абсолютного `XDG_DATA_HOME`, ні абсолютного `HOME`.
    NoHome,
    /// На місці каталогу чи файла-замка — symlink чи об'єкт не того типу.
    NotADirectory,
    /// Каталог належить іншому користувачу: хтось підготував його заздалегідь.
    WrongOwner,
    /// Каталог уже тримає інший екземпляр ядра.
    AlreadyRunning,
    /// Інша помилка ОС; код `errno`.
    Os(i32),
}

impl fmt::Display for DataDirError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoHome => f.write_str("no absolute XDG_DATA_HOME or HOME"),
            Self::NotADirectory => {
                f.write_str("data directory or its lock is a symlink or of a wrong type")
            }
            Self::WrongOwner => f.write_str("data directory belongs to another user"),
            Self::AlreadyRunning => f.write_str("another instance holds the data directory"),
            Self::Os(code) => write!(f, "cannot open the data directory (errno {code})"),
        }
    }
}

impl std::error::Error for DataDirError {}

impl From<Errno> for DataDirError {
    fn from(e: Errno) -> Self {
        Self::Os(crate::os_code(e))
    }
}

/// Відкритий і заблокований каталог даних. Поки значення живе, інший екземпляр той самий
/// каталог не відкриє: `flock` на файлі-замку тримається на дескрипторі й знімається, коли
/// той закривається (зокрема, коли процес гине). Дескриптори — `CLOEXEC`, тож дочірні
/// процеси ні каталогу, ні блокування не успадковують.
#[derive(Debug)]
pub struct DataDir {
    fd: OwnedFd,
    _lock: OwnedFd,
}

impl DataDir {
    /// Відкриває каталог даних користувача, створюючи його за потреби.
    pub fn open() -> Result<Self, DataDirError> {
        let base = data_home(std::env::var_os("XDG_DATA_HOME"), std::env::var_os("HOME"))
            .ok_or(DataDirError::NoHome)?;
        Self::open_in(&base)
    }

    /// Відкриває `<base>/kilogram`. `base` створюється з правами `0700`, якщо його немає.
    ///
    /// Сам `base` може бути symlink (домашній каталог на іншому диску — звичайна справа), а
    /// останній компонент — ні: `O_NOFOLLOW` на `openat` не дає підсунути замість каталогу
    /// посилання на чужий. Після відкриття — перевірка `fstat` уже відкритого: власник —
    /// ефективний користувач процесу, тип — каталог; ширші за `0700` права звужуються.
    pub fn open_in(base: &Path) -> Result<Self, DataDirError> {
        DirBuilder::new()
            .recursive(true)
            .mode(DIR_MODE)
            .create(base)
            .map_err(|e| DataDirError::Os(e.raw_os_error().unwrap_or(0)))?;
        let base = openat(
            CWD,
            base,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
        )?;

        match mkdirat(&base, DIR_NAME, Mode::from_raw_mode(DIR_MODE)) {
            Ok(()) | Err(Errno::EXIST) => {}
            Err(e) => return Err(e.into()),
        }
        let fd = openat(
            &base,
            DIR_NAME,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|e| match e {
            // ELOOP — symlink під O_NOFOLLOW, ENOTDIR — файл під O_DIRECTORY.
            Errno::LOOP | Errno::NOTDIR => DataDirError::NotADirectory,
            e => e.into(),
        })?;

        let stat = fstat(&fd)?;
        if FileType::from_raw_mode(stat.st_mode) != FileType::Directory {
            return Err(DataDirError::NotADirectory);
        }
        if stat.st_uid != geteuid().as_raw() {
            return Err(DataDirError::WrongOwner);
        }
        if stat.st_mode & 0o7777 != DIR_MODE {
            fchmod(&fd, Mode::from_raw_mode(DIR_MODE))?;
        }

        let lock = openat(
            &fd,
            LOCK_NAME,
            OFlags::RDWR | OFlags::CREATE | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::from_raw_mode(LOCK_MODE),
        )
        .map_err(|e| match e {
            Errno::LOOP | Errno::ISDIR => DataDirError::NotADirectory,
            e => e.into(),
        })?;
        if FileType::from_raw_mode(fstat(&lock)?.st_mode) != FileType::RegularFile {
            return Err(DataDirError::NotADirectory);
        }
        flock(&lock, FlockOperation::NonBlockingLockExclusive).map_err(|e| match e {
            Errno::WOULDBLOCK => DataDirError::AlreadyRunning,
            e => e.into(),
        })?;
        Ok(Self { fd, _lock: lock })
    }
}

impl AsFd for DataDir {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }
}

/// База за специфікацією XDG Base Directory: `XDG_DATA_HOME`, якщо він абсолютний, інакше
/// `$HOME/.local/share`. Відносний шлях специфікація велить ігнорувати: він залежав би від
/// поточного каталогу.
fn data_home(xdg_data_home: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    let absolute = |v: OsString| {
        let p = PathBuf::from(v);
        p.is_absolute().then_some(p)
    };
    xdg_data_home
        .and_then(absolute)
        .or_else(|| home.and_then(absolute).map(|h| h.join(".local/share")))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// Тимчасовий каталог без зовнішніх крейтів; прибирається в `Drop`.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            static N: AtomicUsize = AtomicUsize::new(0);
            let p = std::env::temp_dir().join(format!(
                "kg-datadir-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&p).unwrap();
            Self(p)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn creates_private_directory() {
        let s = Scratch::new();
        let base = s.0.join("share");
        let _dir = DataDir::open_in(&base).unwrap();
        let meta = fs::metadata(base.join(DIR_NAME)).unwrap();
        assert!(meta.is_dir());
        assert_eq!(meta.mode() & 0o7777, DIR_MODE);
        assert_eq!(fs::metadata(&base).unwrap().mode() & 0o777, DIR_MODE);
        let lock = fs::symlink_metadata(base.join(DIR_NAME).join(LOCK_NAME)).unwrap();
        assert!(lock.is_file());
        assert_eq!(lock.mode() & 0o777, LOCK_MODE);
    }

    #[test]
    fn rejects_symlink_in_place_of_lock_file() {
        let s = Scratch::new();
        let dir = s.0.join(DIR_NAME);
        fs::create_dir(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        symlink(s.0.join("target"), dir.join(LOCK_NAME)).unwrap();
        assert_eq!(
            DataDir::open_in(&s.0).unwrap_err(),
            DataDirError::NotADirectory
        );
        assert!(!s.0.join("target").exists());
    }

    #[test]
    fn narrows_wide_permissions() {
        let s = Scratch::new();
        let dir = s.0.join(DIR_NAME);
        fs::create_dir(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        let _dir = DataDir::open_in(&s.0).unwrap();
        assert_eq!(fs::metadata(&dir).unwrap().mode() & 0o7777, DIR_MODE);
    }

    #[test]
    fn rejects_symlink_in_place_of_directory() {
        let s = Scratch::new();
        let target = s.0.join("elsewhere");
        fs::create_dir(&target).unwrap();
        symlink(&target, s.0.join(DIR_NAME)).unwrap();
        assert_eq!(
            DataDir::open_in(&s.0).unwrap_err(),
            DataDirError::NotADirectory
        );
    }

    #[test]
    fn rejects_file_in_place_of_directory() {
        let s = Scratch::new();
        fs::write(s.0.join(DIR_NAME), b"").unwrap();
        assert_eq!(
            DataDir::open_in(&s.0).unwrap_err(),
            DataDirError::NotADirectory
        );
    }

    #[test]
    fn second_instance_is_refused_until_first_is_dropped() {
        let s = Scratch::new();
        let first = DataDir::open_in(&s.0).unwrap();
        assert_eq!(
            DataDir::open_in(&s.0).unwrap_err(),
            DataDirError::AlreadyRunning
        );
        drop(first);
        DataDir::open_in(&s.0).unwrap();
    }

    #[test]
    fn xdg_data_home_wins_only_when_absolute() {
        let home = Some(OsString::from("/home/u"));
        assert_eq!(
            data_home(Some("/data".into()), home.clone()),
            Some(PathBuf::from("/data"))
        );
        assert_eq!(
            data_home(Some("relative".into()), home.clone()),
            Some(PathBuf::from("/home/u/.local/share"))
        );
        assert_eq!(
            data_home(Some("".into()), home),
            Some(PathBuf::from("/home/u/.local/share"))
        );
        assert_eq!(data_home(None, Some("relative".into())), None);
        assert_eq!(data_home(None, None), None);
    }
}
