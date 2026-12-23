//! Папки: серверні, лише цього пристрою (від'ємний номер) і місце «усіх чатів» серед них (номер 0).
//! Що в папці, вирішує запит, а не список номерів: чат потрапляє в неї й сам, за видом.

use super::read::listed;
use super::write::Writer;
use super::{Chats, Room, SqlRow, StoreError, Touched, params, peer_flags};

/// Що папка бере сама і чого не бере: [`Folder::flags`].
pub mod folder_flags {
    use super::peer_flags;

    /// Контакти.
    pub const CONTACTS: u32 = peer_flags::CONTACT;
    /// Люди не з контактів.
    pub const STRANGERS: u32 = peer_flags::STRANGER;
    /// Групи.
    pub const GROUPS: u32 = peer_flags::GROUP;
    /// Канали.
    pub const BROADCASTS: u32 = peer_flags::BROADCAST;
    /// Боти.
    pub const BOTS: u32 = peer_flags::BOT;
    /// Крім тих, що мовчать.
    pub const NO_MUTED: u32 = 1;
    /// Крім прочитаних.
    pub const NO_READ: u32 = 1 << 1;
    /// Крім архівних.
    pub const NO_ARCHIVED: u32 = 1 << 2;
    /// Нею поділились: видів і вилучених у такої немає.
    pub const SHARED: u32 = 1 << 3;
}

/// Папка.
#[derive(Clone, PartialEq, Eq)]
pub struct Folder {
    /// Номер: від'ємний — лише на цьому пристрої, 0 — «усі чати», у нової — теж 0.
    pub id: i32,
    /// Назва.
    pub title: String,
    /// Емодзі замість значка; порожній — немає.
    pub emoticon: String,
    /// [`folder_flags`].
    pub flags: u32,
    /// Сирий об'єкт сервера: правка мусить зберегти те, чого ми не показуємо.
    pub tl: Vec<u8>,
    /// Чати й що з ними: −1 — вилучено, 0 — додано, більше — закріплено, більше — вище.
    pub chats: Vec<(i64, i32)>,
}

/// Папка у списку папок.
#[derive(Clone, PartialEq, Eq)]
pub struct FolderRow {
    /// Вона сама.
    pub folder: Folder,
    /// Шар її сирого об'єкта.
    pub layer: i32,
    /// Скільки в ній непрочитаних чатів.
    pub unread: u32,
}

/// Яку частину списку чатів показати.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shelf {
    /// Усе: архівні — після решти.
    All,
    /// Без архіву.
    Main,
    /// Лише архів.
    Archive,
    /// Папку.
    Folder(i32),
}

/// До якого часу чат мовчить: свій строк або спільний для його виду.
pub(super) const MUTED: &str = "coalesce(d.muted, (SELECT muted FROM tg_scope
        WHERE space = d.space AND scope = iif(p.flags & 524288, 2, iif(p.flags & 262144, 1, 0))), 0)";

/// Папка чату `d` і те, що про нього в ній сказано прямо.
const HOW: &str = "LEFT JOIN tg_folder_chat c
        ON c.space = d.space AND c.folder = ?2 AND c.chat = d.chat";

/// Чи чат `d` у папці з прапорцями `?3` о `?4`. Сказане прямо важить більше за вид. Секретний чат —
/// там само, де його співрозмовник.
fn belongs() -> String {
    format!(
        "CASE WHEN c.how IS NOT NULL THEN c.how >= 0 ELSE
             ?3 & 0x1F0000 & coalesce((SELECT u.flags FROM tg_secret s JOIN tg_peer u
                 ON u.space = s.space AND u.id = s.user
                 WHERE s.space = d.space AND s.chat = d.chat), p.flags) <> 0
             AND NOT (?3 & {} <> 0 AND {MUTED} > ?4)
             AND NOT (?3 & {} <> 0 AND d.unread = 0 AND d.marked = 0)
             AND NOT (?3 & {} <> 0 AND d.archived) END",
        folder_flags::NO_MUTED,
        folder_flags::NO_READ,
        folder_flags::NO_ARCHIVED,
    )
}

fn folder(r: &SqlRow<'_>) -> rusqlite::Result<(Folder, i32)> {
    let folder = Folder {
        id: r.get(0)?,
        title: r.get(1)?,
        emoticon: r.get(2)?,
        flags: r.get(3)?,
        tl: r.get(5)?,
        chats: Vec::new(),
    };
    Ok((folder, r.get(4)?))
}

const FOLDERS: &str =
    "SELECT id, title, emoticon, flags, layer, tl FROM tg_folder WHERE space = ?1";

