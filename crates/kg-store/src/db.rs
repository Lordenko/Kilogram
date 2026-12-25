//! База SQLCipher (ARCHITECTURE.md §5): відкриття сирим ключем, прагми й закриття при
//! блокуванні.

use std::cell::RefCell;
use std::fmt;
use std::sync::Arc;

use kg_secmem::{Arena, SecretArray};
use kg_vfs::Mount;
use rusqlite::config::DbConfig;
use rusqlite::{Connection, OpenFlags};

use crate::build::check_build;
use crate::chats::Views;
use crate::error::StoreError;
use crate::migrate::{MIGRATIONS, migrate};
use crate::session::MediaSpace;

/// Довжина сирого ключа в записі SQLCipher: `x'` + 64 шістнадцяткові цифри + `'`.
const RAW_KEY_LEN: usize = 67;

/// Відкрита база. Ключ живе в пам'яті SQLCipher, поки база відкрита: при блокуванні —
/// [`Self::close_for_lock`].
pub struct Database {
    // Поля закриваються в цьому порядку: спершу з'єднання.
    pub(crate) conn: Connection,
    /// Які файли відкривали: на диск — раз, перед закриттям.
    pub(crate) views: Box<RefCell<Views>>,
    space: Option<Arc<dyn MediaSpace>>,
    _mount: Option<Mount>,
}

impl fmt::Debug for Database {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Database { .. }")
    }
}

/// База не закрилась ([`Database::close_for_lock`]).
pub struct CloseError {
    /// Чому.
    pub error: StoreError,
    /// База, якщо лишилась відкритою (`StoreError::NotClosed`): ключ ще в пам'яті SQLCipher, і
    /// викликач вирішує — повторити чи перейти в суворий режим. `None` — закрита, але
    /// контрольна точка не дійшла до кінця.
    pub db: Option<Box<Database>>,
}

impl fmt::Debug for CloseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CloseError")
            .field("error", &self.error)
            .field("still_open", &self.db.is_some())
            .finish()
    }
}

/// База тома, відкрита лише на читання: медіа оголошено, але прагм, міграцій і жодного запису
/// ще не було. Кинута — просто закривається.
pub struct Opening {
    db: Database,
    new: bool,
}

impl fmt::Debug for Opening {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Opening(..)")
    }
}

impl Opening {
    /// Чи том іще без бази: щойно створений або створення обірвалось. Для тома, який уже
    /// працював, це ознака підміненого чи відкоченого файла — вирішує викликач (`AUDIT.md`
    /// S26).
    #[must_use]
    pub const fn is_new(&self) -> bool {
        self.new
    }

    /// Доводить базу до роботи: прагми, міграції, облік обірваних медіа (стирає їх
    /// [`Database::erase_step`]). Кликати після
    /// [`Session::allow_alloc`](crate::Session::allow_alloc): тут уже пишуть.
    ///
    /// # Errors
    /// [`StoreError::Migration`]; помилка SQLite чи контейнера.
    pub fn finish(self) -> Result<Database, StoreError> {
        let mut db = self.db;
        use_wal(&db.conn)?;
        if db.space.is_some() && !self.new {
            settle_wal(&db.conn)?;
        }
        if let Some(space) = &db.space {
            // Контрольна точка — щонайпізніше на половині базового журналу: тоді він не росте, а
            // місця їй досить.
            let pages = (space.wal_base()? >> 1).clamp(1, 1000);
            let set: i64 =
                db.conn
                    .query_row(&format!("PRAGMA wal_autocheckpoint = {pages}"), [], |r| {
                        r.get(0)
                    })?;
            if set != i64::from(pages) {
                return Err(StoreError::Unexpected);
            }
        }
        migrate(&mut db.conn, MIGRATIONS)?;
        if db.space.is_some() {
            db.delete_unfinished()?;
        }
        Ok(db)
    }
}

