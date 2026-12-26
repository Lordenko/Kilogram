//! Кнопки ботів, картки посилань, місця, контакти й коментарі (`ARCHITECTURE.md` §1.18).
//!
//! Що саме в записах, база не знає: пише й читає їх ядро. Окремо лежить лише те, що міняється без
//! самого повідомлення: картка, яку сервер дочитав пізніше, і лічильник коментарів.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::Connection;

use super::read::{Shown, listing};
use super::topics::topic_flags;
use super::write::Writer;
use super::{
    Chats, File, Message, OptionalExtension, Room, StoreError, Touched, params, peer_flags,
};

/// Міграція 18. `who` — кого названо в `body`: номери по вісім байтів. `page` — сторінка за посиланням, про яку сервер ще скаже; 0 — уже сказав. `talk` —
/// група, де коментарі; 0 — їх немає. `tg_board` — остання клавіатура бота в розмові: порожня
/// означає «сховано», і старіше повідомлення її не поверне. `tg_inline` — боти, про яких людині вже
/// сказано, що вони бачать набране.
///
/// `peer` у `tg_topic` — чиє «Збережене»; 0 — це тема чи коментарі. `flat` — група з темами одним
/// чатом.
///
/// Збережена до неї історія кнопок і карток не має, тож перепитується частинами, як у міграції 9.
pub(crate) const MIGRATION_18: &str = "\
CREATE TABLE tg_reach (
    space INTEGER NOT NULL,
    chat INTEGER NOT NULL,
    id INTEGER NOT NULL,
    body BLOB NOT NULL,
    who BLOB NOT NULL,
    card BLOB NOT NULL,
    page INTEGER NOT NULL,
    talk INTEGER NOT NULL,
    count INTEGER NOT NULL CHECK (count >= 0),
    top INTEGER NOT NULL,
    seen INTEGER NOT NULL,
    PRIMARY KEY (space, chat, id)
) STRICT, WITHOUT ROWID;
CREATE INDEX tg_reach_page ON tg_reach (space, page) WHERE page <> 0;
CREATE TABLE tg_board (
    space INTEGER NOT NULL,
    chat INTEGER NOT NULL,
    topic INTEGER NOT NULL,
    id INTEGER NOT NULL,
    used INTEGER NOT NULL CHECK (used IN (0, 1)),
    body BLOB NOT NULL,
    PRIMARY KEY (space, chat, topic)
) STRICT, WITHOUT ROWID;
CREATE TABLE tg_inline (
    space INTEGER NOT NULL,
    bot INTEGER NOT NULL,
    PRIMARY KEY (space, bot)
) STRICT, WITHOUT ROWID;
CREATE TRIGGER tg_reach_gone AFTER DELETE ON tg_message BEGIN
    DELETE FROM tg_reach WHERE space = OLD.space AND chat = OLD.chat AND id = OLD.id;
    DELETE FROM tg_board WHERE space = OLD.space AND chat = OLD.chat AND id = OLD.id;
END;
ALTER TABLE tg_topic ADD COLUMN peer INTEGER NOT NULL DEFAULT 0;
CREATE UNIQUE INDEX tg_topic_peer ON tg_topic (space, chat, peer) WHERE peer <> 0;
ALTER TABLE tg_dialog ADD COLUMN flat INTEGER NOT NULL DEFAULT 0 CHECK (flat IN (0, 1));
UPDATE tg_message SET joined = 0, threaded = 0 WHERE cell IS NULL;";

/// Чого немає в більшості повідомлень.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Reach {
    /// Кнопки, місце, контакт, подія — запис ядра; порожній — нічого з цього.
    pub body: Vec<u8>,
    /// Кого названо в `body`: інакше довелось би шукати ім'я на кожне повідомлення окремо.
    pub who: Vec<Who>,
    /// Картка посилання — запис ядра; порожній — немає.
    pub card: Vec<u8>,
    /// Сторінка, картку якої сервер ще складає; 0 — не складає.
    pub page: i64,
    /// Коментарі до допису.
    pub talk: Option<Talk>,
    /// Клавіатура, яку повідомлення принесло: порожня — «сховати». `None` — про неї ні слова. З бази
    /// сюди не читається: для цього [`Chats::board`].
    pub board: Option<Vec<u8>>,
    /// У «Збереженому» — звідки збережено; 0 — не звідти. З бази не читається.
    pub saved: i64,
    /// Початок гілки відповідей поза темами; 0 — не сказано. Окремою розмовою вона буває лише в
    /// групі без тем і лише коментарями, які вже відкривали. З бази не читається.
    pub thread: i32,
}

