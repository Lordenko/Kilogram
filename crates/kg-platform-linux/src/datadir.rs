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
    AtFlags, CWD, FileType, FlockOperation, Mode, OFlags, RenameFlags, Stat, fchmod, flock, fstat,
    fsync, mkdirat, openat, renameat, renameat_with, statat, unlinkat,
};
use rustix::io::{Errno, read, write};
use rustix::process::geteuid;

use crate::container::{CONTAINER_TEMPORARY, no_cow};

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

/// Межа підйому до `/`: глибшого шляху `PATH_MAX` не дає.
const MAX_DEPTH: usize = 4096;

/// Файли каталогу, які переписуються цілком і атомарно (`ARCHITECTURE.md` §5). Імена однакові
/// в кожного встановлення (інваріант 18).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SmallFile {
    /// Заголовок сховища зі слотами.
    Header,
    /// Лічильник спроб.
    Attempts,
}

impl SmallFile {
    const fn name(self) -> &'static str {
        match self {
            Self::Header => "header",
            Self::Attempts => "attempts",
        }
    }

    const fn temporary(self) -> &'static str {
        match self {
            Self::Header => ".header.new",
            Self::Attempts => ".attempts.new",
        }
    }
}

/// Хто ще може писати в каталоги над каталогом даних.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ancestors {
    /// Лише власник і root.
    Private,
    /// Якийсь предок записуваний групою (чи через ACL: її маска — це біти групи). Попередження
    /// в налаштуваннях, а не відмова: особисту групу надійно не розпізнати (рішення власника
    /// 14/12/2026, `AUDIT.md` D31).
    GroupWritable,
}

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
    /// У каталог над каталогом даних пише будь-хто: його можна підмінити (`AUDIT.md` D31).
    WritableByOthers,
    /// Каталог уже тримає інший екземпляр ядра.
    AlreadyRunning,
    /// Файл не тієї довжини.
    WrongLength,
    /// Контейнер уже є: новий поверх нього не стає.
    Exists,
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
            Self::WritableByOthers => {
                f.write_str("a parent of the data directory is world-writable")
            }
            Self::AlreadyRunning => f.write_str("another instance holds the data directory"),
            Self::WrongLength => f.write_str("a file in the data directory has the wrong length"),
            Self::Exists => f.write_str("a container already exists"),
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
    pub(crate) fd: OwnedFd,
    ancestors: Ancestors,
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
        let ancestors = check_ancestors(&base)?;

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
        // Слід обірваної заміни. Під тимчасовим ім'ям може лежати й попередній заголовок — його
        // слоти ще відкриваються старим паролем, — тож спершу затерти.
        for file in [SmallFile::Header, SmallFile::Attempts] {
            wipe_and_remove(&fd, file.temporary())?;
        }
        remove(&fd, CONTAINER_TEMPORARY)?;
        Ok(Self {
            fd,
            ancestors,
            _lock: lock,
        })
    }

    /// Хто ще може писати в каталоги вище — для статусу в налаштуваннях.
    #[must_use]
    pub const fn ancestors(&self) -> Ancestors {
        self.ancestors
    }

    /// Читає файл у `out`; `false` — файла немає.
    ///
    /// # Errors
    /// [`DataDirError::WrongLength`] — файл не тієї довжини, що `out`;
    /// [`DataDirError::NotADirectory`] — на його місці symlink чи не звичайний файл.
    pub fn read_small(&self, file: SmallFile, out: &mut [u8]) -> Result<bool, DataDirError> {
        // NONBLOCK: підкладений FIFO не повісить відкриття; на звичайний файл не впливає.
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        let fd = match openat(&self.fd, file.name(), flags, Mode::empty()) {
            Ok(fd) => fd,
            Err(Errno::NOENT) => return Ok(false),
            Err(Errno::LOOP) => return Err(DataDirError::NotADirectory),
            Err(e) => return Err(e.into()),
        };
        let stat = fstat(&fd)?;
        if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile {
            return Err(DataDirError::NotADirectory);
        }
        if u64::try_from(stat.st_size).ok() != u64::try_from(out.len()).ok() {
            return Err(DataDirError::WrongLength);
        }
        let mut rest = out;
        while !rest.is_empty() {
            match read(&fd, &mut *rest) {
                Ok(0) => return Err(DataDirError::WrongLength),
                Ok(n) => rest = rest.get_mut(n..).ok_or(DataDirError::WrongLength)?,
                Err(Errno::INTR) => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(true)
    }

    /// Замінює файл цілком: тимчасовий файл → `fsync` → обмін іменами → `fsync` каталогу. Після
    /// збою на місці або старий вміст, або новий.
    ///
    /// Старий заголовок затирається нулями й видаляється: його слоти відкриваються попереднім
    /// паролем, а після стирання — паролями стертих профілів (інваріант 5). Обмін іменами, а не
    /// `rename` поверх: старий файл лишається під тимчасовим ім'ям, і якщо затерти завадив збій,
    /// це доробить наступний запуск. Залишку у флеші, знімках і журналі ФС це не торкається — від
    /// нього захищає лише апаратне стирання.
    ///
    /// # Errors
    /// [`DataDirError::Os`]. Помилка останнього `fsync` означає, що новий вміст уже видно, але
    /// живлення він може не пережити: викликач повторює запис.
    pub fn replace_small(&self, file: SmallFile, bytes: &[u8]) -> Result<Replaced, DataDirError> {
        wipe_and_remove(&self.fd, file.temporary())?;
        let result = self.write_and_swap(file, bytes);
        if result.is_err() {
            // Недописаний новий або, якщо обмін уже стався, старий. Помилка вище важливіша.
            let _ = wipe_and_remove(&self.fd, file.temporary());
        }
        result
    }

    fn write_and_swap(&self, file: SmallFile, bytes: &[u8]) -> Result<Replaced, DataDirError> {
        let flags =
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let mode = Mode::from_raw_mode(LOCK_MODE);
        let (dir, name, temporary) = (&self.fd, file.name(), file.temporary());
        let fd = openat(dir, temporary, flags, mode)?;
        no_cow(&fd);
        write_all(&fd, bytes)?;
        fsync(&fd)?;
        if file == SmallFile::Attempts {
            // Старий лічильник нічого не відкриває.
            renameat(dir, temporary, dir, name)?;
            fsync(dir)?;
            return Ok(Replaced::OldWiped);
        }
        match renameat_with(dir, temporary, dir, name, RenameFlags::EXCHANGE) {
            Ok(()) => {
                let wiped = wipe_and_remove(dir, temporary)?;
                Ok(Replaced::from_wiped(wiped))
            }
            // Міняти нема з чим — файла ще не було.
            Err(Errno::NOENT) => {
                renameat(dir, temporary, dir, name)?;
                fsync(dir)?;
                Ok(Replaced::OldWiped)
            }
            // NFS, частина FUSE й старі ZFS обміну не знають: старий — через дескриптор.
            Err(Errno::INVAL | Errno::NOSYS | Errno::NOTSUP) => self.swap_without_exchange(file),
            Err(e) => Err(e.into()),
        }
    }

    /// Запасний шлях: збій між `rename` і затиранням лишає старий вміст у вільних блоках.
    fn swap_without_exchange(&self, file: SmallFile) -> Result<Replaced, DataDirError> {
        let old = open_to_wipe(&self.fd, file.name());
        renameat(&self.fd, file.temporary(), &self.fd, file.name())?;
        fsync(&self.fd)?;
        Ok(Replaced::from_wiped(old.is_some_and(|old| wipe(&old))))
    }

    /// Затирає й видаляє файл, якщо він є, і фіксує це на диску. Спершу — під тимчасове ім'я:
    /// після збою посередині файла вже немає, а рештки затре наступний запуск.
    ///
    /// # Errors
    /// [`DataDirError::Os`].
    pub fn remove_small(&self, file: SmallFile) -> Result<Replaced, DataDirError> {
        let dir = &self.fd;
        wipe_and_remove(dir, file.temporary())?;
        match renameat(dir, file.name(), dir, file.temporary()) {
            Ok(()) => {}
            Err(Errno::NOENT) => return Ok(Replaced::OldWiped),
            Err(e) => return Err(e.into()),
        }
        let wiped = wipe_and_remove(dir, file.temporary())?;
        Ok(Replaced::from_wiped(wiped))
    }
}

/// Що сталося зі старим вмістом заміненого чи видаленого файла.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum Replaced {
    /// Затертий або його не було.
    OldWiped,
    /// Новий на місці, а старий затерти не вдалося: він лишився у вільних блоках.
    OldLeft,
}

