//! Те, що є не в кожного повідомлення: реакції, опитування, звання автора.
//!
//! Окремі таблиці, а не стовпці `tg_message`: реакції й голоси міняються, коли саме повідомлення
//! лишається тим самим, а опитування одне на всі чати, куди його переслали. Рядки зникають разом
//! із повідомленням — тригером: видаляють його в багатьох місцях, і забути одне не можна.

use std::collections::BTreeMap;

use super::reach::Reach;
use super::read::{Shown, listing};
use super::write::Writer;
use super::{Chats, Message, OptionalExtension, StoreError, message_flags, params};

/// Міграція 7. `mine` — котра з наших ця реакція: більша — новіша, `NULL` — не наша. `voters` —
/// `NULL`: сервер не каже, доки не проголосуєш. `option` — чим відповідь називає сервер.
///
/// Збережена до неї історія цього не має, тож перепитується частинами, як і в міграції 6.
pub(crate) const MIGRATION: &str = "\
CREATE TABLE tg_extra (
    space INTEGER NOT NULL,
    chat INTEGER NOT NULL,
    id INTEGER NOT NULL,
    rank TEXT NOT NULL,
    poll INTEGER,
    PRIMARY KEY (space, chat, id)
) STRICT, WITHOUT ROWID;
CREATE INDEX tg_extra_poll ON tg_extra (space, poll) WHERE poll IS NOT NULL;
CREATE TABLE tg_reaction (
    space INTEGER NOT NULL,
    chat INTEGER NOT NULL,
    id INTEGER NOT NULL,
    place INTEGER NOT NULL,
    emoji TEXT NOT NULL,
    custom INTEGER NOT NULL,
    count INTEGER NOT NULL CHECK (count >= 0),
    mine INTEGER,
    PRIMARY KEY (space, chat, id, place)
) STRICT, WITHOUT ROWID;
CREATE TABLE tg_poll (
    space INTEGER NOT NULL,
    id INTEGER NOT NULL,
    question TEXT NOT NULL,
    flags INTEGER NOT NULL,
    closes INTEGER NOT NULL,
    total INTEGER NOT NULL CHECK (total >= 0),
    solution TEXT NOT NULL,
    PRIMARY KEY (space, id)
) STRICT, WITHOUT ROWID;
CREATE TABLE tg_answer (
    space INTEGER NOT NULL,
    poll INTEGER NOT NULL,
    place INTEGER NOT NULL,
    text TEXT NOT NULL,
    option BLOB NOT NULL,
    voters INTEGER,
    flags INTEGER NOT NULL,
    PRIMARY KEY (space, poll, place)
) STRICT, WITHOUT ROWID;
CREATE TRIGGER tg_message_bare AFTER DELETE ON tg_message BEGIN
    DELETE FROM tg_reaction WHERE space = OLD.space AND chat = OLD.chat AND id = OLD.id;
    DELETE FROM tg_extra WHERE space = OLD.space AND chat = OLD.chat AND id = OLD.id;
END;
CREATE TRIGGER tg_extra_gone AFTER DELETE ON tg_extra WHEN OLD.poll IS NOT NULL BEGIN
    DELETE FROM tg_poll WHERE space = OLD.space AND id = OLD.poll
        AND NOT EXISTS (SELECT 1 FROM tg_extra WHERE space = OLD.space AND poll = OLD.poll);
END;
CREATE TRIGGER tg_poll_gone AFTER DELETE ON tg_poll BEGIN
    DELETE FROM tg_answer WHERE space = OLD.space AND poll = OLD.id;
END;
UPDATE tg_message SET joined = 0, threaded = 0 WHERE cell IS NULL;";

/// Властивості опитування: [`Poll::flags`].
pub mod poll_flags {
    /// Закрите: більше не голосують.
    pub const CLOSED: u32 = 1;
    /// Видно, хто як проголосував.
    pub const PUBLIC: u32 = 1 << 1;
    /// Кілька відповідей.
    pub const MULTIPLE: u32 = 1 << 2;
    /// Вікторина: є правильна відповідь.
    pub const QUIZ: u32 = 1 << 3;
    /// Передумати не можна.
    pub const FINAL: u32 = 1 << 4;
    /// Результати — лише після закриття.
    pub const HIDDEN: u32 = 1 << 5;
    /// Створили ми.
    pub const MINE: u32 = 1 << 6;
    /// Голосують лише давні підписники.
    pub const SUBSCRIBERS: u32 = 1 << 7;
    /// Голосують лише з названих країн.
    pub const COUNTRIES: u32 = 1 << 8;
}

