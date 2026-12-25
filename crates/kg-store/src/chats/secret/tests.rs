//! Секретні чати й кільце їхніх ключів: що видно без кільця, що стирається і що лишається після збою.

use kg_crypto::OsEntropy;

use super::*;
use crate::chats::{Folder, Peer, Photo, Shelf, Shown, Stretch, SyncState};
use crate::db::Database;
use crate::db::tests::{Dir, arena_of, canary, contains, key};
use crate::ring::{RingKey, RingOpened};

const SPACE: u32 = 5;
const USER: i64 = 42;
const DATE: i32 = 1_000;

fn number() -> i64 {
    secret_number(77)
}

struct Base {
    db: Database,
    ring: Ring,
    arena: Arena,
    dir: Dir,
}

const OLD: RingKey<'_> = RingKey {
    root: &[1; 32],
    chip: Some(&[2; 32]),
};
const NEW: RingKey<'_> = RingKey {
    root: &[1; 32],
    chip: Some(&[3; 32]),
};

fn chat_of(id: i32) -> SecretChat {
    SecretChat {
        chat: secret_number(id),
        hash: 9,
        user: USER,
        own: true,
        stage: 1,
        timer: 0,
        date: DATE,
        print: vec![7; 36],
    }
}

impl Base {
    fn new(name: &str) -> Self {
        let dir = Dir::new(&format!("secret-{name}"));
        // Два кільця одразу: стільки треба, доки одне заступає інше.
        let arena = arena_of(128 * 1024);
        let mut db = Database::create(&dir.db(), &key(&arena, 1), &arena).unwrap();
        let ring = db.create_ring(OLD, &mut OsEntropy, &arena).unwrap();
        let person = Change::Peer(Peer {
            id: USER,
            hash: Some(1),
            face: None,
            kind: 0,
            title: "Person".to_owned(),
            flags: 0,
            tl: Vec::new(),
        });
        db.chats(SPACE, Some(&ring)).apply(1, &[person]).unwrap();
        let mut base = Self {
            db,
            ring,
            arena,
            dir,
        };
        base.work(|s| {
            assert!(s.create(&chat_of(77), 5, b"state one")?);
            s.update(&chat_of(77), true)
        });
        base
    }

    fn work<T>(&mut self, work: impl FnOnce(&mut Secrets<'_, '_>) -> Result<T, StoreError>) -> T {
        let mut chats = self.db.chats(SPACE, Some(&self.ring));
        chats.with_secrets(&mut OsEntropy, work).unwrap().1
    }

    fn add(&mut self, random: i64, timer: i32, text: &str) -> i32 {
        self.work(|s| s.add(&message(random, timer, text)))
    }

    fn history(&mut self) -> Stretch {
        let chats = self.db.chats(SPACE, Some(&self.ring));
        chats.older(number().into(), None, 2_000, false).unwrap()
    }

    fn texts(&mut self) -> Vec<String> {
        let history = self.history();
        assert!(history.done && !history.hole);
        history.messages.into_iter().map(|m| m.text).collect()
    }

    fn dead(&self) -> u32 {
        let sql = "SELECT count(*) FROM secret_dead";
        self.db.conn().query_row(sql, [], |r| r.get(0)).unwrap()
    }

    /// Збій: усе, що не в базі, зникло.
    fn crash(self) -> (Database, Arena, Dir) {
        drop(self.ring);
        drop(self.db);
        let db = Database::open(&self.dir.db(), &key(&self.arena, 1), &self.arena).unwrap();
        (db, self.arena, self.dir)
    }

    fn reopen(self, key: RingKey<'_>) -> Self {
        let (mut db, arena, dir) = self.crash();
        let RingOpened::Open(ring) = db.open_ring(key, &arena).unwrap() else {
            panic!("the ring does not open");
        };
        Self {
            db,
            ring,
            arena,
            dir,
        }
    }

    fn sealed(&self, id: i32) -> (u16, Vec<u8>) {
        let sql = "SELECT cell, sealed FROM tg_message WHERE id = ?1";
        let row = |r: &SqlRow<'_>| Ok((r.get(0)?, r.get(1)?));
        self.db.conn().query_row(sql, [id], row).unwrap()
    }
}

fn message(random: i64, timer: i32, text: &str) -> SecretMessage {
    SecretMessage {
        chat: number(),
        random,
        date: DATE,
        out: true,
        timer,
        content: 0,
        text: text.to_owned(),
        marks: Vec::new(),
        detail: String::new(),
        reply: None,
        flags: 0,
        file: None,
    }
}

fn early(date: i32, bytes: &[u8]) -> Early {
    Early {
        date,
        bytes: bytes.to_vec(),
        file: None,
    }
}

