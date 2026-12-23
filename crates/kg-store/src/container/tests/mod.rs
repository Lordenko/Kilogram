//! Рушій на диску з пам'яті: збої живлення на кожному записі, ізоляція смуг, стирання, карта.
#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

mod crash;
pub(crate) mod disk;

use std::collections::BTreeSet;

use kg_crypto::{KeyringBody, MIN_GROUPS, lane_of_block, object_kind, open_blocks};

use self::disk::{Disk, Image, Rng};
use super::*;

impl<D: Device> Container<D> {
    /// Видалення, в якому рядка бази вже немає.
    fn free(&mut self, extents: &[Extent]) -> Result<(), StoreError> {
        self.erase(extents)?;
        self.release(extents)
    }
}

pub(crate) const SEED: [u8; 32] = [0x5e; 32];

pub(crate) fn lane(k: u8) -> Lane {
    Lane::new(k).unwrap()
}

fn arena() -> Arena {
    crate::db::tests::arena_of(256 * 1024)
}

fn mk(byte: u8) -> [u8; 32] {
    [byte; 32]
}

/// Тіло keyring із ключем, що складається з `byte`.
fn body(byte: u8) -> [u8; KEYRING_BODY_LEN] {
    let mut out = [0; KEYRING_BODY_LEN];
    let mut body = KeyringBody::init_empty(&mut out);
    body.insert(kg_crypto::KeyKind::DESIGNS, 0, &[byte; 32])
        .unwrap();
    out
}

fn open(disk: &Disk, k: u8, arena: &Arena) -> Container<Disk> {
    let rng = Box::new(Rng(disk.writes() as u64 + 77));
    Container::open(disk.clone(), &SEED, lane(k), arena, 8, rng).unwrap()
}

/// Новий том у порожній смузі.
fn fresh(k: u8, arena: &Arena) -> (Disk, Container<Disk>, VolumeId) {
    let disk = Disk::new(MIN_GROUPS);
    let mut c = open(&disk, k, arena);
    c.allow_alloc();
    let id = c.create_volume(&mk(1), &body(1)).unwrap();
    (disk, c, id)
}

/// Відкриває том знову й дозволяє розміщення.
fn again(disk: &Disk, k: u8, arena: &Arena) -> (Container<Disk>, VolumeId) {
    let mut c = open(disk, k, arena);
    let id = c.open_volume(&mk(1), &mut [0; KEYRING_BODY_LEN]).unwrap();
    c.allow_alloc();
    (c, id)
}

fn page(tag: u64) -> Page {
    let mut out = [0; PAGE];
    Rng(tag ^ 0xabcd).fill(&mut out).unwrap();
    out
}

fn read(c: &mut Container<Disk>, id: VolumeId, object: Object, page: u32) -> Page {
    let mut out = [0xee; PAGE];
    let n = c.read_at(id, object, bytes(page), &mut out).unwrap();
    assert_eq!(n, PAGE);
    out
}

/// Чий блок — обчислено окремо від [`Places`].
fn whose(number: u64) -> (Lane, u32) {
    let mut permutation = [[0; GROUP_BLOCKS]];
    let group = (number / GROUP_BLOCKS as u64) as u32;
    kg_crypto::lane_permutations(&SEED, group, &mut permutation).unwrap();
    let position = (number % GROUP_BLOCKS as u64) as u8;
    lane_of_block(&permutation[0], group, position).unwrap()
}

/// Блоки смуги, які відкриваються ключем `mk` як дані.
pub(crate) fn readable(image: &Image, k: u8, mk: &[u8; 32], arena: &Arena) -> BTreeSet<u32> {
    let mut places = Places::new(&SEED, lane(k), arena, 8).unwrap();
    (0..lane(k).blocks(MIN_GROUPS) as u32)
        .filter(|i| {
            let n = places.number(*i).unwrap();
            let mut block = [*image.block(n)];
            image.blocks.contains_key(&n)
                && open_blocks(mk, BlockClass::Data, &[n], &mut block).is_ok()
        })
        .collect()
}

/// Вміст блоків смуги, які відкриваються ключем `mk` як дані.
pub(crate) fn readable_mk(image: &Image, k: u8, mk: &[u8; 32], arena: &Arena) -> Vec<Vec<u8>> {
    let mut places = Places::new(&SEED, lane(k), arena, 8).unwrap();
    readable(image, k, mk, arena)
        .into_iter()
        .map(|i| {
            let n = places.number(i).unwrap();
            let mut block = [*image.block(n)];
            open_blocks(mk, BlockClass::Data, &[n], &mut block).unwrap();
            block[0].to_vec()
        })
        .collect()
}

fn container_error<T>(r: Result<T, StoreError>) -> ContainerError {
    match r {
        Err(StoreError::Container(e)) => e,
        Err(e) => panic!("{e}"),
        Ok(_) => panic!("no error"),
    }
}

