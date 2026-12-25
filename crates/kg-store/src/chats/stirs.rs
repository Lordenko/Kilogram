//! Згадки й реакції, яких людина ще не бачила, і вигляд чату (F335, F350).
//!
//! Скільки їх у чаті, каже сервер: старих повідомлень тут може й не бути. Самі рахуємо лише те, що
//! сталось після його слів, — новий рядок, побачене, видалене, — а коли збережене розминулось зі
//! словами сервера, про чат перепитуємо (`Touched::unsure`), а не гадаємо.

use super::write::Writer;
use super::{Chats, Message, OptionalExtension, Room, StoreError, message_flags, params};

/// Міграція 15. `scene` — тема й шпалери чату, як їх пише ядро: без них чат, відкритий до
/// відповіді сервера, блимнув би чужим тлом. Лічильників у збереженого до неї немає, тож списки
/// чатів і тем перепитуються.
pub(crate) const MIGRATION: &str = "\
ALTER TABLE tg_dialog ADD COLUMN mentions INTEGER NOT NULL DEFAULT 0 CHECK (mentions >= 0);
ALTER TABLE tg_dialog ADD COLUMN reactions INTEGER NOT NULL DEFAULT 0 CHECK (reactions >= 0);
ALTER TABLE tg_dialog ADD COLUMN scene BLOB NOT NULL DEFAULT x'';
ALTER TABLE tg_topic ADD COLUMN mentions INTEGER NOT NULL DEFAULT 0 CHECK (mentions >= 0);
ALTER TABLE tg_topic ADD COLUMN reactions INTEGER NOT NULL DEFAULT 0 CHECK (reactions >= 0);
UPDATE tg_dialog SET topics = 0;
UPDATE tg_sync SET listed = 0;";

/// Скільки в розмові повідомлень зі згадкою нас і своїх із реакцією, яких ще не бачили.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stirs {
    /// Згадок.
    pub mentions: u32,
    /// Реакцій.
    pub reactions: u32,
}

/// Обидві позначки разом.
pub(super) const STIRS: u32 = message_flags::MENTION | message_flags::STIRRED;

impl Chats<'_> {
    /// Тема й шпалери чату, як їх записало ядро; порожнє — звичайні.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn scene(&self, chat: i64) -> Result<Vec<u8>, StoreError> {
        let sql = "SELECT scene FROM tg_dialog WHERE space = ?1 AND chat = ?2";
        let mut s = self.conn.prepare_cached(sql)?;
        let row = s.query_row([self.space, chat], |r| r.get(0));
        Ok(row.optional()?.unwrap_or_default())
    }

    /// Записує їх. `false` — такі вже й були, або чату немає.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn set_scene(&self, chat: i64, scene: &[u8]) -> Result<bool, StoreError> {
        let sql = "UPDATE tg_dialog SET scene = ?3
                   WHERE space = ?1 AND chat = ?2 AND scene IS NOT ?3";
        let mut s = self.conn.prepare_cached(sql)?;
        Ok(s.execute(params![self.space, chat, scene])? != 0)
    }
}