/// `AUDIT.md` S83: прапорці лежать повз кільце, і після стирання комірки за ними було б видно, що
/// тут було одноразове.
#[test]
fn the_kind_of_a_message_is_never_in_the_open() {
    let mut base = Base::new("kind");
    let mut once = message(1, 10, "");
    once.content = 13;
    once.flags = message_flags::KIND | message_flags::PENDING;
    let id = base.work(|s| s.add(&once));
    let sql = "SELECT content, flags FROM tg_message WHERE id = ?1";
    let open: (u8, u32) = base
        .db
        .conn()
        .query_row(sql, [id], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap();
    assert_eq!(open, (0, message_flags::PENDING));
    assert_eq!(base.history().messages[0].content, 13);
}

fn packet(number_: u32, bytes: &[u8]) -> SecretPacket {
    SecretPacket {
        chat: number(),
        number: number_,
        seen: 0,
        random: i64::from(number_) + 100,
        service: false,
        print: 55,
        bytes: Some(bytes.to_vec()),
        file: None,
    }
}

#[test]
fn numbers_keep_clear_of_channels() {
    for id in [i32::MIN, -1, 0, 1, i32::MAX] {
        assert_eq!(secret_id(secret_number(id)), Some(id));
        assert!(secret_number(id) < -1_997_852_516_352);
    }
    for chat in [0, 42, -7, -1_000_000_000_009, -1_997_852_516_352, i64::MIN] {
        assert_eq!(secret_id(chat), None);
    }
}

#[test]
fn the_text_needs_the_ring_and_not_only_the_database() {
    let mut base = Base::new("seal");
    let secret = canary("SECRET");
    base.add(1, 0, &secret);
    let mut answer = message(2, 0, "answer");
    answer.reply = Some(1);
    base.work(|s| s.add(&answer));
    let history = base.history();
    assert_eq!(history.messages[0].text, secret);
    let reply = history.messages[1].reply.as_ref().unwrap();
    assert_eq!((reply.id, reply.text.as_str()), (1, secret.as_str()));

    // Ключ бази є, а кільця немає: рядок у списку лишається, тексту — ні.
    let chats = base.db.chats(SPACE, None);
    let (total, rows) = chats.list(Shelf::All, 0, 10, 0).unwrap();
    assert_eq!((total, rows[0].header.title.as_str()), (1, "Person"));
    let last = rows[0].last.as_ref().unwrap();
    assert!(last.text.is_empty() && last.flags & message_flags::SEALED != 0);
    let sql = "SELECT sealed || text || detail || quote FROM tg_message";
    let conn = base.db.conn();
    let mut s = conn.prepare(sql).unwrap();
    let rows = s.query_map([], |r| r.get_ref(0).map(|v| v.as_bytes().unwrap().to_vec()));
    for row in rows.unwrap() {
        assert!(!contains(&row.unwrap(), secret.as_bytes()));
    }
}

/// Мітки кажуть, що в тексті посилання чи сховане: лежать вони там само, де й текст.
#[test]
fn the_formatting_is_sealed_with_the_text() {
    let mut base = Base::new("marks");
    let marked = SecretMessage {
        marks: vec![7; 40],
        ..with_file(1, 0, -5)
    };
    let id = base.work(|s| {
        s.hold_file(-5, HELD, DATE)?;
        s.add(&marked)
    });
    base.add(2, 0, "plain");
    let sql = "SELECT marks IS NULL OR length(marks) = 0 FROM tg_message WHERE id = ?1";
    let conn = base.db.conn();
    let open: bool = conn.query_row(sql, [id], |r| r.get(0)).unwrap();
    assert!(open);
    let history = base.history();
    assert_eq!(history.messages[0].marks, marked.marks);
    assert!(history.messages[0].file.is_some() && history.messages[1].marks.is_empty());
    let whole = base.work(|s| s.message(number(), id)).unwrap();
    assert_eq!(whole.marks, marked.marks);
}

#[test]
fn the_length_of_a_short_text_is_not_told() {
    let mut base = Base::new("length");
    let (short, long) = (base.add(1, 9, "a"), base.add(2, 9, &"b".repeat(100)));
    assert_eq!(base.sealed(short).1.len(), base.sealed(long).1.len());
}

#[test]
fn an_erased_message_does_not_open_with_the_next_ring() {
    let mut base = Base::new("burn");
    base.add(1, 30, "timer");
    base.add(2, 0, "plain");
    let (cell, mut sealed) = base.sealed(1);
    base.work(|s| s.delete(number(), &[1]));
    assert!(base.db.has_dead_cells().unwrap());

    let next = base
        .db
        .prepare_burn(&base.ring, NEW, &mut OsEntropy, &base.arena);
    base.ring = next.unwrap();
    base.db.finish_burn().unwrap();
    assert!(!base.db.has_dead_cells().unwrap());
    let place = Place {
        table: Table::Message,
        space: SPACE.into(),
        chat: number(),
        id: 1,
    };
    assert!(base.ring.open_row(cell, place, &mut sealed).is_err());
    assert_eq!(base.texts(), ["plain"]);

    // Старим ключем чипа кільця вже не відкрити, новим — так.
    let (mut db, arena, _dir) = base.crash();
    assert!(matches!(db.open_ring(OLD, &arena), Ok(RingOpened::Lost)));
    assert!(matches!(db.open_ring(NEW, &arena), Ok(RingOpened::Open(_))));
}

#[test]
fn a_crash_at_any_step_of_the_change_loses_nothing() {
    for changed in [false, true] {
        let mut base = Base::new(&format!("crash-{changed}"));
        base.add(1, 30, "dies");
        base.add(2, 30, "timer");
        base.add(3, 0, "plain");
        base.work(|s| s.delete(number(), &[1]));
        let next = base
            .db
            .prepare_burn(&base.ring, NEW, &mut OsEntropy, &base.arena);
        drop(next.unwrap());
        assert!(base.db.ring_state().unwrap().unwrap().half);
        // Ключ у чипі або ще старий, або вже новий.
        let mut base = base.reopen(if changed { NEW } else { OLD });
        assert!(!base.db.ring_state().unwrap().unwrap().half);
        assert_eq!(base.db.has_dead_cells().unwrap(), !changed);
        assert_eq!(base.texts(), ["timer", "plain"]);
        let arena = &base.arena;
        let state = |s: &mut Secrets<'_, '_>| s.state(number(), arena);
        let mut chats = base.db.chats(SPACE, Some(&base.ring));
        let state = chats.with_secrets(&mut OsEntropy, state).unwrap().1;
        assert_eq!(state.expose(), b"state one");
    }
}

#[test]
fn neighbours_of_an_erased_message_survive() {
    let mut base = Base::new("crowd");
    // Більше, ніж комірок: далі вони діляться.
    let count = 700_i64;
    base.work(|s| {
        for random in 1..=count {
            s.add(&message(random, 60, &format!("m{random}")))?;
        }
        Ok(())
    });
    let gone: Vec<i64> = (1..=count).filter(|n| n % 2 == 0).collect();
    base.work(|s| s.delete(number(), &gone));
    let mut times = 0;
    while base.db.has_dead_cells().unwrap() {
        let next = base
            .db
            .prepare_burn(&base.ring, NEW, &mut OsEntropy, &base.arena);
        base.ring = next.unwrap();
        base.db.finish_burn().unwrap();
        times += 1;
        assert!(times < 5);
    }
    let left: Vec<String> = (1..=count)
        .filter(|n| n % 2 == 1)
        .map(|n| format!("m{n}"))
        .collect();
    assert_eq!(base.texts(), left);
}

#[test]
fn an_old_key_of_the_chat_goes_with_its_cell() {
    let mut base = Base::new("state");
    let state = |base: &mut Base| {
        let arena = &base.arena;
        let mut chats = base.db.chats(SPACE, Some(&base.ring));
        let read = chats.with_secrets(&mut OsEntropy, |s| s.state(number(), arena));
        read.unwrap().1.expose().to_vec()
    };
    base.work(|s| s.save(number(), b"state two", false));
    assert_eq!((state(&mut base), base.dead()), (b"state two".to_vec(), 0));
    base.work(|s| s.save(number(), &[3; STATE_MAX], true));
    assert_eq!((state(&mut base), base.dead()), (vec![3; STATE_MAX], 1));
}

#[test]
fn a_packet_waits_until_seen_and_dies_with_its_message() {
    let mut base = Base::new("packets");
    let (first, second) = (base.add(1, 30, "one"), base.add(2, 0, "two"));
    base.work(|s| {
        s.keep_packet(&packet(0, b"zero"), Some(first))?;
        s.keep_packet(&packet(1, b"one"), Some(second))?;
        s.keep_packet(&packet(2, b"service"), None)
    });
    assert_eq!(base.work(|s| s.unsent(number())).len(), 3);
    base.work(|s| s.sent(number(), 1, Some(DATE + 5), None));
    assert_eq!(base.work(|s| s.unsent(number())).len(), 2);

    // Стерте не повторюється: лишаються номер і відбиток ключа.
    base.work(|s| s.delete(number(), &[1]));
    let packets = base.work(|s| s.packets(number(), 0, 9));
    let bytes: Vec<_> = packets.iter().map(|p| p.bytes.as_deref()).collect();
    assert_eq!(bytes, [None, Some(&b"one"[..]), Some(&b"service"[..])]);
    assert_eq!((packets[0].print, base.dead()), (55, 1));

    // Комірка чату жива, доки є чат, а службовий пакет називає чужі повідомлення: під нею його слід
    // лишився б.
    let sql = "SELECT count(*) FROM tg_packet p JOIN tg_secret s ON p.cell = s.body";
    let shared: u32 = base.db.conn().query_row(sql, [], |r| r.get(0)).unwrap();
    base.work(|s| s.delete(number(), &[2]));
    base.work(|s| s.seen(number(), 3));
    assert!(base.work(|s| s.packets(number(), 0, 9)).is_empty());
    assert_eq!((shared, base.dead()), (1, 2));
}

#[test]
fn an_early_letter_keeps_its_place() {
    let mut base = Base::new("early");
    base.work(|s| {
        s.keep_early(number(), 4, &early(DATE, b"first"))?;
        s.keep_early(number(), 4, &early(DATE + 1, b"second"))
    });
    let taken = base.work(|s| s.take_early(number(), 4));
    assert!(taken == Some(early(DATE, b"first")));
    assert!(base.work(|s| s.take_early(number(), 4)).is_none());
    assert_eq!(base.dead(), 1);
}

#[test]
fn timers_start_once_and_only_for_what_is_read() {
    let mut base = Base::new("timers");
    let mut theirs = message(1, 10, "theirs");
    theirs.out = false;
    base.work(|s| s.add(&theirs));
    base.add(2, 20, "ours");
    base.add(3, 0, "forever");
    let mut pending = message(4, 20, "pending");
    pending.flags = message_flags::PENDING;
    base.work(|s| s.add(&pending));

    let here = Timers::ReadHere(i32::MAX);
    assert_eq!(base.work(|s| s.start_timers(number(), here, 100)), [1]);
    assert!(
        base.work(|s| s.start_timers(number(), here, 500))
            .is_empty()
    );
    // Чуже з нашого списку відліку не починає.
    let named = Timers::Named(&[1, 2, 3, 4]);
    assert_eq!(base.work(|s| s.start_timers(number(), named, 100)), [2]);

    let ring = &base.ring;
    let mut chats = base.db.chats(SPACE, Some(ring));
    chats.expire(110).unwrap();
    assert_eq!(base.texts(), ["ours", "forever", "pending"]);
    base.db.chats(SPACE, Some(&base.ring)).expire(120).unwrap();
    assert_eq!(base.texts(), ["forever", "pending"]);
    assert_eq!(base.dead(), 2);
}

#[test]
fn a_closed_chat_keeps_only_its_history() {
    let mut base = Base::new("close");
    let mut pending = message(1, 0, "pending");
    pending.flags = message_flags::PENDING;
    let id = base.work(|s| s.add(&pending));
    base.work(|s| {
        s.keep_packet(&packet(0, b"zero"), Some(id))?;
        s.keep_early(number(), 4, &early(DATE, b"early"))?;
        s.close(&chat_of(77))
    });
    let history = base.history();
    assert_eq!(history.messages[0].flags, message_flags::FAILED);
    assert!(base.work(|s| s.unsent(number())).is_empty());
    let header = base
        .db
        .chats(SPACE, None)
        .header(number())
        .unwrap()
        .unwrap();
    assert_eq!(header.flags & peer_flags::WRITE, 0);

    base.work(|s| s.forget(number()));
    assert!(
        base.db
            .chats(SPACE, None)
            .header(number())
            .unwrap()
            .is_none()
    );
    // Рання, старий стан, останній стан і вміст.
    assert_eq!(base.dead(), 4);
}

/// Картинка людини каже, що її бачили: останній чат із нею зник — зникає й картинка.
#[test]
fn a_face_goes_with_the_last_chat() {
    let mut base = Base::new("face");
    let photo = Photo {
        id: 7,
        dc: 2,
        hash: Some(1),
        sure: true,
    };
    let person = |id| {
        Change::Peer(Peer {
            id,
            hash: Some(1),
            face: Some(photo),
            kind: 0,
            title: "Person".to_owned(),
            flags: 0,
            tl: Vec::new(),
        })
    };
    let mut chats = base.db.chats(SPACE, Some(&base.ring));
    chats.apply(1, &[person(USER), person(USER + 1)]).unwrap();
    let left = |db: &Database| {
        let kept = |id: &i64| !db.face(SPACE, *id, 0).unwrap().unwrap().data.is_empty();
        [USER, USER + 1].iter().filter(|id| kept(id)).count()
    };
    // Тут база без контейнера, а `keep_face` питає в нього про місце.
    let keep = "UPDATE tg_face SET data = x'07', size = 1";
    base.db.conn().execute_batch(keep).unwrap();
    // Другий чат із тією самою людиною ще є.
    base.work(|s| {
        assert!(s.create(&chat_of(78), 5, b"state")?);
        s.update(&chat_of(78), true)?;
        s.forget(number())
    });
    assert_eq!(left(&base.db), 2);
    base.work(|s| s.forget(secret_number(78)));
    assert_eq!(left(&base.db), 1);
    // Нове кільце забирає всі секретні чати одразу.
    base.work(|s| {
        assert!(s.create(&chat_of(79), 5, b"state")?);
        s.update(&chat_of(79), true)
    });
    base.db.conn().execute_batch(keep).unwrap();
    let ring = base.db.create_ring(NEW, &mut OsEntropy, &base.arena);
    base.ring = ring.unwrap();
    assert_eq!(left(&base.db), 1);
}

#[test]
fn the_list_of_the_server_does_not_touch_secret_chats() {
    let mut base = Base::new("listed");
    base.add(1, 0, "text");
    let mut chats = base.db.chats(SPACE, Some(&base.ring));
    chats.apply(1, &[Change::Listed(Some(Vec::new()))]).unwrap();
    assert_eq!(base.texts(), ["text"]);
    let renamed = Change::Peer(Peer {
        id: USER,
        hash: Some(1),
        face: None,
        kind: 0,
        title: "Renamed".to_owned(),
        flags: 0,
        tl: vec![1],
    });
    let mut chats = base.db.chats(SPACE, Some(&base.ring));
    let touched = chats.apply(1, &[renamed]).unwrap();
    assert!(touched.headers.contains(&number()));
    assert_eq!(chats.header(number()).unwrap().unwrap().title, "Renamed");
}

/// Закріпити й сховати в архів секретний чат може лише цей пристрій: порядок, який назве сервер,
/// його не зрушить (`AUDIT.md` D121).
#[test]
fn a_pinned_secret_chat_stays_where_it_was_put() {
    let mut base = Base::new("pins");
    let mut chats = base.db.chats(SPACE, Some(&base.ring));
    let (one, two, secret) = (41, 42, number());
    let mut changes = Vec::new();
    for chat in [one, two] {
        changes.push(Change::Peer(Peer {
            id: chat,
            hash: Some(1),
            face: None,
            kind: 0,
            title: String::new(),
            flags: 0,
            tl: Vec::new(),
        }));
        changes.push(Change::Dialog(crate::chats::Dialog {
            chat,
            top: 5,
            read_in: 5,
            read_out: 0,
            unread: 0,
            marked: false,
            pinned: false,
            archived: false,
            mentions: 0,
            reactions: 0,
            lives: 0,
        }));
    }
    let pins = |order: &[i64]| Change::Pins {
        archived: false,
        order: order.to_vec(),
    };
    let order = |chats: &Chats<'_>| -> Vec<i64> {
        let (_, rows) = chats.list(Shelf::Main, 0, 10, 0).unwrap();
        let pinned = rows.iter().filter(|row| row.header.pinned);
        pinned.map(|row| row.header.chat).collect()
    };
    changes.push(pins(&[one, secret, two]));
    chats.apply(1, &changes).unwrap();
    assert_eq!(order(&chats), [one, secret, two]);
    chats.apply(1, &[pins(&[two, one])]).unwrap();
    assert_eq!(order(&chats), [two, secret, one]);
    chats.apply(1, &[pins(&[])]).unwrap();
    assert_eq!(order(&chats), [secret]);
    let on = true;
    chats
        .apply(1, &[Change::Archived { chat: secret, on }])
        .unwrap();
    assert_eq!(chats.list(Shelf::Archive, 0, 10, 0).unwrap().0, 1);
}