#[test]
fn volume_survives_reopen() {
    let arena = arena();
    for k in [0, 1, 7, 8] {
        let (disk, mut c, id) = fresh(k, &arena);
        assert_eq!(c.object_len(id, Object::Database).unwrap(), 0);
        for p in 0..100u32 {
            c.write_at(id, Object::Database, bytes(p), &page(p.into()))
                .unwrap();
        }
        // До sync база вже читається, з черги й з диска.
        assert_eq!(read(&mut c, id, Object::Database, 99), page(99));
        c.sync(id, Object::Database).unwrap();
        let log = [page(500), page(501)].concat();
        c.write_at(id, Object::Wal, 0, &log[..32]).unwrap();
        c.write_at(id, Object::Wal, 32, &log[32..5000]).unwrap();
        c.close().unwrap();

        let mut c = open(&disk, k, &arena);
        let mut got = [0; KEYRING_BODY_LEN];
        let id = c.open_volume(&mk(1), &mut got).unwrap();
        assert_eq!(got, body(1));
        assert_eq!(c.object_len(id, Object::Database).unwrap(), bytes(100));
        for p in 0..100u32 {
            assert_eq!(read(&mut c, id, Object::Database, p), page(p.into()));
        }
        // Журнал читається на всю місткість: далі за записане — нулі.
        let mut tail = vec![1; 8192];
        assert_eq!(c.read_at(id, Object::Wal, 0, &mut tail).unwrap(), 8192);
        assert_eq!(tail[..5000], log[..5000]);
        assert!(tail[5000..].iter().all(|b| *b == 0));
        assert!(c.object_len(id, Object::Wal).unwrap() > 8192);
        // Невирівняне читання через межу сторінок і за кінцем.
        let mut odd = [0; 100];
        c.read_at(id, Object::Database, 4050, &mut odd).unwrap();
        assert_eq!(odd[..46], page(0)[4050..]);
        assert_eq!(odd[46..], page(1)[..54]);
        let at = bytes(100) - 10;
        assert_eq!(c.read_at(id, Object::Database, at, &mut odd).unwrap(), 10);
        let past = bytes(100) + 5;
        assert_eq!(c.read_at(id, Object::Database, past, &mut odd).unwrap(), 0);
    }
}

#[test]
fn wrong_key_lane_or_seed_find_nothing() {
    let arena = arena();
    let (disk, c, _) = fresh(3, &arena);
    c.close().unwrap();
    let mut out = [7; KEYRING_BODY_LEN];
    let none = ContainerError::NoVolume;
    let mut c = open(&disk, 3, &arena);
    assert_eq!(container_error(c.open_volume(&mk(2), &mut out)), none);
    assert_eq!(out, [0; KEYRING_BODY_LEN]);
    // Невдале відкриття нічого не займає й не псує: правильний ключ відкриває там же.
    c.open_volume(&mk(1), &mut out).unwrap();
    let mut c = open(&disk, 2, &arena);
    assert_eq!(container_error(c.open_volume(&mk(1), &mut out)), none);
    let rng = Box::new(Rng(1));
    let mut c = Container::open(disk, &[9; 32], lane(3), &arena, 8, rng).unwrap();
    assert_eq!(container_error(c.open_volume(&mk(1), &mut out)), none);
}

#[test]
fn volumes_of_one_lane_share_it() {
    let arena = arena();
    let (disk, mut c, main) = fresh(7, &arena);
    // Чотири якорі з 1024 місць нерідко влучають у зайняте: тоді творець бере інший MK.
    let other = (2..).find(|b| c.anchors_fit(&mk(*b)).unwrap()).unwrap();
    let reserve = c.create_volume(&mk(other), &body(2)).unwrap();
    for (id, tag) in [(main, 10), (reserve, 20)] {
        c.write_at(id, Object::Database, 0, &page(tag)).unwrap();
        c.sync(id, Object::Database).unwrap();
    }
    // Той самий MK вдруге — якорі зайняті; вільний — ні.
    assert!(!c.anchors_fit(&mk(1)).unwrap());
    let taken = ContainerError::AnchorsTaken;
    assert_eq!(container_error(c.create_volume(&mk(1), &body(1))), taken);
    c.close().unwrap();

    let mut c = open(&disk, 7, &arena);
    let mut out = [0; KEYRING_BODY_LEN];
    let main = c.open_volume(&mk(1), &mut out).unwrap();
    let twice = container_error(c.open_volume(&mk(1), &mut out));
    assert_eq!(twice, ContainerError::Overlap);
    let reserve = c.open_volume(&mk(other), &mut out).unwrap();
    assert_eq!(out, body(2));
    assert_eq!(read(&mut c, main, Object::Database, 0), page(10));
    assert_eq!(read(&mut c, reserve, Object::Database, 0), page(20));
}

/// Примус: резервний, що не знає MK основного, стирає його якорі за номерами — і лише його.
#[test]
fn foreign_anchors_are_erased_before_allocation() {
    let arena = arena();
    let (disk, mut c, _main) = fresh(0, &arena);
    let other = (2..).find(|b| c.anchors_fit(&mk(*b)).unwrap()).unwrap();
    let reserve = c.create_volume(&mk(other), &body(2)).unwrap();
    c.write_at(reserve, Object::Database, 0, &page(20)).unwrap();
    let main_anchors = anchors(&mk(1), lane(0)).unwrap();
    let late = container_error(c.erase_foreign_anchors(&main_anchors));
    assert_eq!(late, ContainerError::AlreadyAllocating);
    c.close().unwrap();

    let mut out = [0; KEYRING_BODY_LEN];
    let mut c = open(&disk, 0, &arena);
    c.open_volume(&mk(other), &mut out).unwrap();
    for wrong in [
        anchors(&mk(other), lane(0)).unwrap(),
        anchors(&mk(1), lane(1)).unwrap(),
    ] {
        let error = container_error(c.erase_foreign_anchors(&wrong));
        assert_eq!(error, ContainerError::OutOfRange);
    }
    // Двічі — як після збою посередині.
    c.erase_foreign_anchors(&main_anchors).unwrap();
    c.erase_foreign_anchors(&main_anchors).unwrap();
    c.close().unwrap();

    let mut c = open(&disk, 0, &arena);
    let gone = container_error(c.open_volume(&mk(1), &mut out));
    assert_eq!(gone, ContainerError::NoVolume);
    let reserve = c.open_volume(&mk(other), &mut out).unwrap();
    assert_eq!(read(&mut c, reserve, Object::Database, 0), page(20));
}

