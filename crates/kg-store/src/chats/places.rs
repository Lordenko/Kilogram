//! Де людина спинилась у чатах і який із них був на екрані (F446, F447).
//!
//! Пишеться один раз — перед закриттям бази: запис на кожен рух видав би за двома знімками диска,
//! що людина щось читала (інваріант 18). Секретних чатів тут немає ніколи (інваріант 16).

use super::{Chats, OptionalExtension, Room, StoreError, params, peer_flags, secret_id};
use crate::Database;
use rusqlite::Connection;

/// Стільки розмов пам'ятаємо.
pub const PLACES_MAX: usize = 200;

/// Міграція 12. `id` = 0 — кінець розмови: такий рядок є лише в тієї, що була на екрані. Рядок
/// зникає з чатом — тригером: видаляють його в багатьох місцях, і забути одне не можна. З темою —
/// ні: після довгої перерви список тем забувають цілком і читають наново, а самі теми є.
pub(crate) const MIGRATION_12: &str = "\
CREATE TABLE tg_place (
    space INTEGER NOT NULL,
    chat INTEGER NOT NULL,
    topic INTEGER NOT NULL,
    id INTEGER NOT NULL CHECK (id >= 0),
    shift INTEGER NOT NULL,
    rank INTEGER NOT NULL,
    open INTEGER NOT NULL CHECK (open IN (0, 1)),
    PRIMARY KEY (space, chat, topic)
) STRICT, WITHOUT ROWID;
CREATE TRIGGER tg_place_chat AFTER DELETE ON tg_dialog BEGIN
    DELETE FROM tg_place WHERE space = OLD.space AND chat = OLD.chat;
END;";

/// Де людина спинилась у розмові.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Place {
    /// Де саме.
    pub room: Room,
    /// Перше видиме повідомлення.
    pub id: i32,
    /// Наскільки верх екрана нижчий за верх цього повідомлення.
    pub shift: i32,
}

/// Місця акаунта.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Places {
    /// Прогорнуті розмови, від найсвіжішої. Решта — на кінці.
    pub all: Vec<Place>,
    /// Розмова, що була на екрані; `None` — список чатів або секретний чат.
    pub open: Option<Room>,
}

impl Chats<'_> {
    /// Місця, записані востаннє.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn places(&self) -> Result<Places, StoreError> {
        let mut s = self.conn.prepare_cached(
            "SELECT chat, topic, id, shift, open FROM tg_place WHERE space = ?1 ORDER BY rank",
        )?;
        let mut rows = s.query([self.space])?;
        let mut places = Places::default();
        while let Some(r) = rows.next()? {
            let room = Room {
                chat: r.get(0)?,
                topic: r.get(1)?,
            };
            if r.get(4)? {
                places.open = Some(room);
            }
            let id = r.get(2)?;
            if id != 0 {
                let shift = r.get(3)?;
                places.all.push(Place { room, id, shift });
            }
        }
        Ok(places)
    }
}

impl Database {
    /// Записує місця акаунтів (за простором) замість попередніх. Розмов, яких уже немає, і секретних
    /// чатів не пише. Коміт — один на всіх: на нього чекає блокування.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn set_places(&mut self, all: &[(u32, Places)]) -> Result<(), StoreError> {
        put(&mut self.conn, all)
    }
}

pub(super) fn put(conn: &mut Connection, all: &[(u32, Places)]) -> Result<(), StoreError> {
    let tx = conn.transaction()?;
    for (space, new) in all {
        write(&tx, (*space).into(), new)?;
    }
    tx.commit()?;
    Ok(())
}

fn write(tx: &Connection, space: i64, new: &Places) -> Result<(), StoreError> {
    tx.prepare_cached("DELETE FROM tg_place WHERE space = ?1")?
        .execute([space])?;
    let end = |room| Place {
        room,
        id: 0,
        shift: 0,
    };
    let known = |room: &Room| new.all.iter().any(|place| place.room == *room);
    let open = new.open.filter(|room| !known(room)).map(end);
    let all = new.all.iter().copied().take(PLACES_MAX);
    // Доки список тем групи не прочитано, про тему без рядка невідомо нічого.
    let mut there = tx.prepare_cached(
        "SELECT 1 FROM tg_dialog WHERE space = ?1 AND chat = ?2 AND (?3 = 0
             OR EXISTS (SELECT 1 FROM tg_topic WHERE space = ?1 AND chat = ?2 AND id = ?3)
             OR topics = 0 AND EXISTS
                 (SELECT 1 FROM tg_peer WHERE space = ?1 AND id = ?2 AND flags & ?4 <> 0))",
    )?;
    let mut put = tx.prepare_cached(
        "INSERT OR IGNORE INTO tg_place (space, chat, topic, id, shift, rank, open)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?;
    for (rank, Place { room, id, shift }) in (0_u32..).zip(open.into_iter().chain(all)) {
        let Room { chat, topic } = room;
        let place = params![space, chat, topic, peer_flags::FORUM];
        let exists = there.query_row(place, |_| Ok(())).optional()?.is_some();
        if exists && secret_id(chat).is_none() {
            let open = new.open == Some(room);
            put.execute(params![space, chat, topic, id, shift, rank, open])?;
        }
    }
    Ok(())
}