/// Властивості відповіді: [`Answer::flags`].
pub mod answer_flags {
    /// Наш голос.
    pub const CHOSEN: u32 = 1;
    /// Правильна.
    pub const CORRECT: u32 = 1 << 1;
}

/// Подробиці повідомлення.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Extra {
    /// Звання автора в групі: «admin» чи своє слово власника групи (F73).
    pub rank: String,
    /// Реакції, від найчастішої.
    pub reactions: Vec<Reaction>,
    /// Котрі з реакцій наші, сервер не сказав.
    pub min: bool,
    /// Опитування.
    pub poll: Option<Poll>,
    /// Кнопки, картка, коментарі.
    pub reach: Reach,
}

/// Чим саме відреагували.
#[derive(Clone, PartialEq, Eq)]
pub enum Mark {
    /// Звичайним емодзі.
    Emoji(String),
    /// Своїм емодзі, номер його документа.
    Custom(i64),
    /// Зіркою.
    Paid,
}

/// Реакція.
#[derive(Clone, PartialEq, Eq)]
pub struct Reaction {
    /// Чим.
    pub mark: Mark,
    /// Скільки таких.
    pub count: u32,
    /// Наша, і котра з наших: більша — новіша.
    pub mine: Option<i32>,
}

/// Опитування.
#[derive(Clone, PartialEq, Eq)]
pub struct Poll {
    /// Номер: спільний для всіх чатів, куди його переслали.
    pub id: i64,
    /// Питання.
    pub question: String,
    /// [`poll_flags`].
    pub flags: u32,
    /// Коли закриється, Unix; 0 — само не закриється.
    pub closes: i32,
    /// Відповіді.
    pub answers: Vec<Answer>,
    /// Що сталось із голосами.
    pub votes: Votes,
}

/// Відповідь.
#[derive(Clone, PartialEq, Eq)]
pub struct Answer {
    /// Текст.
    pub text: String,
    /// Чим її називає сервер.
    pub option: Vec<u8>,
    /// Скільки голосів; `None` — сервер ще не каже.
    pub voters: Option<u32>,
    /// [`answer_flags`].
    pub flags: u32,
}

/// Голоси, як їх назвав сервер.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Votes {
    /// Неповні: котрі з них наші й котрі правильні, не сказано.
    pub min: bool,
    /// Скільки людей проголосувало; `None` — не сказано.
    pub total: Option<u32>,
    /// Пояснення вікторини; `None` — не сказано.
    pub solution: Option<String>,
    /// Відповідь, скільки голосів і [`answer_flags`].
    pub answers: Vec<(Vec<u8>, Option<u32>, u32)>,
}

impl Mark {
    fn parts(&self) -> (&str, i64) {
        match self {
            Self::Emoji(emoji) => (emoji, 0),
            Self::Custom(id) => ("", *id),
            Self::Paid => ("", 0),
        }
    }

    fn of(emoji: String, custom: i64) -> Self {
        match (emoji.is_empty(), custom) {
            (false, _) => Self::Emoji(emoji),
            (true, 0) => Self::Paid,
            (true, id) => Self::Custom(id),
        }
    }
}

impl Poll {
    /// Чи наш голос уже тут.
    #[must_use]
    pub fn is_voted(&self) -> bool {
        let chosen = |answer: &Answer| answer.flags & answer_flags::CHOSEN != 0;
        self.answers.iter().any(chosen)
    }
}

