//! Файл контейнера в каталозі даних (`ARCHITECTURE.md` §5). Що в ньому — справа `kg-store`; тут
//! лише ім'я, права й те, чи файлова система перезаписує блоки на місці.

use std::fmt;
use std::fs::File;
use std::os::fd::{AsFd, OwnedFd};

use rustix::fs::{
    AtFlags, FileType, IFlags, Mode, OFlags, RenameFlags, fstat, fstatfs, fstatvfs, fsync,
    ioctl_getflags, ioctl_setflags, openat, renameat, renameat_with, statat,
};
use rustix::io::Errno;

use crate::datadir::{DataDir, DataDirError, remove};

/// Ім'я однакове в кожного встановлення (інваріант 18).
const CONTAINER: &str = "container";
/// Наповнення триває хвилинами, тож іде під іншим ім'ям: обірване прибирає наступний запуск.
pub(crate) const CONTAINER_TEMPORARY: &str = ".container.new";

/// Магічні числа `statfs` (`linux/magic.h`; bcachefs і ZFS — з їхніх модулів).
const BTRFS: u32 = 0x9123_683E;
const IN_PLACE: [u32; 3] = [
    0xEF53,      // ext2, ext3, ext4
    0x5846_5342, // XFS
    0x0102_1994, // tmpfs
];
const COPY_ON_WRITE: [u32; 4] = [
    0xCA45_1A4E, // bcachefs
    0x2FC1_2FC1, // ZFS
    0xF2F5_2010, // F2FS: журнальна
    0x3434,      // NILFS2
];

/// Чи лишає файлова система старий вміст перезаписаного блока. Від цього залежить, чи справді
/// зникає затерте, — для статусу в налаштуваннях (рішення власника 15/12/2026).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overwrite {
    /// Пише на місці, доки файла немає у знімку файлової системи. Не видно звідси: ext4 з
    /// `data=journal` (вміст іде ще й у журнал) і копії XFS через `cp --reflink`.
    InPlace,
    /// Пише в нове місце: старі шифротексти лишаються у вільному просторі.
    Copies,
    /// Невідома файлова система: обіцяти не можна.
    Unknown,
}

/// Порожній файл майбутнього контейнера під тимчасовим ім'ям. Кинутий без
/// [`publish`](Self::publish) — видаляється.
pub struct NewContainer<'a> {
    dir: &'a DataDir,
    file: File,
    published: bool,
}

// `Debug` у `File` друкує шлях, а в ньому — ім'я користувача (інваріант 8).
impl fmt::Debug for NewContainer<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("NewContainer(..)")
    }
}

impl DataDir {
    /// Створює порожній файл під тимчасовим ім'ям; на btrfs — з NOCOW: її ставлять лише
    /// порожньому файлу. Не поставилась — не помилка: про це скаже
    /// [`container_overwrite`](Self::container_overwrite).
    ///
    /// # Errors
    /// [`DataDirError::Exists`] — контейнер уже є; [`DataDirError::Os`].
    pub fn new_container(&self) -> Result<NewContainer<'_>, DataDirError> {
        if self.open_container()?.is_some() {
            return Err(DataDirError::Exists);
        }
        remove(&self.fd, CONTAINER_TEMPORARY)?;
        let flags =
            OFlags::RDWR | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let mode = Mode::from_raw_mode(0o600);
        let fd = openat(&self.fd, CONTAINER_TEMPORARY, flags, mode)?;
        let new = NewContainer {
            dir: self,
            file: File::from(fd),
            published: false,
        };
        no_cow(&new.file);
        Ok(new)
    }

    /// Відкриває контейнер на читання й запис; `None` — його немає.
    ///
    /// # Errors
    /// [`DataDirError::NotADirectory`] — на його місці symlink чи не звичайний файл;
    /// [`DataDirError::Os`].
    pub fn open_container(&self) -> Result<Option<File>, DataDirError> {
        let flags = OFlags::RDWR | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        let fd = match openat(&self.fd, CONTAINER, flags, Mode::empty()) {
            Ok(fd) => fd,
            Err(Errno::NOENT) => return Ok(None),
            Err(Errno::LOOP | Errno::ISDIR) => return Err(DataDirError::NotADirectory),
            Err(e) => return Err(e.into()),
        };
        if FileType::from_raw_mode(fstat(&fd)?.st_mode) != FileType::RegularFile {
            return Err(DataDirError::NotADirectory);
        }
        Ok(Some(File::from(fd)))
    }

    /// Видаляє контейнер і фіксує це на диску. Стирання — не тут: його дає знищення ключів
    /// (інваріант 5).
    ///
    /// # Errors
    /// [`DataDirError::Os`].
    pub fn remove_container(&self) -> Result<(), DataDirError> {
        remove(&self.fd, CONTAINER)?;
        fsync(&self.fd)?;
        Ok(())
    }

    /// Чи затирає перезапис старий вміст файла контейнера.
    ///
    /// # Errors
    /// [`DataDirError::Os`].
    pub fn container_overwrite(file: &File) -> Result<Overwrite, DataDirError> {
        overwrite(file)
    }

    /// Скільки байтів вільно для нас у файловій системі каталогу: від цього залежить розмір
    /// нового контейнера.
    ///
    /// # Errors
    /// [`DataDirError::Os`].
    pub fn free_space(&self) -> Result<u64, DataDirError> {
        let stat = fstatvfs(&self.fd)?;
        Ok(stat.f_bavail.saturating_mul(stat.f_frsize))
    }
}

