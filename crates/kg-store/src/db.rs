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
    conn: Connection,
}

impl fmt::Debug for Database {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Database { .. }")
    }
}

impl Database {
    /// Відкриває чи створює базу за `path` ключем `k_db` і доводить схему до останньої
    /// міграції.
    ///
    /// Порядок важливий: перевірка збірки (і `cipher_memory_security`) — до ключа;
    /// `locking_mode = EXCLUSIVE` — до першого читання, інакше WAL-база при повторному
    /// відкритті створила б `-shm`, а його SQLCipher не шифрує.
    pub fn open(path: &Path, k_db: &SecretArray<32>, arena: &Arena) -> Result<Self, StoreError> {
        Self::open_with(path, k_db, arena, MIGRATIONS)
    }

    pub(crate) fn open_with(
        path: &Path,
        k_db: &SecretArray<32>,
        arena: &Arena,
        migrations: &[Migration],
    ) -> Result<Self, StoreError> {
        check_build()?;
        // Без `SQLITE_OPEN_URI` (він є в `OpenFlags::default()`): ім'я файла не розбирається як
        // URI з `?vfs=` чи `?nolock=`. `NOFOLLOW` — symlink на місці бази дає відмову.
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW
            | OpenFlags::SQLITE_OPEN_EXRESCODE;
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
    /// пам'яті SQLCipher. `Err` — база не закрилась, і ядро переходить у суворий режим.
    pub fn close_for_lock(self) -> Result<(), StoreError> {
        let (busy, log): (i64, i64) =
            self.conn
                .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?;
        let closed = self.conn.close().map_err(|_| StoreError::NotClosed);
        if busy != 0 || log != 0 {
            return Err(StoreError::Unexpected);
        }
        closed
    }

    #[cfg(test)]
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
fn configure(conn: &Connection) -> Result<(), StoreError> {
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
mod tests;