const MEMBERS: &str = "SELECT chat, how FROM tg_folder_chat WHERE space = ?1 AND folder = ?2
    ORDER BY how DESC, chat";

impl Chats<'_> {
    /// Прапорці папки; `None` — такої немає.
    pub(super) fn folder_flags(&self, id: i32) -> Result<Option<u32>, StoreError> {
        let folder = self.folder(id)?;
        Ok(folder.map(|(folder, _)| folder.flags))
    }

    /// Одна папка й шар її сирого об'єкта.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn folder(&self, id: i32) -> Result<Option<(Folder, i32)>, StoreError> {
        let mut s = self.conn.prepare(&format!("{FOLDERS} AND id = ?2"))?;
        let mut rows = s.query(params![self.space, id])?;
        let Some((mut found, layer)) = rows.next()?.map(folder).transpose()? else {
            return Ok(None);
        };
        found.chats = self.members(&mut self.conn.prepare(MEMBERS)?, id)?;
        Ok(Some((found, layer)))
    }

    fn members(
        &self,
        query: &mut rusqlite::Statement<'_>,
        folder: i32,
    ) -> Result<Vec<(i64, i32)>, StoreError> {
        let rows = query.query_map(params![self.space, folder], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Усі папки за порядком. `now` — щоб знати, які чати мовчать.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn folders(&self, now: i32) -> Result<Vec<FolderRow>, StoreError> {
        let mut s = self
            .conn
            .prepare(&format!("{FOLDERS} ORDER BY place, id"))?;
        let rows = s.query_map([self.space], folder)?;
        // Готуються один раз на всі папки: лічильники рахуються після кожної зміни в чатах.
        let mut members = self.conn.prepare(MEMBERS)?;
        let mut count = self.conn.prepare(&format!(
            "SELECT count(*) FROM tg_dialog d JOIN tg_peer p
                 ON p.space = d.space AND p.id = d.chat {HOW}
             WHERE d.space = ?1 AND {} AND (d.unread > 0 OR d.marked)
                 AND {}",
            listed(),
            belongs()
        ))?;
        rows.map(|row| {
            let (mut folder, layer) = row?;
            folder.chats = self.members(&mut members, folder.id)?;
            let unread = if folder.id == 0 {
                self.unread_in(false)?
            } else {
                let place = params![self.space, folder.id, folder.flags, now];
                count.query_row(place, |r| r.get(0))?
            };
            Ok(FolderRow {
                folder,
                layer,
                unread,
            })
        })
        .collect()
    }

    /// Скільки непрочитаних чатів в архіві чи поза ним.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn unread_in(&self, archive: bool) -> Result<u32, StoreError> {
        let sql = format!(
            "SELECT count(*) FROM tg_dialog d JOIN tg_peer p
                 ON p.space = d.space AND p.id = d.chat
             WHERE d.space = ?1 AND {} AND d.archived = ?2
                 AND (d.unread > 0 OR d.marked)",
            listed()
        );
        let mut s = self.conn.prepare(&sql)?;
        Ok(s.query_row(params![self.space, archive], |r| r.get(0))?)
    }

    /// Умова й порядок рядків списку: що дописати після `FROM … WHERE` разом із параметрами
    /// `?2` — папка, `?3` — її прапорці, `?4` — зараз.
    pub(super) fn shelf(shelf: Shelf) -> (&'static str, String, &'static str, &'static str) {
        const DATED: &str = "d.pinned DESC, d.date DESC, d.chat";
        let pinned = "d.pinned > 0";
        match shelf {
            Shelf::All => (
                "",
                "1".into(),
                pinned,
                "d.archived, d.pinned DESC, d.date DESC, d.chat",
            ),
            Shelf::Main => ("", "d.archived = 0".into(), pinned, DATED),
            Shelf::Archive => ("", "d.archived = 1".into(), pinned, DATED),
            Shelf::Folder(_) => (
                HOW,
                belongs(),
                "coalesce(c.how, 0) > 0",
                "max(coalesce(c.how, 0), 0) DESC, d.date DESC, d.chat",
            ),
        }
    }

    /// Створює чи змінює папку цього пристрою. Нова (`id` 0) стає останньою; повертає її номер.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn save_folder(&mut self, new: &Folder) -> Result<(Touched, i32), StoreError> {
        let mut id = new.id;
        let touched = self.write(0, |w| {
            if id == 0 {
                let sql = "SELECT min(id, 0) - 1 FROM
                               (SELECT min(id) AS id FROM tg_folder WHERE space = ?1)";
                let next =
                    w.tx.query_row(sql, [w.space], |r| r.get::<_, Option<i32>>(0))?;
                id = next.unwrap_or(-1);
            }
            w.folder(&Folder { id, ..new.clone() })
        })?;
        Ok((touched, id))
    }
}