impl NewContainer<'_> {
    /// Файл для наповнення.
    #[must_use]
    pub const fn file(&self) -> &File {
        &self.file
    }

    /// Дає наповненому файлу справжнє ім'я: `fsync` → `rename` → `fsync` каталогу.
    ///
    /// # Errors
    /// [`DataDirError::Exists`]; [`DataDirError::Os`].
    pub fn publish(mut self) -> Result<File, DataDirError> {
        let dir = &self.dir.fd;
        fsync(&self.file)?;
        let file = self.file.try_clone();
        let file = file.map_err(|e| DataDirError::Os(e.raw_os_error().unwrap_or(0)))?;
        match renameat_with(
            dir,
            CONTAINER_TEMPORARY,
            dir,
            CONTAINER,
            RenameFlags::NOREPLACE,
        ) {
            Ok(()) => {}
            Err(Errno::EXIST) => return Err(DataDirError::Exists),
            // NFS, частина FUSE й старі ZFS прапорця не знають.
            Err(Errno::INVAL | Errno::NOSYS | Errno::NOTSUP) => rename_if_absent(dir)?,
            Err(e) => return Err(e.into()),
        }
        self.published = true;
        fsync(dir)?;
        Ok(file)
    }
}

impl Drop for NewContainer<'_> {
    fn drop(&mut self) {
        if !self.published {
            let _ = remove(&self.dir.fd, CONTAINER_TEMPORARY);
        }
    }
}

/// Перевірка й перейменування окремо: між ними нікого, бо каталог — під замком `.lock`.
fn rename_if_absent(dir: &OwnedFd) -> Result<(), DataDirError> {
    match statat(dir, CONTAINER, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(_) => Err(DataDirError::Exists),
        Err(Errno::NOENT) => Ok(renameat(dir, CONTAINER_TEMPORARY, dir, CONTAINER)?),
        Err(e) => Err(e.into()),
    }
}

/// На btrfs просить перезаписувати файл на місці. Діє лише на порожній файл; не вийшло — не
/// помилка: затирання там просто нічого не дасть.
pub(crate) fn no_cow(file: &impl AsFd) {
    if magic(file).is_ok_and(|magic| magic == BTRFS)
        && let Ok(flags) = ioctl_getflags(file)
    {
        let _ = ioctl_setflags(file, flags | IFlags::NOCOW);
    }
}

fn magic(file: &impl AsFd) -> Result<u32, DataDirError> {
    // Магія — 32 біти, хоч поле й ширше та зі знаком на частині архітектур.
    let [a, b, c, d, ..] = fstatfs(file)?.f_type.to_le_bytes();
    Ok(u32::from_le_bytes([a, b, c, d]))
}

pub(crate) fn overwrite(file: &impl AsFd) -> Result<Overwrite, DataDirError> {
    let magic = magic(file)?;
    let nocow =
        magic == BTRFS && ioctl_getflags(file).is_ok_and(|flags| flags.contains(IFlags::NOCOW));
    Ok(judge(magic, nocow))
}

