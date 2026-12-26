//! Міграції схеми: номер версії — `PRAGMA user_version`, кожен крок — у своїй транзакції
//! (ARCHITECTURE.md §1.5). Список лише дописується: злитий крок не змінюється ніколи, бо бази
//! користувачів уже пройшли його — це стереже тест `frozen_migrations`. Новий крок — і нова
//! `schema.sql` для порожніх баз.

use rusqlite::Connection;

use crate::error::StoreError;

/// Крок міграції: SQL, що переводить схему з версії `n` на `n + 1`.
#[derive(Clone, Copy, Debug)]
pub struct Migration {
    /// SQL кроку; лише сталий текст із коду, без значень користувача.
    pub sql: &'static str,
}

/// Міграції бази ядра; крок `n` переводить на версію `n + 1`.
pub(crate) const MIGRATIONS: &[Migration] = &[
    // 1 — простори імен (PR 5b).
    Migration {
        sql: crate::ns::MIGRATION_1,
    },
    // 2 — медіа в контейнері (PR 6c).
    Migration {
        sql: crate::media::MIGRATION_2,
    },
    // 3 — чати Telegram (PR B фази 2).
    Migration {
        sql: crate::chats::MIGRATION_3,
    },
    // 4 — файли повідомлень (PR C фази 2).
    Migration {
        sql: crate::chats::MIGRATION_4,
    },
    // 5 — секретні чати, кільце їхніх ключів і вхідна скринька (PR D фази 2).
    Migration {
        sql: crate::chats::MIGRATION_5,
    },
    // 6 — альбоми й строк одноразового (медіа, фаза 3).
    Migration {
        sql: crate::chats::MIGRATION_6,
    },
    // 7 — вимкнені чати (Безпека-2 фази 3).
    Migration {
        sql: crate::chats::MIGRATION_7,
    },
    // 8 — теми, папки, чернетки, оформлення й пересилання (фаза 3, потік «чати»).
    Migration {
        sql: crate::chats::MIGRATION_8,
    },
    // 9 — реакції, опитування, звання (фаза 3, потік «чати»).
    Migration {
        sql: crate::chats::MIGRATION_9,
    },
    // 10 — файли секретних чатів (медіа, фаза 3).
    Migration {
        sql: crate::chats::MIGRATION_10,
    },
    // 11 — обкладинка відео в черзі (медіа, фаза 3).
    Migration {
        sql: crate::chats::MIGRATION_11,
    },
    // 12 — дрібні файли в базі (кеш, фаза 4).
    Migration {
        sql: crate::chats::MIGRATION_12,
    },
    // 13 — місця в чатах (фаза 4, «Після пароля»).
    Migration {
        sql: crate::chats::MIGRATION_13,
    },
    // 14 — аватари (кеш, фаза 4).
    Migration {
        sql: crate::chats::MIGRATION_14,
    },
    // 15 — згадки, реакції й вигляд чату (фаза 5, «Вигляд і рух»).
    Migration {
        sql: crate::chats::MIGRATION_15,
    },
    // 16 — стікери, GIF і власні емодзі (фаза 5, «Стікери й вкладення»).
    Migration {
        sql: crate::chats::MIGRATION_16,
    },
    // 17 — дії над чатами (фаза 5).
    Migration {
        sql: crate::chats::MIGRATION_17,
    },
    // 18 — файли на потім у черзі надсилання й музика чату (фаза 5, «Медіа»).
    Migration {
        sql: crate::chats::MIGRATION_18,
    },
    // 19 — кнопки ботів, картки посилань, коментарі, «Збережене» (фаза 5, «Боти й посилання»).
    Migration {
        sql: crate::chats::MIGRATION_19,
    },
];

/// Схема останньої версії: те саме, що дають усі кроки [`MIGRATIONS`] порожній базі. Згенеровано, руками
/// не правити; звіряє й пише її тест `ready_schema_is_what_the_steps_give`.
const READY: &str = include_str!("schema.sql");

/// Доводить базу ядра до останньої версії; порожню — одразу готовою схемою. Кроками вона
/// створювалась би тим довше, чим їх більше: після кожного `ALTER TABLE` SQLite перечитує всю
/// схему, а `cipher_memory_security` замикає пам'ять на кожному виділенні (`AUDIT.md` P261).
pub(crate) fn prepare(conn: &mut Connection) -> Result<(), StoreError> {
    let current: u32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if current != 0 {
        return migrate(conn, MIGRATIONS);
    }
    let last = u32::try_from(MIGRATIONS.len()).map_err(|_| StoreError::Other)?;
    advance(conn, READY, last)
}

