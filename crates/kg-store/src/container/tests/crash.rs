//! Збій живлення після кожного запису випадкового сценарію, і ще раз — під час відновлення.
//!
//! Сторінка несе (номер, версію), тож видно чужий вміст і відкат. Після збою й відкриття:
//! сторінки бази не старіші за останній завершений `sync`; синхронізований журнал цілий, доки
//! його не почали очищати; keyring — старий або новий, а після повернення `set_keyring` лише
//! новий; у вільних блоках ключ профілю не відкриває нічого.

use std::collections::{BTreeMap, BTreeSet};

use super::disk::{Crashes, Disk, Fate, Image, Rng, Step};
use super::*;

/// Версії (номер сторінки → версія).
type Versions = BTreeMap<u32, u64>;

/// Що мусить пережити збій під час операції.
#[derive(Clone, Default)]
struct Promise {
    /// Перша позиція журналу пристрою, де ця обіцянка чинна.
    from: usize,
    created: bool,
    /// Найстаріші дозволені версії закомічених сторінок бази.
    database: Versions,
    /// База скорочується до стількох сторінок: далі обіцянки немає.
    cut: Option<u32>,
    /// Синхронізований журнал.
    wal: Versions,
    /// Журнал очищається: або цілий, або порожній.
    wal_reset: bool,
    keys: BTreeSet<u8>,
    /// Готові медіа.
    media: Vec<(Vec<Extent>, u64)>,
    /// Екстенти рядків, що пишуться чи видаляються: зайняті, але без обіцянки вмісту.
    claimed: Vec<Vec<Extent>>,
}

fn stamped(page: u32, version: u64) -> Page {
    let mut out = super::page(version);
    out[..4].copy_from_slice(&page.to_le_bytes());
    out[4..12].copy_from_slice(&version.to_le_bytes());
    out
}

/// Версія сторінки; `None` — нулі. Чужий чи зіпсований вміст — падіння.
fn version(page: u32, data: &Page) -> Option<u64> {
    if data == &[0; PAGE] {
        return None;
    }
    let version = u64::from_le_bytes(data[4..12].try_into().unwrap());
    assert!(data == &stamped(page, version), "foreign content in {page}");
    Some(version)
}

struct Script {
    promises: Vec<Promise>,
    log: Vec<Step>,
    start: Image,
}

const LANE: u8 = 7;

fn play(seed: u64, arena: &Arena) -> Script {
    let disk = Disk::new(MIN_GROUPS);
    let start = disk.image();
    let mut rng = Rng(seed);
    let mut promises = vec![Promise::default()];
    let mut now = Promise {
        created: true,
        keys: BTreeSet::from([1]),
        ..Promise::default()
    };
    let mark = |now: &Promise, promises: &mut Vec<Promise>| {
        let from = disk.0.lock().unwrap().log.len();
        promises.push(Promise {
            from,
            ..now.clone()
        });
    };
    let mut c = open(&disk, LANE, arena);
    c.allow_alloc();
    let id = c.create_volume(&mk(1), &body(1)).unwrap();
    mark(&now, &mut promises);
    let (mut database, mut wal): (Versions, Versions) = (Versions::new(), Versions::new());
    let mut next = 1u64;
    for _ in 0..16 {
        let len = (c.object_len(id, Object::Database).unwrap() / PAGE as u64) as u32;
        match rng.below(100) {
            0..40 => {
                let far = if rng.below(6) == 0 { 70 } else { 3 };
                for _ in 0..1 + rng.below(24) {
                    let p = rng.below(u64::from(len) + far) as u32;
                    c.write_at(id, Object::Database, bytes(p), &stamped(p, next))
                        .unwrap();
                    database.insert(p, next);
                    next += 1;
                }
            }
            40..55 => {
                c.sync(id, Object::Database).unwrap();
                now.database = database.clone();
            }
            55..65 if len > 0 => {
                // Як контрольна точка SQLite: спершу сторінки стійкі, потім скорочення.
                c.sync(id, Object::Database).unwrap();
                let new = rng.below(len.into()) as u32;
                database.retain(|p, _| *p < new);
                now.database = database.clone();
                now.cut = Some(new);
                mark(&now, &mut promises);
                c.truncate(id, Object::Database, bytes(new)).unwrap();
                now.cut = None;
            }
            65..80 => {
                let from = wal.len() as u32;
                for p in from..from + 1 + rng.below(40) as u32 {
                    let data = stamped(p, next);
                    c.write_at(id, Object::Wal, bytes(p), &data[..32]).unwrap();
                    c.write_at(id, Object::Wal, bytes(p) + 32, &data[32..])
                        .unwrap();
                    wal.insert(p, next);
                    next += 1;
                }
                c.sync(id, Object::Wal).unwrap();
                now.wal = wal.clone();
            }
            80..83 if !wal.is_empty() => {
                // Перезапущений журнал SQLite обрізає після першого коміту.
                let new = 1 + rng.below(wal.len() as u64) as u32;
                wal.retain(|p, _| *p < new);
                now.wal = wal.clone();
                mark(&now, &mut promises);
                c.truncate(id, Object::Wal, bytes(new)).unwrap();
            }
            80..88 => {
                c.sync(id, Object::Database).unwrap();
                now.database = database.clone();
                now.wal_reset = true;
                mark(&now, &mut promises);
                c.truncate(id, Object::Wal, 0).unwrap();
                wal.clear();
                now.wal.clear();
                now.wal_reset = false;
            }
            88..94 => {
                let key = next as u8 | 1;
                next += 1;
                now.keys.insert(key);
                mark(&now, &mut promises);
                c.set_keyring(id, &body(key)).unwrap();
                now.keys = BTreeSet::from([key]);
            }
            _ => {
                if let Some((media, _)) = now.media.pop() {
                    now.claimed.push(media.clone());
                    mark(&now, &mut promises);
                    c.erase(&media).unwrap();
                    now.claimed.clear();
                    mark(&now, &mut promises);
                    c.release(&media).unwrap();
                } else {
                    let media = c.alloc(3, 4).unwrap();
                    let data = [stamped(0, next), stamped(1, next), stamped(2, next)];
                    now.claimed.push(media.clone());
                    mark(&now, &mut promises);
                    c.write_pages(id, &media, 0, &data).unwrap();
                    c.barrier().unwrap();
                    now.claimed.clear();
                    now.media.push((media, next));
                    next += 1;
                }
            }
        }
        mark(&now, &mut promises);
    }
    c.close().unwrap();
    now.database = database;
    mark(&now, &mut promises);
    let log = disk.0.lock().unwrap().log.clone();
    Script {
        promises,
        log,
        start,
    }
}

