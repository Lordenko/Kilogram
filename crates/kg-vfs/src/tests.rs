//! SQLite поверх тома в пам'яті.
#![allow(clippy::indexing_slicing, clippy::arithmetic_side_effects)]

use rusqlite::{ErrorCode, params};

use super::*;

#[derive(Default)]
struct Memory {
    files: Mutex<[Vec<u8>; 2]>,
    /// Найбільша довжина файла.
    quota: Mutex<Option<usize>>,
    broken: Mutex<bool>,
}

impl Memory {
    fn with<T>(&self, file: File, f: impl FnOnce(&mut Vec<u8>) -> T) -> Result<T, Fault> {
        if *self.broken.lock().unwrap() {
            return Err(Fault::Io);
        }
        let at = usize::from(file == File::Wal);
        Ok(f(&mut self.files.lock().unwrap()[at]))
    }
}

impl Backend for Memory {
    fn len(&self, file: File) -> Result<u64, Fault> {
        self.with(file, |f| f.len() as u64)
    }
    fn read(&self, file: File, offset: u64, out: &mut [u8]) -> Result<usize, Fault> {
        self.with(file, |f| {
            let from = usize::try_from(offset).unwrap().min(f.len());
            let n = out.len().min(f.len() - from);
            out[..n].copy_from_slice(&f[from..from + n]);
            n
        })
    }
    fn write(&self, file: File, offset: u64, data: &[u8]) -> Result<(), Fault> {
        if file == File::Database {
            // Том приймає базу лише цілими сторінками.
            assert!(offset.is_multiple_of(4096) && data.len() == 4096);
        }
        let from = usize::try_from(offset).unwrap();
        let end = from + data.len();
        if self.quota.lock().unwrap().is_some_and(|q| end > q) {
            return Err(Fault::Full);
        }
        self.with(file, |f| {
            f.resize(f.len().max(end), 0);
            f[from..end].copy_from_slice(data);
        })
    }
    fn truncate(&self, file: File, len: u64) -> Result<(), Fault> {
        self.with(file, |f| f.resize(usize::try_from(len).unwrap(), 0))
    }
    fn sync(&self, file: File) -> Result<(), Fault> {
        self.with(file, |_| ())
    }
}

fn flags() -> OpenFlags {
    OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_NO_MUTEX
        | OpenFlags::SQLITE_OPEN_EXRESCODE
        | OpenFlags::SQLITE_OPEN_NOFOLLOW
}

fn pragma(c: &Connection, sql: &str) -> String {
    c.query_row(&format!("PRAGMA {sql}"), [], |r| r.get(0))
        .unwrap()
}

fn wal(mount: &Mount) -> Connection {
    let c = mount.open(flags()).unwrap();
    assert_eq!(pragma(&c, "locking_mode = EXCLUSIVE"), "exclusive");
    if mount.backend().len(File::Database) == Ok(0) {
        // Перша сторінка пишеться ще не через WAL, а файла `-journal` тут немає.
        assert_eq!(pragma(&c, "journal_mode = MEMORY"), "memory");
    }
    assert_eq!(pragma(&c, "journal_mode = WAL"), "wal");
    c.execute_batch("PRAGMA synchronous = FULL").unwrap();
    c
}

fn count(c: &Connection) -> i64 {
    c.query_row("SELECT count(*) FROM t", [], |r| r.get(0))
        .unwrap()
}

#[test]
fn database_lives_in_the_backend() {
    let memory = Arc::new(Memory::default());
    let mount = Mount::new(memory.clone()).unwrap();
    assert_eq!(format!("{mount:?}"), "Mount(..)");
    let c = wal(&mount);
    c.execute_batch("CREATE TABLE t (v BLOB)").unwrap();
    for n in 0..300 {
        c.execute("INSERT INTO t VALUES (?1)", params![vec![n as u8; 900]])
            .unwrap();
    }
    assert!(memory.len(File::Wal).unwrap() > 300 * 900);
    // Транзакція доповнена до сектора: наступна не торкнеться вже синхронізованої сторінки.
    let end = memory.len(File::Wal).unwrap();
    assert!(end.next_multiple_of(4096) - end < 4120, "{end}");
    // VACUUM і велике сортування — без тимчасових файлів, інакше xOpen відмовив би.
    c.execute_batch("DELETE FROM t WHERE rowid % 2; VACUUM;")
        .unwrap();
    c.query_row(
        "SELECT count(*) FROM (SELECT v FROM t ORDER BY v)",
        [],
        |_| Ok(()),
    )
    .unwrap();
    drop(c);
    // Останнє з'єднання прибрало журнал.
    assert_eq!(memory.len(File::Wal), Ok(0));

    let c = wal(&mount);
    assert_eq!(count(&c), 150);
    assert_eq!(pragma(&c, "integrity_check"), "ok");
}