#[test]
fn an_erased_account_leaves_no_living_cell() {
    let mut base = Base::new("account");
    base.add(1, 30, "timer");
    base.add(2, 0, "plain");
    base.db.erase_chats(SPACE).unwrap();
    // Стан, вміст і повідомлення з таймером.
    assert_eq!(base.dead(), 3);
}

#[test]
fn without_the_chip_the_ring_waits_and_a_new_one_starts_clean() {
    let base = Base::new("chip");
    let (mut db, arena, _dir) = base.crash();
    let soft = RingKey { chip: None, ..OLD };
    let folder = Folder {
        color: None,
        id: 0,
        title: "Own".to_owned(),
        emoticon: String::new(),
        flags: 0,
        tl: Vec::new(),
        chats: vec![(number(), 0), (USER, 0)],
    };
    let (_, own) = db.chats(SPACE, None).save_folder(&folder).unwrap();
    assert!(db.ring_state().unwrap().unwrap().hard);
    assert!(matches!(db.open_ring(soft, &arena), Ok(RingOpened::NoChip)));
    let ring = db.create_ring(soft, &mut OsEntropy, &arena).unwrap();
    assert!(!db.ring_state().unwrap().unwrap().hard);
    let chats = db.chats(SPACE, Some(&ring));
    assert!(chats.secrets().unwrap().is_empty());
    assert_eq!(chats.list(Shelf::All, 0, 9, 0).unwrap().0, 0);
    // Номер секретного чату сам каже, що такий був.
    assert_eq!(chats.folder(own).unwrap().unwrap().0.chats, [(USER, 0)]);
    // М'яке кільце чип не заважає відкрити.
    assert!(matches!(db.open_ring(NEW, &arena), Ok(RingOpened::Open(_))));
}

