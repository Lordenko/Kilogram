//! База й медіа в контейнері: SQLCipher поверх справжнього рушія на диску з пам'яті.

use kg_crypto::{KEYRING_BODY_LEN, MIN_GROUPS, OsEntropy};

use super::*;
use crate::container::tests::disk::{Crashes, Disk, Fate, Image, Rng, Step};
use crate::container::tests::{lane, readable, readable_mk};
use crate::db::tests::{canary, contains, key};
use crate::{Container, Session, VolumeId};

const SEED: [u8; 32] = crate::container::tests::SEED;
const LANE: u8 = 4;
/// Стільки ядер має раннер CI; більше впиралось би в ліміт заблокованої пам'яті (8 МіБ).
const CRASH_WORKERS: usize = 4;

fn arena() -> Arena {
    Arena::new(256 * 1024).unwrap()
}

fn mk(byte: u8) -> [u8; 32] {
    [byte; 32]
}

fn body(media: u8) -> [u8; KEYRING_BODY_LEN] {
    let mut out = [0; KEYRING_BODY_LEN];
    KeyringBody::init_empty(&mut out)
        .insert(KeyKind::MEDIA, 0, &[media; 32])
        .unwrap();
    out
}

fn session(disk: &Disk, arena: &Arena) -> Session<Disk> {
    let rng = Box::new(OsEntropy);
    Session::new(Container::open(disk.clone(), &SEED, lane(LANE), arena, 16, rng).unwrap())
}

fn create(disk: &Disk, arena: &Arena) -> (Session<Disk>, VolumeId, Database) {
    let s = session(disk, arena);
    s.allow_alloc().unwrap();
    let id = s.create_volume(&mk(1), &body(1)).unwrap();
    let db = s
        .open_database(id, &key(arena, 7), arena)
        .unwrap()
        .finish()
        .unwrap();
    (s, id, db)
}

fn reopen(disk: &Disk, arena: &Arena) -> (Session<Disk>, Database) {
    let s = session(disk, arena);
    let id = s.open_volume(&mk(1), &mut [0; KEYRING_BODY_LEN]).unwrap();
    let opening = s.open_database(id, &key(arena, 7), arena).unwrap();
    s.allow_alloc().unwrap();
    (s, opening.finish().unwrap())
}

fn lock(s: Session<Disk>, db: Database) {
    db.close_for_lock().unwrap();
    s.close().unwrap();
}

fn bytes(seed: u64, len: usize) -> Vec<u8> {
    let mut out = vec![0; len];
    Rng(seed).fill(&mut out).unwrap();
    out
}

fn upload(db: &Database, data: &[u8], arena: &Arena) -> Result<MediaId, StoreError> {
    let mut keys = body(1);
    let keys = KeyringBody::parse(&mut keys).unwrap();
    let mut up = db.create_media(data.len() as u64, &keys, &mut OsEntropy, arena)?;
    let mut rest = data;
    while let Some(n) = up.next_len() {
        let (chunk, tail) = rest.split_at(n);
        up.write(chunk)?;
        rest = tail;
    }
    up.finish()
}

fn download(db: &Database, id: MediaId, arena: &Arena) -> Result<Vec<u8>, StoreError> {
    let mut keys = body(1);
    let keys = KeyringBody::parse(&mut keys).unwrap();
    let mut file = db.media(id, &keys, arena)?;
    let mut work = Box::new([0; SEALED_CHUNK_LEN]);
    let mut out = Vec::new();
    for i in 0..file.layout()?.chunk_count() {
        let range = file.read_chunk(i, &mut work)?;
        out.extend_from_slice(&work[range]);
    }
    Ok(out)
}

fn rows(db: &Database) -> i64 {
    db.conn()
        .query_row("SELECT count(*) FROM media", [], |r| r.get(0))
        .unwrap()
}

fn integrity(db: &Database) -> String {
    db.conn()
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap()
}