impl Chats<'_> {
    /// Додає подробиці до повідомлень, які показують цілими: по запиту на таблицю, а не на
    /// повідомлення.
    pub(super) fn dress(&self, chat: i64, messages: &mut [Shown]) -> Result<(), StoreError> {
        // Ненадіслане подробиць не має.
        let ids = messages.iter().map(|m| m.id).filter(|id| *id > 0);
        let mut there: BTreeMap<i64, Extra> = ids.map(|id| (id, Extra::default())).collect();
        if there.is_empty() {
            return Ok(());
        }
        let place = params![self.space, chat, listing(there.keys().copied())];
        let mut s = self.conn.prepare_cached(
            "SELECT id, rank, poll FROM tg_extra WHERE space = ?1 AND chat = ?2
                 AND id IN (SELECT value FROM json_each(?3))",
        )?;
        let mut rows = s.query(place)?;
        while let Some(r) = rows.next()? {
            if let Some(extra) = there.get_mut(&r.get(0)?) {
                extra.rank = r.get(1)?;
                let poll: Option<i64> = r.get(2)?;
                extra.poll = poll.map(|id| self.poll(id)).transpose()?.flatten();
            }
        }
        let mut s = self.conn.prepare_cached(
            "SELECT id, emoji, custom, count, mine FROM tg_reaction WHERE space = ?1 AND chat = ?2
                 AND id IN (SELECT value FROM json_each(?3)) ORDER BY id, place",
        )?;
        let mut rows = s.query(place)?;
        while let Some(r) = rows.next()? {
            if let Some(extra) = there.get_mut(&r.get(0)?) {
                extra.reactions.push(Reaction {
                    mark: Mark::of(r.get(1)?, r.get(2)?),
                    count: r.get(3)?,
                    mine: r.get(4)?,
                });
            }
        }
        for message in messages {
            if let Some(extra) = there.remove(&message.id) {
                message.extra = extra;
            }
        }
        Ok(())
    }

    /// Повідомлення, як його прислав сервер, і версія схеми, у якій воно записане. У секретних
    /// чатів такого немає.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn raw(&self, chat: i64, id: i64) -> Result<Option<(i32, Vec<u8>)>, StoreError> {
        let sql = "SELECT layer, tl FROM tg_message
                   WHERE space = ?1 AND chat = ?2 AND id = ?3 AND cell IS NULL";
        let mut s = self.conn.prepare_cached(sql)?;
        let row = s.query_row([self.space, chat, id], |r| Ok((r.get(0)?, r.get(1)?)));
        Ok(row.optional()?)
    }

    /// Людина, група чи канал, як їх прислав сервер.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn raw_peer(&self, id: i64) -> Result<Option<(i32, Vec<u8>)>, StoreError> {
        let sql = "SELECT layer, tl FROM tg_peer WHERE space = ?1 AND id = ?2";
        let mut s = self.conn.prepare_cached(sql)?;
        let row = s.query_row([self.space, id], |r| Ok((r.get(0)?, r.get(1)?)));
        Ok(row.optional()?)
    }

    /// Ми самі, як нас прислав сервер: `kind` — вид чату з собою.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn raw_own(&self, kind: u8) -> Result<Option<(i32, Vec<u8>)>, StoreError> {
        let sql = "SELECT layer, tl FROM tg_peer WHERE space = ?1 AND kind = ?2 LIMIT 1";
        let mut s = self.conn.prepare_cached(sql)?;
        let row = s.query_row(params![self.space, kind], |r| Ok((r.get(0)?, r.get(1)?)));
        Ok(row.optional()?)
    }

    /// Чужі повідомлення з реакціями між двома номерами, від найновішого: про них перепитують.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn reacted(
        &self,
        chat: i64,
        (first, last): (i64, i64),
        limit: u32,
    ) -> Result<Vec<i32>, StoreError> {
        let mut s = self.conn.prepare_cached(
            "SELECT DISTINCT r.id FROM tg_reaction r
             JOIN tg_message m ON m.space = r.space AND m.chat = r.chat AND m.id = r.id
             WHERE r.space = ?1 AND r.chat = ?2 AND r.id BETWEEN ?3 AND ?4 AND NOT m.out
             ORDER BY r.id DESC LIMIT ?5",
        )?;
        let place = params![self.space, chat, first, last, limit];
        let ids = s.query_map(place, |r| r.get(0))?;
        Ok(ids.collect::<Result<_, _>>()?)
    }

    fn poll(&self, id: i64) -> Result<Option<Poll>, StoreError> {
        let mut s = self.conn.prepare_cached(
            "SELECT question, flags, closes, total, solution FROM tg_poll
             WHERE space = ?1 AND id = ?2",
        )?;
        let poll = s.query_row([self.space, id], |r| {
            Ok(Poll {
                id,
                question: r.get(0)?,
                flags: r.get(1)?,
                closes: r.get(2)?,
                answers: Vec::new(),
                votes: Votes {
                    total: r.get(3)?,
                    solution: r.get(4)?,
                    ..Votes::default()
                },
            })
        });
        let Some(mut poll) = poll.optional()? else {
            return Ok(None);
        };
        let mut s = self.conn.prepare_cached(
            "SELECT text, option, voters, flags FROM tg_answer
             WHERE space = ?1 AND poll = ?2 ORDER BY place",
        )?;
        let rows = s.query_map([self.space, id], |r| {
            Ok(Answer {
                text: r.get(0)?,
                option: r.get(1)?,
                voters: r.get(2)?,
                flags: r.get(3)?,
            })
        })?;
        poll.answers = rows.collect::<Result<_, _>>()?;
        Ok(Some(poll))
    }
}

