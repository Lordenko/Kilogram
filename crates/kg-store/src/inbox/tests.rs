//! Скринька на диску з пам'яті: що покладено після блокування, прочитає лише наступне відкриття.

use kg_crypto::{MIN_GROUPS, OsEntropy};

use super::*;
use crate::container::tests::disk::{Crashes, Disk, Fate, Rng};
use crate::db::tests::contains;
use crate::media::tests::{arena, create, erase, lock, reopen, upload};

const SPACE: u32 = 5;
const SECRET: [u8; 32] = [7; 32];

fn message(qts: i32, len: usize) -> Letter {
    let tl = vec![u8::try_from(qts % 251).unwrap(); len];
    let news = SecretNews::Letter(tl);
    Letter { qts, news }
}

fn slit(db: &Database, disk: &Disk, arena: &Arena) -> Slit<Disk> {
    let slit = db.slit(SPACE, &SECRET, disk.clone(), 0, arena).unwrap();
    slit.unwrap()
}

/// Профіль зі скринькою, вже заблокований.
fn locked(disk: &Disk, arena: &Arena) -> Slit<Disk> {
    let (s, _, db) = create(disk, arena);
    assert!(
        db.slit(SPACE, &SECRET, disk.clone(), 0, arena)
            .unwrap()
            .is_none()
    );
    db.make_inbox(SPACE).unwrap();
    let free = s.free_blocks();
    db.make_inbox(SPACE).unwrap();
    assert_eq!(s.free_blocks(), free);
    let slit = slit(&db, disk, arena);
    lock(s, db);
    slit
}

fn read(db: &Database, arena: &Arena) -> (Vec<Letter>, u32) {
    db.letters(SPACE, &SECRET, arena).unwrap()
}

#[test]
fn what_came_while_locked_is_read_once() {
    let arena = arena();
    let disk = Disk::new(MIN_GROUPS);
    let mut slit = locked(&disk, &arena);
    let chat = SecretNews::Chat {
        tl: vec![4; 300],
        date: 9,
    };
    let read_by = SecretNews::Read {
        chat: -5,
        upto: 6,
        date: 7,
    };
    let sent = [
        message(3, 200),
        Letter { qts: 0, news: chat },
        // Довший за блок, і рівно до його краю.
        message(4, 9_000),
        message(5, ROOM - 13),
        Letter {
            qts: 0,
            news: read_by,
        },
    ];
    slit.put(&sent[..3], &mut OsEntropy).unwrap();
    slit.put(&sent[3..4], &mut OsEntropy).unwrap();
    slit.put(&sent[4..], &mut OsEntropy).unwrap();
    slit.put(&[], &mut OsEntropy).unwrap();
    assert_eq!(slit.at, 5);
    drop(slit);
    assert_eq!(arena.in_use(), 0);

    let (s, db) = reopen(&disk, &arena);
    let (letters, used) = read(&db, &arena);
    assert!(letters == sent && used == 5);
    // Без секрету — нічого, навіть коли місце відоме.
    let other = db.letters(SPACE, &[8; 32], &arena).unwrap();
    assert!(other.0.is_empty() && other.1 == 0);
    db.clear_inbox(SPACE, used).unwrap();
    assert!(read(&db, &arena).0.is_empty());
    lock(s, db);
}

/// Хто взяв диск разом із пам'яттю заблокованого ядра, листів однаково не прочитає.
#[test]
fn the_slit_cannot_read() {
    let arena = arena();
    let disk = Disk::new(MIN_GROUPS);
    let mut slit = locked(&disk, &arena);
    slit.put(&[message(1, 3_000)], &mut OsEntropy).unwrap();
    let place = slit.places.expose().first_chunk().unwrap();
    let number = u64::from_le_bytes(*place);
    let mut block = *disk.image().block(number);
    assert!(!contains(&block, &[1; 16]));
    let secret = slit.public;
    assert!(open_inbox(&secret, slit.outer.expose(), number, &mut block).is_err());
}

#[test]
fn a_full_box_refuses_and_keeps_what_it_has() {
    let arena = arena();
    let disk = Disk::new(MIN_GROUPS);
    let mut slit = locked(&disk, &arena);
    for qts in 1..=511 {
        slit.put(&[message(qts, 20)], &mut OsEntropy).unwrap();
    }
    let full = StoreError::Container(ContainerError::NoSpace);
    let long = slit.put(&[message(512, 5_000)], &mut OsEntropy);
    assert_eq!(long, Err(full));
    slit.put(&[message(512, 20)], &mut OsEntropy).unwrap();
    assert_eq!(slit.put(&[message(513, 1)], &mut OsEntropy), Err(full));
    drop(slit);
    let (s, db) = reopen(&disk, &arena);
    let (letters, used) = read(&db, &arena);
    assert_eq!((letters.len(), used), (512, INBOX_BLOCKS));
    assert_eq!(letters[511].qts, 512);
    lock(s, db);
}

