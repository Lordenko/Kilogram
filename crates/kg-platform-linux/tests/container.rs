//! Сховище на справжньому файлі: каталог даних → контейнер → база й медіа. Дочірній процес
//! пише, доки його не вб'ють `SIGKILL`; батьківський відкриває те, що лишилось.
//!
//! Контейнер — 1 ГіБ, тож тест `#[ignore]`: `cargo test --release -p kg-platform-linux --test
//! container -- --ignored --nocapture`. Каталог — `KG_LIVE_DIR`, інакше тимчасовий.

#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::print_stdout)]

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use kg_crypto::{
    KEYRING_BODY_LEN, KeyKind, KeyringBody, Lane, MIN_GROUPS, Namespace, OsEntropy,
    SEALED_CHUNK_LEN, SlotIndex,
};
use kg_platform_linux::DataDir;
use kg_secmem::{Arena, SecretArray};
use kg_store::chats::{Change, Extra, File, Message, Peer, Photo};
use kg_store::{Container, Database, FileDevice, MediaId, Session};

const SEED: [u8; 32] = [0x11; 32];
const MK: [u8; 32] = [0x22; 32];
const CANARY: &[u8] = b"KG-LIVE-CANARY-3f9a";

fn body() -> [u8; KEYRING_BODY_LEN] {
    let mut out = [0; KEYRING_BODY_LEN];
    let mut keys = KeyringBody::init_empty(&mut out);
    keys.insert(KeyKind::MEDIA, 0, &[3; 32]).unwrap();
    keys.insert(KeyKind::PREFS, 0, &[4; 32]).unwrap();
    out
}

fn open(dir: &DataDir, arena: &Arena, create: bool) -> (Session<FileDevice>, Database) {
    let dev = FileDevice::new(dir.open_container().unwrap().unwrap());
    let lane = Lane::of_slot(SlotIndex::new(0).unwrap());
    let container = Container::open(dev, &SEED, lane, arena, 64, Box::new(OsEntropy)).unwrap();
    let session = Session::new(container);
    let id = if create {
        session.allow_alloc().unwrap();
        session.create_volume(&MK, &body()).unwrap()
    } else {
        session
            .open_volume(&MK, &mut [0; KEYRING_BODY_LEN])
            .unwrap()
    };
    let mut key: SecretArray<32> = arena.array().unwrap();
    key.expose_mut().fill(9);
    let opening = session.open_database(id, &key, arena).unwrap();
    session.allow_alloc().unwrap();
    (session, opening.finish().unwrap())
}

/// Пише, доки не вб'ють: рядок у простір, зрідка — медіа. Після кожного — рядок у stdout.
#[test]
#[ignore = "дочірній процес тесту live_kill"]
fn child_writes_forever() {
    let Some(base) = std::env::var_os("KG_LIVE_CHILD") else {
        return;
    };
    let arena = Arena::new(256 * 1024).unwrap();
    let dir = DataDir::open_in(Path::new(&base)).unwrap();
    let (_session, db) = open(&dir, &arena, false);
    let mut body = body();
    let keys = KeyringBody::parse(&mut body).unwrap();
    let prefs = Namespace::new(KeyKind::PREFS, 0).unwrap();
    let start = db.namespace(prefs, &keys).unwrap().usage().unwrap().rows;
    for n in start..u64::MAX {
        let store = db.namespace(prefs, &keys).unwrap();
        let value = [CANARY, &n.to_le_bytes()].concat().repeat(40);
        store.put(&n.to_le_bytes(), &value, &mut OsEntropy).unwrap();
        println!("row {n}");
        if n % 16 == 0 {
            let data = CANARY.repeat(10_000);
            let mut up = db
                .create_media(data.len() as u64, None, &keys, &mut OsEntropy, &arena)
                .unwrap();
            up.write(&db, &data).unwrap();
            let id = up.finish(&db).unwrap();
            println!("media {}", id.get());
            if n % 32 == 0 {
                db.delete_media(id).unwrap();
                while db.erase_step().unwrap() > 0 {}
                println!("gone {}", id.get());
            }
        }
    }
}

