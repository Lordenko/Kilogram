//! Дії над чатами: цитата фрагмента, заміна файла, згадки й реакції, яких людина ще не бачила,
//! очищення, автовидалення й теги папок.

use super::folders::Shelf;
use super::read::listed;
use super::write::Writer;
use super::{
    CHANNELS_BELOW, Chats, OptionalExtension, Room, StoreError, Touched, message_flags, params,
};

/// Міграція 15. `quote`, `quote_marks` і `quote_at` — фрагмент, на який відповідають, його
/// оформлення й місце в тексті, як їх треба назвати серверу; `excerpt` — той самий фрагмент для
/// показу: одним рядком і зі схованим. `edit` — повідомлення, у якому це замінить файл: такий рядок
/// черги — ще не повідомлення, і в історії його не видно. `lives` — скільки живуть нові
/// повідомлення чату. Збережені списки цього не мають, тож сервер мусить назвати чати ще раз.
pub(crate) const MIGRATION_15: &str = "\
ALTER TABLE tg_outbox ADD COLUMN quote TEXT NOT NULL DEFAULT '';
ALTER TABLE tg_outbox ADD COLUMN quote_marks BLOB NOT NULL DEFAULT x'';
ALTER TABLE tg_outbox ADD COLUMN quote_at INTEGER NOT NULL DEFAULT 0;
ALTER TABLE tg_outbox ADD COLUMN excerpt TEXT NOT NULL DEFAULT '';
ALTER TABLE tg_outbox ADD COLUMN edit INTEGER NOT NULL DEFAULT 0;
ALTER TABLE tg_draft ADD COLUMN quote TEXT NOT NULL DEFAULT '';
ALTER TABLE tg_draft ADD COLUMN quote_marks BLOB NOT NULL DEFAULT x'';
ALTER TABLE tg_draft ADD COLUMN quote_at INTEGER NOT NULL DEFAULT 0;
ALTER TABLE tg_dialog ADD COLUMN mentions INTEGER NOT NULL DEFAULT 0;
ALTER TABLE tg_dialog ADD COLUMN reactions INTEGER NOT NULL DEFAULT 0;
ALTER TABLE tg_dialog ADD COLUMN lives INTEGER NOT NULL DEFAULT 0;
ALTER TABLE tg_topic ADD COLUMN mentions INTEGER NOT NULL DEFAULT 0;
ALTER TABLE tg_topic ADD COLUMN reactions INTEGER NOT NULL DEFAULT 0;
ALTER TABLE tg_folder ADD COLUMN color INTEGER;
ALTER TABLE tg_sync ADD COLUMN tags INTEGER NOT NULL DEFAULT 0 CHECK (tags IN (0, 1));
UPDATE tg_sync SET listed = 0;";

/// Фрагмент повідомлення, на який відповідають.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Quote {
    /// Текст.
    pub text: String,
    /// Його оформлення.
    pub marks: Vec<u8>,
    /// Де він починається, одиниць UTF-16.
    pub at: i32,
}

/// Чат, у якому є непрочитане.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unseen {
    /// Чат.
    pub chat: i64,
    /// Останнє повідомлення.
    pub top: i32,
    /// Позначено непрочитаним руками.
    pub marked: bool,
}

