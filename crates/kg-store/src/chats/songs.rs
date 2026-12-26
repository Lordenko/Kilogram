//! Музика чату: з неї програвач складає чергу.

use rusqlite::params;

use super::{Chats, File};
use crate::StoreError;

/// Повідомлення з музикою.
#[derive(Clone, PartialEq, Eq)]
pub struct Song {
    /// Номер повідомлення.
    pub id: i32,
    /// Виконавець і назва або ім'я файла.
    pub title: String,
    /// Що це за файл.
    pub file: File,
}

impl Chats<'_> {
    /// Музика довкола повідомлення `id` чату `chat`, від давнішої: до `each` раніше за нього, воно
    /// саме й до `each` пізніше. У групі з темами — лише з його теми. Секретні чати музикою своїх
    /// повідомлень не називають: їхній вміст запечатано.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn songs(&self, chat: i64, id: i32, each: u16) -> Result<Vec<Song>, StoreError> {
        // Самого повідомлення вже може й не бути: сусіди лишаються ті самі.
        let earlier = "SELECT m.id, m.detail, m.file, m.place
             FROM tg_message m INDEXED BY tg_message_music
             WHERE m.space = ?1 AND m.chat = ?2 AND m.content = 5 AND m.file IS NOT NULL
                 AND m.id <= ?3 AND m.topic = coalesce((SELECT t.topic FROM tg_message t
                     WHERE t.space = ?1 AND t.chat = ?2 AND t.id = ?3), m.topic)
             ORDER BY m.id DESC LIMIT ?4";
        let later = "SELECT m.id, m.detail, m.file, m.place
             FROM tg_message m INDEXED BY tg_message_music
             WHERE m.space = ?1 AND m.chat = ?2 AND m.content = 5 AND m.file IS NOT NULL
                 AND m.id > ?3 AND m.topic = coalesce((SELECT t.topic FROM tg_message t
                     WHERE t.space = ?1 AND t.chat = ?2 AND t.id = ?3), m.topic)
             ORDER BY m.id LIMIT ?4";
        let mut songs = self.some_songs(earlier, chat, id, u32::from(each).saturating_add(1))?;
        // Його самого немає — місце лишилось би сусідові понад міру.
        if songs.first().is_none_or(|song| song.id != id) {
            songs.truncate(each.into());
        }
        songs.reverse();
        songs.extend(self.some_songs(later, chat, id, each.into())?);
        Ok(songs)
    }

    fn some_songs(
        &self,
        sql: &'static str,
        chat: i64,
        id: i32,
        most: u32,
    ) -> Result<Vec<Song>, StoreError> {
        let mut s = self.conn.prepare_cached(sql)?;
        let rows = s.query_map(params![self.space, chat, id, most], |r| {
            Ok(Song {
                id: r.get(0)?,
                title: r.get(1)?,
                file: File {
                    id: r.get(2)?,
                    place: r.get::<_, Option<Vec<u8>>>(3)?.unwrap_or_default(),
                },
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}
