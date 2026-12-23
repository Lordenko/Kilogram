//! Простори імен у справжній базі: міграція, операції, ізоляція, стирання, канарки.

use kg_crypto::{KEYRING_BODY_LEN, KeyKind, KeyringBody, Namespace, OsEntropy};
use rusqlite::{Connection, params};

use super::*;
use crate::db::tests::configure;
use crate::db::tests::{Dir, arena, canary, contains, file_has, key};
use crate::migrate::MIGRATIONS;

fn plugin(id: u32) -> Namespace {
    Namespace::new(KeyKind::PLUGIN, id).unwrap()
}

/// Тіло keyring із ключами просторів, кожен — 32 однакові байти.
fn ring(entries: &[(Namespace, u8)]) -> Box<[u8; KEYRING_BODY_LEN]> {
    let mut buf = Box::new([0u8; KEYRING_BODY_LEN]);
    let mut keys = KeyringBody::init_empty(&mut buf);
    for (ns, byte) in entries {
        keys.insert(ns.kind(), ns.id(), &[*byte; 32]).unwrap();
    }
    buf
}

#[test]
fn migration_one_creates_the_table_and_its_checks_hold() {
    let dir = Dir::new("ns-migrate");
    let arena = arena();
    let db = Database::create(&dir.db(), &key(&arena, 1), &arena).unwrap();
    let version: u32 = db
        .conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version as usize, crate::migrate::MIGRATIONS.len());
    // CHECK з `length()` працює і з `trusted_schema = OFF` та `DEFENSIVE`.
    let short = db.conn.execute(
        "INSERT INTO ns_kv VALUES (6, 1, ?1, x'00')",
        params![vec![0u8; 31]],
    );
    assert!(short.is_err());
    let kind_zero = db.conn.execute(
        "INSERT INTO ns_kv VALUES (0, 1, ?1, x'00')",
        params![vec![0u8; 32]],
    );
    assert!(kind_zero.is_err());
    let text_tag = db
        .conn
        .execute("INSERT INTO ns_kv VALUES (6, 1, 'aaaa', x'00')", []);
    assert!(text_tag.is_err(), "STRICT");
    for (len, ok) in [(104, false), (105, true), (67_625, true), (67_626, false)] {
        let row = db.conn.execute(
            "INSERT INTO ns_kv VALUES (6, ?1, ?2, ?3)",
            params![i64::try_from(len).unwrap(), vec![0u8; 32], vec![0u8; len]],
        );
        assert_eq!(row.is_ok(), ok, "sealed of {len} B");
    }
    db.close_for_lock().unwrap();
    // Повторне відкриття: міграція не повторюється.
    Database::open(&dir.db(), &key(&arena, 1), &arena)
        .unwrap()
        .close_for_lock()
        .unwrap();
}

#[test]
fn get_put_delete_entries_usage() {
    let dir = Dir::new("ns-ops");
    let arena = arena();
    let db = Database::create(&dir.db(), &key(&arena, 1), &arena).unwrap();
    let mut ring = ring(&[(plugin(1), 7)]);
    let keys = KeyringBody::parse(&mut ring).unwrap();
    assert_eq!(
        db.namespace(plugin(2), &keys).map(|_| ()),
        Err(StoreError::NoNamespaceKey)
    );
    let store = db.namespace(plugin(1), &keys).unwrap();
    assert!(store.get(b"a").unwrap().is_none());
    store.put(b"b", b"two", &mut OsEntropy).unwrap();
    store.put(b"a", b"one", &mut OsEntropy).unwrap();
    store.put(b"", b"", &mut OsEntropy).unwrap();
    assert_eq!(store.get(b"a").unwrap().unwrap().value(), b"one");
    store.put(b"a", b"uno", &mut OsEntropy).unwrap();
    assert_eq!(store.get(b"a").unwrap().unwrap().value(), b"uno");
    let names: Vec<Vec<u8>> = store
        .entries()
        .unwrap()
        .iter()
        .map(|e| e.name().to_vec())
        .collect();
    assert_eq!(names, [b"".to_vec(), b"a".to_vec(), b"b".to_vec()]);
    let usage = store.usage().unwrap();
    assert_eq!(usage.rows, 3);
    assert_eq!(
        usage.bytes,
        3 * 105,
        "every small value is padded to the same 105 B"
    );
    assert!(store.delete(b"a").unwrap());
    assert!(!store.delete(b"a").unwrap());
    assert!(store.get(b"a").unwrap().is_none());
    assert_eq!(
        store.put(b"x", &vec![0; 65_537], &mut OsEntropy),
        Err(StoreError::Crypto(CryptoError::TooLarge))
    );
    db.close_for_lock().unwrap();
}