/// Прихований створюється, доки основний відкрито: дві смуги — два контейнери на одному файлі.
#[test]
fn two_lanes_work_at_the_same_time() {
    let arena = arena();
    let (disk, mut a, main) = fresh(0, &arena);
    let mut b = open(&disk, 1, &arena);
    b.allow_alloc();
    let hidden = b.create_volume(&mk(2), &body(2)).unwrap();
    for n in 0..40u32 {
        let offset = u64::from(n) * 4096;
        a.write_at(main, Object::Database, offset, &page(1000 + u64::from(n)))
            .unwrap();
        b.write_at(hidden, Object::Database, offset, &page(2000 + u64::from(n)))
            .unwrap();
        a.sync(main, Object::Database).unwrap();
        b.sync(hidden, Object::Database).unwrap();
    }
    b.close().unwrap();
    a.close().unwrap();
    for (k, key, tag) in [(0, 1, 1000), (1, 2, 2000)] {
        let mut c = open(&disk, k, &arena);
        let id = c.open_volume(&mk(key), &mut [0; KEYRING_BODY_LEN]).unwrap();
        for n in 0..40u32 {
            assert_eq!(
                read(&mut c, id, Object::Database, n),
                page(tag + u64::from(n))
            );
        }
    }
}

#[test]
fn lanes_never_touch_each_other() {
    let arena = arena();
    let disk = Disk::new(MIN_GROUPS);
    for k in 0..Lane::COUNT {
        let from = disk.0.lock().unwrap().log.len();
        let mut c = open(&disk, k, &arena);
        c.allow_alloc();
        let id = c.create_volume(&mk(k + 1), &body(k + 1)).unwrap();
        exercise(&mut c, id, u64::from(k));
        c.close().unwrap();
        for step in &disk.0.lock().unwrap().log[from..] {
            if let disk::Step::Write(number, _) = step {
                assert_eq!(whose(*number).0, lane(k));
            }
        }
    }
    // Записи кожної смуги пережили роботу решти.
    for k in 0..Lane::COUNT {
        let mut c = open(&disk, k, &arena);
        let mut out = [0; KEYRING_BODY_LEN];
        let id = c.open_volume(&mk(k + 1), &mut out).unwrap();
        assert_eq!(out, body(k + 101));
        assert_eq!(read(&mut c, id, Object::Database, 0), page(k.into()));
    }
}

/// Усі види запису: база, журнал, скорочення, keyring, медіа.
fn exercise(c: &mut Container<Disk>, id: VolumeId, tag: u64) {
    for p in 0..90u32 {
        c.write_at(id, Object::Database, bytes(p), &page(tag))
            .unwrap();
    }
    c.sync(id, Object::Database).unwrap();
    c.write_at(id, Object::Wal, 0, &[1; 9000]).unwrap();
    c.sync(id, Object::Wal).unwrap();
    c.write_at(id, Object::Database, 0, &page(tag)).unwrap();
    c.truncate(id, Object::Database, bytes(3)).unwrap();
    c.truncate(id, Object::Wal, 0).unwrap();
    c.set_keyring(id, &body(tag as u8 + 101)).unwrap();
    let media = c.alloc(5, 8).unwrap();
    c.write_pages(id, &media, 0, &[page(1); 5]).unwrap();
    c.barrier().unwrap();
    c.free(&media).unwrap();
}

#[test]
fn erased_is_unreadable_with_the_key() {
    let arena = arena();
    let (disk, mut c, id) = fresh(7, &arena);
    exercise(&mut c, id, 3);
    // Ще до закриття: старого keyring немає в жодній копії — відкриття, яке вирівнює копії, тут
    // ні до чого.
    for copy in [AnchorCopy::A, AnchorCopy::B] {
        let mut out = [0; KEYRING_BODY_LEN];
        assert!(c.read_keyring(id, copy, &mut out).unwrap());
        assert_eq!(out, body(104));
    }
    let own: BTreeSet<u32> = {
        let sb = &c.volume(id).unwrap().sb;
        let db = &sb.objects[0];
        pages(&db.extents, 0, 3).collect()
    };
    // Лишились рівно три сторінки бази: ні відрізаного, ні журналу, ні копій, ні медіа.
    assert_eq!(readable(&disk.image(), 7, &mk(1), &arena), own);
    // Запис без журналу лишає копію — до закриття.
    c.write_at(id, Object::Database, 0, &page(3)).unwrap();
    c.sync(id, Object::Database).unwrap();
    assert!(readable(&disk.image(), 7, &mk(1), &arena).len() > own.len());
    c.close().unwrap();
    assert_eq!(readable(&disk.image(), 7, &mk(1), &arena), own);
}