impl Replaced {
    const fn from_wiped(wiped: bool) -> Self {
        if wiped { Self::OldWiped } else { Self::OldLeft }
    }
}

/// Більше не буває: найбільший малий файл — заголовок, 4 КіБ. Підкладений під тимчасове ім'я
/// великий файл не затримає запуск.
const WIPE_MAX: usize = 4096;

/// Затирає тимчасовий файл нулями й видаляє його. `false` — видалено, але не затерто. Немає
/// файла — нічого й робити.
///
/// Каталог синхронізується **до** затирання, і без цього воно не починається: обмін іменами міг
/// статись, але ще не дійти до диска. Тоді після збою живлення ім'я `header` вказувало б на
/// затертий файл, а іншого заголовка немає.
fn wipe_and_remove(dir: &OwnedFd, name: &str) -> Result<bool, DataDirError> {
    if matches!(
        statat(dir, name, AtFlags::SYMLINK_NOFOLLOW),
        Err(Errno::NOENT)
    ) {
        return Ok(true);
    }
    fsync(dir)?;
    let wiped = open_to_wipe(dir, name).is_some_and(|fd| wipe(&fd));
    remove(dir, name)?;
    fsync(dir)?;
    Ok(wiped)
}

/// Звичайний файл на запис; посилання, FIFO чи каталог — `None`.
fn open_to_wipe(dir: &OwnedFd, name: &str) -> Option<OwnedFd> {
    let flags = OFlags::WRONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let fd = openat(dir, name, flags, Mode::empty()).ok()?;
    let stat = fstat(&fd).ok()?;
    (FileType::from_raw_mode(stat.st_mode) == FileType::RegularFile).then_some(fd)
}