#[test]
fn namespaces_are_isolated_and_rows_do_not_move() {
    let dir = Dir::new("ns-isolate");
    let arena = arena();
    let db = Database::create(&dir.db(), &key(&arena, 1), &arena).unwrap();
    let mut ring1 = ring(&[(plugin(1), 7), (plugin(2), 7)]);
    let keys = KeyringBody::parse(&mut ring1).unwrap();
    // Той самий ключ у двох просторах — як після бага: значення все одно не перетікають.
    db.namespace(plugin(1), &keys)
        .unwrap()
        .put(b"n", b"one", &mut OsEntropy)
        .unwrap();
    assert!(
        db.namespace(plugin(2), &keys)
            .unwrap()
            .get(b"n")
            .unwrap()
            .is_none()
    );
    assert!(
        db.namespace(plugin(2), &keys)
            .unwrap()
            .entries()
            .unwrap()
            .is_empty()
    );
    // Рядок, перенесений у чужий простір чи під чуже ім'я, не відкривається.
    db.namespace(plugin(1), &keys)
        .unwrap()
        .put(b"m", b"two", &mut OsEntropy)
        .unwrap();
    db.conn
        .execute(
            "UPDATE ns_kv SET id = 2 WHERE id = 1 AND sealed = \
             (SELECT sealed FROM ns_kv WHERE id = 1 LIMIT 1)",
            [],
        )
        .unwrap();
    assert_eq!(
        db.namespace(plugin(2), &keys)
            .unwrap()
            .entries()
            .map(|_| ()),
        Err(StoreError::Crypto(CryptoError::Unauthentic))
    );
    db.conn
        .execute("DELETE FROM ns_kv WHERE id = 2", [])
        .unwrap();
    for (name, value) in [(b"n", b"one"), (b"m", b"two")] {
        db.namespace(plugin(1), &keys)
            .unwrap()
            .put(name, value, &mut OsEntropy)
            .unwrap();
    }
    db.conn
        .execute(
            "UPDATE ns_kv SET sealed = (SELECT sealed FROM ns_kv ORDER BY name_tag LIMIT 1) \
             WHERE name_tag = (SELECT name_tag FROM ns_kv ORDER BY name_tag DESC LIMIT 1)",
            [],
        )
        .unwrap();
    let store = db.namespace(plugin(1), &keys).unwrap();
    let n = store.get(b"n").map(|v| v.map(|v| v.value().to_vec()));
    let m = store.get(b"m").map(|v| v.map(|v| v.value().to_vec()));
    assert!(
        [n, m].contains(&Err(StoreError::Crypto(CryptoError::Unauthentic))),
        "the swapped row is refused"
    );
    let mut ring2 = ring(&[(plugin(1), 8)]);
    let other = KeyringBody::parse(&mut ring2).unwrap();
    assert_eq!(
        db.namespace(plugin(1), &other)
            .unwrap()
            .entries()
            .map(|_| ()),
        Err(StoreError::Crypto(CryptoError::Unauthentic))
    );
    db.close_for_lock().unwrap();
}

