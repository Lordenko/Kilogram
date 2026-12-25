//! Про що казати людині: вимкнені чати й нові повідомлення (`AUDIT.md` D88). Чи показати
//! сповіщення й що в ньому написати, вирішує ядро: тут лише те, що сказав сервер.

use super::write::Writer;
use super::{Chats, OptionalExtension, Room, StoreError, params};

/// Міграція 7: до якого часу чат мовчить. Завантажені раніше списки цього не мають, тож сервер
/// мусить назвати чати ще раз.
pub(crate) const MIGRATION_7: &str = "\
CREATE TABLE tg_mute (
    space INTEGER NOT NULL,
    scope INTEGER NOT NULL,
    chat INTEGER NOT NULL,
    until INTEGER NOT NULL,
    PRIMARY KEY (space, scope, chat)
) STRICT, WITHOUT ROWID;
UPDATE tg_sync SET listed = 0;
";

/// Кого стосується налаштування.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Hush {
    /// Одного чату; воно сильніше за спільне.
    Chat(i64),
    /// Усіх людей і ботів, для яких свого немає.
    People,
    /// Усіх груп.
    Groups,
    /// Усіх каналів.
    Channels,
}

impl Hush {
    /// Спільні: їх сервер у списку чатів не називає.
    pub const COMMON: [Self; 3] = [Self::People, Self::Groups, Self::Channels];

    /// Рядок таблиці: рід і чат.
    const fn row(self) -> (u8, i64) {
        match self {
            Self::Chat(chat) => (0, chat),
            Self::People => (1, 0),
            Self::Groups => (2, 0),
            Self::Channels => (3, 0),
        }
    }
}

/// Що відомо про нові повідомлення чату, про які варто сказати.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rings {
    /// Хоч одне надіслано зі звуком.
    pub loud: bool,
    /// Хоч в одному звертаються до власника акаунта: воно дзвонить і у вимкненому чаті.
    pub mentioned: bool,
}

impl Chats<'_> {
    /// Чиїх спільних налаштувань сервер ще не назвав.
    pub(super) fn unhushed(&self) -> Result<Vec<Hush>, StoreError> {
        let known: Vec<u8> = self.all(
            "SELECT scope FROM tg_mute WHERE space = ?1 AND scope > 0",
            |r| r.get(0),
        )?;
        let common = Hush::COMMON.into_iter();
        Ok(common.filter(|h| !known.contains(&h.row().0)).collect())
    }
}

impl Writer<'_> {
    pub(super) fn hush(&mut self, whom: Hush, until: Option<i32>) -> Result<(), StoreError> {
        let (scope, chat) = whom.row();
        let changed = if let Some(until) = until {
            let sql = "INSERT INTO tg_mute VALUES (?1, ?2, ?3, ?4)
                ON CONFLICT DO UPDATE SET until = excluded.until WHERE until != excluded.until";
            let mut s = self.tx.prepare_cached(sql)?;
            s.execute(params![self.space, scope, chat, until])?
        } else {
            let sql = "DELETE FROM tg_mute WHERE space = ?1 AND scope = ?2 AND chat = ?3";
            self.tx.execute(sql, params![self.space, scope, chat])?
        };
        // Від цього залежить і значок у списку, і чи чат у папці «без вимкнених».
        if changed != 0 {
            self.touched.list = true;
            if let Hush::Chat(chat) = whom {
                self.touched.headers.insert(chat);
            }
        }
        Ok(())
    }

    pub(super) fn topic_hush(&mut self, room: Room, until: Option<i32>) -> Result<(), StoreError> {
        let sql = "UPDATE tg_topic SET muted = ?4 WHERE space = ?1 AND chat = ?2 AND id = ?3";
        let place = params![self.space, room.chat, room.topic, until];
        if self.tx.prepare_cached(sql)?.execute(place)? != 0 {
            self.show_room(room);
        }
        Ok(())
    }

    /// Прочитане ще до того, як дійшло сюди, не дзвонить: різниця приносить і таке.
    pub(super) fn ring(&mut self, chat: i64, id: i32, ring: Rings) -> Result<(), StoreError> {
        let Some(known) = self.known(chat)? else {
            return Ok(());
        };
        // Тему називає саме повідомлення, і прочитано її окремо від решти групи.
        let sql = "SELECT topic FROM tg_message WHERE space = ?1 AND chat = ?2 AND id = ?3";
        let place = params![self.space, chat, id];
        let topic = self.tx.prepare_cached(sql)?.query_row(place, |r| r.get(0));
        let topic = topic.optional()?.unwrap_or(0);
        let room = Room { chat, topic };
        let read = match topic {
            0 => known.read_in,
            // Теми, якої ще не названо, ніхто й не читав.
            _ => self.known(room)?.map_or(0, |known| known.read_in),
        };
        if id > read {
            let all = self.touched.rings.entry(room).or_default();
            all.loud |= ring.loud;
            all.mentioned |= ring.mentioned;
        }
        Ok(())
    }
}