/// Відкриває після збою, перевіряє обіцянку й віддає диск із записами відновлення.
fn recover(image: &Image, promise: &Promise, arena: &Arena) -> Disk {
    let disk = Disk::of(image.clone());
    let mut c = open(&disk, LANE, arena);
    let mut got = [0; KEYRING_BODY_LEN];
    let id = match c.open_volume(&mk(1), &mut got) {
        Ok(id) => id,
        Err(StoreError::Container(ContainerError::NoVolume)) if !promise.created => return disk,
        Err(e) => panic!("{e}"),
    };
    let key = (1..=255).find(|k| body(*k) == got).unwrap();
    assert!(promise.keys.contains(&key) || !promise.created, "old key");
    let mut spare = [0; KEYRING_BODY_LEN];
    for copy in [AnchorCopy::A, AnchorCopy::B] {
        assert!(c.read_keyring(id, copy, &mut spare).unwrap());
        assert!(spare == got, "keyring copies differ");
    }
    let len = (c.object_len(id, Object::Database).unwrap() / PAGE as u64) as u32;
    let cut = promise.cut.unwrap_or(u32::MAX);
    assert!(promise.database.keys().all(|p| *p < len), "lost pages");
    for p in 0..len {
        let mut data = [0; PAGE];
        match c.read_at(id, Object::Database, bytes(p), &mut data) {
            Err(_) if p >= cut => continue,
            r => assert_eq!(r.unwrap(), PAGE),
        }
        let version = version(p, &data).unwrap_or(0);
        let floor = promise.database.get(&p).copied().unwrap_or(0);
        assert!(version >= floor, "page {p} rolled back");
    }
    let wal_len = c.object_len(id, Object::Wal).unwrap();
    let mut whole = true;
    for (p, expected) in &promise.wal {
        let mut data = [0; PAGE];
        c.read_at(id, Object::Wal, bytes(*p), &mut data).unwrap();
        let found = bytes(*p) < wal_len && version(*p, &data) == Some(*expected);
        if *p == 0 && !found {
            assert!(promise.wal_reset, "wal header lost");
            whole = false;
        }
        assert!(!whole || found, "wal page {p} lost");
        if !promise.wal_reset {
            assert!(found);
        }
    }
    for (media, expected) in &promise.media {
        c.claim(media).unwrap();
        let mut out = [[0; PAGE]; 3];
        c.read_pages(id, media, 0, &mut out).unwrap();
        for (p, data) in (0..).zip(&out) {
            assert_eq!(version(p, data), Some(*expected));
        }
    }
    disk
}

