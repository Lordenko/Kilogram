//! Бази у тимчасовому каталозі: ключ, файли поруч, канарки на диску й у пам'яті.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use kg_secmem::Arena;
use rusqlite::{Connection, params};

use super::*;
use crate::migrate::{Migration, migrate};

/// Усі прагми разом.
pub(crate) fn configure(conn: &Connection) -> Result<(), StoreError> {
    protect(conn)?;
    use_wal(conn)
}

/// База у звичайному файлі. У застосунку такої немає — бази живуть у контейнері, — а тут на
/// диску видно, що саме пише SQLCipher з нашими прагмами.
impl Database {
    pub(crate) fn create(
        path: &Path,
        k_db: &SecretArray<32>,
        arena: &Arena,
    ) -> Result<Self, StoreError> {
        Self::open_by(path, k_db, arena, true, prepare)
    }

    pub(crate) fn open(
        path: &Path,
        k_db: &SecretArray<32>,
        arena: &Arena,
    ) -> Result<Self, StoreError> {
        Self::open_by(path, k_db, arena, false, prepare)
    }

    pub(crate) fn open_with(
        path: &Path,
        k_db: &SecretArray<32>,
        arena: &Arena,
        migrations: &[Migration],
        create: bool,
    ) -> Result<Self, StoreError> {
        Self::open_by(path, k_db, arena, create, |conn| migrate(conn, migrations))
    }

    fn open_by(
        path: &Path,
        k_db: &SecretArray<32>,
        arena: &Arena,
        create: bool,
        schema: impl FnOnce(&mut Connection) -> Result<(), StoreError>,
    ) -> Result<Self, StoreError> {
        check_build()?;
        let mut conn = Connection::open_with_flags(path, flags(create))?;
        unlock(&conn, k_db, arena)?;
        configure(&conn)?;
        schema(&mut conn)?;
        Ok(Self {
            conn,
            views: Box::default(),
            space: None,
            _mount: None,
        })
    }
}

/// Каталог тесту; прибирається з `Drop`.
pub(crate) struct Dir(pub(crate) PathBuf);