fn judge(magic: u32, nocow: bool) -> Overwrite {
    if IN_PLACE.contains(&magic) || (magic == BTRFS && nocow) {
        Overwrite::InPlace
    } else if COPY_ON_WRITE.contains(&magic) || magic == BTRFS {
        Overwrite::Copies
    } else {
        Overwrite::Unknown
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Write;
    use std::os::unix::fs::{PermissionsExt, symlink};

    use super::*;
    use crate::datadir::tests::Scratch;

    #[test]
    fn published_container_opens_and_is_not_replaced() {
        let s = Scratch::new();
        let dir = DataDir::open_in(&s.0).unwrap();
        let path = s.0.join("kilogram");
        assert!(dir.open_container().unwrap().is_none());
        assert!(dir.free_space().unwrap() > 0);

        let abandoned = dir.new_container().unwrap();
        assert!(path.join(CONTAINER_TEMPORARY).exists());
        drop(abandoned);
        assert!(!path.join(CONTAINER_TEMPORARY).exists());

        let new = dir.new_container().unwrap();
        new.file().write_all(b"noise").unwrap();
        assert!(dir.open_container().unwrap().is_none());
        let file = new.publish().unwrap();
        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::read(path.join(CONTAINER)).unwrap(), b"noise");
        assert!(dir.open_container().unwrap().is_some());
        DataDir::container_overwrite(&file).unwrap();
        assert_eq!(dir.new_container().unwrap_err(), DataDirError::Exists);

        dir.remove_container().unwrap();
        dir.remove_container().unwrap();
        // Хтось поставив файл, поки йшло наповнення: він лишається.
        let new = dir.new_container().unwrap();
        fs::write(path.join(CONTAINER), b"other").unwrap();
        assert_eq!(new.publish().unwrap_err(), DataDirError::Exists);
        assert_eq!(fs::read(path.join(CONTAINER)).unwrap(), b"other");
        assert!(!path.join(CONTAINER_TEMPORARY).exists());
    }

    #[test]
    fn publishing_without_noreplace_keeps_the_existing_file() {
        let s = Scratch::new();
        let dir = DataDir::open_in(&s.0).unwrap();
        let path = s.0.join("kilogram").join(CONTAINER);
        let new = dir.new_container().unwrap();
        assert_eq!(format!("{new:?}"), "NewContainer(..)");
        fs::write(&path, b"other").unwrap();
        assert_eq!(rename_if_absent(&dir.fd), Err(DataDirError::Exists));
        fs::remove_file(&path).unwrap();
        rename_if_absent(&dir.fd).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"");
    }

    #[test]
    fn interrupted_fill_is_removed_on_start() {
        let s = Scratch::new();
        let torn = s.0.join("kilogram").join(CONTAINER_TEMPORARY);
        drop(DataDir::open_in(&s.0).unwrap());
        fs::write(&torn, b"torn").unwrap();
        let _dir = DataDir::open_in(&s.0).unwrap();
        assert!(!torn.exists());
    }

    #[test]
    fn symlink_or_directory_is_not_a_container() {
        let s = Scratch::new();
        let dir = DataDir::open_in(&s.0).unwrap();
        let path = s.0.join("kilogram").join(CONTAINER);
        symlink(s.0.join("target"), &path).unwrap();
        for _ in 0..2 {
            assert_eq!(
                dir.open_container().unwrap_err(),
                DataDirError::NotADirectory
            );
            assert_eq!(
                dir.new_container().unwrap_err(),
                DataDirError::NotADirectory
            );
            // Друге коло — каталог на тому самому місці.
            let _ = fs::remove_file(&path);
            let _ = fs::create_dir(&path);
        }
    }

    #[test]
    fn file_systems_are_judged() {
        assert_eq!(judge(0xEF53, false), Overwrite::InPlace);
        assert_eq!(judge(BTRFS, true), Overwrite::InPlace);
        assert_eq!(judge(BTRFS, false), Overwrite::Copies);
        assert_eq!(judge(0xF2F5_2010, false), Overwrite::Copies);
        assert_eq!(judge(1, false), Overwrite::Unknown);
    }
}