#[test]
fn media_pages_stay_inside_media() {
    let arena = arena();
    let (disk, mut c, id) = fresh(6, &arena);
    let media = c.alloc(40, 8).unwrap();
    let data: Vec<Page> = (0..40).map(page).collect();
    c.write_pages(id, &media, 0, &data[..33]).unwrap();
    c.write_pages(id, &media, 33, &data[33..]).unwrap();
    let mut out = vec![[0; PAGE]; 10];
    c.read_pages(id, &media, 28, &mut out).unwrap();
    assert_eq!(out, data[28..38]);
    let range = ContainerError::OutOfRange;
    assert_eq!(
        container_error(c.read_pages(id, &media, 31, &mut out)),
        range
    );
    assert!(out.as_flattened().iter().all(|b| *b == 0));
    assert_eq!(
        container_error(c.write_pages(id, &media, u32::MAX, &data)),
        range
    );
    // Чуже: місце бази, якір, вільне, поза смугою.
    let database = c.volume(id).unwrap().sb.objects[0].extents[0];
    let anchor = c.volume(id).unwrap().anchors.superblock(AnchorCopy::A);
    let free = (0..).find(|b| c.map.free_after(*b, 1) == 1).unwrap();
    for (start, len) in [
        (database.start, 1),
        (anchor, 1),
        (free, 1),
        (u32::MAX, 5),
        (0, 0),
    ] {
        let e = [Extent { start, len }];
        assert_eq!(container_error(c.free(&e)), range);
        assert_eq!(container_error(c.write_pages(id, &e, 0, &data[..1])), range);
    }
    c.barrier().unwrap();
    c.close().unwrap();

    // Після відкриття медіа ніхто не оголосив: писати його не можна, поки немає claim.
    let (mut c, id) = again(&disk, 6, &arena);
    assert_eq!(container_error(c.free(&media)), range);
    c.claim(&media).unwrap();
    assert_eq!(container_error(c.claim(&media)), ContainerError::Overlap);
    c.read_pages(id, &media, 0, &mut out).unwrap();
    assert_eq!(out, data[..10]);
    c.free(&media).unwrap();
    let e = container_error(c.read_pages(id, &media, 0, &mut out));
    assert_eq!(e, range);
    // Отруєний контейнер теж не лишає в буфері прочитаного раніше.
    out.as_flattened_mut().fill(7);
    c.poisoned = true;
    assert!(c.read_pages(id, &media, 0, &mut out).is_err());
    assert!(out.as_flattened().iter().all(|b| *b == 0));
}

#[test]
fn nothing_is_placed_before_everything_is_claimed() {
    let arena = arena();
    let disk = Disk::new(MIN_GROUPS);
    let mut c = open(&disk, 7, &arena);
    let not_ready = ContainerError::NotReady;
    assert_eq!(
        container_error(c.create_volume(&mk(1), &body(1))),
        not_ready
    );
    assert_eq!(container_error(c.alloc(1, 1)), not_ready);
    c.allow_alloc();
    c.create_volume(&mk(1), &body(1)).unwrap();
    c.close().unwrap();
    let mut c = open(&disk, 7, &arena);
    let id = c.open_volume(&mk(1), &mut [0; KEYRING_BODY_LEN]).unwrap();
    // У межах свого місця база росте й без дозволу, далі — ні.
    for p in 0..DATABASE_BASE {
        c.write_at(id, Object::Database, bytes(p), &page(0))
            .unwrap();
    }
    let more = c.write_at(id, Object::Database, bytes(DATABASE_BASE), &page(0));
    assert_eq!(container_error(more), not_ready);
    c.allow_alloc();
    c.write_at(id, Object::Database, bytes(DATABASE_BASE), &page(0))
        .unwrap();
    // Ще один том чи медіа після дозволу — місце знову під питанням.
    let media = c.alloc(2, 2).unwrap();
    let other = Extent {
        start: (0..).find(|b| c.map.free_after(*b, 1) == 1).unwrap(),
        len: 1,
    };
    c.claim(&[other]).unwrap();
    assert_eq!(container_error(c.alloc(1, 1)), not_ready);
    c.allow_alloc();
    c.free(&media).unwrap();
    c.alloc(1, 1).unwrap();
    let _ = c.open_volume(&mk(99), &mut [0; KEYRING_BODY_LEN]);
    assert_eq!(container_error(c.alloc(1, 1)), not_ready);
    assert_eq!(format!("{id:?}"), "VolumeId(..)");
}

/// Медіа не забирає місця, без якого журнал не перенести в базу.
#[test]
fn media_leaves_room_for_a_checkpoint() {
    let arena = arena();
    let (_, mut c, id) = fresh(7, &arena);
    while c.alloc(16, 16).is_ok() {}
    assert_eq!(container_error(c.alloc(16, 16)), ContainerError::NoSpace);
    c.write_at(id, Object::Wal, 0, &vec![1; 60 * PAGE]).unwrap();
    for p in 0..DATABASE_BASE + 40 {
        c.write_at(id, Object::Database, bytes(p), &page(1))
            .unwrap();
    }
    c.sync(id, Object::Database).unwrap();
    c.truncate(id, Object::Wal, 0).unwrap();
}

#[test]
fn full_lane_is_an_error_and_not_a_loss() {
    let arena = arena();
    let (disk, mut c, id) = fresh(8, &arena);
    let mut written = 0u32;
    let full = loop {
        match c.write_at(
            id,
            Object::Database,
            bytes(written),
            &page(u64::from(written)),
        ) {
            Ok(()) => written += 1,
            Err(e) => break e,
        }
    };
    assert!(matches!(
        full,
        StoreError::Container(ContainerError::NoSpace)
    ));
    // 1024 блоки смуги мінус якорі, журнал і подвійний запис — усе дісталось базі.
    assert_eq!(written, 1024 - 4 - 64 - 16);
    c.sync(id, Object::Database).unwrap();
    assert_eq!(container_error(c.alloc(1, 9)), ContainerError::NoSpace);
    c.close().unwrap();
    let (mut c, id) = again(&disk, 8, &arena);
    for p in (0..written).step_by(37) {
        assert_eq!(read(&mut c, id, Object::Database, p), page(p.into()));
    }
    c.truncate(id, Object::Database, 0).unwrap();
    assert_eq!(
        c.alloc(800, 400)
            .unwrap()
            .iter()
            .map(|e| e.len)
            .sum::<u32>(),
        800
    );
}

