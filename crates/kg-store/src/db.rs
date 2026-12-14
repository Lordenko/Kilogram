//! База SQLCipher (ARCHITECTURE.md §5): відкриття сирим ключем, прагми й закриття при
//! блокуванні.

use std::fmt;
use std::path::Path;

use kg_secmem::{Arena, SecretArray};
use rusqlite::config::DbConfig;
use rusqlite::{Connection, OpenFlags};

use crate::build::check_build;
use crate::error::StoreError;
use crate::migrate::{MIGRATIONS, Migration, migrate};

/// Довжина сирого ключа в записі SQLCipher: `x'` + 64 шістнадцяткові цифри + `'`.
const RAW_KEY_LEN: usize = 67;

/// Відкрита база. Ключ живе в пам'яті SQLCipher, поки база відкрита: при блокуванні —
/// [`Self::close_for_lock`].
pub struct Database {
    pub(crate) conn: Connection,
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
    pub db: Option<Database>,
}

impl fmt::Debug for CloseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CloseError")
            .field("error", &self.error)
            .field("still_open", &self.db.is_some())
            .finish()
    }
}

impl Database {
    /// Створює нову базу за `path`. Файл на цьому місці — [`StoreError::Exists`]: стара база
    /// не перезаписується й не підміняється новою.
    pub fn create(path: &Path, k_db: &SecretArray<32>, arena: &Arena) -> Result<Self, StoreError> {
        if path.symlink_metadata().is_ok() {
            return Err(StoreError::Exists);
        }
        Self::open_with(path, k_db, arena, MIGRATIONS, true)
    }

    /// Відкриває наявну базу ключем `k_db` і доводить схему до останньої міграції. Немає
    /// файла — [`StoreError::Missing`], а не нова порожня база: видалення чи перейменування
    /// бази не має виглядати як перший запуск.
    ///
    /// Порядок важливий: перевірка збірки (і `cipher_memory_security`) — до ключа;
    /// `locking_mode = EXCLUSIVE` — до першого читання, інакше WAL-база при повторному
    /// відкритті створила б `-shm`, а його SQLCipher не шифрує.
    pub fn open(path: &Path, k_db: &SecretArray<32>, arena: &Arena) -> Result<Self, StoreError> {
        if path.symlink_metadata().is_err() {
            return Err(StoreError::Missing);
        }
        Self::open_with(path, k_db, arena, MIGRATIONS, false)
    }

    pub(crate) fn open_with(
        path: &Path,
        k_db: &SecretArray<32>,
        arena: &Arena,
        migrations: &[Migration],
        create: bool,
    ) -> Result<Self, StoreError> {
        check_build()?;
        // Без `SQLITE_OPEN_URI` (він є в `OpenFlags::default()`): ім'я файла не розбирається як
        // URI з `?vfs=` чи `?nolock=`. `NOFOLLOW` на Unix відмовляє, якщо symlink — будь-який
        // компонент шляху (SQLite розгортає шлях сам); на Windows його немає (`AUDIT.md` D31).
        let mut flags = OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW
            | OpenFlags::SQLITE_OPEN_EXRESCODE;
        if create {
            flags |= OpenFlags::SQLITE_OPEN_CREATE;
        }
        let mut conn = Connection::open_with_flags(path, flags)?;
        set_key(&conn, k_db, arena)?;
        let mode: String = conn.query_row("PRAGMA locking_mode = EXCLUSIVE", [], |r| r.get(0))?;
        if mode != "exclusive" {
            return Err(StoreError::Unexpected);
        }
        // Перше читання: чужий ключ чи не база — `SQLITE_NOTADB`.
        conn.query_row("SELECT count(*) FROM sqlite_schema", [], |r| {
            r.get::<_, i64>(0)
        })?;
        configure(&conn)?;
        migrate(&mut conn, migrations)?;
        Ok(Self { conn })
    }

    /// Блокування: зливає WAL у базу, обрізає `-wal` до нуля й закриває базу — ключ іде з
    /// пам'яті SQLCipher. Закриття пробується завжди, навіть якщо контрольна точка не вдалась;
    /// не закрилась — [`StoreError::NotClosed`] разом із базою, а не тихий витік дескриптора з
    /// ключем усередині.
    pub fn close_for_lock(self) -> Result<(), CloseError> {
        let checkpoint = self
            .conn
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
        match self.conn.close() {
            Err((conn, _)) => Err(CloseError {
                error: StoreError::NotClosed,
                db: Some(Self { conn }),
            }),
            Ok(()) => checkpoint.map_err(|error| CloseError { error, db: None }),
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

/// Прагми бази (ARCHITECTURE.md §5). Тимчасове — у пам'яті вже збіркою (`TEMP_STORE=3`), а
/// прагма — другий пасок.
pub(crate) fn configure(conn: &Connection) -> Result<(), StoreError> {
    conn.execute_batch(
        "PRAGMA cipher_log_level = NONE;
         PRAGMA temp_store = MEMORY;
         PRAGMA secure_delete = ON;
         PRAGMA cell_size_check = ON;",
    )?;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)?;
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