/// Відкриває базу тома. Порожня — нова (файла, що міг би зникнути, немає: том без бази — це
/// обірване створення). Порядок — правило 9 `.claude/rules/store/kg-store.md`.
pub(crate) fn open_mounted(
    mount: Mount,
    space: Arc<dyn MediaSpace>,
    k_db: &SecretArray<32>,
    arena: &Arena,
) -> Result<Opening, StoreError> {
    check_build()?;
    let empty = mount
        .backend()
        .len(kg_vfs::File::Database)
        .map_err(|_| StoreError::Unexpected)?
        == 0;
    let conn = mount.open(flags(false))?;
    // Контрольна точка — лише явна: інакше закриття бази, яку тільки читали, писало б у том.
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
    let db = Database {
        conn,
        views: Box::default(),
        space: Some(space),
        _mount: Some(mount),
    };
    unlock(&db.conn, k_db, arena)?;
    let mut media = Vec::new();
    if empty {
        // Перша сторінка пишеться ще не через WAL, а файла `-journal` VFS не дає.
        let mode: String = db
            .conn
            .query_row("PRAGMA journal_mode = MEMORY", [], |r| r.get(0))?;
        if mode != "memory" {
            return Err(StoreError::Unexpected);
        }
    } else {
        let version: i64 = db.conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        let version = usize::try_from(version).map_err(|_| StoreError::NewerSchema)?;
        if version > MIGRATIONS.len() {
            // Де лежить медіа новішої схеми, ми не знаємо, тож і розміщувати поруч не можна.
            return Err(StoreError::NewerSchema);
        }
        if version >= crate::media::SINCE {
            media = db.media_extents()?;
        }
        if version >= crate::inbox::SINCE {
            media.extend(db.all_inbox_extents()?);
        }
    }
    db.space()?.claim(&media)?;
    Ok(Opening { db, new: empty })
}

fn flags(create: bool) -> OpenFlags {
    // Без `SQLITE_OPEN_URI` (він є в `OpenFlags::default()`): ім'я файла не розбирається як
    // URI з `?vfs=` чи `?nolock=`.
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_NO_MUTEX
        | OpenFlags::SQLITE_OPEN_NOFOLLOW
        | OpenFlags::SQLITE_OPEN_EXRESCODE;
    if create {
        flags | OpenFlags::SQLITE_OPEN_CREATE
    } else {
        flags
    }
}

/// Ключ → `EXCLUSIVE` → перше читання → захисні прагми. `EXCLUSIVE` — саме до читання: інакше WAL потребував би
/// спільної пам'яті, а `-shm` SQLCipher не шифрує.
fn unlock(conn: &Connection, k_db: &SecretArray<32>, arena: &Arena) -> Result<(), StoreError> {
    set_key(conn, k_db, arena)?;
    let mode: String = conn.query_row("PRAGMA locking_mode = EXCLUSIVE", [], |r| r.get(0))?;
    if mode != "exclusive" {
        return Err(StoreError::Unexpected);
    }
    // Чужий ключ чи не база — `SQLITE_NOTADB`.
    conn.query_row("SELECT count(*) FROM sqlite_schema", [], |r| {
        r.get::<_, i64>(0)
    })?;
    protect(conn)
}

impl Database {
    /// Місце під медіа. `None` — лише база у файлі, тобто в тестах.
    pub(crate) fn space(&self) -> Result<&dyn MediaSpace, StoreError> {
        self.space.as_deref().ok_or(StoreError::Unexpected)
    }

    /// `PRAGMA integrity_check`: довго, на великій базі — хвилини.
    ///
    /// # Errors
    /// [`StoreError::Corrupt`] — база пошкоджена; помилка SQLite.
    pub fn check_integrity(&self) -> Result<(), StoreError> {
        let verdict: String = self
            .conn
            .query_row("PRAGMA integrity_check(1)", [], |r| r.get(0))?;
        if verdict == "ok" {
            Ok(())
        } else {
            // Сам вердикт називає таблиці й сторінки: у помилку він не йде (інваріант 8).
            Err(StoreError::Corrupt)
        }
    }

    /// Блокування: зливає WAL у базу, обрізає `-wal` до нуля й закриває базу — ключ іде з
    /// пам'яті SQLCipher. Закриття пробується завжди, навіть якщо контрольна точка не вдалась;
    /// не закрилась — [`StoreError::NotClosed`] разом із базою, а не тихий витік дескриптора з
    /// ключем усередині.
    pub fn close_for_lock(self) -> Result<(), CloseError> {
        let Self {
            conn,
            views,
            space,
            _mount: mount,
        } = self;
        let checkpoint = conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
            })
            .map_err(StoreError::from)
            .and_then(|(busy, log)| {
                if busy == 0 && log == 0 {
                    Ok(())
                } else {
                    Err(StoreError::Unexpected)
                }
            });
        match conn.close() {
            Err((conn, _)) => Err(CloseError {
                error: StoreError::NotClosed,
                db: Some(Box::new(Self {
                    conn,
                    views,
                    space,
                    _mount: mount,
                })),
            }),
            Ok(()) => checkpoint.map_err(|error| CloseError { error, db: None }),
        }
    }

    /// Зливає журнал: стертого не лишається й у ньому.
    pub(crate) fn truncate_wal(&self) -> Result<(), StoreError> {
        let (busy, log): (i64, i64) =
            self.conn
                .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?;
        if busy == 0 && log == 0 {
            Ok(())
        } else {
            Err(StoreError::Unexpected)
        }
    }

    // Лише для тестів `db::tests`, а вони — лише Unix (див. нижче).
    #[cfg(test)]
    #[cfg(unix)]
    pub(crate) fn conn(&self) -> &Connection {
        &self.conn
    }
}