#[test]
fn gaps_and_bad_offsets() {
    let arena = arena();
    let (_, mut c, id) = fresh(7, &arena);
    c.write_at(id, Object::Database, bytes(5), &page(5))
        .unwrap();
    assert_eq!(c.object_len(id, Object::Database).unwrap(), bytes(6));
    assert_eq!(read(&mut c, id, Object::Database, 3), [0; PAGE]);
    c.truncate(id, Object::Database, bytes(9)).unwrap();
    c.sync(id, Object::Database).unwrap();
    assert_eq!(read(&mut c, id, Object::Database, 8), [0; PAGE]);
    let range = ContainerError::OutOfRange;
    for (at, len) in [(1, PAGE), (0, 100), (u64::MAX, PAGE), (1 << 50, PAGE)] {
        let data = vec![0; len];
        assert_eq!(
            container_error(c.write_at(id, Object::Database, at, &data)),
            range
        );
    }
    let data = [0; 64];
    let wal = c.write_at(id, Object::Wal, u64::MAX - 5, &data);
    assert_eq!(container_error(wal), range);
    assert_eq!(
        container_error(c.truncate(id, Object::Database, 100)),
        range
    );
    assert_eq!(container_error(c.truncate(id, Object::Wal, 1 << 40)), range);
    let nobody = VolumeId(4);
    assert_eq!(container_error(c.object_len(nobody, Object::Wal)), range);
    // Жодна з цих відмов не отруїла контейнера.
    c.barrier().unwrap();
}

#[test]
fn wal_grows_and_shrinks_back() {
    let arena = arena();
    let (disk, mut c, id) = fresh(7, &arena);
    let mut all = Vec::new();
    for p in 0..200 {
        all.extend_from_slice(&page(p));
    }
    // Кадри не вирівняні, як у SQLite: 32 Б заголовка й по 4120 Б.
    c.write_at(id, Object::Wal, 0, &all[..32]).unwrap();
    for start in (32..all.len()).step_by(4120) {
        let end = (start + 4120).min(all.len());
        c.write_at(id, Object::Wal, start as u64, &all[start..end])
            .unwrap();
    }
    let mut out = vec![0; all.len()];
    c.read_at(id, Object::Wal, 0, &mut out).unwrap();
    assert!(out == all);
    c.sync(id, Object::Wal).unwrap();
    drop(c);
    let (mut c, id) = again(&disk, 7, &arena);
    c.read_at(id, Object::Wal, 0, &mut out).unwrap();
    assert!(out == all);
    // Контрольна точка без очищення: старі кадри відрізано, і ключем їх уже не прочитати.
    c.truncate(id, Object::Wal, 4096).unwrap();
    assert_eq!(c.object_len(id, Object::Wal).unwrap(), 4096);
    assert_eq!(readable(&disk.image(), 7, &mk(1), &arena).len(), 1);
    drop(c);
    let (mut c, id) = again(&disk, 7, &arena);
    c.read_at(id, Object::Wal, 0, &mut out).unwrap();
    assert!(out[..4096] == all[..4096]);
    assert!(out[4096..].iter().all(|b| *b == 0));
    c.truncate(id, Object::Wal, 0).unwrap();
    assert_eq!(c.object_len(id, Object::Wal).unwrap(), 0);
    let sb = &c.volume(id).unwrap().sb;
    let wal = find(sb, object_kind::WAL).unwrap();
    assert_eq!((wal.size, capacity(&wal.extents)), (0, 64));
    c.close().unwrap();
    assert!(readable(&disk.image(), 7, &mk(1), &arena).is_empty());
}

#[test]
fn failed_write_or_sync_poisons() {
    let arena = arena();
    // Кожна операція запису по черзі відмовляє.
    let mut failures = 0;
    for n in 0..400usize {
        let (disk, mut c, id) = fresh(7, &arena);
        let (from, total) = {
            let mut state = disk.0.lock().unwrap();
            state.fail_at = Some(state.steps + n * 5);
            (state.steps, n * 5)
        };
        let run = (|| {
            for p in 0..40u32 {
                c.write_at(id, Object::Database, bytes(p), &page(1))?;
            }
            c.sync(id, Object::Database)?;
            c.write_at(id, Object::Database, 0, &page(2))?;
            c.sync(id, Object::Database)?;
            c.write_at(id, Object::Wal, 0, &[1; 9000])?;
            c.sync(id, Object::Wal)?;
            c.set_keyring(id, &body(9))?;
            c.truncate(id, Object::Database, bytes(2))?;
            c.truncate(id, Object::Wal, 0)
        })();
        let Err(e) = run else {
            assert!(disk.0.lock().unwrap().steps <= from + total);
            break;
        };
        assert!(matches!(e, StoreError::Device(_)), "{e}");
        failures += 1;
        let writes = disk.writes();
        let poisoned = ContainerError::Poisoned;
        let data = page(0);
        assert_eq!(
            container_error(c.write_at(id, Object::Database, 0, &data)),
            poisoned
        );
        assert_eq!(container_error(c.sync(id, Object::Wal)), poisoned);
        assert_eq!(container_error(c.object_len(id, Object::Wal)), poisoned);
        assert_eq!(container_error(c.barrier()), poisoned);
        assert_eq!(container_error(c.alloc(1, 1)), poisoned);
        assert_eq!(container_error(c.close()), poisoned);
        assert_eq!(disk.writes(), writes);
        // Пристрій ожив — том відкривається.
        disk.0.lock().unwrap().fail_at = None;
        again(&disk, 7, &arena);
    }
    assert!(failures > 20, "{failures}");
}