/// Сервер пакета не взяв: людина бачить невдачу, а номер пакета лишається зайнятим.
#[test]
fn a_refused_packet_leaves_its_number_and_a_failed_message() {
    let mut base = Base::new("refused");
    let mut pending = message(1, 0, "refused");
    pending.flags = message_flags::PENDING;
    let id = base.work(|s| s.add(&pending));
    base.work(|s| {
        s.keep_packet(&packet(0, b"zero"), Some(id))?;
        s.keep_packet(&packet(1, b"service"), None)
    });
    assert_eq!(base.work(|s| s.count_waiting()), 1);
    let waiting = base.work(|s| s.waiting(number(), id)).unwrap();
    assert_eq!((waiting.number, waiting.bytes), (0, None));

    let blank = base.work(|s| s.refused(number(), 0, None)).unwrap();
    assert_eq!((blank.number, blank.bytes), (0, None));
    assert_eq!(base.history().messages[0].flags, message_flags::FAILED);
    assert_eq!(base.work(|s| s.count_waiting()), 0);
    assert!(base.work(|s| s.waiting(number(), id)).is_none());
    let left = base.work(|s| s.unsent(number()));
    let left: Vec<_> = left.iter().map(|p| (p.number, p.bytes.is_some())).collect();
    assert_eq!(left, [(0, false), (1, true)]);
    // У службовому повідомлення немає: таку відмову чат не переживає.
    assert!(base.work(|s| s.refused(number(), 1, None)).is_none());
}