/// Нулі поверх вмісту, на місці, і `fsync`.
fn wipe(fd: &OwnedFd) -> bool {
    let len = fstat(fd).map_or(0, |stat| usize::try_from(stat.st_size).unwrap_or(0));
    let zeros = [0u8; WIPE_MAX];
    let done = write_all(fd, zeros.get(..len.min(WIPE_MAX)).unwrap_or(&zeros));
    done.is_ok() && fsync(fd).is_ok() && len <= WIPE_MAX
}

fn write_all(fd: &OwnedFd, mut rest: &[u8]) -> Result<(), DataDirError> {
    while !rest.is_empty() {
        match write(fd, rest) {
            Ok(0) => return Err(DataDirError::Os(0)),
            Ok(n) => rest = rest.get(n..).ok_or(DataDirError::WrongLength)?,
            Err(Errno::INTR) => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

pub(crate) fn remove(dir: &OwnedFd, name: &str) -> Result<(), DataDirError> {
    match unlinkat(dir, name, AtFlags::empty()) {
        Ok(()) | Err(Errno::NOENT) => Ok(()),
        Err(e) => Err(e.into()),
    }
}

/// Піднімається від `base` до `/` через `..` відкритих дескрипторів: це справжні предки, хоч
/// через які symlink прийшов шлях. Хто пише в предка, може перейменувати в ньому наш каталог і
/// підкласти свій, а власник предка сам дасть собі права, тож власник — лише root чи ми. У
/// «липкому» каталозі (`/tmp`) чужого не перейменувати.
fn check_ancestors(base: &OwnedFd) -> Result<Ancestors, DataDirError> {
    let mut result = Ancestors::Private;
    let mut stat = fstat(base)?;
    let mut current: Option<OwnedFd> = None;
    for _ in 0..MAX_DEPTH {
        if judge(&stat, geteuid().as_raw())? == Ancestors::GroupWritable {
            result = Ancestors::GroupWritable;
        }
        let parent = openat(
            current.as_ref().unwrap_or(base),
            "..",
            OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
        )?;
        let above = fstat(&parent)?;
        // `..` кореня — сам корінь.
        if (above.st_dev, above.st_ino) == (stat.st_dev, stat.st_ino) {
            return Ok(result);
        }
        stat = above;
        current = Some(parent);
    }
    Err(Errno::LOOP.into())
}

fn judge(stat: &Stat, euid: u32) -> Result<Ancestors, DataDirError> {
    if stat.st_uid != 0 && stat.st_uid != euid {
        return Err(DataDirError::WrongOwner);
    }
    let mode = Mode::from_raw_mode(stat.st_mode);
    if mode.contains(Mode::SVTX) {
        Ok(Ancestors::Private)
    } else if mode.contains(Mode::WOTH) {
        Err(DataDirError::WritableByOthers)
    } else if mode.contains(Mode::WGRP) {
        Ok(Ancestors::GroupWritable)
    } else {
        Ok(Ancestors::Private)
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
pub(crate) mod tests {
    use std::fs;
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// Тимчасовий каталог без зовнішніх крейтів; прибирається в `Drop`.
    pub(crate) struct Scratch(pub(crate) PathBuf);

    impl Scratch {
        pub(crate) fn new() -> Self {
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

    fn chmod(path: &Path, mode: u32) {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn ancestors_writable_by_others_are_refused_or_reported() {
        let s = Scratch::new();
        chmod(&s.0, 0o755);
        let middle = s.0.join("middle");
        let base = middle.join("share");
        assert_eq!(
            DataDir::open_in(&base).unwrap().ancestors(),
            Ancestors::Private
        );
        for dir in [&middle, &base] {
            chmod(dir, 0o777);
            assert_eq!(
                DataDir::open_in(&base).unwrap_err(),
                DataDirError::WritableByOthers
            );
            // «Липкий» біт забороняє чужим перейменовувати наше.
            chmod(dir, 0o1777);
            assert_eq!(
                DataDir::open_in(&base).unwrap().ancestors(),
                Ancestors::Private
            );
            chmod(dir, 0o770);
            assert_eq!(
                DataDir::open_in(&base).unwrap().ancestors(),
                Ancestors::GroupWritable
            );
            chmod(dir, 0o700);
        }
    }

    #[test]
    fn ancestors_are_physical_even_through_a_symlink() {
        let s = Scratch::new();
        chmod(&s.0, 0o755);
        let open = s.0.join("open");
        fs::create_dir_all(open.join("share")).unwrap();
        chmod(&open, 0o777);
        chmod(&open.join("share"), 0o700);
        symlink(open.join("share"), s.0.join("link")).unwrap();
        assert_eq!(
            DataDir::open_in(&s.0.join("link")).unwrap_err(),
            DataDirError::WritableByOthers
        );
    }

    #[test]
    fn foreign_owner_is_refused() {
        let s = Scratch::new();
        let stat = rustix::fs::stat(&s.0).unwrap();
        let me = geteuid().as_raw();
        assert!(judge(&stat, me).is_ok());
        // Той самий каталог очима іншого користувача.
        if me != 0 {
            assert_eq!(judge(&stat, me + 1), Err(DataDirError::WrongOwner));
        }
    }

    #[test]
    fn small_files_are_replaced_whole() {
        let s = Scratch::new();
        let dir = DataDir::open_in(&s.0).unwrap();
        let path = s.0.join(DIR_NAME);
        let mut out = [0u8; 4096];
        assert_eq!(dir.read_small(SmallFile::Header, &mut out), Ok(false));
        let _ = dir.replace_small(SmallFile::Header, &[1; 4096]).unwrap();
        let first = fs::metadata(path.join("header")).unwrap();
        assert_eq!(first.mode() & 0o777, 0o600);
        // Залишок обірваного запису не заважає.
        fs::write(path.join(".header.new"), b"torn").unwrap();
        let _ = dir.replace_small(SmallFile::Header, &[2; 4096]).unwrap();
        assert_eq!(dir.read_small(SmallFile::Header, &mut out), Ok(true));
        assert_eq!(out, [2; 4096]);
        assert!(!path.join(".header.new").exists());
        assert_eq!(
            dir.read_small(SmallFile::Header, &mut [0; 4095]),
            Err(DataDirError::WrongLength)
        );
        let _ = dir.remove_small(SmallFile::Header).unwrap();
        let _ = dir.remove_small(SmallFile::Header).unwrap();
        assert_eq!(dir.read_small(SmallFile::Header, &mut out), Ok(false));
    }

    /// Друге ім'я показує, що сталося з блоками файла після заміни.
    #[test]
    fn replaced_and_removed_headers_are_wiped() {
        let s = Scratch::new();
        let dir = DataDir::open_in(&s.0).unwrap();
        let path = s.0.join(DIR_NAME);
        let header = path.join("header");
        let keep = |name: &str| {
            let kept = s.0.join(name);
            fs::hard_link(&header, &kept).unwrap();
            kept
        };
        let replace = |byte| dir.replace_small(SmallFile::Header, &[byte; 4096]);
        assert_eq!(replace(1), Ok(Replaced::OldWiped));
        let first = keep("first");
        assert_eq!(replace(2), Ok(Replaced::OldWiped));
        assert_eq!(fs::read(&first).unwrap(), [0; 4096]);
        assert_eq!(fs::read(&header).unwrap(), [2; 4096]);

        // Файлова система без обміну іменами.
        let second = keep("second");
        fs::write(path.join(".header.new"), [3; 4096]).unwrap();
        assert_eq!(
            dir.swap_without_exchange(SmallFile::Header),
            Ok(Replaced::OldWiped)
        );
        assert_eq!(fs::read(&second).unwrap(), [0; 4096]);
        assert_eq!(fs::read(&header).unwrap(), [3; 4096]);

        let third = keep("third");
        assert_eq!(dir.remove_small(SmallFile::Header), Ok(Replaced::OldWiped));
        assert_eq!(fs::read(&third).unwrap(), [0; 4096]);
        assert!(!header.exists() && !path.join(".header.new").exists());
    }

    /// Процес загинув між обміном імен і затиранням: старий заголовок — під тимчасовим ім'ям.
    #[test]
    fn interrupted_replacement_is_finished_on_open() {
        let s = Scratch::new();
        drop(DataDir::open_in(&s.0).unwrap());
        let path = s.0.join(DIR_NAME);
        let old = s.0.join("old");
        fs::write(&old, [1; 4096]).unwrap();
        fs::hard_link(&old, path.join(".header.new")).unwrap();
        fs::write(path.join("header"), [2; 4096]).unwrap();
        let _dir = DataDir::open_in(&s.0).unwrap();
        assert_eq!(fs::read(&old).unwrap(), [0; 4096]);
        assert_eq!(fs::read(path.join("header")).unwrap(), [2; 4096]);
        assert!(!path.join(".header.new").exists());
    }

    #[test]
    fn torn_temporary_is_removed_on_open() {
        let s = Scratch::new();
        drop(DataDir::open_in(&s.0).unwrap());
        let torn = s.0.join(DIR_NAME).join(".attempts.new");
        fs::write(&torn, b"torn").unwrap();
        let _dir = DataDir::open_in(&s.0).unwrap();
        assert!(!torn.exists());
    }

    #[test]
    fn symlinks_in_place_of_small_files_are_not_followed() {
        let s = Scratch::new();
        let dir = DataDir::open_in(&s.0).unwrap();
        let path = s.0.join(DIR_NAME);
        let target = s.0.join("target");
        fs::write(&target, [7; 16]).unwrap();
        symlink(&target, path.join("header")).unwrap();
        symlink(&target, path.join(".header.new")).unwrap();
        assert_eq!(
            dir.read_small(SmallFile::Header, &mut [0; 16]),
            Err(DataDirError::NotADirectory)
        );
        // Посилання затерти не можна — лише прибрати.
        assert_eq!(
            dir.replace_small(SmallFile::Header, &[9; 16]),
            Ok(Replaced::OldLeft)
        );
        assert_eq!(fs::read(&target).unwrap(), [7; 16]);
        assert!(fs::symlink_metadata(path.join("header")).unwrap().is_file());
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