#[test]
fn secrets_leave_the_arena_on_close() {
    let arena = arena();
    let (disk, mut c, id) = fresh(7, &arena);
    c.write_at(id, Object::Database, 0, &page(1)).unwrap();
    assert!(arena.in_use() > 0);
    assert_eq!(format!("{c:?}"), "Container(..)");
    c.close().unwrap();
    assert_eq!(arena.in_use(), 0);
    let (mut c, id) = again(&disk, 7, &arena);
    c.write_at(id, Object::Database, 0, &page(1)).unwrap();
    let state = disk.0.lock().unwrap().steps;
    disk.0.lock().unwrap().fail_at = Some(state);
    assert!(c.close().is_err());
    assert_eq!(arena.in_use(), 0);
}

#[test]
fn contents_are_not_on_the_disk() {
    let arena = arena();
    let (disk, mut c, id) = fresh(7, &arena);
    let secret = crate::db::tests::canary("container");
    let mut data = [0; PAGE];
    data[100..100 + secret.len()].copy_from_slice(secret.as_bytes());
    c.write_at(id, Object::Database, 0, &data).unwrap();
    c.write_at(id, Object::Wal, 0, &data).unwrap();
    let media = c.alloc(1, 1).unwrap();
    c.write_pages(id, &media, 0, &[data]).unwrap();
    c.sync(id, Object::Database).unwrap();
    c.sync(id, Object::Wal).unwrap();
    c.write_at(id, Object::Database, 0, &data).unwrap();
    c.close().unwrap();
    for step in &disk.0.lock().unwrap().log {
        if let disk::Step::Write(_, block) = step {
            assert!(!crate::db::tests::contains(&block[..], secret.as_bytes()));
            assert!(!crate::db::tests::contains(&block[..], &[1; 32]));
        }
    }
}

#[test]
fn growth_keeps_volumes_and_adds_room() {
    let arena = arena();
    let (disk, mut c, id) = fresh(8, &arena);
    c.write_at(id, Object::Database, 0, &page(1)).unwrap();
    let gib = container_len(MIN_GROUPS).unwrap();
    disk.0.lock().unwrap().discard = true;
    // На диску скінчилось місце посеред другого ГіБ: хвіст відрізано, робота триває.
    disk.0.lock().unwrap().quota = Some(gib + 10 * GROUP_LEN);
    let e = c.grow(2 * MIN_GROUPS, &mut |_| {}).unwrap_err();
    assert!(matches!(
        e,
        StoreError::Device(DeviceError { code: 28, .. })
    ));
    assert_eq!(disk.size().unwrap(), gib);
    assert_eq!(
        container_error(c.grow(MIN_GROUPS + 1, &mut |_| {})),
        ContainerError::Geometry
    );
    disk.0.lock().unwrap().discard = false;
    c.sync(id, Object::Database).unwrap();
    assert_eq!(container_error(c.alloc(1024, 99)), ContainerError::NoSpace);
    // Справжнє наповнення — у тесті fill_is_random_and_sized; тут важить лише довжина.
    {
        let mut state = disk.0.lock().unwrap();
        state.quota = None;
        state.now.len = 2 * gib + 5000;
    }
    c.close().unwrap();
    let (mut c, id) = again(&disk, 8, &arena);
    assert_eq!(read(&mut c, id, Object::Database, 0), page(1));
    let media = c.alloc(1024, 9).unwrap();
    c.write_pages(id, &media, 0, &[page(4)]).unwrap();
    c.write_at(id, Object::Database, bytes(1), &page(2))
        .unwrap();
    c.close().unwrap();
    // Суперблок уже від двох ГіБ: менший файл — пошкодження, а не порожній профіль.
    disk.0.lock().unwrap().now.len = gib;
    let mut c = open(&disk, 8, &arena);
    let e = container_error(c.open_volume(&mk(1), &mut [0; KEYRING_BODY_LEN]));
    assert_eq!(e, ContainerError::Damaged);
}

#[test]
#[ignore = "1 ГіБ шуму: хвилина в debug"]
fn fill_is_random_and_sized() {
    struct Count {
        len: u64,
        synced: u64,
        ones: u64,
        bits: u64,
    }
    impl Device for Count {
        fn size(&self) -> Result<u64, DeviceError> {
            Ok(self.len)
        }
        fn read_at(&self, _: u64, _: &mut [u8]) -> Result<(), DeviceError> {
            unreachable!()
        }
        fn write_at(&mut self, offset: u64, data: &[u8]) -> Result<(), DeviceError> {
            assert_eq!(offset, self.len);
            self.len += data.len() as u64;
            // Останній блок — лише після sync решти.
            if self.len == container_len(MIN_GROUPS).unwrap() {
                assert_eq!(self.synced, self.len - LEN);
            }
            for word in data.as_chunks::<8>().0 {
                self.ones += u64::from(u64::from_le_bytes(*word).count_ones());
                self.bits += 64;
            }
            Ok(())
        }
        fn sync(&mut self) -> Result<(), DeviceError> {
            self.synced = self.len;
            Ok(())
        }
        fn set_len(&mut self, _: u64) -> Result<(), DeviceError> {
            unreachable!()
        }
    }
    use self::disk::LEN;
    let mut dev = Count {
        len: 0,
        synced: 0,
        ones: 0,
        bits: 0,
    };
    let mut seen = Vec::new();
    let mut os = kg_crypto::OsEntropy;
    Container::format(&mut dev, MIN_GROUPS, &mut os, &mut |n| seen.push(n)).unwrap();
    assert_eq!(dev.len, container_len(MIN_GROUPS).unwrap());
    assert_eq!((dev.synced, seen), (dev.len, vec![1]));
    let off = dev.ones.abs_diff(dev.bits / 2);
    // σ = √bits / 2 ≈ 46 тис.; 6σ.
    assert!(off < 280_000, "{off}");
    let again = Container::format(&mut dev, MIN_GROUPS, &mut os, &mut |_| {});
    assert_eq!(container_error(again), ContainerError::Geometry);
}