#[test]
fn a_long_value_comes_back_whole_and_leaves_nothing_behind() {
    let dir = Dir::new("ns-long");
    let arena = arena();
    let db = Database::create(&dir.db(), &key(&arena, 1), &arena).unwrap();
    let mut ring = ring(&[(plugin(1), 7)]);
    let keys = KeyringBody::parse(&mut ring).unwrap();
    let store = db.namespace(plugin(1), &keys).unwrap();
    assert_eq!(store.get_long(b"d").unwrap(), b"");
    // Рядків — на один більше, ніж шматків: у ньому їхнє число.
    for (len, rows) in [
        (3 * NS_MAX_VALUE_LEN + 1, 5),
        (2 * NS_MAX_VALUE_LEN, 3),
        (NS_MAX_VALUE_LEN + 1, 3),
        (1, 2),
        (0, 0),
    ] {
        let value: Vec<u8> = (0..=250).cycle().take(len).collect();
        store.put_long(b"d", &value, &mut OsEntropy).unwrap();
        assert!(store.get_long(b"d").unwrap() == value, "{len}");
        assert_eq!(store.usage().unwrap().rows, rows, "{len}");
    }
    // Без шматка — помилка, а не коротше значення.
    let value = vec![1; NS_MAX_VALUE_LEN + 1];
    store.put_long(b"d", &value, &mut OsEntropy).unwrap();
    assert!(store.delete(&piece_name(b"d", 1)).unwrap());
    assert!(store.get_long(b"d").is_err());
    // Лічильник зіпсовано: не прочитати, але замінити й стерти без слідів — можна.
    for value in [&b"new"[..], b""] {
        store.put_long(b"d", &[1; 3], &mut OsEntropy).unwrap();
        store.put(b"d", b"what", &mut OsEntropy).unwrap();
        assert!(store.get_long(b"d").is_err());
        store.put_long(b"d", value, &mut OsEntropy).unwrap();
        assert_eq!(store.get_long(b"d").unwrap(), value);
        assert_eq!(
            store.usage().unwrap().rows,
            2 * u64::from(!value.is_empty())
        );
    }
    db.close_for_lock().unwrap();
}

#[test]
fn erase_and_orphans() {
    let dir = Dir::new("ns-erase");
    let arena = arena();
    let db = Database::create(&dir.db(), &key(&arena, 1), &arena).unwrap();
    let prefs = Namespace::new(KeyKind::PREFS, 0).unwrap();
    let mut ring = ring(&[(plugin(1), 1), (plugin(2), 2), (plugin(3), 3), (prefs, 9)]);
    let keys = KeyringBody::parse(&mut ring).unwrap();
    for id in [3, 1, 2] {
        db.namespace(plugin(id), &keys)
            .unwrap()
            .put(b"n", b"v", &mut OsEntropy)
            .unwrap();
    }
    db.namespace(prefs, &keys)
        .unwrap()
        .put(b"n", b"v", &mut OsEntropy)
        .unwrap();
    assert_eq!(db.namespace_ids(KeyKind::PLUGIN).unwrap(), [1, 2, 3]);
    assert_eq!(db.erase_namespace(plugin(2)).unwrap(), 1);
    assert_eq!(db.erase_namespace(plugin(2)).unwrap(), 0);
    assert_eq!(db.namespace_ids(KeyKind::PLUGIN).unwrap(), [1, 3]);
    assert_eq!(db.namespace_ids(KeyKind::PREFS).unwrap(), [0]);
    assert_eq!(
        db.namespace(plugin(1), &keys)
            .unwrap()
            .get(b"n")
            .unwrap()
            .unwrap()
            .value(),
        b"v"
    );
    db.close_for_lock().unwrap();
}

/// Ні імені, ні значення у файлі бази, і навіть у сторінках, розшифрованих `K_db`.
#[test]
fn names_and_values_are_not_visible_with_the_database_key() {
    let dir = Dir::new("ns-canary");
    let arena = arena();
    let name = canary("ns-name");
    let value = canary("ns-value");
    let db = Database::create(&dir.db(), &key(&arena, 0x3c), &arena).unwrap();
    let mut ring = ring(&[(plugin(1), 7)]);
    let keys = KeyringBody::parse(&mut ring).unwrap();
    db.namespace(plugin(1), &keys)
        .unwrap()
        .put(name.as_bytes(), value.as_bytes(), &mut OsEntropy)
        .unwrap();
    let blobs: Vec<u8> = {
        let mut s = db
            .conn
            .prepare("SELECT name_tag, sealed FROM ns_kv")
            .unwrap();
        let rows = s
            .query_map([], |r| {
                Ok([r.get::<_, Vec<u8>>(0)?, r.get::<_, Vec<u8>>(1)?].concat())
            })
            .unwrap();
        rows.flat_map(Result::unwrap).collect()
    };
    for needle in [&name, &value] {
        assert!(!contains(&blobs, needle.as_bytes()));
        assert!(!file_has(&dir.db(), needle));
        assert!(!file_has(&dir.side("-wal"), needle));
    }
    db.close_for_lock().unwrap();
}