/// Повтор, обірваний блокуванням, мусить згадатись після відкриття.
#[test]
fn a_repeated_packet_is_unsent_again() {
    let mut base = Base::new("resend");
    base.work(|s| {
        for (n, bytes) in [b"zero", b"onee", b"twoo"].into_iter().enumerate() {
            s.keep_packet(&packet(u32::try_from(n).unwrap(), bytes), None)?;
            s.sent(number(), u32::try_from(n).unwrap(), Some(DATE), None)?;
        }
        Ok(())
    });
    assert!(base.work(|s| s.unsent(number())).is_empty());
    assert_eq!(base.work(|s| s.resend(number(), 1, 2)).len(), 2);
    let left = base.work(|s| s.unsent(number()));
    assert_eq!(left.iter().map(|p| p.number).collect::<Vec<_>>(), [1, 2]);
}

/// Прочитане й відлік таймера — одна транзакція, і сервер рахує часом чужого повідомлення.
#[test]
fn reading_tells_the_date_once_and_starts_the_timers() {
    let mut base = Base::new("read");
    let mut theirs = message(1, 10, "theirs");
    theirs.out = false;
    let id = base.work(|s| s.add(&theirs));
    base.add(2, 0, "ours");
    let date = base.work(|s| s.date(number(), i32::MAX));
    assert!(date.is_some());
    assert_eq!(base.work(|s| s.read(number(), id, 100)), date);
    assert_eq!(base.work(|s| s.read(number(), id, 200)), None);
    let ring = &base.ring;
    base.db.chats(SPACE, Some(ring)).expire(111).unwrap();
    assert_eq!(base.texts(), ["ours"]);
}

/// Комірок на всіх не вистачить колись: це відповідь, а не помилка, яка зупинила б синхронізацію.
#[test]
fn too_many_chats_are_refused_quietly() {
    let mut base = Base::new("many");
    let made = (1_000..1_140)
        .filter(|id| base.work(|s| s.create(&chat_of(*id), 5, b"state")))
        .count();
    assert!((100..128).contains(&made), "{made}");
    assert_eq!(base.work(|s| s.all()).len(), made + 1);
}

/// Повідомлення з таймером, на яке сервер ще не відповів, у пакеті `n`.
fn unanswered(base: &mut Base, n: u32) {
    let mut pending = message(i64::from(n) + 1, 20, &format!("message {n}"));
    pending.flags = message_flags::PENDING;
    base.work(|s| {
        let id = s.add(&pending)?;
        s.keep_packet(&packet(n, b"packet"), Some(id))
    });
}