/// Сирий ключ — через `sqlite3_key_v2`, а не `PRAGMA key`: на помилці розбору rusqlite кладе
/// текст SQL у `Error`, і ключ опинився б у `String`. Запис `x'…'` — в арені й стирається.
/// Зіпсований запис SQLCipher мовчки взяв би за пароль і пропустив би через PBKDF2 — це
/// стереже тест `raw_key_skips_the_kdf`.
fn set_key(conn: &Connection, k_db: &SecretArray<32>, arena: &Arena) -> Result<(), StoreError> {
    let mut record = arena.array::<RAW_KEY_LEN>()?;
    write_raw_key(k_db.expose(), record.expose_mut());
    conn.key(None::<&str>, record.expose(), false)?;
    Ok(())
}

fn write_raw_key(key: &[u8; 32], out: &mut [u8; RAW_KEY_LEN]) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let (head, rest) = out.split_at_mut(2);
    head.copy_from_slice(b"x'");
    let (digits, tail) = rest.split_at_mut(64);
    tail.copy_from_slice(b"'");
    for (pair, byte) in digits.as_chunks_mut::<2>().0.iter_mut().zip(key) {
        let hi = HEX.get(usize::from(byte >> 4)).copied().unwrap_or(b'0');
        let lo = HEX.get(usize::from(byte & 0x0f)).copied().unwrap_or(b'0');
        *pair = [hi, lo];
    }
}

/// Стільки готових запитів тримає з'єднання. Текст кожного — сталий: у кеш не потрапляє жодного
/// значення, лише `?n`.
const STATEMENTS: usize = 128;

/// Прагми, що нічого не пишуть (ARCHITECTURE.md §5): діють уже під час першого читання рядків.
/// Тимчасове — у пам'яті вже збіркою (`TEMP_STORE=3`), а прагма — другий пасок.
fn protect(conn: &Connection) -> Result<(), StoreError> {
    conn.execute_batch(
        "PRAGMA cipher_log_level = NONE;
         PRAGMA temp_store = MEMORY;
         PRAGMA secure_delete = ON;
         PRAGMA synchronous = FULL;
         PRAGMA cell_size_check = ON;",
    )?;
    // Розбір запиту тут дорожчий за саме читання: SQLCipher блокує в пам'яті й затирає кожне
    // виділення (`AUDIT.md` D261). Кеш скидає значення з запиту, щойно його виконано, а сам
    // зникає із закриттям бази.
    conn.set_prepared_statement_cache_capacity(STATEMENTS);
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)?;
    // Без FULL закомічене могло б лишитись у пам'яті, а транзакція — не доповнена до межі
    // сторінки: тоді наступна ризикувала б нею (`container/object.rs`).
    let synchronous: i64 = conn.query_row("PRAGMA synchronous", [], |r| r.get(0))?;
    if synchronous == 2 {
        Ok(())
    } else {
        Err(StoreError::Unexpected)
    }
}

/// Зливає журнал, відновлений після збою, до першого запису в нього (`AUDIT.md` S34). Хвіст
/// доповнення останньої транзакції міг не дійти до диска, і тоді наступна дописувала б у
/// сторінку, де лежить кінець уже підтвердженої: обрив посеред запису забрав би обидві.
/// Контрольна точка в журнал не пише.
fn settle_wal(conn: &Connection) -> Result<(), StoreError> {
    let done = conn
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
        })
        .map_err(StoreError::from);
    match done {
        Ok((0, 0)) => Ok(()),
        // Місце під сторінки журналу зайнято наперед (`AUDIT.md` S35), тож сюди не дійде; а якби
        // дійшло — краще база з ризиком другого збою, ніж жодної.
        Err(StoreError::Sqlite { extended }) if extended == rusqlite::ffi::SQLITE_FULL => Ok(()),
        Ok(_) => Err(StoreError::Unexpected),
        Err(e) => Err(e),
    }
}

/// Журнал — WAL, який після контрольної точки обрізається до нуля. Перший раз це пише в базу.
fn use_wal(conn: &Connection) -> Result<(), StoreError> {
    let journal: String = conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
    if journal != "wal" {
        return Err(StoreError::Unexpected);
    }
    let limit: i64 = conn.query_row("PRAGMA journal_size_limit = 0", [], |r| r.get(0))?;
    if limit != 0 {
        return Err(StoreError::Unexpected);
    }
    Ok(())
}

// Арени `kg-secmem` на Windows ще немає (`AUDIT.md` D23) — базу там не відкрити.
#[cfg(test)]
#[cfg(unix)]
#[allow(clippy::indexing_slicing, clippy::arithmetic_side_effects)]
pub(crate) mod tests;