#[test]
fn database_survives_lock_and_unclean_close() {
    let arena = arena();
    let disk = Disk::new(MIN_GROUPS);
    let (s, _, db) = create(&disk, &arena);
    db.conn()
        .execute_batch("CREATE TABLE t (v TEXT); INSERT INTO t VALUES ('one');")
        .unwrap();
    lock(s, db);
    assert_eq!(arena.in_use(), 0);

    let (s, db) = reopen(&disk, &arena);
    for n in 0..2000 {
        db.conn()
            .execute("INSERT INTO t VALUES (?1)", params![format!("{n:0>500}")])
            .unwrap();
    }
    // Обрив: ні контрольної точки, ні закриття.
    drop(db);
    drop(s);
    assert_eq!(arena.in_use(), 0);
    let (s, db) = reopen(&disk, &arena);
    let n: i64 = db
        .conn()
        .query_row("SELECT count(*) FROM t", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 2001);
    assert_eq!(integrity(&db), "ok");
    lock(s, db);

    // Чужий ключ бази — як і був: не база.
    let s = session(&disk, &arena);
    let id = s.open_volume(&mk(1), &mut [0; KEYRING_BODY_LEN]).unwrap();
    assert_eq!(
        s.open_database(id, &key(&arena, 8), &arena).unwrap_err(),
        StoreError::Unauthentic
    );
}

#[test]
fn opening_alone_writes_nothing() {
    let arena = arena();
    let disk = Disk::new(MIN_GROUPS);
    let (s, _, db) = create(&disk, &arena);
    let data = bytes(1, 100_000);
    upload(&db, &data, &arena).unwrap();
    lock(s, db);
    let writes = disk.writes();
    let s = session(&disk, &arena);
    let id = s.open_volume(&mk(1), &mut [0; KEYRING_BODY_LEN]).unwrap();
    let opening = s.open_database(id, &key(&arena, 7), &arena).unwrap();
    assert_eq!(format!("{opening:?} {s:?}"), "Opening(..) Session(..)");
    assert!(!opening.is_new());
    drop(opening);
    s.close().unwrap();
    assert_eq!(disk.writes(), writes);

    // І з непорожнім журналом теж: закриття не зливає його саме.
    let (_s, db) = reopen(&disk, &arena);
    db.conn().execute_batch("CREATE TABLE t (v)").unwrap();
    let disk = Disk::of(disk.image());
    let s = session(&disk, &arena);
    // Сам том після обриву пише: затирає копії подвійного запису.
    let id = s.open_volume(&mk(1), &mut [0; KEYRING_BODY_LEN]).unwrap();
    let writes = disk.writes();
    drop(s.open_database(id, &key(&arena, 7), &arena).unwrap());
    assert_eq!(disk.writes(), writes);
}

#[test]
fn closed_session_refuses_databases_left_open() {
    let arena = arena();
    let disk = Disk::new(MIN_GROUPS);
    let (s, _, db) = create(&disk, &arena);
    s.close().unwrap();
    assert!(
        db.conn()
            .execute_batch("CREATE TABLE t (v); INSERT INTO t VALUES (1);")
            .is_err()
    );
    assert!(upload(&db, b"x", &arena).is_err());
    drop(db);
    assert_eq!(arena.in_use(), 0);
}

#[test]
fn media_round_trip() {
    let arena = arena();
    let disk = Disk::new(MIN_GROUPS);
    let (s, _, db) = create(&disk, &arena);
    let files: Vec<Vec<u8>> = [0, 1, 4071, 4072, 4073, 65_528, 65_529, 300_000]
        .iter()
        .map(|n| bytes(*n as u64, *n))
        .collect();
    let ids: Vec<MediaId> = files
        .iter()
        .map(|f| upload(&db, f, &arena).unwrap())
        .collect();
    assert_eq!(format!("{:?}", ids[0]), "MediaId(..)");
    lock(s, db);
    let (s, db) = reopen(&disk, &arena);
    let free = s.free_blocks();
    for (id, f) in ids.iter().zip(&files) {
        assert!(download(&db, *id, &arena).unwrap() == *f);
    }
    for id in &ids {
        assert!(db.delete_media(*id).unwrap());
        assert!(!db.delete_media(*id).unwrap());
        assert_eq!(download(&db, *id, &arena).unwrap_err(), StoreError::NoMedia);
    }
    assert_eq!(rows(&db), 0);
    let sizes = files.iter().map(|f| {
        let w = MediaWriter::new(f.len() as u64, &mut OsEntropy).unwrap();
        w.layout().file_len().div_ceil(4096) as u32
    });
    assert_eq!(s.free_blocks(), free + sizes.sum::<u32>());
    lock(s, db);
}

