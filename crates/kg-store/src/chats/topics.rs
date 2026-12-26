//! Теми груп, чернетки й закріплені повідомлення.

use super::write::Writer;
use super::{
    BTreeMap, BTreeSet, CHANNELS_BELOW, Chats, Draft, GENERAL, Message, OptionalExtension, Quote,
    Room, Shown, SqlRow, Stirs, StoreError, Touched, message_flags, params, peer_flags,
};

/// Стан теми: [`Topic::flags`].
pub mod topic_flags {
    /// Створили ми.
    pub const MINE: u32 = 1;
    /// Закрита: писати можуть лише адміністратори.
    pub const CLOSED: u32 = 1 << 1;
    /// Схована; буває лише «General».
    pub const HIDDEN: u32 = 1 << 2;
    /// Не тема, а розмова в чаті без тем: коментарі до допису чи чиєсь «Збережене».
    pub const THREAD: u32 = 1 << 3;
}

/// Тема, як її бачить сервер.
#[derive(Clone, PartialEq, Eq)]
pub struct Topic {
    /// Де вона.
    pub room: Room,
    /// Назва.
    pub title: String,
    /// Колір значка, RGB.
    pub color: i32,
    /// Емодзі замість значка; 0 — немає.
    pub icon: i64,
    /// [`topic_flags`].
    pub flags: u32,
    /// Останнє повідомлення.
    pub top: i32,
    /// До якого прочитали ми.
    pub read_in: i32,
    /// До якого прочитали нас.
    pub read_out: i32,
    /// Скільки непрочитаних.
    pub unread: u32,
    /// Згадки й реакції, яких не бачили.
    pub stirs: Stirs,
    /// Закріплено.
    pub pinned: bool,
    /// До якого часу мовчить; `None` — як уся група.
    pub muted: Option<i32>,
}

/// Рядок списку тем.
#[derive(Clone, PartialEq, Eq)]
pub struct TopicRow {
    /// Тема.
    pub topic: Topic,
    /// Останнє повідомлення, зокрема ще не надіслане.
    pub last: Option<Shown>,
    /// Чернетка.
    pub draft: Option<Draft>,
    /// Чиє це «Збережене»; 0 — нічиє, це тема.
    pub peer: i64,
}

const TOPIC: &str = "SELECT id, title, color, icon, flags, top, read_in, read_out, unread,
        pinned > 0, muted, mentions, reactions, peer FROM tg_topic WHERE space = ?1 AND chat = ?2";

fn topic(chat: i64, r: &SqlRow<'_>) -> rusqlite::Result<Topic> {
    Ok(Topic {
        room: Room {
            chat,
            topic: r.get(0)?,
        },
        title: r.get(1)?,
        color: r.get(2)?,
        icon: r.get(3)?,
        flags: r.get(4)?,
        top: r.get(5)?,
        read_in: r.get(6)?,
        read_out: r.get(7)?,
        unread: r.get(8)?,
        pinned: r.get(9)?,
        muted: r.get(10)?,
        stirs: Stirs {
            mentions: r.get(11)?,
            reactions: r.get(12)?,
        },
    })
}

const DRAFT: &str = "SELECT chat, topic, text, marks, reply, date, quote, quote_marks, quote_at
    FROM tg_draft WHERE space = ?1";

fn draft(r: &SqlRow<'_>) -> rusqlite::Result<Draft> {
    Ok(Draft {
        room: Room {
            chat: r.get(0)?,
            topic: r.get(1)?,
        },
        text: r.get(2)?,
        marks: r.get(3)?,
        reply: r.get(4)?,
        date: r.get(5)?,
        quote: quote(r, 6)?,
    })
}