impl Writer<'_> {
    /// Лічильник чату й теми, у яких побільшало чи поменшало на одне повідомлення з `flags`.
    pub(super) fn stir(
        &mut self,
        (chat, topic): (i64, i32),
        flags: u32,
        by: i32,
    ) -> Result<(), StoreError> {
        let counters = [
            (message_flags::MENTION, "mentions = max(0, mentions + ?3)"),
            (message_flags::STIRRED, "reactions = max(0, reactions + ?3)"),
        ];
        let rooms = [Room::from(chat), Room { chat, topic }];
        let rooms = if topic == 0 { &rooms[..1] } else { &rooms[..] };
        for (flag, set) in counters {
            if flags & flag == 0 {
                continue;
            }
            for room in rooms {
                if self.update(set, *room, by)? {
                    self.show_room(*room);
                }
            }
        }
        Ok(())
    }

    /// Нове повідомлення, якого сервер у своїх словах ще не лічив.
    pub(super) fn stirred(&mut self, room: Room, flags: u32) -> Result<(), StoreError> {
        for (flag, set) in [
            (message_flags::MENTION, "mentions = mentions + ?3"),
            (message_flags::STIRRED, "reactions = reactions + ?3"),
        ] {
            if flags & flag != 0 && self.update(set, room, 1)? {
                self.show_room(room);
            }
        }
        Ok(())
    }

    /// Згадку й реакцію в цьому повідомленні вже бачили. `false` — нічого не змінилось.
    pub(super) fn seen(&mut self, chat: i64, id: i32) -> Result<bool, StoreError> {
        self.set_stirs(chat, id, STIRS, 0)
    }

    /// Ставить повідомленню позначки `flags` з тих, що в `among`, і поправляє лічильники.
    pub(super) fn set_stirs(
        &mut self,
        chat: i64,
        id: i32,
        among: u32,
        flags: u32,
    ) -> Result<bool, StoreError> {
        let sql = "SELECT flags & ?4, topic FROM tg_message
                   WHERE space = ?1 AND chat = ?2 AND id = ?3";
        let row: Option<(u32, i32)> = self
            .tx
            .prepare_cached(sql)?
            .query_row(params![self.space, chat, id, among], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()?;
        let Some((old, topic)) = row.filter(|(old, _)| *old != flags) else {
            return Ok(false);
        };
        self.tx
            .prepare_cached(
                "UPDATE tg_message SET flags = flags & ~?4 | ?5
                 WHERE space = ?1 AND chat = ?2 AND id = ?3",
            )?
            .execute(params![self.space, chat, id, among, flags])?;
        self.stir((chat, topic), flags & !old, 1)?;
        self.stir((chat, topic), old & !flags, -1)?;
        self.touch(chat, id);
        Ok(true)
    }

    /// Те саме за словом сервера, який чату не назвав: у решти, крім каналів, нумерація спільна.
    pub(super) fn seen_common(&mut self, id: i32) -> Result<(), StoreError> {
        let sql = format!(
            "SELECT chat FROM tg_message INDEXED BY tg_message_common
             WHERE space = ?1 AND id = ?2 AND chat > {} AND flags & ?3 <> 0",
            super::CHANNELS_BELOW
        );
        let chat = self
            .tx
            .prepare_cached(&sql)?
            .query_row(params![self.space, id, STIRS], |r| r.get(0))
            .optional()?;
        if let Some(chat) = chat {
            self.seen(chat, id)?;
        }
        Ok(())
    }

    /// Позначки нового рядка: побачене, про яке сервер ще не знає, він називає новим.
    pub(super) fn unseen(&self, chat: i64, id: i32, flags: u32) -> Result<u32, StoreError> {
        if flags & STIRS == 0 {
            return Ok(flags);
        }
        let sql = "SELECT EXISTS (SELECT 1 FROM tg_heard
                       WHERE space = ?1 AND chat = ?2 AND id = ?3)";
        let told: bool = self
            .tx
            .prepare_cached(sql)?
            .query_row(params![self.space, chat, id], |r| r.get(0))?;
        Ok(if told { flags & !STIRS } else { flags })
    }

    /// Те саме для цілого повідомлення. Неповні реакції (`min`) не кажуть, чи їх бачили: це знає лише
    /// збережене.
    pub(super) fn unseen_in(&self, m: &Message) -> Result<u32, StoreError> {
        if !m.extra.min {
            return self.unseen(m.chat, m.id, m.flags);
        }
        let stirred = message_flags::STIRRED;
        let sql = "SELECT flags & ?4 FROM tg_message WHERE space = ?1 AND chat = ?2 AND id = ?3";
        let known: Option<u32> = self
            .tx
            .prepare_cached(sql)?
            .query_row(params![self.space, m.chat, m.id, stirred], |r| r.get(0))
            .optional()?;
        self.unseen(m.chat, m.id, m.flags & !stirred | known.unwrap_or(0))
    }

    /// Збережене каже одне, а сервер — інше: скільки їх насправді, знає лише він.
    pub(super) fn doubt_stirs(&mut self, chat: i64, topic: i32) {
        self.touched.unsure.insert(chat);
        if topic != 0 {
            self.touched.unsure_topics.insert(Room { chat, topic });
        }
    }
}