/// Місце скриньки не дістанеться нікому, а після виходу з акаунта повертається шумом.
#[test]
fn the_place_is_its_own_until_the_account_goes() {
    let arena = arena();
    let disk = Disk::new(MIN_GROUPS);
    let mut slit = locked(&disk, &arena);
    slit.put(&[message(1, 100)], &mut OsEntropy).unwrap();
    let first = u64::from_le_bytes(*slit.places.expose().first_chunk().unwrap());
    drop(slit);
    let (s, mut db) = reopen(&disk, &arena);
    for _ in 0..40 {
        upload(&db, &[3; 100_000], &arena).unwrap();
    }
    assert_eq!(read(&db, &arena).0.len(), 1);
    db.conn().execute_batch("DELETE FROM media").unwrap();
    erase(&db);
    lock(s, db);
    let (s, reopened) = reopen(&disk, &arena);
    db = reopened;
    // Уже після того, як база виросла під рядки медіа: міряємо лише скриньку.
    let free = s.free_blocks();
    let sealed = disk.image().block(first);
    db.erase_chats(SPACE).unwrap();
    assert!(s.free_blocks() >= free + INBOX_BLOCKS);
    assert!(disk.image().block(first) != sealed);
    assert!(db.chat_spaces().unwrap().is_empty());
    assert!(read(&db, &arena).0.is_empty());
    lock(s, db);
}

/// Підтверджене серверу переживає збій живлення на будь-якому записі, а обірване не показується.
#[test]
fn a_power_loss_keeps_what_was_promised() {
    let arena = arena();
    let disk = Disk::new(MIN_GROUPS);
    let mut slit = locked(&disk, &arena);
    let start = disk.image();
    let position = || disk.0.lock().unwrap().log.len();
    disk.0.lock().unwrap().log.clear();
    let mut promised = vec![(0, 0)];
    let letters: Vec<_> = (1..=6)
        .map(|n| message(n, 3_000 * n.unsigned_abs() as usize))
        .collect();
    for (n, letter) in letters.iter().enumerate() {
        slit.put(std::slice::from_ref(letter), &mut OsEntropy)
            .unwrap();
        promised.push((position(), n + 1));
    }
    let log = disk.0.lock().unwrap().log.clone();
    let mut crashes = Crashes::new(start, log);
    let mut rng = Rng(3);
    let mut at = 0;
    loop {
        let kept = promised.iter().rfind(|(place, _)| *place <= at).unwrap().1;
        for fate in [
            Fate::None,
            Fate::All,
            Fate::LastTorn,
            Fate::OnlyLast,
            Fate::Mix(rng.next()),
        ] {
            let after = Disk::of(crashes.crash(fate));
            let (s, db) = reopen(&after, &arena);
            let (found, used) = read(&db, &arena);
            assert!(found.len() >= kept, "{at} {fate:?}");
            assert!(letters.starts_with(&found), "{at} {fate:?}");
            // Після прибирання старе не сплутати з новим.
            db.clear_inbox(SPACE, used).unwrap();
            assert!(read(&db, &arena).0.is_empty());
            lock(s, db);
        }
        if !crashes.advance() {
            break;
        }
        at += 1;
    }
}

#[test]
fn a_failed_write_closes_the_slit() {
    let arena = arena();
    let disk = Disk::new(MIN_GROUPS);
    let mut slit = locked(&disk, &arena);
    let steps = disk.0.lock().unwrap().steps;
    disk.0.lock().unwrap().fail_at = Some(steps + 1);
    let error = slit.put(&[message(1, 10)], &mut OsEntropy);
    assert!(matches!(error, Err(StoreError::Device(_))));
    let closed = StoreError::Container(ContainerError::Poisoned);
    assert_eq!(slit.put(&[message(1, 10)], &mut OsEntropy), Err(closed));
}

/// Чужі байти в скриньці неможливі, але розбір однаково не панікує.
#[test]
fn unpacking_is_strict() {
    let bytes = pack(&[message(1, 40), message(2, 3)]);
    let mut all = Vec::new();
    assert!(unpack(&bytes, &mut all).is_some() && all.len() == 2);
    for cut in 0..bytes.len() {
        let mut some = Vec::new();
        let whole = unpack(&bytes[..cut], &mut some).is_some();
        assert_eq!(whole, cut == 0 || cut == 53);
        assert!(all.starts_with(&some));
    }
    assert!(unpack(&[9; 40], &mut Vec::new()).is_none());
}