#[test]
fn unfinished_upload_leaves_nothing() {
    let arena = arena();
    let disk = Disk::new(MIN_GROUPS);
    let (s, _, db) = create(&disk, &arena);
    let mut keys = body(1);
    let keys = KeyringBody::parse(&mut keys).unwrap();
    let mut up = db
        .create_media(200_000, &keys, &mut OsEntropy, &arena)
        .unwrap();
    let n = up.next_len().unwrap();
    assert!(up.write(&vec![1; n - 1]).is_err());
    up.write(&vec![1; n]).unwrap();
    assert_eq!(rows(&db), 1);
    assert_eq!(up.finish().unwrap_err(), StoreError::Unexpected);
    assert_eq!(rows(&db), 0);
    // Завелике: рядка теж немає.
    let e = db.create_media(1 << 30, &keys, &mut OsEntropy, &arena);
    assert_eq!(
        e.unwrap_err(),
        StoreError::Container(ContainerError::NoSpace)
    );
    assert_eq!(rows(&db), 0);
    let mut none = [0; KEYRING_BODY_LEN];
    let none = KeyringBody::init_empty(&mut none);
    let e = db.create_media(1, &none, &mut OsEntropy, &arena);
    assert_eq!(e.unwrap_err(), StoreError::NoNamespaceKey);
    lock(s, db);
}

#[test]
fn keys_do_not_move_between_rows() {
    let arena = arena();
    let disk = Disk::new(MIN_GROUPS);
    let (_s, _, db) = create(&disk, &arena);
    let a = upload(&db, &bytes(1, 9000), &arena).unwrap();
    let b = upload(&db, &bytes(2, 9000), &arena).unwrap();
    // Чанка немає — у буфері викликача нулі.
    let mut own = body(1);
    let own = KeyringBody::parse(&mut own).unwrap();
    let mut work = Box::new([1; SEALED_CHUNK_LEN]);
    let mut file = db.media(a, &own, &arena).unwrap();
    assert!(file.read_chunk(9, &mut work).is_err());
    assert!(work.iter().all(|b| *b == 0));
    drop(file);
    // Інший K_media не відкриває.
    let mut keys = body(2);
    let keys = KeyringBody::parse(&mut keys).unwrap();
    assert!(matches!(
        db.media(a, &keys, &arena).unwrap_err(),
        StoreError::Crypto(_)
    ));
    db.conn()
        .execute(
            "UPDATE media SET key = (SELECT key FROM media WHERE id = ?2) WHERE id = ?1",
            params![a.get(), b.get()],
        )
        .unwrap();
    assert!(matches!(
        download(&db, a, &arena).unwrap_err(),
        StoreError::Crypto(_)
    ));
    assert_eq!(MediaId::from_raw(b.get()), b);
    for bad in [&b""[..], &[0; 7], &[0; 12], &[0; 8200]] {
        assert!(decode(bad).is_err());
    }
}

/// Ні текст бази, ні медіа не видно в жодному записі на диск і ключем профілю після стирання.
#[test]
fn canary_never_reaches_the_disk() {
    let arena = arena();
    let disk = Disk::new(MIN_GROUPS);
    let secret = canary("vfs");
    let (s, _, db) = create(&disk, &arena);
    db.conn()
        .execute_batch("CREATE TABLE m (v TEXT); CREATE INDEX m_v ON m (v);")
        .unwrap();
    db.conn()
        .execute("INSERT INTO m VALUES (?1)", params![secret])
        .unwrap();
    let media = upload(&db, secret.repeat(400).as_bytes(), &arena).unwrap();
    db.conn()
        .query_row(
            "SELECT count(*) FROM m WHERE v = ?1",
            params![secret],
            |r| r.get::<_, i64>(0),
        )
        .unwrap();
    db.delete_media(media).unwrap();
    lock(s, db);
    for block in disk.image().blocks.values() {
        assert!(!contains(&block[..], secret.as_bytes()));
        assert!(!contains(&block[..], b"SQLite format 3"));
    }
    // Навіть ключ профілю бачить у блоках лише шифротекст SQLCipher.
    for page in readable_mk(&disk.image(), LANE, &mk(1), &arena) {
        assert!(!contains(&page, secret.as_bytes()));
    }
}