#[test]
#[ignore = "пише 1 ГіБ"]
fn live_kill() {
    let base = std::env::var_os("KG_LIVE_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
    let base = base.join(format!("kg-live-{}", std::process::id()));
    std::fs::create_dir(&base).unwrap();
    let result = std::panic::catch_unwind(|| run(&base));
    std::fs::remove_dir_all(&base).unwrap();
    result.unwrap();
}

fn run(base: &Path) {
    let arena = Arena::new(256 * 1024).unwrap();
    let dir = DataDir::open_in(base).unwrap();
    let begin = Instant::now();
    let new = dir.new_container().unwrap();
    let mut dev = FileDevice::new(new.file().try_clone().unwrap());
    Container::format(&mut dev, MIN_GROUPS, &mut OsEntropy, &mut |_| ()).unwrap();
    let file = new.publish().unwrap();
    println!("format: {:?}", begin.elapsed());
    println!("overwrite: {:?}", DataDir::container_overwrite(&file));
    let (session, db) = open(&dir, &arena, true);
    db.close_for_lock().unwrap();
    session.close().unwrap();
    drop(dir);

    let (mut rows, mut media, mut gone) = (0u64, Vec::new(), Vec::new());
    for round in 0..12u64 {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "child_writes_forever",
                "--nocapture",
            ])
            .env("KG_LIVE_CHILD", base)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut out = BufReader::new(child.stdout.take().unwrap());
        let mut lines = Vec::new();
        for _ in 0..40 + round * 37 {
            let mut line = String::new();
            assert_ne!(out.read_line(&mut line).unwrap(), 0, "child died early");
            lines.push(line);
        }
        child.kill().unwrap();
        child.wait().unwrap();
        let mut rest = String::new();
        out.read_to_string(&mut rest).unwrap();
        for line in lines.iter().map(String::as_str).chain(rest.lines()) {
            // Рядок libtest передує першому нашому, тож шукаємо всередині.
            let words: Vec<&str> = line.split_whitespace().collect();
            let Some([what, n]) = words.last_chunk() else {
                continue;
            };
            match *what {
                "row" => rows = n.parse::<u64>().unwrap() + 1,
                "media" => media.push(n.parse::<i64>().unwrap()),
                "gone" => gone.push(n.parse::<i64>().unwrap()),
                _ => {}
            }
        }

        let dir = DataDir::open_in(base).unwrap();
        let begin = Instant::now();
        let (session, db) = open(&dir, &arena, false);
        let opened = begin.elapsed();
        db.check_integrity().unwrap();
        let mut body = body();
        let keys = KeyringBody::parse(&mut body).unwrap();
        let prefs = Namespace::new(KeyKind::PREFS, 0).unwrap();
        let found = db.namespace(prefs, &keys).unwrap().entries().unwrap().len() as u64;
        assert!(found >= rows, "{found} rows instead of {rows}");
        let mut work = Box::new([0; SEALED_CHUNK_LEN]);
        for id in media.iter().filter(|id| !gone.contains(id)) {
            // Видалення могло встигнути до `gone`: останнє медіа кола тоді зникло чесно.
            let Ok(mut file) = db.media(MediaId::from_raw(*id), None, &keys, &arena) else {
                assert_eq!(Some(id), media.last(), "media is lost");
                continue;
            };
            for i in 0..file.layout().unwrap().chunk_count() {
                file.read_chunk(i, &mut work).unwrap();
            }
        }
        media.retain(|id| {
            !gone.contains(id)
                && db
                    .media(MediaId::from_raw(*id), None, &keys, &arena)
                    .is_ok()
        });
        println!(
            "round {round}: {found} rows, {} media, open {opened:?}",
            media.len()
        );
        db.close_for_lock().unwrap();
        session.close().unwrap();
    }

    let begin = Instant::now();
    let mut file = DataDir::open_in(base)
        .unwrap()
        .open_container()
        .unwrap()
        .unwrap();
    let mut tail = Vec::new();
    let mut chunk = vec![0; 1 << 20];
    loop {
        let n = file.read(&mut chunk).unwrap();
        if n == 0 {
            break;
        }
        tail.extend_from_slice(&chunk[..n]);
        for secret in [CANARY, b"SQLite format 3", &MK[..], &SEED[..]] {
            assert!(!tail.windows(secret.len()).any(|w| w == secret));
        }
        tail.drain(..tail.len() - 64);
    }
    println!("canary scan: {:?}", begin.elapsed());
}