/// Фрагмент, на який відповідають: три стовпці від `at`.
pub(super) fn quote(r: &SqlRow<'_>, at: usize) -> rusqlite::Result<Option<Quote>> {
    let text: String = r.get(at)?;
    Ok(if text.is_empty() {
        None
    } else {
        Some(Quote {
            text,
            marks: r.get(at.saturating_add(1))?,
            at: r.get(at.saturating_add(2))?,
        })
    })
}

impl Chats<'_> {
    /// Чи завантажено список тем групи.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn has_topics(&self, chat: i64) -> Result<bool, StoreError> {
        let sql = "SELECT topics FROM tg_dialog WHERE space = ?1 AND chat = ?2";
        let mut s = self.conn.prepare_cached(sql)?;
        let row = s.query_row([self.space, chat], |r| r.get(0));
        Ok(row.optional()?.unwrap_or(false))
    }

    /// Чи відомо, які повідомлення чату закріплено.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn has_pins(&self, chat: i64) -> Result<bool, StoreError> {
        let sql = "SELECT pins FROM tg_dialog WHERE space = ?1 AND chat = ?2";
        let mut s = self.conn.prepare_cached(sql)?;
        let row = s.query_row([self.space, chat], |r| r.get(0));
        Ok(row.optional()?.unwrap_or(false))
    }

    /// Тема; `None` — такої немає.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn topic(&self, room: Room) -> Result<Option<Topic>, StoreError> {
        let mut s = self.conn.prepare_cached(&format!("{TOPIC} AND id = ?3"))?;
        let row = s.query_row(params![self.space, room.chat, room.topic], |r| {
            topic(room.chat, r)
        });
        Ok(row.optional()?)
    }

    /// Рядки списку тем від `first` і скільки їх усього. Схованої «General» немає: її бачать лише
    /// ті, хто керує темами, — `hidden`.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn topics(
        &self,
        chat: i64,
        first: u32,
        count: u16,
        hidden: bool,
    ) -> Result<(u32, Vec<TopicRow>), StoreError> {
        let seen = if hidden {
            "1".to_owned()
        } else {
            format!("flags & {} = 0", topic_flags::HIDDEN)
        };
        let sql =
            format!("SELECT count(*) FROM tg_topic WHERE space = ?1 AND chat = ?2 AND {seen}");
        let total = self
            .conn
            .prepare_cached(&sql)?
            .query_row([self.space, chat], |r| r.get(0))?;
        let sql =
            format!("{TOPIC} AND {seen} ORDER BY pinned DESC, date DESC, id LIMIT ?4 OFFSET ?3");
        let mut s = self.conn.prepare_cached(&sql)?;
        let rows = s.query_map(params![self.space, chat, first, count], |r| {
            Ok((topic(chat, r)?, r.get(13)?))
        })?;
        let rows = rows.map(|row| {
            let (topic, peer) = row?;
            Ok(TopicRow {
                last: self.last(topic.room, topic.top)?,
                draft: self.draft(topic.room)?,
                peer,
                topic,
            })
        });
        Ok((total, rows.collect::<Result<_, StoreError>>()?))
    }

    /// Чернетка розмови; `None` — немає.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn draft(&self, room: Room) -> Result<Option<Draft>, StoreError> {
        let sql = format!("{DRAFT} AND chat = ?2 AND topic = ?3 AND text <> ''");
        let mut s = self.conn.prepare_cached(&sql)?;
        Ok(
            s.query_row(params![self.space, room.chat, room.topic], draft)
                .optional()?,
        )
    }

    /// Чернетки чатів без тем і груп, де теми показано одним чатом: за номером чату.
    pub(super) fn chat_drafts(&self) -> Result<BTreeMap<i64, Draft>, StoreError> {
        let sql = format!(
            "{DRAFT} AND text <> '' AND (topic = 0 OR topic = 1 AND EXISTS (SELECT 1 FROM tg_dialog d
                 WHERE d.space = ?1 AND d.chat = tg_draft.chat AND d.flat <> 0))"
        );
        let mut s = self.conn.prepare_cached(&sql)?;
        let drafts = s.query_map([self.space], draft)?;
        let drafts = drafts.map(|draft| draft.map(|draft| (draft.room.chat, draft)));
        Ok(drafts.collect::<Result<_, _>>()?)
    }

    /// Чернетки, про які сервер ще не знає.
    pub(super) fn untold_drafts(&self) -> Result<Vec<Draft>, StoreError> {
        let mut s = self.conn.prepare_cached(&format!("{DRAFT} AND told = 0"))?;
        let rows = s.query_map([self.space], draft)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Людина набрала й не надіслала; порожній текст — стерла. Повертає її такою, якою записано:
    /// за часом упізнають, чи саме її прийняв сервер. `None` — чернетка вже така.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn set_draft(&mut self, new: &Draft) -> Result<Option<(Touched, Draft)>, StoreError> {
        let mut kept = None;
        let touched = self.write(0, |w| {
            let room = w.room(new.room)?;
            let old = w.any_draft(room)?.map(|(old, _)| old);
            if old.as_ref().is_some_and(|old| old.says(new)) || old.is_none() && new.is_empty() {
                return Ok(());
            }
            let date = old.map_or(0, |old| old.date);
            let draft = Draft {
                room,
                date: new.date.max(date.saturating_add(1)),
                ..new.clone()
            };
            w.put_draft(room, &draft, false)?;
            kept = Some(draft);
            Ok(())
        })?;
        Ok(kept.map(|draft| (touched, draft)))
    }

    /// Закріплені повідомлення розмови, від найновішого, і скільки їх усього. Текст — лише початок.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn pinned(&self, room: Room, limit: u16) -> Result<(u32, Vec<Shown>), StoreError> {
        let only = room.only(3);
        let sql = format!(
            "SELECT id FROM tg_message INDEXED BY tg_message_pinned
             WHERE space = ?1 AND chat = ?2 AND flags & 4096 <> 0{only} ORDER BY id DESC"
        );
        let mut s = self.conn.prepare_cached(&sql)?;
        let rows = s.query_map(params![self.space, room.chat, room.topic], |r| r.get(0))?;
        let ids: Vec<i32> = rows.collect::<Result<_, _>>()?;
        let total = u32::try_from(ids.len()).unwrap_or(u32::MAX);
        let shown = ids.into_iter().take(limit.into());
        let shown = shown.filter_map(|id| self.excerpt(room.chat, id).transpose());
        Ok((total, shown.collect::<Result<_, _>>()?))
    }
}