/// Людина чи чат, названі в повідомленні.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Who {
    /// Номер.
    pub id: i64,
    /// Назва; порожня — тут такого немає. У базу не пишеться.
    pub title: String,
    /// [`super::peer_flags`]. У базу не пишеться.
    pub flags: u32,
    /// Шар і сам бот, яким його назвав сервер: його кличуть @іменем, а не назвою. Решта — порожні.
    /// У базу не пишеться.
    pub bot: (i32, Vec<u8>),
}

impl From<i64> for Who {
    fn from(id: i64) -> Self {
        Self {
            id,
            ..Self::default()
        }
    }
}

/// Коментарі до допису.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Talk {
    /// Група, де вони.
    pub chat: i64,
    /// Скільки їх.
    pub count: u32,
    /// Найновіший; 0 — сервер не сказав.
    pub top: i32,
    /// До якого прочитали.
    pub seen: i32,
}

/// Клавіатура бота.
#[derive(Clone, PartialEq, Eq)]
pub struct Board {
    /// Повідомлення, яке її принесло.
    pub id: i32,
    /// Нею вже скористались.
    pub used: bool,
    /// Запис ядра.
    pub body: Vec<u8>,
}

/// Чи нема чого писати.
fn is_empty(reach: &Reach) -> bool {
    reach.body.is_empty() && reach.card.is_empty() && reach.page == 0 && reach.talk.is_none()
}

fn is_thread(db: &Connection, space: i64, room: Room) -> Result<bool, StoreError> {
    if room.topic <= 0 {
        return Ok(false);
    }
    let sql = "SELECT EXISTS (SELECT 1 FROM tg_topic
               WHERE space = ?1 AND chat = ?2 AND id = ?3 AND flags & ?4 <> 0)";
    let mut s = db.prepare_cached(sql)?;
    let place = params![space, room.chat, room.topic, topic_flags::THREAD];
    Ok(s.query_row(place, |r| r.get(0))?)
}