/// Блоки, де ключ профілю щось відкриває, належать тому чи оголошеному медіа, а після
/// скорочення бази й закриття лишаються тільки її сторінки.
fn free_is_noise(disk: &Disk, promise: &Promise, arena: &Arena) {
    let mut c = open(disk, LANE, arena);
    let Ok(id) = c.open_volume(&mk(1), &mut [0; KEYRING_BODY_LEN]) else {
        return;
    };
    let rows = promise.media.iter().map(|(m, _)| m).chain(&promise.claimed);
    let rows: Vec<Vec<Extent>> = rows.cloned().collect();
    rows.iter().for_each(|m| c.claim(m).unwrap());
    let doublewrite = c.volume(id).unwrap().sb.objects[2].extents.clone();
    let doublewrite: BTreeSet<u32> = pages(&doublewrite, 0, u32::MAX).collect();
    for index in readable(&disk.image(), LANE, &mk(1), arena) {
        assert!(c.map.is_used(index), "{index} is free");
        assert!(!doublewrite.contains(&index), "{index} is a stale copy");
    }
    // Завершення перерваного: медіа — шум, журнал — геть, база — одна сторінка.
    rows.iter().for_each(|m| c.free(m).unwrap());
    let len = c.object_len(id, Object::Database).unwrap().min(4096);
    c.truncate(id, Object::Database, len).unwrap();
    // Поза контрольною точкою (журнал порожній) SQLite бази не пише, тож і хвоста за її
    // довжиною після збою не буває.
    let checkpoint = c.object_len(id, Object::Wal).unwrap() > 0;
    c.truncate(id, Object::Wal, 0).unwrap();
    let database = c.volume(id).unwrap().sb.objects[0].extents.clone();
    c.close().unwrap();
    let left = readable(&disk.image(), LANE, &mk(1), arena);
    let own: BTreeSet<u32> = pages(
        &database,
        0,
        if checkpoint {
            (len / 4096) as u32
        } else {
            u32::MAX
        },
    )
    .collect();
    assert!(left.is_subset(&own), "{left:?}");
}

fn run(seed: u64) -> usize {
    let arena = arena();
    let script = play(seed, &arena);
    check(seed, script, &arena)
}

/// Кілька пакетів подвійного запису поспіль, без `sync` від викликача між ними: копії другого
/// лягають поверх першого, тож перший на місці вже мусить бути стійким.
#[test]
fn consecutive_batches() {
    let arena = arena();
    let (disk, mut c, id) = fresh(LANE, &arena);
    let pages = 50u32;
    let mut promise = Promise {
        created: true,
        keys: BTreeSet::from([1]),
        ..Promise::default()
    };
    for p in 0..pages {
        c.write_at(id, Object::Database, bytes(p), &stamped(p, 1))
            .unwrap();
        promise.database.insert(p, 1);
    }
    c.sync(id, Object::Database).unwrap();
    let start = disk.image();
    disk.0.lock().unwrap().log.clear();
    for p in 0..pages {
        c.write_at(id, Object::Database, bytes(p), &stamped(p, 2))
            .unwrap();
    }
    c.sync(id, Object::Database).unwrap();
    let log = disk.0.lock().unwrap().log.clone();
    let script = Script {
        promises: vec![promise],
        log,
        start,
    };
    assert!(check(3, script, &arena) > 500);
}

fn check(seed: u64, script: Script, arena: &Arena) -> usize {
    let mut crashes = Crashes::new(script.start, script.log);
    let mut rng = Rng(seed ^ 0xdead);
    let (mut at, mut current, mut points) = (0usize, 0usize, 0usize);
    loop {
        // Обіцянка чинна, щойно операція повернулась: записів пізніших за неї ще немає.
        while script
            .promises
            .get(current + 1)
            .is_some_and(|p| p.from <= at)
        {
            current += 1;
        }
        let promise = &script.promises[current];
        let fates = [
            Fate::All,
            Fate::None,
            Fate::LastTorn,
            Fate::OnlyLast,
            Fate::Mix(rng.next()),
            Fate::Mix(rng.next()),
        ];
        for fate in fates {
            let image = crashes.crash(fate);
            let disk = recover(&image, promise, arena);
            points += 1;
            if rng.below(20) == 0 {
                free_is_noise(&Disk::of(disk.image()), promise, arena);
            }
            // Ще один збій — посеред самого відновлення.
            let log = std::mem::take(&mut disk.0.lock().unwrap().log);
            if !log.is_empty() && rng.below(4) == 0 {
                let stop = rng.below(log.len() as u64);
                let mut second = Crashes::new(image, log);
                (0..=stop).for_each(|_| assert!(second.advance()));
                recover(&second.crash(Fate::Mix(rng.next())), promise, arena);
                points += 1;
            }
        }
        if !crashes.advance() {
            return points;
        }
        at += 1;
    }
}

macro_rules! scenarios {
    ($($name:ident: $seeds:expr;)*) => {$(
        #[test]
        fn $name() {
            let points: usize = $seeds.map(run).sum();
            assert!(points > 500, "{points}");
        }
    )*};
}

// Окремі тести — щоб ішли паралельно.
scenarios! {
    power_loss_a: 1..2;
    power_loss_b: 2..3;
    power_loss_c: 4..5;
    power_loss_d: 5..6;
}

/// Довгий прогін: `KG_CRASH_SEEDS=100..200 cargo test --release -- --ignored power_loss_many`.
#[test]
#[ignore = "хвилини: для змін у протоколах"]
fn power_loss_many() {
    let range = std::env::var("KG_CRASH_SEEDS").unwrap_or_else(|_| "100..140".into());
    let (from, to) = range.split_once("..").unwrap();
    let next = std::sync::atomic::AtomicU64::new(from.parse().unwrap());
    let to: u64 = to.parse().unwrap();
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().unwrap().get() {
            s.spawn(|| {
                loop {
                    let seed = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if seed >= to {
                        break;
                    }
                    let points = run(seed);
                    println!("{seed}: {points}");
                }
            });
        }
    });
}