/// Файл, довший за k ГіБ, — лише після того, як ці k ГіБ на диску.
#[test]
fn growth_is_durable_gib_by_gib() {
    let mut disk = Disk::default();
    disk.0.lock().unwrap().now.len = 1022 * GROUP_LEN;
    let mut seen = Vec::new();
    fill(&mut disk, 1022, 1025, &mut Rng(1), &mut |n| seen.push(n)).unwrap();
    assert_eq!(seen, [1]);
    let edge = u64::from(MIN_GROUPS) * GROUP_BLOCKS as u64;
    let state = disk.0.lock().unwrap();
    let mut pending = Vec::new();
    for step in &state.log {
        match step {
            disk::Step::Sync => pending.clear(),
            disk::Step::Write(number, _) => {
                // Останній блок ГіБ — коли решта вже стійка; наступний ГіБ — коли стійкий він.
                assert!(*number != edge - 1 || pending.is_empty());
                assert!(*number < edge || pending.iter().all(|n| *n >= edge));
                pending.push(*number);
            }
        }
    }
    assert_eq!(state.log.len(), 3 * 256 + 2);
}

#[test]
fn bad_geometry() {
    let arena = arena();
    let mut rng = Rng(1);
    let mut empty = Disk::default();
    for groups in [0, 1, MIN_GROUPS + 1, u32::MAX] {
        assert_eq!(
            container_error(Container::format(&mut empty, groups, &mut rng, &mut |_| {})),
            ContainerError::Geometry
        );
    }
    let r = Container::open(empty, &SEED, lane(0), &arena, 8, Box::new(rng));
    assert_eq!(container_error(r), ContainerError::Geometry);
}

#[test]
fn places_agree_with_the_format_whatever_the_cache() {
    let arena = arena();
    for k in 0..Lane::COUNT {
        let lane = lane(k);
        let mut small = Places::new(&SEED, lane, &arena, 1).unwrap();
        let mut large = Places::new(&SEED, lane, &arena, 64).unwrap();
        let blocks = lane.blocks(MIN_GROUPS) as u32;
        let mut rng = Rng(k.into());
        for _ in 0..40 {
            let index = rng.below(blocks.into()) as u32;
            let number = small.number(index).unwrap();
            assert_eq!(large.number(index).unwrap(), number);
            assert_eq!(whose(number), (lane, index));
        }
        assert!(small.number(u32::MAX).is_err());
    }
}

#[test]
fn map_agrees_with_a_naive_one() {
    let mut rng = Rng(5);
    let (mut map, mut naive) = (FreeMap::new(1000), vec![false; 1000]);
    let mut held: Vec<Extent> = Vec::new();
    let mut tight = 0;
    for _ in 0..4000 {
        if rng.below(5) < 3 {
            let n = 1 + rng.below(60) as u32;
            let max = 1 + rng.below(4) as usize;
            match map.alloc(n, max, &mut rng) {
                Ok(extents) => {
                    assert_eq!(extents.iter().map(|e| e.len).sum::<u32>(), n);
                    assert!(extents.len() <= max);
                    for e in &extents {
                        for b in e.start..e.start + e.len {
                            assert!(!std::mem::replace(&mut naive[b as usize], true));
                        }
                    }
                    held.extend(extents);
                }
                Err(e) => {
                    let free = naive.iter().filter(|u| !**u).count();
                    let e = container_error::<()>(Err(e));
                    assert_eq!(e == ContainerError::NoSpace, free < n as usize);
                    tight += 1;
                }
            }
        } else if !held.is_empty() {
            let e = held.swap_remove(rng.below(held.len() as u64) as usize);
            map.release(e);
            (e.start..e.start + e.len).for_each(|b| naive[b as usize] = false);
        }
        let at = rng.below(1000) as u32;
        let run = naive[at as usize..].iter().take(90).take_while(|u| !**u);
        assert_eq!(map.free_after(at, 90) as usize, run.count());
    }
    assert!(tight > 50);
    // Невдале take нічого не лишає зайнятим.
    let mut map = FreeMap::new(20);
    let e = |start, len| Extent { start, len };
    assert!(map.take(&[e(0, 5), e(10, 2), e(4, 1)]).is_err());
    assert!(map.take(&[e(0, 5), e(19, 2)]).is_err());
    assert_eq!(map.free_after(0, 99), 20);
    // Довгий пробіг від випадкового місця: кожен блок буває початком.
    let mut seen = BTreeSet::new();
    for _ in 0..400 {
        let got = map.alloc(1, 1, &mut rng).unwrap();
        seen.insert(got[0].start);
        map.release(got[0]);
    }
    assert_eq!(seen.len(), 20);
}