impl Chats<'_> {
    /// Чати цієї частини списку, де є непрочитане, — усі, а не лише видимі.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn unseen(&self, shelf: Shelf, now: i32) -> Result<Vec<Unseen>, StoreError> {
        let (folder, flags) = match shelf {
            Shelf::Folder(id) => match self.folder_flags(id)? {
                Some(flags) => (id, flags),
                None => return Ok(Vec::new()),
            },
            _ => (0, 0),
        };
        let (joins, only, ..) = Self::shelf(shelf);
        // Усі параметри названо завжди: текст запиту сталий для кожної частини списку.
        let sql = format!(
            "SELECT d.chat, d.top, d.marked FROM tg_dialog d JOIN tg_peer p
                 ON p.space = d.space AND p.id = d.chat {joins}
             WHERE d.space = ?1 AND {} AND {only} AND (d.unread > 0 OR d.marked)
                 AND ?2 IS NOT NULL AND ?3 >= 0 AND ?4 IS NOT NULL",
            listed()
        );
        let mut s = self.conn.prepare_cached(&sql)?;
        let rows = s.query_map(params![self.space, folder, flags, now], |r| {
            Ok(Unseen {
                chat: r.get(0)?,
                top: r.get(1)?,
                marked: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Теми групи, де є непрочитане: тема й останнє в ній.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn unseen_topics(&self, chat: i64) -> Result<Vec<(Room, i32)>, StoreError> {
        let mut s = self.conn.prepare_cached(
            "SELECT id, top FROM tg_topic WHERE space = ?1 AND chat = ?2 AND unread > 0",
        )?;
        let rows = s.query_map([self.space, chat], |r| {
            Ok((
                Room {
                    chat,
                    topic: r.get(0)?,
                },
                r.get(1)?,
            ))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Перше збережене повідомлення чату з цього часу, а коли пізніших немає — останнє.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn dated(&self, chat: i64, date: i32) -> Result<Option<i32>, StoreError> {
        let mut s = self.conn.prepare_cached(
            "SELECT coalesce(min(iif(date >= ?3, id, NULL)), max(id)) FROM tg_message
             WHERE space = ?1 AND chat = ?2",
        )?;
        Ok(s.query_row(params![self.space, chat, date], |r| r.get(0))?)
    }

    /// Людина прочитала ці розмови до названого місця. Другим — ті, про які сервер ще не знає.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn read_all(
        &mut self,
        rooms: &[(Room, i32)],
    ) -> Result<(Touched, Vec<(Room, i32)>), StoreError> {
        let mut fresh = Vec::new();
        let touched = self.write(0, |w| {
            for (room, upto) in rooms {
                if w.read_here(*room, *upto)? {
                    fresh.push((*room, *upto));
                }
                if room.topic != 0 {
                    w.show_room(*room);
                }
            }
            Ok(())
        })?;
        Ok((touched, fresh))
    }

    /// Чи показувати теги папок у списку чатів.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn has_tags(&self) -> Result<bool, StoreError> {
        let sql = "SELECT tags FROM tg_sync WHERE space = ?1";
        let row = self.conn.query_row(sql, [self.space], |r| r.get(0));
        Ok(row.optional()?.unwrap_or(false))
    }

    /// Повідомлення, файл яких саме замінюється.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn replacing(&self, chat: i64) -> Result<Vec<i32>, StoreError> {
        let sql = "SELECT edit FROM tg_outbox WHERE space = ?1 AND chat = ?2 AND edit <> 0";
        let mut s = self.conn.prepare_cached(sql)?;
        let rows = s.query_map([self.space, chat], |r| r.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

impl Writer<'_> {
    /// Лічильник згадок чи реакцій розмови стане на `by` більший; нижче нуля він не йде.
    fn bump(&mut self, mentions: bool, room: Room, by: i32) -> Result<(), StoreError> {
        let set = if mentions {
            "mentions = max(0, mentions + ?3)"
        } else {
            "reactions = max(0, reactions + ?3)"
        };
        if self.update(set, room, by)? {
            self.show_room(room);
        }
        Ok(())
    }

    /// У повідомлення з'явились (`by` = 1) чи зникли (−1) ці позначки: лічильники чату й теми.
    pub(super) fn stir(
        &mut self,
        (chat, topic): (i64, i32),
        flags: u32,
        by: i32,
    ) -> Result<(), StoreError> {
        let rooms = [
            Some(Room::from(chat)),
            (topic != 0).then_some(Room { chat, topic }),
        ];
        for room in rooms.into_iter().flatten() {
            if flags & message_flags::MENTION != 0 {
                self.bump(true, room, by)?;
            }
            if flags & message_flags::REACTED != 0 {
                self.bump(false, room, by)?;
            }
        }
        Ok(())
    }

    /// Згадки й реакції цих повідомлень людина побачила. `chat` — `None`, якщо сервер назвав лише
    /// номери: вони спільні для всіх чатів, крім каналів.
    pub(super) fn looked(&mut self, chat: Option<i64>, ids: &[i32]) -> Result<(), StoreError> {
        let fresh = message_flags::MENTION | message_flags::REACTED;
        for id in ids {
            let chat = match chat {
                Some(chat) => Some(chat),
                None => self
                    .tx
                    .prepare_cached(&format!(
                        "SELECT chat FROM tg_message INDEXED BY tg_message_common
                         WHERE space = ?1 AND id = ?2 AND chat > {CHANNELS_BELOW}"
                    ))?
                    .query_row(params![self.space, id], |r| r.get(0))
                    .optional()?,
            };
            if let Some(chat) = chat {
                self.stirred(chat, *id, fresh, false)?;
            }
        }
        Ok(())
    }

    /// Ставить чи знімає позначку «ще не бачили» й рухає лічильники.
    pub(super) fn stirred(
        &mut self,
        chat: i64,
        id: i32,
        flags: u32,
        on: bool,
    ) -> Result<(), StoreError> {
        let sql = "SELECT flags, topic FROM tg_message WHERE space = ?1 AND chat = ?2 AND id = ?3";
        let row: Option<(u32, i32)> = self
            .tx
            .prepare_cached(sql)?
            .query_row(params![self.space, chat, id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()?;
        let Some((old, topic)) = row else {
            return Ok(());
        };
        let changed = if on { flags & !old } else { flags & old };
        if changed == 0 {
            return Ok(());
        }
        let sql = "UPDATE tg_message SET flags = iif(?5, flags | ?4, flags & ~?4)
                   WHERE space = ?1 AND chat = ?2 AND id = ?3";
        let place = params![self.space, chat, id, changed, on];
        self.tx.prepare_cached(sql)?.execute(place)?;
        self.stir((chat, topic), changed, if on { 1 } else { -1 })?;
        self.touch(chat, id);
        Ok(())
    }

    /// Усі згадки (`mentions`) чи реакції розмови побачено.
    pub(super) fn all_looked(&mut self, room: Room, mentions: bool) -> Result<(), StoreError> {
        let flag = if mentions {
            message_flags::MENTION
        } else {
            message_flags::REACTED
        };
        let sql = "SELECT id FROM tg_message WHERE space = ?1 AND chat = ?2 AND flags & ?3 <> 0
                       AND (?4 = 0 OR topic = ?4)";
        let ids: Vec<i32> = self
            .tx
            .prepare_cached(sql)?
            .query_map(params![self.space, room.chat, flag, room.topic], |r| {
                r.get(0)
            })?
            .collect::<Result<_, _>>()?;
        for id in ids {
            self.stirred(room.chat, id, flag, false)?;
        }
        // Чого тут не завантажено, те сервер теж рахував.
        let set = if mentions {
            "mentions = ?3"
        } else {
            "reactions = ?3"
        };
        self.update(set, room, 0)?;
        if room.topic != 0 {
            self.touched.unsure.insert(room.chat);
        }
        self.show_room(room);
        Ok(())
    }

    /// Нові повідомлення чату живуть стільки секунд; 0 — завжди.
    pub(super) fn lives(&mut self, chat: i64, seconds: i32) -> Result<(), StoreError> {
        if self.update("lives = ?3", chat, seconds)? {
            self.show_room(chat.into());
        }
        Ok(())
    }

    /// Історію чату стерто, а сам він лишається: що в ньому тепер останнє, скаже сервер.
    pub(super) fn cleared(&mut self, chat: i64) -> Result<(), StoreError> {
        self.forget(Some(chat))?;
        self.unquote(chat, None)?;
        let sql = "UPDATE tg_dialog SET top = 0, counted = 0, unread = 0, marked = 0,
                       mentions = 0, reactions = 0
                   WHERE space = ?1 AND chat = ?2";
        if self.tx.prepare_cached(sql)?.execute([self.space, chat])? != 0 {
            self.touched.unsure.insert(chat);
            self.settling.insert(chat.into());
        }
        self.show_room(chat.into());
        Ok(())
    }

    /// Файл замінено: рядок черги вже ні до чого, а новий файл — той, що ми щойно вивантажили.
    /// `kept` — сервер прийняв; інакше лишається старий.
    pub(super) fn replaced(&mut self, random: i64, kept: bool) -> Result<(), StoreError> {
        let mut s = self.tx.prepare_cached(
            "DELETE FROM tg_outbox WHERE space = ?1 AND random = ?2 AND edit <> 0
             RETURNING chat, edit, media, size, date",
        )?;
        let row: Option<(i64, i32, Option<i64>, i64, i32)> = s
            .query_row([self.space, random], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .optional()?;
        drop(s);
        let Some((chat, id, media, size, date)) = row else {
            return Ok(());
        };
        if let Some(media) = media.filter(|_| kept) {
            self.tx
                .prepare_cached(
                    "INSERT OR IGNORE INTO tg_file (space, file, media, size, used)
                     SELECT ?1, file, ?4, ?5, ?6 FROM tg_message
                     WHERE space = ?1 AND chat = ?2 AND id = ?3 AND file IS NOT NULL",
                )?
                .execute(params![
                    self.space,
                    chat,
                    id,
                    media,
                    size,
                    super::files::day(date)
                ])?;
        }
        if self.has(chat, id)? {
            self.touch(chat, id);
        }
        Ok(())
    }

    pub(super) fn tags(&mut self, on: bool) -> Result<(), StoreError> {
        let sql = "UPDATE tg_sync SET tags = ?2 WHERE space = ?1 AND tags <> ?2";
        if self
            .tx
            .prepare_cached(sql)?
            .execute(params![self.space, on])?
            != 0
        {
            self.touched.folders = true;
        }
        Ok(())
    }
}