impl Writer<'_> {
    /// Подробиці щойно записаного повідомлення: ті, що були, більше не дійсні.
    pub(super) fn extra(&mut self, m: &Message) -> Result<(), StoreError> {
        let (chat, id) = (m.chat, m.id);
        let poll = m.extra.poll.as_ref();
        // Опитування було інше: прибрати його вміє лише видалення рядка.
        let sql = "DELETE FROM tg_extra
                   WHERE space = ?1 AND chat = ?2 AND id = ?3 AND poll IS NOT ?4";
        let mut s = self.tx.prepare_cached(sql)?;
        s.execute(params![self.space, chat, id, poll.map(|p| p.id)])?;
        if let Some(poll) = poll {
            self.poll(poll)?;
        }
        if m.extra.rank.is_empty() && poll.is_none() {
            let sql = "DELETE FROM tg_extra WHERE space = ?1 AND chat = ?2 AND id = ?3";
            let mut s = self.tx.prepare_cached(sql)?;
            s.execute(params![self.space, chat, id])?;
        } else {
            let sql = "INSERT INTO tg_extra VALUES (?1, ?2, ?3, ?4, ?5)
                       ON CONFLICT DO UPDATE SET rank = excluded.rank, poll = excluded.poll";
            let mut s = self.tx.prepare_cached(sql)?;
            s.execute(params![
                self.space,
                chat,
                id,
                m.extra.rank,
                poll.map(|p| p.id)
            ])?;
        }
        self.set_reactions(chat, id, m.extra.min, &m.extra.reactions)
    }

    /// `min` — котрі з них наші, сервер не сказав: лишаються ті, що були.
    fn set_reactions(
        &self,
        chat: i64,
        id: i32,
        min: bool,
        all: &[Reaction],
    ) -> Result<(), StoreError> {
        let mut all = all.to_vec();
        if min {
            let mut s = self.tx.prepare_cached(
                "SELECT mine FROM tg_reaction WHERE space = ?1 AND chat = ?2 AND id = ?3
                     AND emoji = ?4 AND custom = ?5",
            )?;
            for one in &mut all {
                let (emoji, custom) = one.mark.parts();
                let place = params![self.space, chat, id, emoji, custom];
                let mine = s.query_row(place, |r| r.get(0)).optional()?;
                one.mine = mine.flatten();
            }
        }
        let sql = "DELETE FROM tg_reaction WHERE space = ?1 AND chat = ?2 AND id = ?3";
        let mut s = self.tx.prepare_cached(sql)?;
        s.execute(params![self.space, chat, id])?;
        let sql = "INSERT INTO tg_reaction VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)";
        let mut s = self.tx.prepare_cached(sql)?;
        for (place, one) in (0_u32..).zip(&all) {
            let (emoji, custom) = one.mark.parts();
            let (count, mine) = (one.count, one.mine);
            s.execute(params![
                self.space, chat, id, place, emoji, custom, count, mine
            ])?;
        }
        Ok(())
    }

    /// Нові реакції без самого повідомлення.
    pub(super) fn reacted(
        &mut self,
        chat: i64,
        id: i32,
        (min, all): (bool, &[Reaction]),
        fresh: Option<bool>,
    ) -> Result<(), StoreError> {
        if !self.has(chat, id)? {
            // Старе, якого тут немає: скільки таких тепер, знає сервер.
            if fresh == Some(true) {
                self.doubt_stirs(chat, 0);
            }
            return Ok(());
        }
        self.set_reactions(chat, id, min, all)?;
        if let Some(fresh) = fresh {
            let flag = message_flags::STIRRED;
            let now = self.unseen(chat, id, if fresh { flag } else { 0 })?;
            self.set_stirs(chat, id, flag, now)?;
        }
        self.touch(chat, id);
        Ok(())
    }

    fn poll(&mut self, poll: &Poll) -> Result<(), StoreError> {
        let sql = "INSERT INTO tg_poll VALUES (?1, ?2, ?3, ?4, ?5, 0, '')
                   ON CONFLICT DO UPDATE SET question = excluded.question,
                       flags = excluded.flags, closes = excluded.closes";
        let mut s = self.tx.prepare_cached(sql)?;
        s.execute(params![
            self.space,
            poll.id,
            poll.question,
            poll.flags,
            poll.closes
        ])?;
        let count = u32::try_from(poll.answers.len()).unwrap_or(u32::MAX);
        let sql = "DELETE FROM tg_answer WHERE space = ?1 AND poll = ?2 AND place >= ?3";
        let mut s = self.tx.prepare_cached(sql)?;
        s.execute(params![self.space, poll.id, count])?;
        // Інша відповідь на тому самому місці — уже не та, за яку голосували.
        let sql = "INSERT INTO tg_answer VALUES (?1, ?2, ?3, ?4, ?5, NULL, 0)
                   ON CONFLICT DO UPDATE SET text = excluded.text, option = excluded.option,
                       voters = iif(option = excluded.option, voters, NULL),
                       flags = iif(option = excluded.option, flags, 0)";
        let mut s = self.tx.prepare_cached(sql)?;
        for (place, answer) in (0_u32..).zip(&poll.answers) {
            s.execute(params![
                self.space,
                poll.id,
                place,
                answer.text,
                answer.option
            ])?;
        }
        self.votes(poll.id, &poll.votes)
    }

    fn votes(&self, poll: i64, votes: &Votes) -> Result<(), StoreError> {
        let sql = "UPDATE tg_poll SET total = coalesce(?3, total),
                       solution = coalesce(?4, solution) WHERE space = ?1 AND id = ?2";
        let mut s = self.tx.prepare_cached(sql)?;
        s.execute(params![self.space, poll, votes.total, votes.solution])?;
        if !votes.min {
            // Голос забрали: повний перелік без нього це й каже.
            let sql =
                "UPDATE tg_answer SET voters = NULL, flags = 0 WHERE space = ?1 AND poll = ?2";
            self.tx.prepare_cached(sql)?.execute([self.space, poll])?;
        }
        let sql = "UPDATE tg_answer SET voters = coalesce(?4, voters), flags = iif(?5, flags, ?6)
                   WHERE space = ?1 AND poll = ?2 AND option = ?3";
        let mut s = self.tx.prepare_cached(sql)?;
        for (option, voters, flags) in &votes.answers {
            s.execute(params![self.space, poll, option, voters, votes.min, flags])?;
        }
        Ok(())
    }

    /// Новина про опитування: саме воно, якщо змінилось, і голоси.
    pub(super) fn polled(
        &mut self,
        id: i64,
        poll: Option<&Poll>,
        votes: &Votes,
    ) -> Result<(), StoreError> {
        let sql = "SELECT chat, id FROM tg_extra WHERE space = ?1 AND poll = ?2";
        let mut s = self.tx.prepare_cached(sql)?;
        let rows = s.query_map([self.space, id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let places: Vec<(i64, i32)> = rows.collect::<Result<_, _>>()?;
        // Опитування, якого ніхто не показує, лишилось би в базі назавжди.
        if places.is_empty() {
            return Ok(());
        }
        match poll {
            Some(poll) => self.poll(poll)?,
            None => self.votes(id, votes)?,
        }
        for (chat, id) in places {
            self.touch(chat, id);
        }
        Ok(())
    }
}