/// Останній блок медіа стійкий раніше, ніж рядок каже «готове».
#[test]
fn blocks_settle_before_the_row_is_ready() {
    let arena = arena();
    let disk = Disk::new(MIN_GROUPS);
    let (_s, _, db) = create(&disk, &arena);
    let mut keys = body(1);
    let keys = KeyringBody::parse(&mut keys).unwrap();
    let mut up = db
        .create_media(3000, &keys, &mut OsEntropy, &arena)
        .unwrap();
    up.write(&[7; 3000]).unwrap();
    assert!(!up.tail.is_empty());
    let from = disk.0.lock().unwrap().log.len();
    up.finish().unwrap();
    let state = disk.0.lock().unwrap();
    assert!(matches!(state.log[from], Step::Write(..)));
    // Окремо блоки, окремо рядок.
    let syncs = state.log[from..].iter();
    assert_eq!(syncs.filter(|s| matches!(s, Step::Sync)).count(), 2);
}

/// Блоки видаленого медіа не відкриваються й ключем профілю.
#[test]
fn deleted_media_is_noise() {
    let arena = arena();
    let disk = Disk::new(MIN_GROUPS);
    let (_s, _, db) = create(&disk, &arena);
    let id = upload(&db, &bytes(1, 200_000), &arena).unwrap();
    let blocks: Vec<u32> = db
        .media_extents()
        .unwrap()
        .iter()
        .flat_map(|e| e.start..e.start + e.len)
        .collect();
    let left = || {
        let readable = readable(&disk.image(), LANE, &mk(1), &arena);
        blocks.iter().filter(|b| readable.contains(b)).count()
    };
    assert!(blocks.len() > 48 && left() == blocks.len());
    db.delete_media(id).unwrap();
    assert_eq!(left(), 0);
}

/// Одна база — одне з'єднання; закрита відкривається знову в тій самій сесії.
#[test]
fn one_connection_per_volume() {
    let arena = arena();
    let disk = Disk::new(MIN_GROUPS);
    let (s, id, db) = create(&disk, &arena);
    let data = bytes(1, 50_000);
    let media = upload(&db, &data, &arena).unwrap();
    let k = key(&arena, 7);
    assert_eq!(
        s.open_database(id, &k, &arena).unwrap_err(),
        StoreError::AlreadyOpen
    );
    db.close_for_lock().unwrap();
    // Невдале відкриття місця не тримає.
    assert_eq!(
        s.open_database(id, &key(&arena, 8), &arena).unwrap_err(),
        StoreError::Unauthentic
    );
    drop(s.open_database(id, &k, &arena).unwrap());
    let db = s.open_database(id, &k, &arena).unwrap().finish().unwrap();
    assert!(download(&db, media, &arena).unwrap() == data);
    upload(&db, &data, &arena).unwrap();
    lock(s, db);
}

/// Смуга повна: SQLite відкочує транзакцію, а база й контейнер працюють далі.
#[test]
fn full_lane_is_survivable() {
    let arena = arena();
    let disk = Disk::new(MIN_GROUPS);
    let (s, _, db) = create(&disk, &arena);
    db.conn().execute_batch("CREATE TABLE t (v BLOB)").unwrap();
    let mut kept = 0i64;
    let error = loop {
        match db
            .conn()
            .execute("INSERT INTO t VALUES (zeroblob(1000000))", [])
        {
            Ok(_) => kept += 1,
            Err(e) => break StoreError::from(e),
        }
    };
    let full = StoreError::Sqlite {
        extended: rusqlite::ffi::SQLITE_FULL,
    };
    assert_eq!(error, full);
    assert!(kept > 5, "{kept}");
    drop((db, s));
    let (s, db) = reopen(&disk, &arena);
    let count = || -> i64 {
        db.conn()
            .query_row("SELECT count(*) FROM t", [], |r| r.get(0))
            .unwrap()
    };
    assert_eq!(count(), kept);
    // Частинами: `secure_delete` веде кожну звільнену сторінку через журнал, а росту йому нема.
    for n in 1..=kept {
        db.conn()
            .execute("DELETE FROM t WHERE rowid = ?1", params![n])
            .unwrap();
    }
    db.check_integrity().unwrap();
    lock(s, db);
}