/// `secure_delete` стирає видалені рядки `WITHOUT ROWID`, і з деревом у кілька рівнів, де записи
/// лежать і у внутрішніх вузлах. База без ключа — щоб байти було видно у файлі; контроль — з
/// `secure_delete = OFF`.
#[test]
fn erased_rows_are_wiped_from_the_file() {
    for secure in [true, false] {
        let dir = Dir::new(if secure { "ns-sdel-on" } else { "ns-sdel-off" });
        let secret = canary("ns-sdel");
        let c = Connection::open(dir.db()).unwrap();
        c.query_row("PRAGMA locking_mode = EXCLUSIVE", [], |r| {
            r.get::<_, String>(0)
        })
        .unwrap();
        configure(&c).unwrap();
        if !secure {
            c.execute_batch("PRAGMA secure_delete = OFF").unwrap();
        }
        c.execute_batch(MIGRATIONS[0].sql).unwrap();
        for id in [1u32, 2] {
            for i in 0..1500u32 {
                let mut tag = [0u8; 32];
                tag[..4].copy_from_slice(&i.to_be_bytes());
                let sealed = format!("{secret}-{id}-{i}-{}", "x".repeat(200));
                c.execute(
                    "INSERT INTO ns_kv VALUES (6, ?1, ?2, ?3)",
                    params![id, tag.as_slice(), sealed.as_bytes()],
                )
                .unwrap();
            }
        }
        // Блоби на 8–64 КіБ лягають у сторінки переповнення; канарка — посередині.
        for (id, size) in [
            (1u32, 8usize * 1024),
            (1, 40 * 1024),
            (1, 67_000),
            (2, 30 * 1024),
        ] {
            let mut tag = [0xffu8; 32];
            tag[..8].copy_from_slice(&size.to_be_bytes());
            let pad = "y".repeat(size / 2);
            let sealed = format!("{pad}{secret}-big{id}-{pad}");
            let sealed = &sealed.as_bytes()[..size.min(sealed.len())];
            c.execute(
                "INSERT INTO ns_kv VALUES (6, ?1, ?2, ?3)",
                params![id, tag.as_slice(), sealed],
            )
            .unwrap();
        }
        c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
            .unwrap();
        let big_erased = format!("{secret}-big1-");
        assert!(file_has(&dir.db(), &big_erased), "control: overflow pages");
        let erased = format!("{secret}-1-");
        let kept = format!("{secret}-2-");
        assert!(file_has(&dir.db(), &erased), "control: plaintext db");
        c.execute(ERASE, params![6, 1]).unwrap();
        c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
            .unwrap();
        c.close().unwrap();
        assert!(file_has(&dir.db(), &kept));
        assert!(file_has(&dir.db(), &format!("{secret}-big2-")));
        assert_eq!(file_has(&dir.db(), &big_erased), !secure, "overflow pages");
        assert_eq!(
            file_has(&dir.db(), &erased),
            !secure,
            "secure_delete={secure}"
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn value_canary_leaves_memory_after_lock() {
    const MASK: u8 = 0x3c;
    let dir = Dir::new("ns-memory");
    let arena = arena();
    let masked: Vec<u8> = {
        let secret = canary("ns-mem");
        let db = Database::create(&dir.db(), &key(&arena, 0x42), &arena).unwrap();
        let mut ring = ring(&[(plugin(1), 7)]);
        let keys = KeyringBody::parse(&mut ring).unwrap();
        let store = db.namespace(plugin(1), &keys).unwrap();
        store
            .put(b"name", secret.as_bytes(), &mut OsEntropy)
            .unwrap();
        assert_eq!(
            store.get(b"name").unwrap().unwrap().value(),
            secret.as_bytes()
        );
        assert_eq!(store.entries().unwrap().len(), 1);
        db.close_for_lock().unwrap();
        secret.bytes().map(|b| b ^ MASK).collect()
    };
    let hits = crate::db::tests::memory_hits(&masked, MASK);
    assert!(hits.is_empty(), "canary still in memory: {hits:#?}");
}