/// Скільки з десяти тисяч забраних файлів додає до входу: половина — аватари, половина — дрібне з
/// повідомлень (`ARCHITECTURE.md` §12.4: не більше 50 мс).
#[test]
#[ignore = "пише 1 ГіБ"]
fn login_with_many_files() {
    const FILES: i32 = 10_000;
    let base = std::env::var_os("KG_LIVE_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
    let base = base.join(format!("kg-login-{}", std::process::id()));
    std::fs::create_dir(&base).unwrap();
    let arena = Arena::new(256 * 1024).unwrap();
    let dir = DataDir::open_in(&base).unwrap();
    let new = dir.new_container().unwrap();
    let mut dev = FileDevice::new(new.file().try_clone().unwrap());
    Container::format(&mut dev, MIN_GROUPS, &mut OsEntropy, &mut |_| ()).unwrap();
    new.publish().unwrap();
    let (session, db) = open(&dir, &arena, true);
    db.close_for_lock().unwrap();
    session.close().unwrap();
    let before = login(&dir, &arena, 0);

    let (session, mut db) = open(&dir, &arena, false);
    for from in (0..FILES).step_by(1000) {
        let new: Vec<Change> = (from..from + 1000).map(change).collect();
        db.chats(1, None).apply(1, &new).unwrap();
    }
    // Разом — трохи менше за межу дрібного, 64 МіБ.
    let bytes = [0x5a; 6500];
    for id in 0..FILES {
        let n = i64::from(id) + 1;
        let kept = if id % 2 == 0 {
            db.keep_face(1, (n, n), &bytes, 1).unwrap()
        } else {
            db.keep_small(1, n, &bytes, 1).unwrap()
        };
        assert!(kept, "{id}");
    }
    db.close_for_lock().unwrap();
    session.close().unwrap();
    let after = login(&dir, &arena, 20);
    // Далі потік сховища прибирає, а перше прохання людини може його й застати.
    cold(&dir);
    let (session, db) = open(&dir, &arena, false);
    let begin = Instant::now();
    db.delete_lost_files().unwrap();
    let sweep = begin.elapsed();
    let begin = Instant::now();
    assert!(db.trim_files(1 << 20).unwrap());
    let trim = begin.elapsed();
    db.close_for_lock().unwrap();
    session.close().unwrap();
    std::fs::remove_dir_all(&base).unwrap();
    println!(
        "без файлів: {before:?}; {FILES} файлів: {after:?}; сироти: {sweep:?}; забути один: {trim:?}"
    );
    assert!(after < before + Duration::from_millis(50));
    assert!(sweep < Duration::from_millis(200), "{sweep:?}");
}

/// Людина з фото — для аватара, повідомлення з файлом — для решти.
fn change(id: i32) -> Change {
    let n = i64::from(id) + 1;
    if id % 2 == 0 {
        return Change::Peer(Peer {
            id: n,
            hash: Some(1),
            face: Some(Photo {
                id: n,
                dc: 2,
                hash: Some(1),
                sure: true,
            }),
            kind: 0,
            title: format!("peer {n}"),
            flags: 0,
            tl: Vec::new(),
        });
    }
    Change::New(Message {
        topic: 0,
        marks: Vec::new(),
        origin: None,
        chat: 1,
        id: id + 1,
        date: 1000 + id,
        sender: 1,
        out: false,
        content: 1,
        text: String::new(),
        detail: String::new(),
        reply: None,
        quote: String::new(),
        edited: false,
        expires: None,
        flags: 0,
        file: Some(File {
            id: n,
            place: vec![1],
        }),
        extra: Extra::default(),
        album: None,
        tl: Vec::new(),
    })
}

/// Кеш диска — порожній.
fn cold(dir: &DataDir) {
    let file = dir.open_container().unwrap().unwrap();
    rustix::fs::fadvise(&file, 0, None, rustix::fs::Advice::DontNeed).unwrap();
}

/// Медіана входу з холодним кешем диска: відкрити базу й показати `faces` аватарів.
fn login(dir: &DataDir, arena: &Arena, faces: i64) -> Duration {
    let mut times: Vec<_> = (0..11)
        .map(|_| {
            cold(dir);
            let begin = Instant::now();
            let (session, db) = open(dir, arena, false);
            for n in 0..faces {
                assert!(!db.face(1, n * 2 + 1, 1).unwrap().unwrap().data.is_empty());
            }
            let took = begin.elapsed();
            db.close_for_lock().unwrap();
            session.close().unwrap();
            took
        })
        .collect();
    times.sort_unstable();
    times[times.len() / 2]
}