impl Writer<'_> {
    pub(super) fn folder(&mut self, new: &Folder) -> Result<(), StoreError> {
        // Нова — за рештою; змінена лишається на своєму місці.
        self.tx
            .prepare(
                "INSERT INTO tg_folder (space, id, place, title, emoticon, flags, layer, tl)
                 VALUES (?1, ?2, (SELECT coalesce(max(place), 0) + 1 FROM tg_folder
                     WHERE space = ?1), ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT DO UPDATE SET title = excluded.title, emoticon = excluded.emoticon,
                     flags = excluded.flags, layer = excluded.layer, tl = excluded.tl",
            )?
            .execute(params![
                self.space,
                new.id,
                new.title,
                new.emoticon,
                new.flags,
                self.layer,
                new.tl
            ])?;
        self.empty_folder(new.id)?;
        for (chat, how) in &new.chats {
            self.tx
                .prepare("INSERT OR REPLACE INTO tg_folder_chat VALUES (?1, ?2, ?3, ?4)")?
                .execute(params![self.space, new.id, chat, how.max(&-1)])?;
        }
        self.touched.folders = true;
        self.touched.list = true;
        Ok(())
    }

    fn empty_folder(&self, id: i32) -> Result<(), StoreError> {
        let sql = "DELETE FROM tg_folder_chat WHERE space = ?1 AND folder = ?2";
        self.tx.prepare(sql)?.execute(params![self.space, id])?;
        Ok(())
    }

    pub(super) fn folder_gone(&mut self, id: i32) -> Result<(), StoreError> {
        self.empty_folder(id)?;
        let sql = "DELETE FROM tg_folder WHERE space = ?1 AND id = ?2";
        self.tx.prepare(sql)?.execute(params![self.space, id])?;
        self.touched.folders = true;
        self.touched.list = true;
        Ok(())
    }

    /// Усі серверні папки. Своїх сервер не знає: вони лишаються, де стояли.
    pub(super) fn all_folders(&mut self, all: &[Folder]) -> Result<(), StoreError> {
        let known: Vec<i32> = self
            .tx
            .prepare("SELECT id FROM tg_folder WHERE space = ?1 AND id >= 0")?
            .query_map([self.space], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        for id in known {
            if !all.iter().any(|folder| folder.id == id) {
                self.folder_gone(id)?;
            }
        }
        all.iter().try_for_each(|folder| self.folder(folder))?;
        let order: Vec<i32> = all.iter().map(|folder| folder.id).collect();
        self.folder_order(&order)
    }

    /// Порядок названих папок; решта лишається між ними там, де була.
    pub(super) fn folder_order(&mut self, order: &[i32]) -> Result<(), StoreError> {
        let mut places: Vec<(i32, i32)> = self
            .tx
            .prepare("SELECT id, place FROM tg_folder WHERE space = ?1 ORDER BY place, id")?
            .query_map([self.space], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        let mut named: Vec<i32> = Vec::new();
        for id in order {
            let known = places.iter().any(|(place, _)| place == id);
            if known && !named.contains(id) {
                named.push(*id);
            }
        }
        let mut next = named.clone().into_iter();
        for (id, _) in &mut places {
            if named.contains(id)
                && let Some(new) = next.next()
            {
                *id = new;
            }
        }
        for (place, (id, _)) in (1..).zip(places) {
            self.tx
                .prepare("UPDATE tg_folder SET place = ?3 WHERE space = ?1 AND id = ?2")?
                .execute(params![self.space, id, place])?;
        }
        self.touched.folders = true;
        Ok(())
    }

    /// Вимкнені сповіщення розмови.
    pub(super) fn muted(&mut self, room: Room, until: Option<i32>) -> Result<(), StoreError> {
        let (table, only) = room.bounds();
        let sql = format!("UPDATE {table} SET muted = ?3 WHERE space = ?1 AND chat = ?2{only}");
        let changed = self
            .tx
            .prepare(&sql)?
            .execute(params![self.space, room.chat, until])?;
        if changed != 0 {
            self.show_room(room);
        }
        Ok(())
    }

    pub(super) fn scope_muted(&mut self, scope: u8, until: i32) -> Result<(), StoreError> {
        self.tx
            .prepare(
                "INSERT INTO tg_scope VALUES (?1, ?2, ?3)
                 ON CONFLICT DO UPDATE SET muted = excluded.muted",
            )?
            .execute(params![self.space, scope, until])?;
        self.touched.list = true;
        Ok(())
    }
}
