//! VFS SQLite, за якою не файли, а [`Backend`] — том контейнера `kg-store` (ARCHITECTURE.md §5).
//! Увесь `unsafe` між SQLite і рушієм — тут; сам рушій лишається під `forbid(unsafe_code)`.
//!
//! - **Два файли й більше нічого.** База і `-wal`. Будь-який інший (`-journal`, тимчасовий,
//!   super-journal) — `SQLITE_CANTOPEN`: у SQLite немає шляху записати щось повз контейнер
//!   (інваріант 1). Тому порожня база починається з `journal_mode = MEMORY`, а далі — `WAL`:
//!   її перша сторінка інакше пішла б через `-journal`.
//! - **`-shm` немає.** Методи версії 1, без спільної пам'яті: WAL працює лише з
//!   `locking_mode = EXCLUSIVE`, увімкненим до першого читання.
//! - **Без припущення PSOW.** Блок контейнера цілий або втрачений увесь, тож дописати в уже
//!   синхронізовану сторінку журналу не можна: `xSectorSize` = 4096 і жодних властивостей
//!   пристрою — тоді SQLite доповнює транзакцію до межі сектора.
//! - **Реєстрація одна на процес і назавжди**, а томи приєднуються до неї за номером
//!   ([`Mount`]). Вказівник на VFS, що переживе з'єднання, тому не буває висячим, хоч у якому
//!   порядку викликач усе закриє.
//!
//! Помилки — коди: тексту звідси не виходить (інваріант 8).

#![allow(unsafe_code)]

mod shim;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use rusqlite::{Connection, OpenFlags};

/// Який із двох файлів SQLite.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum File {
    /// База.
    Database,
    /// Журнал WAL.
    Wal,
}

/// Чому операція не вдалась.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// Немає місця: SQLite відкотить транзакцію й працюватиме далі.
    Full,
    /// Решта.
    Io,
}

/// Куди SQLite читає й пише.
pub trait Backend: Send + Sync {
    /// Довжина в байтах. Журнал довжини 0 для SQLite не існує.
    ///
    /// # Errors
    /// [`Fault`], як і решта методів.
    fn len(&self, file: File) -> Result<u64, Fault>;
    /// Читає від `offset`; повертає, скільки байтів є. Решту `out` обнуляє VFS.
    ///
    /// # Errors
    /// [`Fault::Io`].
    fn read(&self, file: File, offset: u64, out: &mut [u8]) -> Result<usize, Fault>;
    /// Пише всі байти, за потреби продовжуючи файл.
    ///
    /// # Errors
    /// [`Fault::Full`] — нічого з попереднього не зіпсовано.
    fn write(&self, file: File, offset: u64, data: &[u8]) -> Result<(), Fault>;
    /// Змінює довжину. Журнал до нуля — його видалення.
    ///
    /// # Errors
    /// [`Fault::Io`].
    fn truncate(&self, file: File, len: u64) -> Result<(), Fault>;
    /// Усе записане у файл переживе збій живлення.
    ///
    /// # Errors
    /// [`Fault::Io`].
    fn sync(&self, file: File) -> Result<(), Fault>;
}

/// SQLite не прийняла VFS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unregistered;

impl fmt::Display for Unregistered {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("sqlite refused the vfs")
    }
}

impl std::error::Error for Unregistered {}

type Mounts = BTreeMap<u64, Weak<dyn Backend>>;

static MOUNTS: Mutex<Mounts> = Mutex::new(BTreeMap::new());
static NEXT: AtomicU64 = AtomicU64::new(1);

fn mounts() -> MutexGuard<'static, Mounts> {
    // Карта цілісна після будь-якого зриву: кожна зміна — один виклик.
    MOUNTS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Том, приєднаний до VFS. Поки він живий, його можна відкрити; відкриті файли тримають том
/// самі, тож порядок закриття не важить.
pub struct Mount {
    id: u64,
    backend: Arc<dyn Backend>,
}

impl fmt::Debug for Mount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Mount(..)")
    }
}

impl Mount {
    /// Приєднує том.
    ///
    /// # Errors
    /// [`Unregistered`].
    pub fn new(backend: Arc<dyn Backend>) -> Result<Self, Unregistered> {
        if !shim::register() {
            return Err(Unregistered);
        }
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        mounts().insert(id, Arc::downgrade(&backend));
        Ok(Self { id, backend })
    }

    /// Відкриває базу тома. `flags` — без `SQLITE_OPEN_URI` і `SQLITE_OPEN_MEMORY`.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn open(&self, flags: OpenFlags) -> rusqlite::Result<Connection> {
        let flags = flags - OpenFlags::SQLITE_OPEN_URI - OpenFlags::SQLITE_OPEN_MEMORY;
        Connection::open_with_flags_and_vfs(format!("{PREFIX}{}", self.id), flags, shim::NAME)
    }

    /// Том.
    #[must_use]
    pub fn backend(&self) -> &Arc<dyn Backend> {
        &self.backend
    }
}

impl Drop for Mount {
    fn drop(&mut self) {
        mounts().remove(&self.id);
    }
}

const PREFIX: &str = "kg-";

/// Який файл SQLite назвала: `kg-<номер>` чи `kg-<номер>-wal`.
fn resolve(name: &[u8]) -> Option<(Arc<dyn Backend>, File)> {
    let name = std::str::from_utf8(name).ok()?.strip_prefix(PREFIX)?;
    let (id, file) = match name.strip_suffix("-wal") {
        Some(id) => (id, File::Wal),
        None => (name, File::Database),
    };
    let id: u64 = id.parse().ok()?;
    Some((mounts().get(&id)?.upgrade()?, file))
}
