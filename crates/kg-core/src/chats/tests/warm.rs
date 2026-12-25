//! Скільки чекає людина після пароля: список і останні чати без мережі.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kg_store::VolumeId;
use kg_store::chats::{Answer as Choice, File, Mark, Poll, Reaction, Shelf, Votes};

use super::*;

/// Диск, що переживає закриту базу.
#[derive(Clone, Default)]
struct Kept(Arc<Mutex<Sparse>>);

impl Device for Kept {
    fn size(&self) -> Result<u64, DeviceError> {
        self.0.lock().unwrap().size()
    }

    fn read_at(&self, offset: u64, out: &mut [u8]) -> Result<(), DeviceError> {
        self.0.lock().unwrap().read_at(offset, out)
    }

    fn write_at(&mut self, offset: u64, data: &[u8]) -> Result<(), DeviceError> {
        self.0.lock().unwrap().write_at(offset, data)
    }

    fn sync(&mut self) -> Result<(), DeviceError> {
        Ok(())
    }

    fn set_len(&mut self, len: u64) -> Result<(), DeviceError> {
        self.0.lock().unwrap().set_len(len)
    }
}

fn session(disk: &Kept, arena: &Arena) -> Session<Kept> {
    let rng = Box::new(OsEntropy);
    let container = Container::open(disk.clone(), &[1; 32], Lane::MAIN, arena, 64, rng).unwrap();
    let session = Session::new(container);
    session.allow_alloc().unwrap();
    session
}

fn database(session: &Session<Kept>, volume: VolumeId, arena: &Arena) -> Database {
    let mut key = arena.array::<32>().unwrap();
    key.expose_mut().fill(3);
    let opening = session.open_database(volume, &key, arena).unwrap();
    opening.finish().unwrap()
}

/// Чат, як у житті: відповіді, реакції, фото, інколи опитування.
fn lively(chat: i64, id: i32) -> Row {
    let word = "слово за словом, ";
    let emoji = |place: usize| Reaction {
        mark: Mark::Emoji(["👍", "🔥", "😁"][place].into()),
        count: 3,
        mine: None,
    };
    let poll = (id % 50 == 0).then(|| Poll {
        id: chat * 100_000 + i64::from(id),
        question: word.repeat(3),
        flags: 0,
        closes: 0,
        answers: (0..6)
            .map(|place| Choice {
                text: word.into(),
                option: vec![place],
                voters: None,
                flags: 0,
            })
            .collect(),
        votes: Votes::default(),
    });
    Row {
        sender: 1000 + i64::from(id % 40),
        text: word.repeat(usize::try_from(id % 17).unwrap()),
        reply: (id % 3 == 0 && id > 9).then(|| id - 7),
        file: (id % 8 == 0).then(|| File {
            id: chat * 100_000 + i64::from(id),
            place: vec![7; 300],
        }),
        extra: Extra {
            reactions: (0..usize::try_from(id % 4).unwrap()).map(emoji).collect(),
            poll,
            ..Extra::default()
        },
        tl: vec![1; 500],
        ..row(chat, id)
    }
}

const CHATS: i64 = 300;
const RECENT: i64 = 10;
const LONG: i32 = 3000;

fn fill(base: &mut Base) {
    base.apply(vec![Change::State(SyncState {
        pts: 1,
        qts: 1,
        date: 1,
        seq: 1,
    })]);
    let people = (1..=CHATS).chain(1000..1040);
    base.apply(
        people
            .map(|id| peer(id, ChatKind::Group, peer_flags::WRITE))
            .collect(),
    );
    for chat in 1..=CHATS {
        let long = if chat <= RECENT { LONG } else { 60 };
        let mut changes = vec![
            Change::Top(lively(chat, long)),
            dialog(chat, long, long, 0),
            Change::AllPinned {
                chat,
                messages: Vec::new(),
            },
        ];
        // Сторінками, як від сервера: рядки одного чату лежать не поспіль.
        for page in (0..long / 50).rev() {
            let (lo, hi) = (page * 50, page * 50 + 51);
            changes.push(Change::Page {
                room: chat.into(),
                lo,
                next: hi,
                messages: (lo + 1..hi).map(|id| lively(chat, id)).collect(),
            });
        }
        base.apply(changes);
    }
}

fn say(what: &str, mut times: Vec<Duration>) {
    times.sort_unstable();
    let at = |part: usize| times[(times.len() - 1) * part / 100];
    println!(
        "{what}: p50 {:?}, p95 {:?}, max {:?} ({})",
        at(50),
        at(95),
        at(100),
        times.len()
    );
}

/// Скільки пам'яті процесу заблоковано, КіБ.
fn locked_kib() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find_map(|line| line.strip_prefix("VmLck:"));
    let number = line.unwrap().trim().trim_end_matches(" kB");
    number.trim().parse().unwrap()
}

/// Замір для `AUDIT.md` D261: `cargo test --release -p kg-core --lib warm::price -- --ignored
/// --nocapture`. Контейнер — у пам'яті, тож тут ціна запитів і розшифрування, а не диска.
#[test]
#[ignore = "вимір, лише release"]
fn price_of_the_first_look() {
    let arena = arena();
    let disk = Kept::default();
    disk.0.lock().unwrap().len = container_len(GROUPS_PER_GIB).unwrap();
    let first = session(&disk, &arena);
    let mut keyring = [0; KEYRING_BODY_LEN];
    KeyringBody::init_empty(&mut keyring);
    let volume = first.create_volume(&[2; 32], &keyring).unwrap();
    let mut base = Base {
        db: database(&first, volume, &arena),
        ring: None,
        book: Book::new(arena.clone()),
        arena: arena.clone(),
        random: 0,
    };
    fill(&mut base);
    base.db.close_for_lock().unwrap();
    first.close().unwrap();

    let mut locked = 0;
    let mut times: [Vec<Duration>; 5] = Default::default();
    for _ in 0..20 {
        let session = session(&disk, &arena);
        let volume = session
            .open_volume(&[2; 32], &mut [0; KEYRING_BODY_LEN])
            .unwrap();
        let mut db = database(&session, volume, &arena);
        let mut book = Book::new(arena.clone());
        let mut clock = |place: usize, work: &mut dyn FnMut()| {
            let begin = Instant::now();
            work();
            times[place].push(begin.elapsed());
        };
        for place in [0, 1] {
            clock(place, &mut || {
                let (total, rows) = db.chats(1, None).list(Shelf::Main, 0, 40, NOW).unwrap();
                assert_eq!((total, rows.len()), (300, 40));
            });
        }
        // Уперше, вдруге, і з середини, як відкривається прогорнутий.
        for (place, at) in [(2, 0), (3, 0), (4, 1500)] {
            for chat in 1..=RECENT {
                clock(place, &mut || {
                    let stamp = Stamp {
                        now: NOW,
                        random: 1,
                    };
                    let answer = book.ask(&mut db.chats(1, None), open(chat, at), stamp);
                    let answer = answer.unwrap();
                    let history = history(&answer);
                    assert!(history.messages.len() >= 25);
                    for told in &answer.tell {
                        told.frame().unwrap();
                    }
                });
            }
        }
        // Готові запити теж заблоковано в пам'яті, а межа на це одна з аренами ключів.
        locked = locked.max(locked_kib());
        db.close_for_lock().unwrap();
        session.close().unwrap();
    }
    println!("locked memory: {locked} KiB");
    let names = [
        "list, first",
        "list, again",
        "chat, first",
        "chat, again",
        "chat, middle",
    ];
    for (name, times) in names.into_iter().zip(times) {
        say(name, times);
    }
}