fn left_at(base: &mut Base, now: i32) -> Vec<String> {
    base.db.chats(SPACE, Some(&base.ring)).expire(now).unwrap();
    base.texts()
}

/// Відповідь сервера загубилась, а «прочитано» прийшло раніше за повтор: таймер однаково йде.
#[test]
fn a_reading_that_outran_the_answer_still_starts_the_timer() {
    let cases = [
        // Час сервера; без нього — коли написали.
        (Some(DATE + 3), true),
        (None, true),
        // Це написано вже після прочитаного.
        (Some(DATE + 9), false),
    ];
    for (n, (date, read)) in cases.into_iter().enumerate() {
        let mut base = Base::new(&format!("outran-{n}"));
        unanswered(&mut base, 0);
        base.work(|s| s.read_there(number(), DATE + 5, 100));
        assert_eq!(left_at(&mut base, i32::MAX), ["message 0"]);
        base.work(|s| s.sent(number(), 0, date, None));
        assert_eq!(left_at(&mut base, 119), ["message 0"]);
        assert_eq!(left_at(&mut base, 120).is_empty(), read, "{date:?}");
    }
}

/// Співрозмовник назвав наш номер — отже, повідомлення дійшло, хоч відповіді й не було.
#[test]
fn what_the_other_side_has_seen_was_sent() {
    let mut base = Base::new("seen");
    unanswered(&mut base, 0);
    unanswered(&mut base, 1);
    base.work(|s| s.seen(number(), 1));
    let flags = |base: &mut Base| -> Vec<bool> {
        let shown = base.history().messages.into_iter();
        shown
            .map(|m| m.flags & message_flags::PENDING != 0)
            .collect()
    };
    assert_eq!(flags(&mut base), [false, true]);
    base.work(|s| s.read_there(number(), DATE, 100));
    assert_eq!(left_at(&mut base, 120), ["message 1"]);
    base.work(|s| s.seen(number(), 2));
    assert!(left_at(&mut base, 120).is_empty());
}

#[test]
fn a_damaged_message_does_not_hide_the_rest() {
    let mut base = Base::new("damaged");
    base.add(1, 0, "whole");
    base.add(2, 0, "damaged");
    let sql = "UPDATE tg_message SET sealed = zeroblob(length(sealed)) WHERE id = 2";
    base.db.conn().execute_batch(sql).unwrap();
    let chats = base.db.chats(SPACE, Some(&base.ring));
    let (count, rows) = chats.list(Shelf::All, 0, 5, 0).unwrap();
    let last = rows[0].last.as_ref().unwrap();
    assert_eq!((count, last.text.as_str()), (1, ""));
    assert!(last.flags & message_flags::SEALED != 0);
    assert_eq!(base.texts(), ["whole", ""]);
}

#[test]
fn a_goodbye_waits_for_the_server() {
    let mut base = Base::new("goodbye");
    let other = secret_number(78);
    base.work(|s| {
        s.say_goodbye(number(), true)?;
        s.say_goodbye(number(), false)?;
        s.say_goodbye(other, false)?;
        s.forget(number())
    });
    let mut base = base.reopen(OLD);
    let mut waiting = base.work(|s| s.goodbyes());
    waiting.sort_unstable();
    let mut both = [(number(), true), (other, false)];
    both.sort_unstable();
    assert_eq!(waiting, both);
    base.work(|s| s.goodbye_said(number()));
    assert_eq!(base.work(|s| s.goodbyes()), [(other, false)]);
}

/// Чип мовчить: новин класти нікуди, тож і номер їхній лишається старим.
#[test]
fn without_the_ring_the_news_will_come_again() {
    let mut base = Base::new("no-ring");
    let state = |n| SyncState {
        pts: n,
        qts: n,
        date: n,
        seq: n,
    };
    let mut chats = base.db.chats(SPACE, Some(&base.ring));
    chats.apply(1, &[Change::State(state(3))]).unwrap();
    let news = [
        Change::State(state(9)),
        Change::Secret(SecretNews::Letter(vec![1])),
    ];
    let mut chats = base.db.chats(SPACE, None);
    let hand: Hand<'_> = &mut |_, _| panic!("нікуди класти");
    chats.apply_with(1, &news, &mut OsEntropy, hand).unwrap();
    let kept = SyncState {
        pts: 9,
        seq: 9,
        ..state(3)
    };
    assert_eq!(chats.sync_state().unwrap(), Some(kept));
}

fn with_file(random: i64, timer: i32, file: i64) -> SecretMessage {
    SecretMessage {
        flags: message_flags::PENDING,
        file: Some(File {
            id: file,
            place: format!("place of {file}").into_bytes(),
        }),
        ..message(random, timer, "caption")
    }
}

const HELD: Stored = Stored {
    media: MediaId::from_raw(4),
    size: 300,
};