/// Збій живлення під справжньою SQLite: закомічене ціле, медіа — готові або без сліду.
#[test]
fn power_loss_under_sqlite() {
    let arena = arena();
    let disk = Disk::new(MIN_GROUPS);
    let s = session(&disk, &arena);
    s.allow_alloc().unwrap();
    s.create_volume(&mk(1), &body(1)).unwrap();
    s.close().unwrap();
    let start: Image = disk.image();
    disk.0.lock().unwrap().log.clear();
    let position = || disk.0.lock().unwrap().log.len();

    // Від самого створення бази: `reopen` береться й за порожню.
    let (s, db) = reopen(&disk, &arena);
    db.conn()
        .execute_batch("CREATE TABLE t (n INTEGER PRIMARY KEY, v BLOB)")
        .unwrap();
    // (місце журналу, скільки рядків мусить бути; `None` — таблиці може ще не бути)
    let mut promised = vec![(0, None), (position(), Some(0i64))];
    let kept = bytes(5, 20_000);
    let kept_id = upload(&db, &kept, &arena).unwrap();
    let kept_at = position();
    for n in 1..=40i64 {
        db.conn()
            .execute(
                "INSERT INTO t VALUES (?1, ?2)",
                params![n, bytes(n.unsigned_abs(), 900)],
            )
            .unwrap();
        promised.push((position(), Some(n)));
        if n == 10 {
            let id = upload(&db, &bytes(6, 30_000), &arena).unwrap();
            db.delete_media(id).unwrap();
        }
        if n == 25 {
            db.conn()
                .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
                .unwrap();
        }
    }
    lock(s, db);
    let log = disk.0.lock().unwrap().log.clone();
    let total = log.len();
    // Кожне місце — одна доля: разом вони накривають усі.
    let mut rng = Rng(9);
    let fates: Vec<Fate> = (0..=total)
        .map(|at| match at % 5 {
            0 => Fate::None,
            1 => Fate::All,
            2 => Fate::LastTorn,
            _ => Fate::Mix(rng.next()),
        })
        .collect();
    // Місця незалежні: кожен потік проходить увесь журнал, а перевіряє свою частку.
    std::thread::scope(|scope| {
        for worker in 0..CRASH_WORKERS {
            let (start, log) = (start.clone(), log.clone());
            let (fates, promised, kept) = (&fates, &promised, &kept);
            scope.spawn(move || {
                let arena = Arena::new(256 * 1024).unwrap();
                let mut crashes = Crashes::new(start, log);
                for (at, &fate) in fates.iter().enumerate() {
                    if at % CRASH_WORKERS != worker {
                        crashes.advance();
                        continue;
                    }
                    let broken = Disk::of(crashes.crash(fate));
                    let (_s, db) = reopen(&broken, &arena);
                    assert_eq!(integrity(&db), "ok", "at {at} {fate:?}");
                    let ready: i64 = db
                        .conn()
                        .query_row("SELECT count(*) FROM media WHERE state = 1", [], |r| {
                            r.get(0)
                        })
                        .unwrap();
                    assert_eq!(ready, rows(&db));
                    let ids = db
                        .conn()
                        .prepare("SELECT id FROM media")
                        .unwrap()
                        .query_map([], |r| r.get(0))
                        .unwrap()
                        .collect::<Result<Vec<i64>, _>>()
                        .unwrap();
                    for id in ids {
                        download(&db, MediaId::from_raw(id), &arena).unwrap();
                    }
                    if at >= kept_at {
                        assert!(download(&db, kept_id, &arena).unwrap() == *kept);
                    }
                    crashes.advance();
                    let Some(floor) = promised.iter().rev().find(|(p, _)| *p <= at).unwrap().1
                    else {
                        continue;
                    };
                    let (count, max): (i64, i64) = db
                        .conn()
                        .query_row("SELECT count(*), coalesce(max(n), 0) FROM t", [], |r| {
                            Ok((r.get(0)?, r.get(1)?))
                        })
                        .unwrap();
                    assert!(count == max && count >= floor, "{count} {max} < {floor}");
                    // Другий збій, посеред першого ж запису після відновлення: підтверджене лишається.
                    if at % 11 == 0 {
                        drop((db, _s));
                        let again = broken.image();
                        broken.0.lock().unwrap().log.clear();
                        let (s, db) = reopen(&broken, &arena);
                        db.conn()
                            .execute("INSERT INTO t VALUES (?1, x'00')", params![count + 1])
                            .unwrap();
                        drop((db, s));
                        let log = broken.0.lock().unwrap().log.clone();
                        let mut second = Crashes::new(again, log);
                        loop {
                            let disk = Disk::of(second.crash(Fate::LastTorn));
                            let (_s, db) = reopen(&disk, &arena);
                            let now: i64 = db
                                .conn()
                                .query_row("SELECT count(*) FROM t", [], |r| r.get(0))
                                .unwrap();
                            assert!(now >= count, "at {at}: {now} rows of {count}");
                            if !second.advance() {
                                break;
                            }
                        }
                    }
                }
            });
        }
    });
}

