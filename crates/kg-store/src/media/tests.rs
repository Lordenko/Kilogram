//! База й медіа в контейнері: SQLCipher поверх справжнього рушія на диску з пам'яті.

use kg_crypto::{KEYRING_BODY_LEN, MIN_GROUPS, OsEntropy};

use super::*;
use crate::chats::{
    Attached, Change, Doc, File, Kept, Load, Message, Outgoing, Peer, Photo, SMALL_MAX, Stock,
    Stored,
};
use crate::container::tests::disk::{Crashes, Disk, Fate, Image, Rng, Step};
use crate::container::tests::{lane, readable, readable_mk};
use crate::db::tests::{canary, contains, key};
use crate::{Container, Session, VolumeId};

const SEED: [u8; 32] = crate::container::tests::SEED;
const LANE: u8 = 4;
/// Стільки ядер має раннер CI; більше впиралось би в ліміт заблокованої пам'яті (8 МіБ).
const CRASH_WORKERS: usize = 4;

pub(crate) fn arena() -> Arena {
    crate::db::tests::arena_of(256 * 1024)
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

pub(crate) fn create(disk: &Disk, arena: &Arena) -> (Session<Disk>, VolumeId, Database) {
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

pub(crate) fn reopen(disk: &Disk, arena: &Arena) -> (Session<Disk>, Database) {
    let s = session(disk, arena);
    let id = s.open_volume(&mk(1), &mut [0; KEYRING_BODY_LEN]).unwrap();
    let opening = s.open_database(id, &key(arena, 7), arena).unwrap();
    s.allow_alloc().unwrap();
    (s, opening.finish().unwrap())
}

pub(crate) fn lock(s: Session<Disk>, db: Database) {
    db.close_for_lock().unwrap();
    s.close().unwrap();
}

pub(crate) fn bytes(seed: u64, len: usize) -> Vec<u8> {
    let mut out = vec![0; len];
    Rng(seed).fill(&mut out).unwrap();
    out
}

pub(crate) fn upload(db: &Database, data: &[u8], arena: &Arena) -> Result<MediaId, StoreError> {
    let mut keys = body(1);
    let keys = KeyringBody::parse(&mut keys).unwrap();
    let mut up = db.create_media(data.len() as u64, None, &keys, &mut OsEntropy, arena)?;
    // Частини з мережі до чанків не рівняються.
    for part in data.chunks(40_000) {
        up.write(db, part)?;
    }
    up.finish(db)
}

fn download(db: &Database, id: MediaId, arena: &Arena) -> Result<Vec<u8>, StoreError> {
    let mut keys = body(1);
    let keys = KeyringBody::parse(&mut keys).unwrap();
    let mut file = db.media(id, None, &keys, arena)?;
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

/// Стирає видалене до кінця, як ядро, коли йому нема чого робити.
pub(crate) fn erase(db: &Database) {
    while db.erase_step().unwrap() > 0 {}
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
    erase(&db);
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
        .create_media(200_000, None, &keys, &mut OsEntropy, &arena)
        .unwrap();
    up.write(&db, &[1; 70_000]).unwrap();
    assert_eq!(rows(&db), 1);
    assert_eq!(up.finish(&db).unwrap_err(), StoreError::Unexpected);
    erase(&db);
    assert_eq!(rows(&db), 0);
    let mut up = db
        .create_media(9, None, &keys, &mut OsEntropy, &arena)
        .unwrap();
    up.write(&db, &[1; 8]).unwrap();
    assert_eq!(up.write(&db, &[1; 2]).unwrap_err(), StoreError::Unexpected);
    db.abandon_media(up);
    erase(&db);
    assert_eq!(rows(&db), 0);
    // Забуте видаляє наступне відкриття.
    drop(
        db.create_media(9, None, &keys, &mut OsEntropy, &arena)
            .unwrap(),
    );
    assert_eq!(rows(&db), 1);
    lock(s, db);
    let (s, db) = reopen(&disk, &arena);
    erase(&db);
    assert_eq!(rows(&db), 0);
    // Завелике: рядка теж немає.
    let e = db.create_media(1 << 30, None, &keys, &mut OsEntropy, &arena);
    assert_eq!(
        e.unwrap_err(),
        StoreError::Container(ContainerError::NoSpace)
    );
    assert_eq!(rows(&db), 0);
    let mut none = [0; KEYRING_BODY_LEN];
    let none = KeyringBody::init_empty(&mut none);
    let e = db.create_media(1, None, &none, &mut OsEntropy, &arena);
    assert_eq!(e.unwrap_err(), StoreError::NoNamespaceKey);
    lock(s, db);
}

#[test]
fn any_stretch_can_be_read() {
    let arena = arena();
    let disk = Disk::new(MIN_GROUPS);
    let (_s, _, db) = create(&disk, &arena);
    let mut keys = body(1);
    let keys = KeyringBody::parse(&mut keys).unwrap();
    for len in [0, 1, 65_527, 65_528, 65_529, 300_000] {
        let data = bytes(3, len);
        let id = upload(&db, &data, &arena).unwrap();
        for from in [
            0, 1, 4096, 65_527, 65_528, 131_063, 299_999, 300_000, 400_000,
        ] {
            for take in [0, 1, 65_536, 131_072, 500_000] {
                let read = db
                    .read_media(id, None, &keys, &arena, from as u64, take)
                    .unwrap();
                let from = from.min(len);
                assert!(read == data[from..len.min(from + take)]);
            }
        }
    }
}

/// Інваріант 16: ключів профілю для файла секретного чату мало, потрібен ще замок із повідомлення.
#[test]
fn a_locked_file_needs_its_lock() {
    let arena = arena();
    let disk = Disk::new(MIN_GROUPS);
    let (_s, _, db) = create(&disk, &arena);
    let mut keys = body(1);
    let keys = KeyringBody::parse(&mut keys).unwrap();
    let (data, lock) = (bytes(3, 70_000), [9; 32]);
    let len = data.len() as u64;
    let mut up = db
        .create_media(len, Some(&lock), &keys, &mut OsEntropy, &arena)
        .unwrap();
    up.write(&db, &data).unwrap();
    let id = up.finish(&db).unwrap();
    let read = |lock| db.read_media(id, lock, &keys, &arena, 0, data.len());
    assert!(read(Some(&lock)).unwrap() == data);
    for wrong in [None, Some(&[0; 32]), Some(&[8; 32])] {
        assert!(matches!(read(wrong), Err(StoreError::Crypto(_))));
    }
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
    let mut file = db.media(a, None, &own, &arena).unwrap();
    assert!(file.read_chunk(9, &mut work).is_err());
    assert!(work.iter().all(|b| *b == 0));
    drop(file);
    // Інший K_media не відкриває.
    let mut keys = body(2);
    let keys = KeyringBody::parse(&mut keys).unwrap();
    assert!(matches!(
        db.media(a, None, &keys, &arena).unwrap_err(),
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

const CHAT: i64 = 7;
const PHOTO: u8 = 1;

fn photo(id: i32, file: i64) -> Change {
    Change::New(Message {
        topic: 0,
        marks: Vec::new(),
        origin: None,
        chat: CHAT,
        id,
        date: 1000 + id,
        sender: CHAT,
        out: false,
        content: PHOTO,
        text: String::new(),
        detail: String::new(),
        reply: None,
        quote: String::new(),
        edited: false,
        expires: None,
        flags: 0,
        file: Some(File {
            id: file,
            place: vec![id.to_le_bytes()[0]],
        }),
        extra: crate::chats::Extra::default(),
        album: None,
        tl: Vec::new(),
    })
}

fn keep(db: &Database, file: i64, len: usize, now: i32, arena: &Arena) -> MediaId {
    let mut keys = body(1);
    let keys = KeyringBody::parse(&mut keys).unwrap();
    let size = len as u64;
    let mut up = loop {
        if let Some(up) = db
            .create_file(size, None, &keys, &mut OsEntropy, arena)
            .unwrap()
        {
            break up;
        }
    };
    up.write(db, &bytes(1, len)).unwrap();
    let media = up.finish(db).unwrap();
    db.keep_file(1, file, Stored { media, size }, now).unwrap();
    media
}

fn outgoing(random: i64, media: MediaId, size: u64) -> Outgoing {
    Outgoing {
        edit: 0,
        excerpt: String::new(),
        quote: None,
        topic: 0,
        marks: Vec::new(),
        forward: None,
        num: 0,
        random,
        chat: CHAT,
        text: "caption".into(),
        reply: 0,
        load: Some(Load {
            content: PHOTO,
            name: String::new(),
            media: Some(media),
            size,
            sides: (4, 3),
            seconds: 3,
            length: 7,
            wave: vec![1, 2, 3],
            cover: vec![4, 5],
            doc: None,
            spoiler: false,
        }),
        album: Some(-2),
        quiet: false,
        later: 0,
    }
}

/// Те саме, що робить ядро.
fn sweep(db: &Database) {
    db.delete_lost_files().unwrap();
    erase(db);
}

/// Файл живе стільки, скільки повідомлення з ним: видалене повідомлення не лишає на диску
/// нічого, а забраного двічі не тримаємо.
#[test]
fn a_file_goes_with_its_last_message() {
    let arena = arena();
    let disk = Disk::new(MIN_GROUPS);
    let (_s, _, mut db) = create(&disk, &arena);
    let new = [photo(1, 50), photo(2, 50), photo(3, 60)];
    db.chats(1, None).apply(1, &new).unwrap();
    let first = keep(&db, 50, 9000, 1, &arena);
    keep(&db, 50, 9000, 1, &arena);
    keep(&db, 60, 9000, 1, &arena);
    // Обкладинка відео: свого повідомлення в неї немає, живе з чужим.
    keep(&db, !50, 900, 1, &arena);
    sweep(&db);
    assert_eq!(rows(&db), 3);
    assert_eq!(
        download(&db, first, &arena).unwrap_err(),
        StoreError::NoMedia
    );
    let here =
        |db: &mut Database, id| match db.chats(1, None).message(CHAT, id).unwrap().unwrap().file {
            Some(Attached::There { file, here }) => (file.id, file.place[0], here),
            _ => panic!("no file"),
        };
    assert_eq!(here(&mut db, 1), (50, 1, true));
    let gone = |ids: &[i32]| Change::Deleted {
        channel: None,
        ids: ids.to_vec(),
    };
    db.chats(1, None).apply(1, &[gone(&[1])]).unwrap();
    sweep(&db);
    assert!(db.stored_file(1, 50, 2).unwrap().is_some());
    assert!(db.stored_file(1, !50, 2).unwrap().is_some());
    assert!(db.stored_file(2, 50, 2).unwrap().is_none());
    db.chats(1, None).apply(1, &[gone(&[2])]).unwrap();
    sweep(&db);
    assert!(db.stored_file(1, 50, 2).unwrap().is_none());
    assert!(db.stored_file(1, !50, 2).unwrap().is_none());
    assert_eq!(here(&mut db, 3), (60, 3, true));
    assert_eq!(rows(&db), 1);
    db.erase_chats(1).unwrap();
    sweep(&db);
    assert_eq!(rows(&db), 0);
}

/// Надіслане фото вже тут: ні стирати його, ні забирати із сервера знову не треба, хоч що сервер
/// скаже першим — номер повідомлення чи саме повідомлення.
#[test]
fn a_sent_file_stays() {
    let arena = arena();
    let disk = Disk::new(MIN_GROUPS);
    let (_s, _, mut db) = create(&disk, &arena);
    for (random, whole) in [(1, true), (2, false)] {
        let waiting = upload(&db, b"photo", &arena).unwrap();
        let out = outgoing(random, waiting, 5);
        db.chats(1, None).enqueue(vec![out], 1).unwrap().unwrap();
        let id = i32::try_from(random).unwrap();
        let sent = Change::Sent { random, id };
        let file = random + 50;
        if whole {
            db.chats(1, None)
                .apply(1, &[sent, photo(id, file)])
                .unwrap();
        } else {
            db.chats(1, None)
                .apply(1, &[photo(id, file), sent])
                .unwrap();
        }
        sweep(&db);
        let stored = db.stored_file(1, file, 9).unwrap();
        let (media, size) = (waiting, 5);
        assert!(stored == Some(Kept::Media(Stored { media, size })));
    }
    // Самого повідомлення ще немає, а файл уже не в черзі.
    let waiting = upload(&db, b"photo", &arena).unwrap();
    let out = outgoing(3, waiting, 5);
    db.chats(1, None).enqueue(vec![out], 1).unwrap().unwrap();
    let sent = Change::Sent { random: 3, id: 3 };
    db.chats(1, None).apply(1, &[sent]).unwrap();
    sweep(&db);
    let shown = db.chats(1, None).message(CHAT, 3).unwrap().unwrap();
    assert!(matches!(
        shown.file,
        Some(Attached::There { here: true, .. })
    ));
    db.chats(1, None).apply(1, &[photo(3, 53)]).unwrap();
    sweep(&db);
    let (media, size) = (waiting, 5);
    let stored = db.stored_file(1, 53, 9).unwrap();
    assert!(stored == Some(Kept::Media(Stored { media, size })));
}

/// Ненадіслане — єдина копія: ні брак місця, ні прибирання його не чіпають.
#[test]
fn space_is_taken_from_files_opened_long_ago() {
    let arena = arena();
    let disk = Disk::new(MIN_GROUPS);
    let (s, _, mut db) = create(&disk, &arena);
    let new = [photo(1, 50), photo(2, 60), photo(3, 70)];
    db.chats(1, None).apply(1, &new).unwrap();
    let mut keys = body(1);
    let keys = KeyringBody::parse(&mut keys).unwrap();
    let waiting = upload(&db, b"waiting", &arena).unwrap();
    let out = outgoing(1, waiting, 7);
    let crate::chats::Waiting { all: queued, .. } =
        db.chats(1, None).enqueue(vec![out], 5).unwrap().unwrap();
    assert!(queued[0].num > 0 && db.chats(1, None).snapshot().unwrap().outbox == queued);
    let third = s.free_blocks() as usize / 3 * 4096;
    keep(&db, 50, third, 1, &arena);
    keep(&db, 60, third, 2, &arena);
    assert!(db.stored_file(1, 50, 9).unwrap().is_some());
    keep(&db, 70, third, 3, &arena);
    let left = [50, 60, 70].map(|file| db.stored_file(1, file, 9).unwrap().is_some());
    assert_eq!(left, [true, false, true]);
    let huge = db.create_file(1 << 30, None, &keys, &mut OsEntropy, &arena);
    assert_eq!(
        huge.unwrap_err(),
        StoreError::Container(ContainerError::NoSpace)
    );
    assert!(db.stored_file(1, 50, 9).unwrap().is_some());
    sweep(&db);
    assert_eq!(download(&db, waiting, &arena).unwrap(), b"waiting");
    let shown = db
        .chats(1, None)
        .outbox(CHAT.into())
        .unwrap()
        .pop()
        .unwrap();
    assert!(shown.content == PHOTO && matches!(shown.file, Some(Attached::Queued(_))));
    assert_eq!(rows(&db), 3);
}

const DAY: i32 = 24 * 60 * 60;

fn used(db: &Database, file: i64) -> i32 {
    let sql = "SELECT used FROM tg_file WHERE space = 1 AND file = ?1";
    db.conn().query_row(sql, [file], |r| r.get(0)).unwrap()
}

/// Що тут лишилось; саме питання переглядом не є.
fn left(db: &Database) -> Vec<i64> {
    let sql = "SELECT file FROM tg_file ORDER BY file";
    let mut s = db.conn().prepare(sql).unwrap();
    let rows = s.query_map([], |r| r.get(0)).unwrap();
    rows.map(Result::unwrap).collect()
}

/// Перегляд диска не торкається, а на диск іде лише день (інваріант 18). Доки база відкрита, порядок
/// усе одно точний: забувається те, чого не відкривали, а з відкритого — давніше.
#[test]
fn looking_writes_nothing_until_the_end() {
    let arena = arena();
    let disk = Disk::new(MIN_GROUPS);
    let (_s, _, mut db) = create(&disk, &arena);
    let files = [50, 60, 70, 80];
    let new: Vec<_> = (1..).zip(files).map(|(id, file)| photo(id, file)).collect();
    db.chats(1, None).apply(1, &new).unwrap();
    for file in files {
        keep(&db, file, 9000, DAY + 5, &arena);
    }
    assert_eq!(files.map(|file| used(&db, file)), [DAY; 4]);
    let changes = || db.conn().total_changes();
    let before = (changes(), disk.writes());
    for file in [70, 50, 60, 50, 70] {
        assert!(db.stored_file(1, file, 3 * DAY + 7).unwrap().is_some());
    }
    assert_eq!((changes(), disk.writes()), before);
    assert!(db.trim_files(30_000).unwrap());
    db.save_views().unwrap();
    assert_eq!([50, 60, 70].map(|file| used(&db, file)), [3 * DAY; 3]);
    assert_eq!(left(&db), [50, 60, 70]);
    // Другий раз того ж дня писати вже нічого.
    let rows = changes();
    for file in [60, 70, 50] {
        db.stored_file(1, file, 3 * DAY + 9).unwrap();
    }
    db.save_views().unwrap();
    assert_eq!(changes(), rows);
    // Завеликий іде першим, хоч його щойно відкривали.
    keep(&db, 60, 20_000, DAY, &arena);
    for file in [70, 60, 50] {
        db.stored_file(1, file, 4 * DAY).unwrap();
    }
    assert!(db.trim_files(19_000).unwrap());
    assert_eq!(left(&db), [50, 70]);
    assert!(db.trim_files(9000).unwrap());
    assert_eq!(left(&db), [50]);
    // Поспіхом чи перед стиранням не пишемо нічого, і згодом теж (`AUDIT.md` S260).
    let before = used(&db, 50);
    db.stored_file(1, 50, 9 * DAY).unwrap();
    db.forget_views();
    db.save_views().unwrap();
    assert_eq!(used(&db, 50), before);
}

/// Дрібне лежить у базі й зникає так само, як і решта: з повідомленням, за межею, з акаунтом.
#[test]
fn small_files_live_in_the_database() {
    let arena = arena();
    let disk = Disk::new(MIN_GROUPS);
    let (_s, _, mut db) = create(&disk, &arena);
    let new = [photo(1, 50), photo(2, 60), photo(3, 70)];
    db.chats(1, None).apply(1, &new).unwrap();
    let small = |db: &Database| -> i64 {
        let sql = "SELECT count(*) FROM tg_small";
        db.conn().query_row(sql, [], |r| r.get(0)).unwrap()
    };
    let read = |db: &Database, file| match db.stored_file(1, file, 0).unwrap() {
        Some(Kept::Small(bytes)) => bytes,
        _ => panic!("not a small file"),
    };
    db.keep_small(1, 50, b"first", DAY).unwrap();
    db.keep_small(1, 50, b"second", DAY).unwrap();
    db.keep_small(1, 60, &[7; SMALL_MAX], 2 * DAY).unwrap();
    assert_eq!(
        (read(&db, 50), read(&db, 60).len()),
        (b"second".into(), SMALL_MAX)
    );
    assert_eq!((small(&db), rows(&db)), (2, 0));
    assert!(db.stored_file(2, 50, 0).unwrap().is_none());
    assert!(matches!(
        db.chats(1, None).message(CHAT, 1).unwrap().unwrap().file,
        Some(Attached::There { here: true, .. })
    ));
    for wrong in [&[][..], &[7; SMALL_MAX + 1]] {
        assert!(db.keep_small(1, 70, wrong, DAY).is_err());
    }
    // Звичайний файл поруч живе, а межа рахує обидва.
    let media = keep(&db, 70, 9000, 3 * DAY, &arena);
    sweep(&db);
    assert_eq!(download(&db, media, &arena).unwrap(), bytes(1, 9000));
    let all = SMALL_MAX as u64 + 9006;
    assert_eq!(db.files_size().unwrap(), all);
    // Те саме, але вже в контейнері: старого в базі не лишається.
    keep(&db, 50, 9000, 4 * DAY, &arena);
    sweep(&db);
    assert_eq!((small(&db), rows(&db)), (1, 2));
    db.save_views().unwrap();
    assert!(db.trim_files(20_000).unwrap());
    assert_eq!(small(&db), 0);
    db.keep_small(1, 60, b"again", DAY).unwrap();
    let gone = Change::Deleted {
        channel: None,
        ids: vec![2],
    };
    db.chats(1, None).apply(1, &[gone]).unwrap();
    sweep(&db);
    assert_eq!((small(&db), rows(&db)), (0, 2));
    // Копія, що дописалась, коли повідомлення вже видалили, не лишається (`AUDIT.md` S263).
    assert!(!db.keep_small(1, 60, b"late", DAY).unwrap());
    keep(&db, 60, 9000, DAY, &arena);
    erase(&db);
    assert_eq!((small(&db), rows(&db)), (0, 2));
    assert!(db.keep_small(1, 70, b"account", DAY).unwrap());
    assert_eq!(db.chat_spaces().unwrap(), [1]);
    db.erase_chats(1).unwrap();
    assert_eq!(small(&db), 0);
}

/// Стікер із панелі не належить жодному повідомленню, але файл його — не сирота.
#[test]
fn a_document_keeps_its_file() {
    let arena = arena();
    let disk = Disk::new(MIN_GROUPS);
    let (_s, _, mut db) = create(&disk, &arena);
    let docs = vec![Doc {
        id: 50,
        content: 3,
        place: vec![1],
        emoji: String::new(),
        flags: 0,
    }];
    let stock = Stock {
        docs,
        ..Stock::default()
    };
    let new = [Change::Stock(Box::new(stock))];
    db.chats(1, None).apply(1, &new).unwrap();
    assert!(db.keep_small(1, 50, b"sticker", DAY).unwrap());
    // Те саме під `~`: менша картинка того ж документа.
    assert!(db.keep_small(1, !50, b"cover", DAY).unwrap());
    assert!(!db.keep_small(1, 60, b"nobody", DAY).unwrap());
    assert!(!db.keep_small(2, 50, b"stranger", DAY).unwrap());
    sweep(&db);
    assert!(db.stored_file(1, 50, DAY).unwrap().is_some());
    assert_eq!(db.files_by_content().unwrap(), [(3, 12)]);
}

/// Повне сховище забуває давнє, а не те, що щойно забрали й показали (`AUDIT.md` C260).
#[test]
fn a_file_just_kept_is_not_the_oldest() {
    let arena = arena();
    let disk = Disk::new(MIN_GROUPS);
    let (_s, _, mut db) = create(&disk, &arena);
    let new = [photo(1, 50), photo(2, 60), photo(3, 70)];
    db.chats(1, None).apply(1, &new).unwrap();
    keep(&db, 50, 9000, DAY, &arena);
    keep(&db, 60, 9000, DAY, &arena);
    db.stored_file(1, 50, DAY).unwrap();
    db.keep_small(1, 70, &[7; 9000], DAY).unwrap();
    assert!(db.trim_files(20_000).unwrap());
    assert_eq!(left(&db), [50, 70]);
    assert!(db.trim_files(10_000).unwrap());
    assert_eq!(left(&db), [70]);
}

fn owner(id: i64, photo: Option<Photo>) -> Change {
    Change::Peer(Peer {
        id,
        hash: Some(1),
        face: photo,
        kind: 0,
        title: format!("peer {id}"),
        flags: 0,
        tl: Vec::new(),
    })
}

const fn portrait(id: i64, hash: i64) -> Option<Photo> {
    Some(Photo {
        id,
        dc: 2,
        hash: Some(hash),
        sure: true,
    })
}

/// Картинка живе, доки фото те саме, а де його взяти, знає останній об'єкт сервера.
#[test]
fn a_face_lives_as_long_as_the_photo() {
    let arena = arena();
    let disk = Disk::new(MIN_GROUPS);
    let (_s, _, mut db) = create(&disk, &arena);
    let tell = |db: &mut Database, photo| {
        let told = db.chats(1, None).apply(1, &[owner(CHAT, photo)]);
        drop(told.unwrap());
        db.face(1, CHAT, DAY).unwrap()
    };
    assert!(tell(&mut db, None).is_none());
    let face = tell(&mut db, portrait(7, 70)).unwrap();
    assert_eq!(
        (face.peer, face.photo, face.dc, face.hash),
        (CHAT, 7, 2, 70)
    );
    assert!(face.data.is_empty());
    assert_eq!(db.chats(1, None).photo(CHAT).unwrap(), 7);
    // Пізня копія попереднього фото, чужий акаунт, завелике — ні.
    assert!(!db.keep_face(1, (CHAT, 6), b"late", DAY).unwrap());
    assert!(!db.keep_face(2, (CHAT, 7), b"other", DAY).unwrap());
    for wrong in [&[][..], &[7; SMALL_MAX + 1]] {
        assert!(db.keep_face(1, (CHAT, 7), wrong, DAY).is_err());
    }
    assert!(db.keep_face(1, (CHAT, 7), b"seven", DAY).unwrap());
    // Нове право чи мовчання про фото картинки не чіпають.
    let face = tell(&mut db, portrait(7, 71)).unwrap();
    assert_eq!((face.hash, face.data), (71, b"seven".to_vec()));
    assert_eq!(tell(&mut db, None).unwrap().data, b"seven");
    // Повний об'єкт буває й без права: відоме лишається.
    let unnamed = portrait(7, 0).map(|photo| Photo {
        hash: None,
        ..photo
    });
    assert_eq!(tell(&mut db, unnamed).unwrap().hash, 71);
    // Неповний об'єкт про знайомого фото не міняє, а про нового — каже.
    let unsure = |id| {
        portrait(id, 5).map(|photo| Photo {
            sure: false,
            ..photo
        })
    };
    assert_eq!(tell(&mut db, unsure(0)).unwrap().photo, 7);
    assert_eq!(tell(&mut db, unsure(9)).unwrap().photo, 7);
    let stranger = [owner(CHAT + 1, unsure(9))];
    db.chats(1, None).apply(1, &stranger).unwrap();
    assert_eq!(db.face(1, CHAT + 1, DAY).unwrap().unwrap().photo, 9);
    // Інше фото — старе зникає одразу; фото прибрали — немає й рядка.
    let face = tell(&mut db, portrait(8, 71)).unwrap();
    assert!(face.photo == 8 && face.data.is_empty());
    assert!(db.keep_face(1, (CHAT, 8), b"eight", DAY).unwrap());
    assert_eq!(db.faces_size().unwrap(), 5);
    assert!(tell(&mut db, portrait(0, 0)).is_none());
    assert_eq!(db.faces_size().unwrap(), 0);
    db.erase_chats(1).unwrap();
    assert!(db.face(1, CHAT + 1, DAY).unwrap().is_none());
}

/// Аватари — частина тієї самої межі, а чистити їх можна й окремо.
#[test]
fn faces_share_the_limit_and_are_counted_apart() {
    let arena = arena();
    let disk = Disk::new(MIN_GROUPS);
    let (_s, _, mut db) = create(&disk, &arena);
    let mut new = vec![photo(1, 50), photo(2, 60)];
    new.extend([1, 2, 3].map(|id| owner(id, portrait(id * 10, 1))));
    db.chats(1, None).apply(1, &new).unwrap();
    let faces = |db: &Database| {
        let kept = |id: &i64| !db.face(1, *id, 0).unwrap().unwrap().data.is_empty();
        let left: Vec<i64> = [1, 2, 3].into_iter().filter(kept).collect();
        db.forget_views();
        left
    };
    keep(&db, 50, 9000, 2 * DAY, &arena);
    db.keep_small(1, !50, &[7; 500], 9 * DAY).unwrap();
    for (id, day) in [(1, 1), (2, 3), (3, 4)] {
        let picture = [7; 1000];
        assert!(db.keep_face(1, (id, id * 10), &picture, day * DAY).unwrap());
    }
    assert_eq!(db.files_size().unwrap(), 12_500);
    assert_eq!(db.faces_size().unwrap(), 3000);
    // Кого забути, каже самий індекс: інакше кожен крок читав би всі картинки.
    let plan = "EXPLAIN QUERY PLAN SELECT space, peer, 0, size, used FROM tg_face WHERE size > 0";
    let plan: String = db.conn().query_row(plan, [], |r| r.get(3)).unwrap();
    assert!(plan.contains("COVERING INDEX tg_face_used"), "{plan}");
    // Менша картинка — той самий вид, що й повідомлення.
    assert_eq!(db.files_by_content().unwrap(), [(PHOTO, 9500)]);
    db.save_views().unwrap();
    // Найдавніше першим, хоч би що воно було.
    assert!(db.trim_files(12_000).unwrap());
    assert_eq!((faces(&db), left(&db)), (vec![2, 3], vec![!50, 50]));
    assert!(db.trim_files(11_000).unwrap());
    assert_eq!((faces(&db), left(&db)), (vec![2, 3], vec![!50]));
    db.forget_files_of(&[PHOTO + 1, 0]).unwrap();
    assert_eq!(left(&db), [!50]);
    db.forget_files_of(&[PHOTO]).unwrap();
    assert_eq!((faces(&db), left(&db)), (vec![2, 3], vec![]));
    keep(&db, 60, 9000, DAY, &arena);
    db.forget_faces().unwrap();
    assert_eq!((faces(&db), left(&db)), (vec![], vec![60]));
    // Саме фото нікуди не ділось: картинку сервер віддасть знову.
    assert!(db.keep_face(1, (2, 20), b"again", DAY).unwrap());
    db.forget_files().unwrap();
    assert_eq!((faces(&db), left(&db)), (vec![], vec![]));
}

/// Забули картинку — забули й те, що її бачили: інакше закриття записало б день перегляду
/// знову (`AUDIT.md` S264).
#[test]
fn a_forgotten_face_was_never_seen() {
    let arena = arena();
    let disk = Disk::new(MIN_GROUPS);
    let (_s, _, mut db) = create(&disk, &arena);
    let listed = |db: &mut Database, chats| {
        let told = db.chats(1, None).apply(1, &[Change::Listed(Some(chats))]);
        drop(told.unwrap());
    };
    let used = |db: &Database| -> Vec<i32> {
        db.save_views().unwrap();
        let mut s = db.conn().prepare("SELECT used FROM tg_face").unwrap();
        let rows = s.query_map([], |r| r.get(0)).unwrap();
        rows.map(Result::unwrap).collect()
    };
    let seen = |db: &Database| {
        assert!(db.keep_face(1, (CHAT, 7), b"seven", DAY).unwrap());
        assert_eq!(db.face(1, CHAT, 5 * DAY).unwrap().unwrap().data, b"seven");
    };
    let new = [owner(CHAT, portrait(7, 70)), photo(1, 50)];
    db.chats(1, None).apply(1, &new).unwrap();
    seen(&db);
    assert_eq!(used(&db), [5 * DAY]);
    seen(&db);
    db.forget_faces().unwrap();
    assert_eq!(used(&db), [0]);
    // Фото змінили.
    seen(&db);
    let new = [owner(CHAT, portrait(8, 70)), owner(CHAT, portrait(7, 70))];
    db.chats(1, None).apply(1, &new).unwrap();
    assert_eq!(used(&db), [0]);
    // Чату з людиною більше немає.
    seen(&db);
    listed(&mut db, Vec::new());
    assert_eq!((used(&db), db.faces_size().unwrap()), (vec![0], 0));
}

/// Повне сховище: дрібному місце звільняє найдавніше, а ненадісланого не чіпає ніхто
/// (`AUDIT.md` D100).
#[test]
fn a_small_file_waits_for_room() {
    let arena = arena();
    let disk = Disk::new(MIN_GROUPS);
    let (_s, _, mut db) = create(&disk, &arena);
    let mut new: Vec<Change> = (3..40).map(|id| photo(id, id.into())).collect();
    new.extend([photo(2, 60), owner(1, portrait(10, 1))]);
    db.chats(1, None).apply(1, &new).unwrap();
    let room = |db: &Database| usize::try_from(db.space().unwrap().room().unwrap()).unwrap();
    let small = [7; SMALL_MAX];
    let half = room(&db) / 2;
    let waiting = upload(&db, &bytes(1, half * 4096), &arena).unwrap();
    let out = outgoing(1, waiting, (half * 4096) as u64);
    db.chats(1, None).enqueue(vec![out], 5).unwrap().unwrap();
    for file in 3..40 {
        // Разом із мітками справжності файл займає трохи більше, ніж важить.
        if room(&db) > 20 {
            keep(&db, file, room(&db) * 9 / 10 * 4096, DAY, &arena);
        }
    }
    let full = StoreError::Container(ContainerError::NoSpace);
    assert_eq!(db.keep_small(1, 60, &small, DAY).unwrap_err(), full);
    assert_eq!(db.keep_face(1, (1, 10), &small, DAY).unwrap_err(), full);
    let mut steps = 0;
    while db.keep_small(1, 60, &small, DAY).is_err() {
        assert!(db.free_step().unwrap());
        steps += 1;
    }
    // Пішло найдавніше, і лише воно: далі місця вже досить.
    let after = left(&db);
    assert!(steps > 1 && !after.contains(&3) && after.contains(&4) && after.contains(&60));
    assert!(db.keep_face(1, (1, 10), &small, 0).unwrap());
    while db.free_step().unwrap() {}
    assert_eq!((db.files_size().unwrap(), rows(&db)), (0, 1));
    assert_eq!(download(&db, waiting, &arena).unwrap().len(), half * 4096);
}

/// Межа забирає те, чого найдовше не відкривали, а «очистити» — усе, крім ненадісланого.
#[test]
fn the_cache_has_a_limit_and_can_be_emptied() {
    let arena = arena();
    let disk = Disk::new(MIN_GROUPS);
    let (_s, _, mut db) = create(&disk, &arena);
    let new = [photo(1, 50), photo(2, 60), photo(3, 70)];
    db.chats(1, None).apply(1, &new).unwrap();
    let waiting = upload(&db, b"waiting", &arena).unwrap();
    let out = outgoing(1, waiting, 7);
    db.chats(1, None).enqueue(vec![out], 5).unwrap().unwrap();
    for (file, used) in [(50, 3), (60, 1), (70, 2)] {
        keep(&db, file, 9000, used * DAY, &arena);
    }
    // Наступне відкриття бази: точного порядку вже немає, лише дні.
    db.save_views().unwrap();
    assert_eq!(db.files_size().unwrap(), 27_000);
    assert!(!db.trim_files(27_000).unwrap());
    assert!(db.trim_files(10_000).unwrap());
    assert_eq!(left(&db), [50, 70]);
    assert!(db.trim_files(10_000).unwrap());
    assert_eq!(left(&db), [50]);
    assert!(!db.trim_files(10_000).unwrap());
    // Завеликий сам іде раніше за давніший малий.
    keep(&db, 60, 20_000, 4 * DAY, &arena);
    assert!(db.trim_files(10_000).unwrap());
    assert_eq!(left(&db), [50]);
    keep(&db, 60, 9000, 4 * DAY, &arena);
    db.forget_files().unwrap();
    erase(&db);
    assert_eq!((db.files_size().unwrap(), rows(&db)), (0, 1));
    assert!(!db.trim_files(0).unwrap());
    assert_eq!(download(&db, waiting, &arena).unwrap(), b"waiting");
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
    erase(&db);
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
        .create_media(3000, None, &keys, &mut OsEntropy, &arena)
        .unwrap();
    up.write(&db, &[7; 3000]).unwrap();
    assert!(!up.tail.is_empty());
    let from = disk.0.lock().unwrap().log.len();
    up.finish(&db).unwrap();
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
    erase(&db);
    assert_eq!(left(), 0);
}

/// Великий файл стирається частинами: між ними потік сховища бере інше. Ключа немає одразу, а
/// обірване на середині доробляє наступне відкриття.
#[test]
fn a_big_file_is_erased_in_parts() {
    let arena = arena();
    let disk = Disk::new(MIN_GROUPS);
    let (s, _, db) = create(&disk, &arena);
    let before = s.free_blocks();
    let id = upload(&db, &bytes(1, 20 << 20), &arena).unwrap();
    let blocks = before - s.free_blocks();
    assert!(db.delete_media(id).unwrap());
    assert_eq!(download(&db, id, &arena).unwrap_err(), StoreError::NoMedia);
    let key: Vec<u8> = db
        .conn()
        .query_row("SELECT key FROM media", [], |r| r.get(0))
        .unwrap();
    assert_eq!(key, [0; 105]);
    assert_eq!(db.erase_step().unwrap(), 2048);
    assert_eq!(rows(&db), 1);
    assert_eq!(before - s.free_blocks(), blocks - 2048);
    lock(s, db);
    let (s, db) = reopen(&disk, &arena);
    assert_eq!(before - s.free_blocks(), blocks - 2048);
    erase(&db);
    assert_eq!((rows(&db), s.free_blocks()), (0, before));
    lock(s, db);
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
            erase(&db);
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
                let arena = self::arena();
                let mut crashes = Crashes::new(start, log);
                for (at, &fate) in fates.iter().enumerate() {
                    if at % CRASH_WORKERS != worker {
                        crashes.advance();
                        continue;
                    }
                    let broken = Disk::of(crashes.crash(fate));
                    let (_s, db) = reopen(&broken, &arena);
                    assert_eq!(integrity(&db), "ok", "at {at} {fate:?}");
                    // Стирання могло обірватись і між частинами.
                    erase(&db);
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