/// Файл показують за рядком, а де він і чим відкривається, знає лише запечатане.
#[test]
fn the_place_of_a_file_is_sealed_with_its_message() {
    let mut base = Base::new("place");
    let id = base.work(|s| s.add(&with_file(1, 30, -5)));
    let shown = |base: &mut Base| base.history().messages.remove(0).file;
    let there = |place: &[u8], here| {
        let place = place.to_vec();
        let file = File { id: -5, place };
        Some(crate::chats::Attached::There { file, here })
    };
    assert!(shown(&mut base) == there(b"place of -5", false));
    base.work(|s| s.hold_file(-5, HELD, DATE));
    assert!(shown(&mut base) == there(b"place of -5", true));
    let (cell, _) = base.sealed(id);
    base.work(|s| s.set_place(number(), id, b"moved".to_vec()));
    assert!(shown(&mut base) == there(b"moved", true));
    assert_eq!(base.sealed(id).0, cell);

    let sql = "SELECT place IS NULL, sealed FROM tg_message WHERE id = ?1";
    let row = |r: &SqlRow<'_>| Ok((r.get::<_, bool>(0)?, r.get::<_, Vec<u8>>(1)?));
    let (open, sealed) = base.db.conn().query_row(sql, [id], row).unwrap();
    assert!(open && !contains(&sealed, b"moved"));
    let chats = base.db.chats(SPACE, None);
    let last = chats.message(number(), id.into()).unwrap().unwrap();
    assert!(last.file.is_none() && last.flags & message_flags::SEALED != 0);
}

/// Без пакета повідомлення ще не має номера в чаті: вивантаження після збою починається знову.
#[test]
fn an_unloaded_file_is_remembered_until_its_packet() {
    let mut base = Base::new("unloaded");
    let id = base.work(|s| {
        s.hold_file(-5, HELD, DATE)?;
        s.add(&with_file(1, 0, -5))
    });
    base.add(2, 0, "text");
    let mut base = base.reopen(OLD);
    let unloaded = base.work(|s| s.unloaded(number()));
    let waits = Unsent {
        id,
        random: 1,
        media: HELD.media,
    };
    assert!(unloaded == [waits.clone()]);
    assert_eq!(base.work(|s| s.count_waiting()), 1);
    let read = base.work(|s| s.message(number(), id)).unwrap();
    assert!(read == with_file(1, 0, -5));

    base.work(|s| {
        s.not_loaded(number(), id)?;
        assert!(s.unloaded(number())?.is_empty());
        // Повтор: те саме повідомлення з тим самим файлом, але новим числом.
        let old = s.message(number(), id)?.unwrap();
        assert_eq!(old.flags, message_flags::FAILED);
        s.delete(number(), &[1])?;
        s.add(&with_file(3, 0, -5))
    });
    let [again] = &base.work(|s| s.unloaded(number()))[..] else {
        panic!("not one");
    };
    assert_eq!((again.random, again.media), (3, HELD.media));
    let mut packet = packet(1, b"packet");
    packet.file = Some(b"uploaded".to_vec());
    let id = again.id;
    base.work(|s| s.keep_packet(&packet, Some(id)));
    assert!(base.work(|s| s.unloaded(number())).is_empty());
    assert_eq!(base.work(|s| s.count_waiting()), 1);
    assert!(base.work(|s| s.unsent(number())) == [packet.clone()]);

    // Прийнято: повтор посилається вже на те, що записав сервер.
    let raw = |base: &Base| -> Vec<u8> {
        let sql = "SELECT sealed FROM tg_packet";
        base.db.conn().query_row(sql, [], |r| r.get(0)).unwrap()
    };
    // Номери сервера — лише запечатаними, як і саме повідомлення.
    assert!(!contains(&raw(&base), b"uploaded"));
    let sent = base.work(|s| s.sent(number(), 1, None, Some(b"on the server")));
    assert_eq!(sent, Some(id));
    assert!(!contains(&raw(&base), b"on the server"));
    packet.file = Some(b"on the server".to_vec());
    assert!(base.work(|s| s.packets(number(), 1, 1)) == [packet]);
    // Повідомлення стерто: і файла в пакеті вже немає.
    base.work(|s| s.delete(number(), &[3]));
    let left = base.work(|s| s.packets(number(), 1, 1));
    assert!(left[0].bytes.is_none() && left[0].file.is_none());
}

#[test]
fn the_only_copy_of_a_file_is_never_forgotten_for_room() {
    let mut base = Base::new("held");
    base.work(|s| {
        s.hold_file(-5, HELD, DATE)?;
        s.add(&with_file(1, 0, -5))
    });
    assert_eq!(base.db.files_size().unwrap(), 0);
    base.db.forget_files().unwrap();
    assert!(!base.db.trim_files(0).unwrap());
    // Уже не єдина: сервер узяв (хай навіть не сказавши куди) або співрозмовник бачив.
    for confirm in [
        (|s| s.sent(number(), 0, None, None).map(drop)) as fn(&mut Secrets<'_, '_>) -> _,
        |s| s.seen(number(), 1),
    ] {
        base.work(|s| {
            assert!(s.hold_again(-5)?);
            s.seen(number(), 1)?;
            assert!(s.hold_again(-5)?);
            s.keep_packet(&packet(0, b"packet"), Some(1))
        });
        assert_eq!(base.db.files_size().unwrap(), 0);
        base.work(confirm);
        assert_eq!(base.db.files_size().unwrap(), HELD.size);
    }
    base.db.forget_files().unwrap();
    assert!(!base.work(|s| s.hold_again(-5)));
}

/// Вивантажене на сервері зникло раніше за пакет: номер іде порожнім, а повідомлення знову чекає на
/// свій файл — під новим числом, бо старого сервер удруге не візьме.
#[test]
fn a_file_lost_on_the_server_waits_again() {
    let mut base = Base::new("lost-file");
    let id = base.work(|s| {
        s.hold_file(-5, HELD, DATE)?;
        let id = s.add(&with_file(1, 0, -5))?;
        s.keep_packet(&packet(0, b"packet"), Some(id))?;
        Ok(id)
    });
    assert_eq!(base.work(|s| s.carried(number(), 0)), Some(id));
    let blank = base.work(|s| s.refused(number(), 0, Some(7))).unwrap();
    assert!(blank.bytes.is_none() && blank.file.is_none());
    assert_eq!(base.work(|s| s.carried(number(), 0)), None);
    let [again] = &base.work(|s| s.unloaded(number()))[..] else {
        panic!("not one");
    };
    assert_eq!((again.id, again.random), (id, 7));
    assert_eq!(base.history().messages[0].flags, message_flags::PENDING);
}