/// Ціна контейнера проти файла SQLCipher (`AUDIT.md` D39). Пише 5 ГіБ у `KG_LIVE_DIR`.
#[test]
#[ignore = "вимір, 5 ГіБ на диску"]
fn price_of_the_container() {
    use std::time::Instant;

    const ROWS: i64 = 600_000;

    fn measure(name: &str, db: &Database) {
        let time = |what: &str, f: &mut dyn FnMut()| {
            let begin = Instant::now();
            f();
            println!("{name}: {what}: {:?}", begin.elapsed());
        };
        db.conn()
            .execute_batch("CREATE TABLE IF NOT EXISTS t (n INTEGER PRIMARY KEY, v BLOB)")
            .unwrap();
        let empty: i64 = db
            .conn()
            .query_row("SELECT count(*) FROM (SELECT 1 FROM t LIMIT 1)", [], |r| {
                r.get(0)
            })
            .unwrap();
        if empty == 0 {
            let mut rng = Rng(3);
            let mut v = vec![0; 1000];
            time("insert 600 MB by 5000 rows", &mut || {
                for n in 0..ROWS {
                    if n % 5000 == 0 {
                        db.conn().execute_batch("BEGIN").unwrap();
                    }
                    rng.fill(&mut v).unwrap();
                    db.conn()
                        .prepare("INSERT INTO t VALUES (?1, ?2)")
                        .unwrap()
                        .execute(params![n, v])
                        .unwrap();
                    if n % 5000 == 4999 {
                        db.conn().execute_batch("COMMIT").unwrap();
                    }
                }
            });
            time("200 commits of one row", &mut || {
                for n in 0..200 {
                    db.conn()
                        .execute("UPDATE t SET v = ?2 WHERE n = ?1", params![n * 2999, v])
                        .unwrap();
                }
            });
            time("checkpoint", &mut || {
                db.conn()
                    .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
                    .unwrap();
            });
        } else {
            let mut rng = Rng(4);
            time("2000 random rows", &mut || {
                for _ in 0..2000 {
                    let n = i64::try_from(rng.below(600_000)).unwrap();
                    db.conn()
                        .query_row("SELECT length(v) FROM t WHERE n = ?1", params![n], |r| {
                            r.get::<_, i64>(0)
                        })
                        .unwrap();
                }
            });
            for what in ["full scan", "full scan again"] {
                time(what, &mut || {
                    db.conn()
                        .query_row("SELECT sum(unicode(v)) FROM t", [], |_| Ok(()))
                        .unwrap();
                });
            }
        }
    }

    let arena = arena();
    let base = std::env::var_os("KG_LIVE_DIR").map_or_else(std::env::temp_dir, Into::into);
    let dir = base.join(format!("kg-price-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let open = || {
        let mut options = std::fs::OpenOptions::new();
        let options = options.read(true).write(true).create(true).truncate(false);
        crate::FileDevice::new(options.open(dir.join("container")).unwrap())
    };
    Container::format(&mut open(), 4 * MIN_GROUPS, &mut OsEntropy, &mut |_| ()).unwrap();
    for fresh in [true, false] {
        let rng = Box::new(OsEntropy);
        let c = Container::open(open(), &SEED, lane(0), &arena, 512, rng).unwrap();
        let s = Session::new(c);
        s.allow_alloc().unwrap();
        let id = if fresh {
            s.create_volume(&mk(1), &body(1)).unwrap()
        } else {
            s.open_volume(&mk(1), &mut [0; KEYRING_BODY_LEN]).unwrap()
        };
        let opening = s.open_database(id, &key(&arena, 7), &arena).unwrap();
        s.allow_alloc().unwrap();
        let db = opening.finish().unwrap();
        measure("container", &db);
        db.close_for_lock().unwrap();
        s.close().unwrap();
        let path = dir.join("plain");
        let db = Database::open_with(
            &path,
            &key(&arena, 7),
            &arena,
            crate::migrate::MIGRATIONS,
            fresh,
        )
        .unwrap();
        measure("file", &db);
        db.close_for_lock().unwrap();
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