impl Chats<'_> {
    /// Додає до повідомлень кнопки, картки й коментарі: одним запитом на всю частину.
    pub(super) fn reach_out(&self, chat: i64, messages: &mut [Shown]) -> Result<(), StoreError> {
        let ids = messages.iter().map(|m| m.id).filter(|id| *id > 0);
        let ids: Vec<i64> = ids.collect();
        if ids.is_empty() {
            return Ok(());
        }
        let mut s = self.conn.prepare_cached(
            "SELECT id, body, card, page, talk, count, top, seen, who FROM tg_reach
             WHERE space = ?1 AND chat = ?2 AND id IN (SELECT value FROM json_each(?3))",
        )?;
        let rows = s.query_map(params![self.space, chat, listing(ids.into_iter())], |r| {
            let talk = Talk {
                chat: r.get(4)?,
                count: r.get(5)?,
                top: r.get(6)?,
                seen: r.get(7)?,
            };
            let who: Vec<u8> = r.get(8)?;
            let (who, _) = who.as_chunks();
            let reach = Reach {
                body: r.get(1)?,
                who: who
                    .iter()
                    .map(|id| i64::from_le_bytes(*id).into())
                    .collect(),
                card: r.get(2)?,
                page: r.get(3)?,
                talk: (talk.chat != 0).then_some(talk),
                ..Reach::default()
            };
            Ok((r.get::<_, i64>(0)?, reach))
        })?;
        let mut there: BTreeMap<i64, Reach> = rows.collect::<Result<_, _>>()?;
        let named = there.values().flat_map(|reach| &reach.who);
        let named: BTreeSet<i64> = named.map(|who| who.id).collect();
        if !named.is_empty() {
            let mut s = self.conn.prepare_cached(
                "SELECT id, title, flags, iif(flags & ?3 <> 0, layer, 0),
                     iif(flags & ?3 <> 0, tl, x'') FROM tg_peer
                 WHERE space = ?1 AND id IN (SELECT value FROM json_each(?2))",
            )?;
            let place = params![self.space, listing(named), peer_flags::BOT];
            let rows = s.query_map(place, |r| {
                Ok(Who {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    flags: r.get(2)?,
                    bot: (r.get(3)?, r.get(4)?),
                })
            })?;
            let known: Vec<Who> = rows.collect::<Result<_, _>>()?;
            for who in there.values_mut().flat_map(|reach| &mut reach.who) {
                if let Some(known) = known.iter().find(|known| known.id == who.id) {
                    who.clone_from(known);
                }
            }
        }
        for message in messages {
            if let Some(reach) = there.remove(&message.id) {
                message.extra.reach = reach;
            }
        }
        Ok(())
    }

    /// Клавіатура бота в розмові; `None` — немає. `whole` — теми показано одним чатом: діє
    /// найновіша, хоч би в якій темі її прислали.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn board(&self, room: Room, whole: bool) -> Result<Option<Board>, StoreError> {
        let sql = "SELECT id, used, body FROM tg_board
                   WHERE space = ?1 AND chat = ?2 AND (?4 OR topic = ?3) ORDER BY id DESC LIMIT 1";
        let mut s = self.conn.prepare_cached(sql)?;
        let row = s.query_row(params![self.space, room.chat, room.topic, whole], |r| {
            Ok(Board {
                id: r.get(0)?,
                used: r.get(1)?,
                body: r.get(2)?,
            })
        });
        // Порожня найновіша — «сховати», а не «показати попередню».
        Ok(row
            .optional()?
            .filter(|board: &Board| !board.body.is_empty()))
    }

    /// Клавіатурою з повідомлення `id` скористались. `false` — її вже немає або так і було.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn use_board(&mut self, chat: i64, id: i32) -> Result<bool, StoreError> {
        let sql = "UPDATE tg_board SET used = 1
                   WHERE space = ?1 AND chat = ?2 AND id = ?3 AND used = 0";
        let mut s = self.conn.prepare_cached(sql)?;
        Ok(s.execute(params![self.space, chat, id])? != 0)
    }

    /// Чи знає людина, що цей бот бачить набране після його імені.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn trusts_bot(&self, bot: i64) -> Result<bool, StoreError> {
        let sql = "SELECT EXISTS (SELECT 1 FROM tg_inline WHERE space = ?1 AND bot = ?2)";
        let mut s = self.conn.prepare_cached(sql)?;
        Ok(s.query_row([self.space, bot], |r| r.get(0))?)
    }

    /// Людині про це сказано, і вона погодилась.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn trust_bot(&self, bot: i64) -> Result<(), StoreError> {
        let sql = "INSERT OR IGNORE INTO tg_inline VALUES (?1, ?2)";
        self.conn.prepare_cached(sql)?.execute([self.space, bot])?;
        Ok(())
    }

    /// Чи є в чаті без тем така окрема розмова: коментарі, які вже відкривали, або чиєсь
    /// «Збережене».
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn is_thread(&self, room: Room) -> Result<bool, StoreError> {
        is_thread(self.conn, self.space, room)
    }

    /// Теми, у яких є непрочитане не новіше за `upto`: групу з темами читають і одним чатом, а
    /// серверу про прочитане кажуть однаково про кожну.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn unread_topics(&self, chat: i64, upto: i32) -> Result<Vec<Room>, StoreError> {
        let sql = "SELECT t.id FROM tg_topic t WHERE t.space = ?1 AND t.chat = ?2 AND t.unread > 0
                       AND t.read_in < ?3 AND EXISTS (SELECT 1 FROM tg_message m
                           WHERE m.space = ?1 AND m.chat = ?2 AND m.topic = t.id
                               AND m.id > t.read_in AND m.id <= ?3)
                   LIMIT 100";
        let mut s = self.conn.prepare_cached(sql)?;
        let rows = s.query_map(params![self.space, chat, upto], |r| {
            Ok(Room {
                chat,
                topic: r.get(0)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Останні повідомлення чату з «#» у тексті, від найновіших: чи своє і сам текст.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn hashtagged(&self, chat: i64) -> Result<Vec<(bool, String)>, StoreError> {
        // Далі за це не дивимось: підказка не варта того, щоб читати весь чат.
        let sql = "SELECT out, text FROM (SELECT out, text FROM tg_message
                       WHERE space = ?1 AND chat = ?2 ORDER BY id DESC LIMIT 2000)
                   WHERE instr(text, '#') > 0 LIMIT 200";
        let mut s = self.conn.prepare_cached(sql)?;
        let rows = s.query_map([self.space, chat], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Чиє це «Збережене»; 0 — нічиє.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn saved_from(&self, room: Room) -> Result<i64, StoreError> {
        let sql = "SELECT peer FROM tg_topic WHERE space = ?1 AND chat = ?2 AND id = ?3";
        let mut s = self.conn.prepare_cached(sql)?;
        let row = s.query_row(params![self.space, room.chat, room.topic], |r| r.get(0));
        Ok(row.optional()?.unwrap_or(0))
    }

    /// Відкрити коментарі: розмову `room` заводимо, якщо її ще немає. `name` — чий допис.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn open_thread(
        &mut self,
        room: Room,
        name: &str,
        (top, seen, unread): (i32, i32, u32),
    ) -> Result<Touched, StoreError> {
        self.write(0, |w| {
            let sql = "INSERT INTO tg_topic (space, chat, id, title, color, icon, flags, top,
                         counted, read_in, read_out, told, unread, pinned, muted, date)
                     VALUES (?1, ?2, ?3, ?4, 0, 0, ?5, ?6, ?6, ?7, 0, ?7, ?8, 0, NULL, 0)
                     ON CONFLICT DO UPDATE SET title = excluded.title, top = max(top, excluded.top),
                         counted = max(counted, excluded.counted),
                         read_in = max(read_in, excluded.read_in),
                         told = max(told, excluded.told), unread = excluded.unread";
            w.tx.prepare_cached(sql)?.execute(params![
                w.space,
                room.chat,
                room.topic,
                name,
                topic_flags::THREAD,
                top,
                seen,
                unread
            ])?;
            // Сам допис і те, що вже прочитано разом із групою, — теж частина розмови: решту
            // назве сервер, коли її відкриють.
            let sql = "UPDATE tg_message SET topic = ?3, threaded = 1
                       WHERE space = ?1 AND chat = ?2 AND id = ?3 AND topic = 0";
            let place = params![w.space, room.chat, room.topic];
            w.tx.prepare_cached(sql)?.execute(place)?;
            w.show_room(room);
            w.settling.insert(room);
            Ok(())
        })
    }
}

impl Writer<'_> {
    /// Кнопки, картка й коментарі щойно записаного повідомлення.
    pub(super) fn reach(&mut self, m: &Message, topic: i32) -> Result<(), StoreError> {
        let reach = &m.extra.reach;
        if is_empty(reach) {
            let sql = "DELETE FROM tg_reach WHERE space = ?1 AND chat = ?2 AND id = ?3";
            let place = params![self.space, m.chat, m.id];
            self.tx.prepare_cached(sql)?.execute(place)?;
        } else {
            let talk = reach.talk.unwrap_or_default();
            let who: Vec<u8> = reach
                .who
                .iter()
                .flat_map(|who| who.id.to_le_bytes())
                .collect();
            // Прочитане тут новіше за те, що сервер пам'ятав, складаючи відповідь.
            let sql = "INSERT INTO tg_reach VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10,
                           ?11)
                       ON CONFLICT DO UPDATE SET body = excluded.body, who = excluded.who, card = excluded.card,
                           page = excluded.page, talk = excluded.talk, count = excluded.count,
                           top = iif(excluded.top = 0, top, excluded.top),
                           seen = max(seen, excluded.seen)";
            self.tx.prepare_cached(sql)?.execute(params![
                self.space, m.chat, m.id, reach.body, who, reach.card, reach.page, talk.chat,
                talk.count, talk.top, talk.seen,
            ])?;
        }
        let Some(board) = &reach.board else {
            return Ok(());
        };
        let sql = "INSERT INTO tg_board VALUES (?1, ?2, ?3, ?4, 0, ?5)
                   ON CONFLICT DO UPDATE SET used = iif(id = excluded.id AND body = excluded.body,
                           used, 0), id = excluded.id, body = excluded.body
                       WHERE excluded.id >= id";
        let place = params![self.space, m.chat, topic, m.id, board];
        if self.tx.prepare_cached(sql)?.execute(place)? != 0 {
            let chat = m.chat;
            self.touched.boards.insert(Room { chat, topic });
        }
        Ok(())
    }

    /// Сервер дочитав сторінку: картка з'являється в усіх повідомленнях, що її чекали.
    pub(super) fn paged(
        &mut self,
        page: i64,
        card: &[u8],
        file: Option<&File>,
    ) -> Result<(), StoreError> {
        let sql = "UPDATE tg_reach SET card = ?3, page = 0 WHERE space = ?1 AND page = ?2
                   RETURNING chat, id";
        let mut s = self.tx.prepare_cached(sql)?;
        let rows = s.query_map(params![self.space, page, card], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
        let places: Vec<(i64, i32)> = rows.collect::<Result<_, _>>()?;
        drop(s);
        for (chat, id) in places {
            if let Some(file) = file {
                let sql = "UPDATE tg_message SET file = ?4, place = ?5
                           WHERE space = ?1 AND chat = ?2 AND id = ?3";
                let place = params![self.space, chat, id, file.id, file.place];
                self.tx.prepare_cached(sql)?.execute(place)?;
            }
            self.touch(chat, id);
        }
        Ok(())
    }

    /// Скільки тепер коментарів; `None` — сервер цього не сказав.
    pub(super) fn talked(
        &mut self,
        (chat, id): (i64, i32),
        count: Option<u32>,
        (top, seen): (i32, i32),
    ) -> Result<(), StoreError> {
        let sql = "UPDATE tg_reach SET count = coalesce(?4, count),
                       top = iif(?5 = 0, top, ?5), seen = max(seen, ?6)
                   WHERE space = ?1 AND chat = ?2 AND id = ?3 AND talk <> 0
                       AND (count <> coalesce(?4, count) OR ?5 NOT IN (0, top) OR seen < ?6)";
        let place = params![self.space, chat, id, count, top, seen];
        if self.tx.prepare_cached(sql)?.execute(place)? != 0 {
            self.touch(chat, id);
        }
        Ok(())
    }

    /// Чат зник чи змінив вид: окремих розмов у ньому вже немає.
    pub(super) fn drop_threads(&self, chat: i64) -> Result<(), StoreError> {
        let sql = "DELETE FROM tg_topic WHERE space = ?1 AND chat = ?2 AND flags & ?3 <> 0";
        let place = params![self.space, chat, topic_flags::THREAD];
        self.tx.prepare_cached(sql)?.execute(place)?;
        Ok(())
    }

    pub(super) fn flatten(&mut self, chat: i64, on: bool) -> Result<(), StoreError> {
        let sql = "UPDATE tg_dialog SET flat = ?3 WHERE space = ?1 AND chat = ?2 AND flat <> ?3";
        let place = params![self.space, chat, on];
        if self.tx.prepare_cached(sql)?.execute(place)? != 0 {
            self.show_room(chat.into());
        }
        Ok(())
    }

    /// Чи є в чаті без тем окрема розмова: коментарі, які вже відкривали, або чиєсь «Збережене».
    pub(super) fn is_thread(&self, room: Room) -> Result<bool, StoreError> {
        is_thread(self.tx, self.space, room)
    }

    /// Чиє «Збережене»: номер його розмови тут. Нового заводимо одразу — сервер назве його згодом.
    /// Номер, який лишився на повідомленнях забутої розмови, вдруге не роздаємо.
    pub(super) fn saved(&self, chat: i64, peer: i64) -> Result<i32, StoreError> {
        let sql = "SELECT id FROM tg_topic WHERE space = ?1 AND chat = ?2 AND peer = ?3";
        let mut s = self.tx.prepare_cached(sql)?;
        let known = s.query_row([self.space, chat, peer], |r| r.get(0));
        if let Some(id) = known.optional()? {
            return Ok(id);
        }
        let sql = "INSERT INTO tg_topic (space, chat, id, title, color, icon, flags, top, counted,
                     read_in, read_out, told, unread, pinned, muted, date, peer)
                 VALUES (?1, ?2, 1 + max(
                         (SELECT coalesce(max(id), 0) FROM tg_topic WHERE space = ?1 AND chat = ?2),
                         (SELECT coalesce(max(topic), 0) FROM tg_message
                             WHERE space = ?1 AND chat = ?2 AND topic <> 0)),
                     '', 0, 0, ?4, 0, 0, 0, 0, 0, 0, 0, NULL, 0, ?3)
                 RETURNING id";
        let mut s = self.tx.prepare_cached(sql)?;
        let place = params![self.space, chat, peer, topic_flags::THREAD];
        Ok(s.query_row(place, |r| r.get(0))?)
    }

    /// Розмови «Збереженого», від закріплених. `whole` — чого тут немає, того вже немає.
    pub(super) fn all_saved(
        &mut self,
        chat: i64,
        all: &[(i64, i32, bool)],
        whole: bool,
    ) -> Result<(), StoreError> {
        // Рядка самого чату ще може не бути: його повідомлення прийшли з цим переліком, і нове серед
        // них уже нічого не створило б (`AUDIT.md` C224). Решту про чат скаже сервер.
        if !all.is_empty() {
            self.dialog(chat)?;
        }
        let mut named = Vec::with_capacity(all.len());
        for (peer, top, _) in all {
            let id = self.saved(chat, *peer)?;
            let room = Room { chat, topic: id };
            self.update("top = max(top, ?3), counted = max(counted, ?3)", room, *top)?;
            self.settling.insert(room);
            named.push(id);
        }
        let pinned = all.iter().zip(&named).filter(|((.., pinned), _)| *pinned);
        let pinned: Vec<i32> = pinned.map(|(_, id)| *id).collect();
        if whole {
            self.all_topics(chat, &named)?;
        }
        self.topic_pins(chat, &pinned)
    }
}