/// Доводить схему до `list.len()`.
pub(crate) fn migrate(conn: &mut Connection, list: &[Migration]) -> Result<(), StoreError> {
    let current: u32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    let current = usize::try_from(current).map_err(|_| StoreError::NewerSchema)?;
    if current > list.len() {
        return Err(StoreError::NewerSchema);
    }
    for (index, m) in list.iter().enumerate().skip(current) {
        let step = index
            .checked_add(1)
            .and_then(|s| u32::try_from(s).ok())
            .ok_or(StoreError::Other)?;
        advance(conn, m.sql, step)?;
    }
    Ok(())
}

/// Схема й номер версії — однією транзакцією: збій лишає попередню версію цілою.
fn advance(conn: &mut Connection, sql: &str, version: u32) -> Result<(), StoreError> {
    let fail = |_| StoreError::Migration { step: version };
    let tx = conn.transaction().map_err(fail)?;
    tx.execute_batch(sql).map_err(fail)?;
    tx.pragma_update(None, "user_version", version)
        .map_err(fail)?;
    tx.commit().map_err(fail)
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests {
    use sha2::{Digest, Sha256};

    use super::*;

    /// SHA-256 тексту кожного злитого кроку. Новий крок — новий рядок тут; змінений текст
    /// старого кроку — провал.
    const FROZEN: &[&str] = &[
        // 1 — простори імен, PR 5b.
        "28702a9513068e268f433fc9f33c28fa860c354bb663f3a8e33c1940b35fe464",
        "6553ee831b988cc103b5321b71332d66295ede26d5e338c88294edd5986054b7",
        // 3 — чати Telegram, PR B фази 2.
        "7f723e198290f9dbffdd2023fcf811c7ab33ecb2792e520316b54242e7d2ae65",
        // 4 — файли повідомлень, PR C фази 2.
        "99c44ad6ba05bb8052a4639313577084399a4b4f7f865262cff02c37a757ca5e",
        // 5 — секретні чати, PR D фази 2.
        "aea1ef988933c7695d0d5afe4a96166990673a249554baccb114817e63e2e901",
        "89565c0728682851e88808d3be82f96991d6c4d2fcbc767309e069245420990b",
        // 7 — вимкнені чати, Безпека-2 фази 3.
        "4e825337edaf319449c850f1b650fc5f33ea74218fe986b05e75a7498f8e58c3",
        "7d299747f57b388c7d13312875f6235ea36eafed5023e5857910c024e4d33929",
        // 9 — реакції, опитування, звання, PR «Чати-2» фази 3.
        "db46287db99b38a2126401cfa397f8324112bf5f8ee2e3739c4ce05c4e8a116b",
        // 10 — файли секретних чатів, «Медіа-3» фази 3.
        "4a90985767b465cdde7b9914988895d135d1809de76efa96b28f6a1f71cd5da5",
        // 11 — обкладинка відео в черзі, «Медіа-4» фази 3.
        "f4232c0832ed677c99fb3ddd22077d852f6d6916b7e0fa02829e443de1b5ea54",
        // 12 — дрібні файли в базі, «Швидкі картинки» фази 4.
        "f00195045a2123c8a76215b7607d17b861a38449ff29af99e55f407c3b86f0d4",
        // 13 — місця в чатах, «Після пароля» фази 4.
        "0d172b749c9349170ba6d2996df69324b7b3e39adbef13780d421dfac816b680",
        // 14 — аватари, «Сховище й аватари» фази 4.
        "f88b9499a787337b2bf70f18961cd01288b07fbc81bb3732d1a8942307c8b86b",
        // 15 — згадки, реакції й вигляд чату, «Вигляд і рух» фази 5.
        "44c30619c50537d9cfd3ade3f072c43cf89bd718ad3bdb286a656dc1be47de46",
        // 16 — стікери, GIF і власні емодзі, «Стікери й вкладення» фази 5.
        "1581da896d3bbcfeca1a3f34398fdb7fedddfe663d23b4d26244393233563fb0",
        // 17 — дії над чатами, «Дії» фази 5.
        "7da66f2471660cce66ca28d1a32e8674ac2da2413f4522765715edde1f44b777",
        // 18 — файли на потім у черзі й музика чату, «Медіа» фази 5.
        "ecb570d1a9a3b55c4f2072f271230adcbaf8c22659fcd7237df787d955f6bd3d",
        // 19 — кнопки, картки, коментарі й «Збережене», «Боти й посилання» фази 5.
        "eab66436c5f12b8007a70d874096b7e7827e1344add9d46c13255beb985de16f",
    ];

    #[test]
    fn frozen_migrations() {
        let hashes: Vec<String> = MIGRATIONS
            .iter()
            .map(|m| {
                Sha256::digest(m.sql.as_bytes())
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect()
            })
            .collect();
        assert_eq!(hashes, FROZEN);
    }

    /// Усе, що є в схемі, у порядку створення. Рядків у таблицях кроки не лишають — інакше готова
    /// схема їх загубила б.
    fn schema(c: &Connection) -> Vec<(String, String, String, Option<String>)> {
        let mut all = c
            .prepare("SELECT type, name, tbl_name, sql FROM sqlite_schema ORDER BY rowid")
            .unwrap();
        let all: Vec<(String, String, String, Option<String>)> = all
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        for (_, name, ..) in all.iter().filter(|(kind, ..)| kind == "table") {
            let rows: i64 = c
                .query_row(&format!("SELECT count(*) FROM \"{name}\""), [], |r| {
                    r.get(0)
                })
                .unwrap();
            assert_eq!(rows, 0, "{name}");
        }
        all
    }

    /// Порожня база дістає схему одразу, а наявна — кроками; різниці бути не може. Додав крок —
    /// `KG_WRITE_SCHEMA=1 cargo test -p kg-store ready_schema` перепише файл.
    #[test]
    fn ready_schema_is_what_the_steps_give() {
        let mut stepped = memory();
        migrate(&mut stepped, MIGRATIONS).unwrap();
        let expected = schema(&stepped);
        let text: String = expected
            .iter()
            .filter(|(_, name, ..)| !name.starts_with("sqlite_"))
            .filter_map(|(.., sql)| sql.as_ref())
            .map(|sql| format!("{sql};\n"))
            .collect();
        if std::env::var_os("KG_WRITE_SCHEMA").is_some() {
            std::fs::write(
                concat!(env!("CARGO_MANIFEST_DIR"), "/src/schema.sql"),
                &text,
            )
            .unwrap();
            // `READY` тут іще старий: нову побачить наступна збірка.
            return;
        }
        // Без `assert_eq`: схема — сотні рядків, і в повідомленні вони ховали б причину.
        assert!(
            text == READY,
            "schema.sql is old: KG_WRITE_SCHEMA=1 rewrites it"
        );

        let mut ready = memory();
        prepare(&mut ready).unwrap();
        let mut found = schema(&ready);
        let mut expected = expected;
        // Внутрішні індекси SQLite заводить сама, і місце в переліку в них може бути інше.
        found.sort();
        expected.sort();
        assert_eq!(found, expected);
        assert_eq!(version(&ready), version(&stepped));
        // Удруге — нічого не робить.
        prepare(&mut ready).unwrap();
        assert_eq!(version(&ready), version(&stepped));
    }

    const STEPS: &[Migration] = &[
        Migration {
            sql: "CREATE TABLE a (x INTEGER)",
        },
        Migration {
            sql: "CREATE TABLE b (y INTEGER)",
        },
        Migration {
            sql: "ALTER TABLE a ADD COLUMN z INTEGER",
        },
    ];

    /// Перше з'єднання процесу — лише з `check_build` (`AUDIT.md` W23).
    fn memory() -> Connection {
        crate::check_build().unwrap();
        Connection::open_in_memory().unwrap()
    }

    fn version(c: &Connection) -> u32 {
        c.query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn migrates_from_every_version() {
        for start in 0..=STEPS.len() {
            let mut c = memory();
            migrate(&mut c, &STEPS[..start]).unwrap();
            assert_eq!(version(&c), u32::try_from(start).unwrap());
            migrate(&mut c, STEPS).unwrap();
            assert_eq!(version(&c), 3);
            c.execute("INSERT INTO a (x, z) VALUES (1, 2)", []).unwrap();
        }
    }

    #[test]
    fn failed_step_rolls_back() {
        let mut c = memory();
        let broken = [
            STEPS[0],
            Migration {
                sql: "CREATE TABLE c (q INTEGER); CREATE TABLE a (dup INTEGER)",
            },
        ];
        assert_eq!(
            migrate(&mut c, &broken),
            Err(StoreError::Migration { step: 2 })
        );
        assert_eq!(version(&c), 1);
        let c_exists: i64 = c
            .query_row(
                "SELECT count(*) FROM sqlite_schema WHERE name = 'c'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(c_exists, 0);
    }

    #[test]
    fn newer_schema_is_refused() {
        let mut c = memory();
        migrate(&mut c, STEPS).unwrap();
        assert_eq!(migrate(&mut c, &STEPS[..2]), Err(StoreError::NewerSchema));
    }
}