impl Writer<'_> {
    /// Чи це група з темами. Теми бувають лише в супергрупах, тож про решту й не питаємо.
    pub(super) fn is_forum(&self, chat: i64) -> Result<bool, StoreError> {
        if chat >= CHANNELS_BELOW {
            return Ok(false);
        }
        let sql = "SELECT flags & ?3 <> 0 FROM tg_peer WHERE space = ?1 AND id = ?2";
        let mut s = self.tx.prepare_cached(sql)?;
        let row = s.query_row(params![self.space, chat, peer_flags::FORUM], |r| r.get(0));
        Ok(row.optional()?.unwrap_or(false))
    }

    /// Розмова, як її веде база: сказане в групі з темами без теми — у «General», а поза такими
    /// групами тем немає, лише коментарі й «Збережене» ([`topic_flags::THREAD`]).
    pub(super) fn room(&self, room: Room) -> Result<Room, StoreError> {
        let topic = if self.is_forum(room.chat)? {
            room.topic.max(GENERAL)
        } else if self.is_thread(room)? {
            room.topic
        } else {
            0
        };
        Ok(Room { topic, ..room })
    }

    /// Чи завантажено теми групи: доти змін у них і не чекаємо.
    pub(super) fn has_topics(&self, chat: i64) -> Result<bool, StoreError> {
        let sql = "SELECT topics FROM tg_dialog WHERE space = ?1 AND chat = ?2";
        let mut s = self.tx.prepare_cached(sql)?;
        let row = s.query_row([self.space, chat], |r| r.get(0));
        Ok(row.optional()?.unwrap_or(false))
    }

    /// Розмова в списку змінилась.
    pub(super) fn show_room(&mut self, room: Room) {
        self.touched.list = true;
        self.touched.headers.insert(room.chat);
        if room.topic != 0 {
            self.touched.topics.insert(room.chat);
        }
    }

    pub(super) fn topic(&mut self, new: &Topic) -> Result<(), StoreError> {
        let room = new.room;
        self.touched.unsure_topics.remove(&room);
        let old = self.known(room)?;
        // Повідомлення, новіші за названі сервером, прийшли, поки він відповідав.
        let sql = "SELECT max(id), count(*) FILTER (WHERE out = 0 AND id > ?4 AND id > ?5),
                 count(*) FILTER (WHERE id > ?4 AND flags & ?6 <> 0),
                 count(*) FILTER (WHERE id > ?4 AND flags & ?7 <> 0)
             FROM tg_message WHERE space = ?1 AND chat = ?2 AND topic = ?3";
        let place = params![
            self.space,
            room.chat,
            room.topic,
            new.top,
            new.read_in,
            message_flags::MENTION,
            message_flags::STIRRED
        ];
        let (highest, extra, stirs) = self.tx.prepare_cached(sql)?.query_row(place, |r| {
            let later = Stirs {
                mentions: r.get(2)?,
                reactions: r.get(3)?,
            };
            Ok((r.get::<_, Option<i32>>(0)?, r.get::<_, u32>(1)?, later))
        })?;
        self.tx
            .prepare_cached(
                "INSERT INTO tg_topic (space, chat, id, title, color, icon, flags, top, counted,
                     read_in, read_out, told, unread, pinned, muted, date, mentions, reactions)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?10, ?12, 0, ?13, 0, ?14,
                     ?15)
                 ON CONFLICT DO UPDATE SET title = excluded.title, color = excluded.color,
                     icon = excluded.icon, flags = excluded.flags, top = excluded.top,
                     counted = excluded.counted, read_in = excluded.read_in,
                     read_out = max(read_out, excluded.read_out), told = max(told, excluded.told),
                     unread = excluded.unread, muted = excluded.muted,
                     mentions = excluded.mentions, reactions = excluded.reactions",
            )?
            .execute(params![
                self.space,
                room.chat,
                room.topic,
                new.title,
                new.color,
                new.icon,
                new.flags,
                highest.unwrap_or(0).max(new.top),
                new.top,
                new.read_in,
                new.read_out,
                new.unread.saturating_add(extra),
                new.muted,
                new.stirs.mentions.saturating_add(stirs.mentions),
                new.stirs.reactions.saturating_add(stirs.reactions),
            ])?;
        self.topic_pinned(room, new.pinned)?;
        // Прочитане без зв'язку сервер ще не знає.
        if let Some(old) = old.filter(|old| old.read_in > new.read_in) {
            self.read_here(room, old.read_in)?;
        }
        self.show_room(room);
        self.settling.insert(room);
        Ok(())
    }

    /// Увесь список тем: чого в ньому немає, того вже немає.
    pub(super) fn all_topics(&mut self, chat: i64, all: &[i32]) -> Result<(), StoreError> {
        let sql = "UPDATE tg_dialog SET topics = 1 WHERE space = ?1 AND chat = ?2";
        self.tx.prepare_cached(sql)?.execute([self.space, chat])?;
        let known: Vec<i32> = self
            .tx
            .prepare_cached("SELECT id FROM tg_topic WHERE space = ?1 AND chat = ?2")?
            .query_map([self.space, chat], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        for topic in known.into_iter().filter(|id| !all.contains(id)) {
            self.topic_gone(Room { chat, topic })?;
        }
        // Список забували: тема могла зникнути, поки її рядка тут не було.
        let stood = "DELETE FROM tg_place WHERE space = ?1 AND chat = ?2 AND topic <> 0
                         AND topic NOT IN (SELECT id FROM tg_topic WHERE space = ?1 AND chat = ?2)";
        self.tx.prepare_cached(stood)?.execute([self.space, chat])?;
        self.touched.topics.insert(chat);
        self.settling.insert(chat.into());
        Ok(())
    }

    pub(super) fn topic_gone(&mut self, room: Room) -> Result<(), StoreError> {
        for sql in [
            "DELETE FROM tg_topic WHERE space = ?1 AND chat = ?2 AND id = ?3",
            "DELETE FROM tg_draft WHERE space = ?1 AND chat = ?2 AND topic = ?3",
            "DELETE FROM tg_place WHERE space = ?1 AND chat = ?2 AND topic = ?3",
        ] {
            let place = params![self.space, room.chat, room.topic];
            self.tx.prepare_cached(sql)?.execute(place)?;
        }
        self.touched.unsure_topics.remove(&room);
        self.show_room(room);
        self.settling.insert(room.chat.into());
        Ok(())
    }

    pub(super) fn topic_stale(&mut self, room: Room) -> Result<(), StoreError> {
        if self.has_topics(room.chat)? {
            self.touched.unsure_topics.insert(self.room(room)?);
        }
        Ok(())
    }

    pub(super) fn topic_pinned(&mut self, room: Room, on: bool) -> Result<(), StoreError> {
        // Щойно закріплена — перша, як і з чатами.
        let set = "pinned = CASE WHEN ?3 = 0 THEN 0 WHEN pinned > 0 THEN pinned ELSE
                   (SELECT max(p.pinned) + 1 FROM tg_topic p WHERE p.space = ?1 AND p.chat = ?2) END";
        if self.update(set, room, i32::from(on))? {
            self.show_room(room);
        }
        Ok(())
    }

    pub(super) fn topic_pins(&mut self, chat: i64, order: &[i32]) -> Result<(), StoreError> {
        self.tx
            .prepare_cached("UPDATE tg_topic SET pinned = 0 WHERE space = ?1 AND chat = ?2")?
            .execute([self.space, chat])?;
        for (rank, topic) in (1..).zip(order.iter().rev()) {
            // Нульова тема — це весь чат: його закріплення тут ні до чого.
            if *topic > 0 {
                let room = Room {
                    chat,
                    topic: *topic,
                };
                self.update("pinned = ?3", room, rank)?;
            }
        }
        self.touched.topics.insert(chat);
        Ok(())
    }

    /// Прочитали на іншому пристрої. Скільки лишилось, сервер не каже: або порахуємо самі, або
    /// перепитаємо.
    pub(super) fn topic_read(&mut self, room: Room, upto: i32) -> Result<(), StoreError> {
        if self.is_thread(room)? {
            self.update("told = max(told, ?3)", room, upto)?;
            self.read_here(room, upto)?;
            return Ok(());
        }
        if !self.has_topics(room.chat)? {
            // Лічильник тут — усієї групи, і назве його лише сервер.
            if self.known(room.chat)?.is_some() {
                self.touched.unsure.insert(room.chat);
            }
            return Ok(());
        }
        let Some(known) = self.known(room)? else {
            self.touched.unsure_topics.insert(room);
            return Ok(());
        };
        self.update("told = max(told, ?3)", room, upto)?;
        if upto > known.read_in {
            self.read_here(room, upto)?;
            self.touched.unsure_topics.insert(room);
        }
        Ok(())
    }

    fn take_draft(&mut self, new: &Draft) -> Result<(), StoreError> {
        let room = self.room(new.room)?;
        let Some((old, told)) = self.any_draft(room)? else {
            return if new.text.is_empty() {
                Ok(())
            } else {
                self.touched.drafts.insert(room);
                self.put_draft(room, new, true)
            };
        };
        // Набране тут і ще не прийняте сервером новіше за те, що він пам'ятає.
        if !told && old.date >= new.date {
            return Ok(());
        }
        if !old.says(new) {
            self.touched.drafts.insert(room);
        }
        self.put_draft(room, new, true)
    }

    /// Чернетка з іншого пристрою. Фрагмент у ній, якого тут звірити нема з чим, може бути
    /// підписом одноразового: на диск йому не можна (інваріант 15).
    pub(super) fn server_draft(&mut self, new: &Draft) -> Result<(), StoreError> {
        let quoted = new.quote.is_some() && new.reply != 0;
        if quoted && !self.lasts(new.room.chat, new.reply)? {
            let bare = Draft {
                quote: None,
                ..new.clone()
            };
            return self.take_draft(&bare);
        }
        self.take_draft(new)
    }

    /// Чернетка розмови, зокрема порожня, і чи знає про неї сервер.
    fn any_draft(&self, room: Room) -> Result<Option<(Draft, bool)>, StoreError> {
        let sql = "SELECT chat, topic, text, marks, reply, date, quote, quote_marks, quote_at, told
                   FROM tg_draft WHERE space = ?1 AND chat = ?2 AND topic = ?3";
        let mut s = self.tx.prepare_cached(sql)?;
        let row = s.query_row(params![self.space, room.chat, room.topic], |r| {
            Ok((draft(r)?, r.get(9)?))
        });
        Ok(row.optional()?)
    }

    fn put_draft(&mut self, room: Room, new: &Draft, told: bool) -> Result<(), StoreError> {
        if told && new.text.is_empty() {
            return self.drop_draft(room);
        }
        let quote = new.quote.clone().unwrap_or_default();
        self.tx
            .prepare_cached(
                "INSERT OR REPLACE INTO tg_draft (space, chat, topic, text, marks, reply, date, told,
                     quote, quote_marks, quote_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            )?
            .execute(params![
                self.space, room.chat, room.topic, new.text, new.marks, new.reply, new.date, told,
                quote.text, quote.marks, quote.at
            ])?;
        self.show_room(room);
        self.settling.insert(room);
        Ok(())
    }

    /// Стирає чернетку, про що серверу ще треба сказати. `None` — її й не було.
    pub(super) fn empty_draft(
        &mut self,
        room: Room,
        date: i32,
    ) -> Result<Option<Draft>, StoreError> {
        let sql = "SELECT date FROM tg_draft WHERE space = ?1 AND chat = ?2 AND topic = ?3";
        let place = params![self.space, room.chat, room.topic];
        let old = self.tx.prepare_cached(sql)?.query_row(place, |r| r.get(0));
        let Some(old) = old.optional()? else {
            return Ok(None);
        };
        let old: i32 = old;
        let draft = Draft {
            room,
            text: String::new(),
            marks: Vec::new(),
            reply: 0,
            quote: None,
            date: date.max(old.saturating_add(1)),
        };
        self.put_draft(room, &draft, false)?;
        Ok(Some(draft))
    }

    /// Чернетки більше немає, і сервер про це знає чи ось-ось дізнається.
    pub(super) fn drop_draft(&mut self, room: Room) -> Result<(), StoreError> {
        let sql = "DELETE FROM tg_draft WHERE space = ?1 AND chat = ?2 AND topic = ?3";
        let place = params![self.space, room.chat, room.topic];
        if self.tx.prepare_cached(sql)?.execute(place)? != 0 {
            self.show_room(room);
            self.settling.insert(room);
        }
        Ok(())
    }

    pub(super) fn draft_told(&self, room: Room, date: i32) -> Result<(), StoreError> {
        let room = self.room(room)?;
        let place = params![self.space, room.chat, room.topic, date];
        // Поки відповідь ішла, могли набрати далі: та чернетка ще не доставлена.
        for sql in [
            "DELETE FROM tg_draft
             WHERE space = ?1 AND chat = ?2 AND topic = ?3 AND date = ?4 AND text = ''",
            "UPDATE tg_draft SET told = 1
             WHERE space = ?1 AND chat = ?2 AND topic = ?3 AND date = ?4",
        ] {
            self.tx.prepare_cached(sql)?.execute(place)?;
        }
        Ok(())
    }

    pub(super) fn pinned_messages(
        &mut self,
        chat: i64,
        ids: &[i32],
        on: bool,
    ) -> Result<(), StoreError> {
        for id in ids {
            let sql = "UPDATE tg_message SET flags = iif(?4, flags | ?5, flags & ~?5)
                       WHERE space = ?1 AND chat = ?2 AND id = ?3";
            let place = params![self.space, chat, id, on, message_flags::PINNED];
            if self.tx.prepare_cached(sql)?.execute(place)? != 0 {
                self.touched
                    .messages
                    .entry((chat, (*id).into()))
                    .or_insert(0);
            } else if on {
                self.touched.unsure_pins.insert(chat);
            }
        }
        self.touched.pins.insert(chat);
        Ok(())
    }

    /// Усі закріплені. Самі повідомлення можуть стояти посеред ще не завантаженої історії: пропуск
    /// перед ними лишається пропуском.
    pub(super) fn all_pinned(&mut self, chat: i64, all: &[Message]) -> Result<(), StoreError> {
        for m in all.iter().filter(|m| m.chat == chat) {
            self.top(m)?;
        }
        let named: BTreeSet<i32> = all.iter().map(|m| m.id).collect();
        let known: Vec<i32> = self
            .tx
            .prepare_cached(
                "SELECT id FROM tg_message INDEXED BY tg_message_pinned
                 WHERE space = ?1 AND chat = ?2 AND flags & 4096 <> 0",
            )?
            .query_map([self.space, chat], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        let gone: Vec<i32> = known.into_iter().filter(|id| !named.contains(id)).collect();
        self.pinned_messages(chat, &gone, false)?;
        let named: Vec<i32> = named.into_iter().collect();
        self.pinned_messages(chat, &named, true)?;
        self.touched.unsure_pins.remove(&chat);
        let sql = "UPDATE tg_dialog SET pins = 1 WHERE space = ?1 AND chat = ?2";
        self.tx.prepare_cached(sql)?.execute([self.space, chat])?;
        Ok(())
    }

    /// Група стала з темами чи перестала: тем у збережених повідомлень немає або вони вже зайві.
    pub(super) fn renew_forum(&mut self, chat: i64, was: bool) -> Result<(), StoreError> {
        if self.is_forum(chat)? != was && self.known(chat)?.is_some() {
            self.forget(Some(chat))?;
            self.drop_threads(chat)?;
            // Ненадіслане переходить у «General» і назад. Лишене на старому місці, воно йшло б
            // серверу знову й знову: відповідь називає вже нове.
            let gone = "DELETE FROM tg_draft WHERE space = ?1 AND chat = ?2
                            AND (told = 1 OR topic NOT IN (0, 1))";
            self.tx.prepare_cached(gone)?.execute([self.space, chat])?;
            let moved = "UPDATE OR REPLACE tg_draft SET topic = ?3 WHERE space = ?1 AND chat = ?2";
            let place = params![self.space, chat, if was { 0 } else { GENERAL }];
            self.tx.prepare_cached(moved)?.execute(place)?;
            // Місце в групі без тем у групі з темами нічого не значить, і навпаки.
            let stood = "DELETE FROM tg_place WHERE space = ?1 AND chat = ?2";
            self.tx.prepare_cached(stood)?.execute([self.space, chat])?;
            self.touched.unsure.insert(chat);
        }
        Ok(())
    }
}