#[test]
fn journal_is_recovered() {
    let memory = Arc::new(Memory::default());
    let mount = Mount::new(memory.clone()).unwrap();
    let c = wal(&mount);
    c.execute_batch("CREATE TABLE t (v); INSERT INTO t VALUES (1);")
        .unwrap();
    // Знімок посеред роботи — як після збою.
    let copy = Arc::new(Memory {
        files: Mutex::new(memory.files.lock().unwrap().clone()),
        ..Memory::default()
    });
    c.execute_batch("INSERT INTO t VALUES (2)").unwrap();
    let other = Mount::new(copy).unwrap();
    assert_eq!(count(&wal(&other)), 1);
    assert_eq!(count(&c), 2);
}

#[test]
fn only_the_database_and_its_wal_exist() {
    let mount = Mount::new(Arc::new(Memory::default())).unwrap();
    let c = mount.open(flags()).unwrap();
    // Журнал відкату: створити його ніде.
    let e = c.execute_batch("CREATE TABLE t (v)").unwrap_err();
    assert_eq!(e.sqlite_error_code(), Some(ErrorCode::CannotOpen));
    // Чужа база — ні через ATTACH, ні за шляхом.
    let e = c.execute_batch("ATTACH '/tmp/kg-vfs-escape' AS x");
    assert!(e.is_err());
    assert!(!std::path::Path::new("/tmp/kg-vfs-escape").exists());
    assert!(c.execute_batch("ATTACH 'kg-999999' AS x").is_err());
    // Без EXCLUSIVE журнал WAL потребував би спільної пам'яті.
    assert_ne!(pragma(&c, "journal_mode = WAL"), "wal");
    for name in [
        &b"kg-"[..],
        b"kg--wal",
        b"kg-1-journal",
        b"1",
        b"",
        b"kg-\xff",
    ] {
        assert!(resolve(name).is_none());
    }
}

#[test]
fn full_and_broken_backends_are_sqlite_errors() {
    let memory = Arc::new(Memory::default());
    let mount = Mount::new(memory.clone()).unwrap();
    let c = wal(&mount);
    c.execute_batch("CREATE TABLE t (v BLOB)").unwrap();
    *memory.quota.lock().unwrap() = Some(200_000);
    let e = (0..100)
        .find_map(|_| c.execute("INSERT INTO t VALUES (zeroblob(9000))", []).err())
        .unwrap();
    assert_eq!(e.sqlite_error_code(), Some(ErrorCode::DiskFull));
    let rows = count(&c);
    assert!(rows > 0);
    *memory.quota.lock().unwrap() = None;
    c.execute("INSERT INTO t VALUES (1)", []).unwrap();
    assert_eq!(count(&c), rows + 1);
    *memory.broken.lock().unwrap() = true;
    let e = c.execute("INSERT INTO t VALUES (1)", []).unwrap_err();
    assert_eq!(e.sqlite_error_code(), Some(ErrorCode::SystemIoFailure));
    drop(c);
    assert!(
        mount.open(flags()).is_err() || {
            let c = mount.open(flags()).unwrap();
            c.query_row("SELECT count(*) FROM sqlite_schema", [], |_| Ok(()))
                .is_err()
        }
    );
}

#[test]
fn any_order_of_closing_is_fine() {
    let memory = Arc::new(Memory::default());
    let weak = Arc::downgrade(&memory);
    let mount = Mount::new(memory).unwrap();
    let c = wal(&mount);
    c.execute_batch("CREATE TABLE t (v); INSERT INTO t VALUES (1);")
        .unwrap();
    let path = format!("{PREFIX}{}", mount.id);
    drop(mount);
    // Від'єднаний том нових не відкриває, а відкрите з'єднання працює далі.
    assert!(resolve(path.as_bytes()).is_none());
    assert_eq!(count(&c), 1);
    c.execute_batch("INSERT INTO t VALUES (2)").unwrap();
    drop(c);
    assert!(weak.upgrade().is_none());
}

#[test]
fn mounts_are_independent_across_threads() {
    std::thread::scope(|s| {
        for n in 0..8 {
            s.spawn(move || {
                let mount = Mount::new(Arc::new(Memory::default())).unwrap();
                let c = wal(&mount);
                c.execute_batch("CREATE TABLE t (v)").unwrap();
                for _ in 0..n {
                    c.execute("INSERT INTO t VALUES (1)", []).unwrap();
                }
                assert_eq!(count(&c), n);
            });
        }
    });
}