/// Маніфест, що складається не так, — пошкодження: ні запису поза базою, ні тихого пропуску.
#[test]
fn impossible_manifest_is_damage() {
    let arena = arena();
    let damaged = ContainerError::Damaged;
    for case in 0..3 {
        let (disk, mut c, id) = fresh(7, &arena);
        for p in 0..2u32 {
            c.write_at(id, Object::Database, bytes(p), &page(1))
                .unwrap();
        }
        c.sync(id, Object::Database).unwrap();
        let (io, volume) = c.parts(id).unwrap();
        let database: Vec<u32> = pages(&volume.sb.objects[0].extents, 0, 3).collect();
        let copies: Vec<u32> = pages(&volume.sb.objects[2].extents, 0, 2).collect();
        // 0 — справжній пакет, 1 — сторінка поза базою, 2 — маніфест, новіший за суперблок.
        let home = if case == 1 { database[2] } else { database[1] };
        let mut entries = Vec::new();
        let mk = volume.mk.expose();
        io.write(mk, BlockClass::Data, &[(copies[1], &page(9))], |nonce| {
            entries.push(kg_crypto::DwEntry { home, nonce })
        })
        .unwrap();
        let seq = volume.sb.seq + u64::from(case == 2);
        let mut payload = [0; PAGE];
        kg_crypto::DwManifest { seq, entries }
            .encode(&mut payload)
            .unwrap();
        io.write(mk, BlockClass::Data, &[(copies[0], &payload)], |_| {})
            .unwrap();
        drop(c);
        let mut c = open(&disk, 7, &arena);
        let writes = disk.writes();
        let opened = c.open_volume(&super::tests::mk(1), &mut [0; KEYRING_BODY_LEN]);
        if case == 0 {
            let id = opened.unwrap();
            assert_eq!(read(&mut c, id, Object::Database, 1), page(9));
        } else {
            assert_eq!(container_error(opened), damaged);
            assert_eq!(disk.writes(), writes);
        }
    }
}

/// Копії подвійного запису не переживають ні скорочення бази, ні очищення журналу.
#[test]
fn copies_go_with_what_they_copied() {
    let arena = arena();
    let (disk, mut c, id) = fresh(7, &arena);
    let left = |disk: &Disk| readable(&disk.image(), 7, &mk(1), &arena).len();
    for round in 0..2 {
        for p in 0..5u32 {
            c.write_at(id, Object::Database, bytes(p), &page(round))
                .unwrap();
        }
        c.sync(id, Object::Database).unwrap();
    }
    assert_eq!(left(&disk), 5 + 5 + 1);
    c.truncate(id, Object::Database, bytes(2)).unwrap();
    assert_eq!(left(&disk), 2);
    c.write_at(id, Object::Wal, 0, &page(7)).unwrap();
    c.write_at(id, Object::Database, 0, &page(8)).unwrap();
    c.sync(id, Object::Database).unwrap();
    c.truncate(id, Object::Wal, 0).unwrap();
    assert_eq!(left(&disk), 2);
}

/// Рядок «видаляється» (він у журналі) стійкий раніше, ніж шум замість його блоків.
#[test]
fn free_settles_the_journal_first() {
    let arena = arena();
    let (disk, mut c, id) = fresh(7, &arena);
    let media = c.alloc(3, 3).unwrap();
    c.write_pages(id, &media, 0, &[page(1); 3]).unwrap();
    c.write_at(id, Object::Wal, 0, &page(5)).unwrap();
    let from = disk.0.lock().unwrap().log.len();
    c.free(&media).unwrap();
    let wal = c.volume(id).unwrap().sb.objects[1].extents[0].start;
    let wal = c.io.places.number(wal).unwrap();
    let state = disk.0.lock().unwrap();
    let mut steps = state.log[from..].iter();
    assert!(matches!(steps.next(), Some(disk::Step::Write(n, _)) if *n == wal));
    assert!(matches!(steps.next(), Some(disk::Step::Sync)));
    assert_eq!(steps.count(), 3 + 1);
}

/// Доки рядок не видалено, його блоки не дістаються нікому.
#[test]
fn erased_blocks_wait_for_their_row() {
    let arena = arena();
    let (_, mut c, id) = fresh(7, &arena);
    let media = c.alloc(3, 3).unwrap();
    c.write_pages(id, &media, 0, &[page(1); 3]).unwrap();
    c.erase(&media).unwrap();
    assert!(pages(&media, 0, u32::MAX).all(|i| c.map.is_used(i)));
    c.release(&media).unwrap();
    assert!(!pages(&media, 0, u32::MAX).any(|i| c.map.is_used(i)));
}

/// Після нечистого закриття ділянка копій затирається, хоч жодна й не відкрилась: обірвану
/// ключ розшифрував би без перевірки тегу.
#[test]
fn torn_copies_are_wiped_after_an_unclean_close() {
    let arena = arena();
    for unclean in [false, true] {
        let (disk, mut c, id) = fresh(7, &arena);
        if unclean {
            c.write_at(id, Object::Wal, 0, &page(1)).unwrap();
            c.sync(id, Object::Wal).unwrap();
        }
        let copies = c.volume(id).unwrap().sb.objects[2].extents.clone();
        let copies: Vec<u64> = pages(&copies, 0, u32::MAX)
            .map(|i| c.io.places.number(i).unwrap())
            .collect();
        drop(c);
        let before = disk.image();
        again(&disk, 7, &arena);
        let after = disk.image();
        for n in copies {
            assert_eq!(before.block(n) != after.block(n), unclean);
        }
    }
}