impl Dir {
    pub(crate) fn new(name: &str) -> Self {
        // Тести йдуть разом, і однакова назва в двох із них стерла б базу одного (`AUDIT.md` D210).
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let (process, own) = (std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let p = std::env::temp_dir().join(format!("kg-store-{name}-{process}-{own}"));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir(&p).unwrap();
        Self(p)
    }

    pub(crate) fn db(&self) -> PathBuf {
        self.0.join("db")
    }

    pub(crate) fn side(&self, suffix: &str) -> PathBuf {
        self.0.join(format!("db{suffix}"))
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn arena() -> Arena {
    arena_of(kg_secmem::DEFAULT_CAPACITY)
}

/// Тести йдуть паралельно, а заблокованої пам'яті на процес — 8 МіБ: немає — інший її ось-ось
/// віддасть (`AUDIT.md` W22, W24).
pub(crate) fn arena_of(capacity: usize) -> Arena {
    for _ in 0..600 {
        if let Ok(arena) = Arena::new(capacity) {
            return arena;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    Arena::new(capacity).unwrap()
}

pub(crate) fn key(arena: &Arena, byte: u8) -> SecretArray<32> {
    let mut k = arena.array::<32>().unwrap();
    k.expose_mut().fill(byte);
    k
}

fn hex(byte: u8) -> String {
    format!("{byte:02x}").repeat(32)
}

/// Унікальна канарка: щоб збіг не прийшов з іншого тесту чи запуску.
pub(crate) fn canary(tag: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("KG-CANARY-{tag}-{nanos:x}-{:x}", std::process::id())
}

pub(crate) fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

pub(crate) fn file_has(path: &Path, needle: &str) -> bool {
    fs::read(path).is_ok_and(|b| contains(&b, needle.as_bytes()))
}

#[test]
fn raw_key_record_is_exact() {
    let mut out = [0u8; RAW_KEY_LEN];
    let mut k = [0u8; 32];
    k[0] = 0xab;
    k[31] = 0x01;
    write_raw_key(&k, &mut out);
    let expect = format!("x'ab{}01'", "00".repeat(30));
    assert_eq!(&out[..], expect.as_bytes());
}

#[test]
fn reopen_and_wrong_key() {
    let dir = Dir::new("reopen");
    let arena = arena();
    let db = Database::create(&dir.db(), &key(&arena, 7), &arena).unwrap();
    db.conn()
        .execute_batch("CREATE TABLE t (v TEXT); INSERT INTO t VALUES ('one');")
        .unwrap();
    db.close_for_lock().unwrap();

    let db = Database::open(&dir.db(), &key(&arena, 7), &arena).unwrap();
    let v: String = db
        .conn()
        .query_row("SELECT v FROM t", [], |r| r.get(0))
        .unwrap();
    assert_eq!(v, "one");
    db.close_for_lock().unwrap();

    let err = Database::open(&dir.db(), &key(&arena, 8), &arena).unwrap_err();
    assert_eq!(err, StoreError::Unauthentic);
    // Помилка не несе ключа (інваріант 8).
    for text in [format!("{err}"), format!("{err:?}")] {
        assert!(!text.contains(&hex(8)) && !text.contains(&hex(7)), "{text}");
    }
}

#[test]
fn raw_key_skips_the_kdf() {
    let dir = Dir::new("rawkey");
    let arena = arena();
    let db = Database::create(&dir.db(), &key(&arena, 0x3c), &arena).unwrap();
    db.conn().execute_batch("CREATE TABLE t (v)").unwrap();
    db.close_for_lock().unwrap();
    // Сирий ключ PBKDF2 не проходить, тож число ітерацій не важить. Якби запис `x'…'` пішов як
    // пароль, ключ із `kdf_iter = 1` був би іншим і база не відкрилась би.
    let c = Connection::open(dir.db()).unwrap();
    c.execute_batch(&format!(
        "PRAGMA key = \"x'{}'\"; PRAGMA kdf_iter = 1;",
        hex(0x3c)
    ))
    .unwrap();
    let n: i64 = c
        .query_row(
            "SELECT count(*) FROM sqlite_schema WHERE name = 't'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 1);
}

#[test]
fn not_a_database_is_unauthentic() {
    let dir = Dir::new("garbage");
    fs::write(dir.db(), vec![0x55; 8192]).unwrap();
    let arena = arena();
    assert_eq!(
        Database::open(&dir.db(), &key(&arena, 1), &arena).unwrap_err(),
        StoreError::Unauthentic
    );
}

#[test]
fn file_canary_and_side_files() {
    let dir = Dir::new("files");
    let arena = arena();
    let secret = canary("file");
    let db = Database::create(&dir.db(), &key(&arena, 9), &arena).unwrap();
    db.conn()
        .execute_batch("CREATE TABLE m (v TEXT); CREATE INDEX m_v ON m (v);")
        .unwrap();
    db.conn()
        .execute("INSERT INTO m VALUES (?1)", params![secret])
        .unwrap();
    // Поки база відкрита: текст ні в базі, ні в `-wal`; `-shm` немає — wal-index у купі.
    assert!(dir.side("-wal").exists());
    for f in [dir.db(), dir.side("-wal")] {
        assert!(!file_has(&f, &secret), "{}", f.display());
    }
    assert!(!dir.side("-shm").exists());
    // Права — лише власнику (`SQLITE_DEFAULT_FILE_PERMISSIONS=0600`), а не 0644 мінус umask.
    {
        use std::os::unix::fs::PermissionsExt;
        for f in [dir.db(), dir.side("-wal")] {
            let mode = fs::metadata(&f).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "{}", f.display());
        }
    }
    db.close_for_lock().unwrap();
    for s in ["-wal", "-shm", "-journal"] {
        assert!(!dir.side(s).exists(), "{s} left after lock");
    }
    assert!(!file_has(&dir.db(), &secret));

    // Повторне відкриття WAL-бази теж без `-shm`.
    let db = Database::open(&dir.db(), &key(&arena, 9), &arena).unwrap();
    let n: i64 = db
        .conn()
        .query_row(
            "SELECT count(*) FROM m WHERE v = ?1",
            params![secret],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 1);
    assert!(!dir.side("-shm").exists());
    db.close_for_lock().unwrap();
    assert!(!dir.side("-wal").exists());
}

/// `secure_delete` на шифрованій базі не побачити, тож — та сама конфігурація без ключа:
/// стерте видаленням не лишається у файлі. Без прагми — лишається (контроль).
#[test]
fn secure_delete_wipes_deleted_rows() {
    for secure in [true, false] {
        let dir = Dir::new(if secure { "sdel-on" } else { "sdel-off" });
        let secret = canary("sdel");
        let c = Connection::open(dir.db()).unwrap();
        c.query_row("PRAGMA locking_mode = EXCLUSIVE", [], |r| {
            r.get::<_, String>(0)
        })
        .unwrap();
        configure(&c).unwrap();
        if !secure {
            c.execute_batch("PRAGMA secure_delete = OFF").unwrap();
        }
        c.execute_batch("CREATE TABLE m (v TEXT)").unwrap();
        c.execute("INSERT INTO m VALUES (?1)", params![secret])
            .unwrap();
        c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
            .unwrap();
        assert!(file_has(&dir.db(), &secret), "control: plaintext db");
        c.execute("DELETE FROM m", []).unwrap();
        c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
            .unwrap();
        c.close().unwrap();
        assert_eq!(
            file_has(&dir.db(), &secret),
            !secure,
            "secure_delete={secure}"
        );
    }
}

/// Канарка в пам'яті процесу після закриття бази: SQLCipher стирає звільнене
/// (`cipher_memory_security`), Rust — `ZeroizingAlloc` (lib.rs). Пам'ять читаємо з
/// `/proc/self/mem`; шаблон тримаємо під XOR, щоб сам пошук не дав збігу.
#[cfg(target_os = "linux")]
#[test]
fn memory_canary_after_lock() {
    const MASK: u8 = 0x5a;
    let dir = Dir::new("memory");
    let arena = arena();
    let masked: Vec<u8> = {
        let secret = canary("mem");
        let db = Database::create(&dir.db(), &key(&arena, 0x42), &arena).unwrap();
        db.conn()
            .execute_batch("CREATE TABLE m (v TEXT); CREATE INDEX m_v ON m (v);")
            .unwrap();
        db.conn()
            .execute("INSERT INTO m VALUES (?1)", params![secret])
            .unwrap();
        let back: String = db
            .conn()
            .query_row("SELECT v FROM m", [], |r| r.get(0))
            .unwrap();
        assert_eq!(back, secret);
        db.close_for_lock().unwrap();
        secret.bytes().map(|b| b ^ MASK).collect()
    };
    let hits = memory_hits(&masked, MASK);
    assert!(hits.is_empty(), "canary still in memory: {hits:#?}");
}

/// Готові запити лишаються до закриття бази, а прочитане ними й передане їм — ні: ні після
/// обірваного читання, ні після помилки в рядку, ні після відмови самої бази. І закритись базі
/// вони не заважають.
#[cfg(target_os = "linux")]
#[test]
fn cached_queries_keep_nothing() {
    const MASK: u8 = 0x3c;
    let dir = Dir::new("cached");
    let arena = arena();
    // Довга: коротку зіпсував би й сам glibc (правило 2 `kg-core`), а в сторінку вона влазить.
    let long = |tag: &str| canary(tag).repeat(20);
    let masked: Vec<Vec<u8>> = {
        let secrets = [long("row"), long("bound"), long("refused")];
        let [row, bound, refused] = &secrets;
        let db = Database::create(&dir.db(), &key(&arena, 0x43), &arena).unwrap();
        let conn = db.conn();
        conn.execute_batch("CREATE TABLE c (n INTEGER PRIMARY KEY, v TEXT NOT NULL UNIQUE)")
            .unwrap();
        let insert = "INSERT INTO c (v) VALUES (?1)";
        for n in 0..3 {
            let mut s = conn.prepare_cached(insert).unwrap();
            s.execute([format!("{row}{n}")]).unwrap();
        }
        {
            let mut s = conn.prepare_cached("SELECT v FROM c ORDER BY v").unwrap();
            let mut rows = s.query([]).unwrap();
            let first: String = rows.next().unwrap().unwrap().get(0).unwrap();
            assert!(first.starts_with(row.as_str()));
        }
        {
            let mut s = conn.prepare_cached("SELECT v FROM c WHERE v > ?1").unwrap();
            let wrong = s.query_row([&bound[..1]], |r| r.get::<_, i64>(0));
            assert!(wrong.is_err());
            s.exists([bound]).unwrap();
        }
        let mut s = conn.prepare_cached(insert).unwrap();
        s.execute([refused]).unwrap();
        assert!(s.execute([refused]).is_err());
        drop(s);
        let masked = secrets
            .iter()
            .map(|s| s.bytes().map(|b| b ^ MASK).collect())
            .collect::<Vec<Vec<u8>>>();
        // Пошук бачить те, що є: сторінка з рядком ще в пам'яті бази.
        assert!(!memory_hits(&masked[0], MASK).is_empty());
        drop(secrets);
        db.close_for_lock().unwrap();
        masked
    };
    for masked in &masked {
        let hits = memory_hits(masked, MASK);
        assert!(hits.is_empty(), "canary still in memory: {hits:#?}");
    }
}

/// Ділянки пам'яті процесу, де є `masked ^ mask`. Шаблон — під XOR, щоб сам пошук не дав збігу.
#[cfg(target_os = "linux")]
pub(crate) fn memory_hits(masked: &[u8], mask: u8) -> Vec<String> {
    use std::os::unix::fs::FileExt;

    let maps = fs::read_to_string("/proc/self/maps").unwrap();
    let mem = fs::File::open("/proc/self/mem").unwrap();
    let mut hits = Vec::new();
    let mut chunk = vec![0u8; 1 << 20];
    for line in maps.lines() {
        let mut parts = line.split_whitespace();
        let (Some(range), Some(perms)) = (parts.next(), parts.next()) else {
            continue;
        };
        let name = parts.nth(3).unwrap_or("");
        if !perms.starts_with('r') || name.starts_with("[v") {
            continue;
        }
        let Some((a, b)) = range.split_once('-') else {
            continue;
        };
        let (a, b) = (
            u64::from_str_radix(a, 16).unwrap(),
            u64::from_str_radix(b, 16).unwrap(),
        );
        let mut at = a;
        while at < b {
            let len = usize::try_from((b - at).min(chunk.len() as u64)).unwrap();
            let buf = &mut chunk[..len];
            if mem.read_exact_at(buf, at).is_err() {
                // Захисна сторінка стека лежить у тій самій ділянці (`AUDIT.md` W261).
                for (page, at) in buf.chunks_mut(4096).zip((at..).step_by(4096)) {
                    if mem.read_exact_at(page, at).is_err() {
                        page.fill(0);
                    }
                }
            }
            // Перекриття шматків не потрібне: канарка шукається у межах шматка, а межі 1 MiB
            // вирівняні, тож пропуск на межі можливий, але рідкісний — його ловить повтор.
            if let Some(pos) = buf
                .windows(masked.len())
                .position(|w| w.iter().zip(masked).all(|(x, m)| x ^ mask == *m))
            {
                // Адреса збігу й відстань під поточним кадром: чи це власний стек потоку і чи
                // його мало накрити стирання стека `kg-crypto`.
                let here = std::ptr::from_ref(&at) as u64;
                let hit = at + pos as u64;
                hits.push(format!(
                    "{line} hit {hit:#x}, {} B below this frame",
                    i128::from(here) - i128::from(hit)
                ));
            }
            at += len as u64;
        }
    }
    chunk.fill(0);
    hits
}