/// Файл дістає час від сервера пізніше за текст, написаний після нього: прочитаний текст не робить
/// прочитаним файл.
#[test]
fn a_late_file_is_not_read_with_the_text_after_it() {
    let mut base = Base::new("late-file");
    let file = base.work(|s| {
        s.hold_file(-5, HELD, DATE)?;
        s.add(&with_file(1, 0, -5))
    });
    unanswered(&mut base, 0);
    let read = |base: &mut Base| {
        let header = base.db.chats(SPACE, None).header(number()).unwrap();
        header.unwrap().read_out
    };
    base.work(|s| s.sent(number(), 0, Some(DATE + 1), None));
    base.work(|s| s.read_there(number(), DATE + 5, 100));
    assert_eq!(read(&mut base), 0);
    base.work(|s| s.keep_packet(&packet(1, b"packet"), Some(file)));
    base.work(|s| s.sent(number(), 1, Some(DATE + 9), None));
    assert_eq!(read(&mut base), 0);
    base.work(|s| s.read_there(number(), DATE + 9, 200));
    assert_eq!(read(&mut base), file + 1);
}

#[test]
fn an_early_file_waits_with_its_letter() {
    let mut base = Base::new("early-file");
    let mut waits = early(DATE, b"letter");
    waits.file = Some(b"file".to_vec());
    base.work(|s| s.keep_early(number(), 4, &waits));
    assert!(base.work(|s| s.take_early(number(), 4)) == Some(waits));
}

fn once(random: i64, timer: i32) -> SecretMessage {
    let mut m = with_file(random, timer, -random);
    m.out = false;
    m.flags = message_flags::PROTECTED | message_flags::ONE_TIME | message_flags::OPENABLE;
    m
}

/// Ключ до одноразового чекає у власній комірці, а зникає з нею ще до показу. З відкритих колонок
/// про це не видно нічого.
#[test]
fn the_key_of_one_time_media_goes_with_its_cell() {
    const KIND: u32 = message_flags::KIND;
    let mut base = Base::new("once");
    let id = base.work(|s| s.add(&once(1, 30)));
    let text = base.add(2, 30, "ours");
    let open = |base: &Base, id: i32| {
        let sql = "SELECT flags, file FROM tg_message WHERE id = ?1";
        let row = |r: &SqlRow<'_>| Ok((r.get::<_, u32>(0)?, r.get::<_, Option<i64>>(1)?));
        base.db.conn().query_row(sql, [id], row).unwrap()
    };
    // Так само, як у тексту з тим самим таймером.
    assert_eq!((open(&base, id), open(&base, text)), ((0, None), (0, None)));
    let shown = |base: &mut Base| {
        let mine = |m: &Shown| m.id == i64::from(id);
        let found = base.history().messages.into_iter().find(mine);
        found.map(|m| {
            (
                m.flags & (KIND | message_flags::PROTECTED),
                m.file.is_some(),
            )
        })
    };
    let guarded = message_flags::ONE_TIME | message_flags::PROTECTED;
    let waiting = guarded | message_flags::OPENABLE;
    assert_eq!(shown(&mut base), Some((waiting, true)));

    let (cell, mut old) = base.sealed(id);
    let done = base.work(|s| s.open_once(number(), id, DATE));
    assert_eq!((done, base.dead()), (Some(1), 1));
    let spent = guarded | message_flags::SPENT;
    assert_eq!(shown(&mut base), Some((spent, false)));
    assert_eq!(open(&base, id), (0, None));
    // Удруге — ні, і того, що одноразовим не є, — теж.
    assert_eq!(base.work(|s| s.open_once(number(), id, DATE)), None);
    assert_eq!(base.work(|s| s.open_once(number(), id + 1, DATE)), None);
    assert_ne!(base.sealed(id).0, cell);

    let next = base
        .db
        .prepare_burn(&base.ring, NEW, &mut OsEntropy, &base.arena);
    base.ring = next.unwrap();
    base.db.finish_burn().unwrap();
    let place = Place {
        table: Table::Message,
        space: SPACE.into(),
        chat: number(),
        id: id.into(),
    };
    assert!(base.ring.open_row(cell, place, &mut old).is_err());
    assert_eq!(shown(&mut base), Some((spent, false)));
}

/// Прочитати чат — ще не відкрити одноразове: його відлік починається з показу, інакше воно зникло
/// б непобаченим.
#[test]
fn one_time_media_waits_to_be_opened() {
    let mut base = Base::new("once-timer");
    let first = base.work(|s| s.add(&once(1, 30)));
    let second = base.work(|s| {
        let mut text = message(2, 30, "text");
        text.out = false;
        s.add(&text)
    });
    base.work(|s| s.read(number(), second, DATE));
    let expires = |base: &Base, id: i32| {
        let sql = "SELECT expires FROM tg_message WHERE id = ?1";
        let row = |r: &SqlRow<'_>| r.get::<_, Option<i32>>(0);
        base.db.conn().query_row(sql, [id], row).unwrap()
    };
    assert_eq!(expires(&base, first), None);
    assert_eq!(expires(&base, second), Some(DATE + 30));
    base.work(|s| s.open_once(number(), first, DATE + 500));
    assert_eq!(expires(&base, first), Some(DATE + 530));
}
