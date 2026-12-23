//! Запис: зміни від сервера, черга надсилання, строки.

use super::{
    BTreeSet, CHANNELS_BELOW, Change, ChannelState, Chats, Dialog, File, Load, MediaId, Message,
    OUTBOX_MAX, OptionalExtension, Outgoing, Peer, Snapshot, StoreError, SyncState, Touched,
    Transaction, message_flags, params, secret_id,
};

/// Стільки повідомлень зі строком стирає одна транзакція.
const EXPIRED_MAX: u32 = 500;

impl Chats<'_> {
    /// Записує зміни однією транзакцією. `layer` — шар сирих об'єктів.
    ///
    /// # Errors
    /// Помилка SQLite: не записано нічого.
    pub fn apply(&mut self, layer: i32, changes: &[Change]) -> Result<Touched, StoreError> {
        // «Відкрито» — останніми: у різниці сервер кладе їх перед повідомленнями, про які йдеться,
        // і без рядка в базі новина пропала б (`AUDIT.md` U28).
        let late =
            |change: &&Change| matches!(change, Change::Opened { .. } | Change::Heard { .. });
        self.write(layer, |w| {
            let mut first = changes.iter().filter(|change| !late(change));
            first.try_for_each(|change| w.one(change))?;
            changes
                .iter()
                .filter(late)
                .try_for_each(|change| w.one(change))
        })
    }

    /// Людина прочитала до `upto`. `false` — уже було прочитано.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn read_up_to(&mut self, chat: i64, upto: i32) -> Result<(Touched, bool), StoreError> {
        let mut fresh = false;
        let touched = self.write(0, |w| {
            fresh = w.read_here(chat, upto)?;
            Ok(())
        })?;
        Ok((touched, fresh))
    }

    /// Ставить повідомлення в чергу, усі або жодного: половина альбому — уже інший альбом. `None` —
    /// черга повна. Другим — їхні номери в ній.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn enqueue(
        &mut self,
        all: &[Outgoing],
        date: i32,
    ) -> Result<Option<(Touched, Vec<i64>)>, StoreError> {
        let more = u32::try_from(all.len()).unwrap_or(u32::MAX);
        let mut taken = None;
        let touched = self.write(0, |w| {
            let waiting: u32 = w.tx.query_row(
                "SELECT count(*) FROM tg_outbox WHERE space = ?1",
                [w.space],
                |r| r.get(0),
            )?;
            if waiting.saturating_add(more) > OUTBOX_MAX {
                return Ok(());
            }
            let nums = all.iter().map(|new| w.enqueue(new, date));
            taken = Some(nums.collect::<Result<_, _>>()?);
            Ok(())
        })?;
        Ok(taken.map(|nums| (touched, nums)))
    }

    /// Знову ставить у чергу те, у чому сервер відмовив. `id` — від'ємний. Решта альбому, якщо він
    /// був, уже надіслана чи чекає свого «ще раз», тож це повідомлення йде саме.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn retry(&mut self, chat: i64, id: i64) -> Result<Option<(Touched, Outgoing)>, StoreError> {
        let mut found = None;
        let touched = self.write(0, |w| {
            found = w.queued(chat, id, true)?;
            if let Some(out) = &mut found {
                out.album = None;
                w.tx.prepare("UPDATE tg_outbox SET failed = 0, album = NULL WHERE num = -?1")?
                    .execute([id])?;
                w.touched.messages.insert((chat, id), 0);
                w.touched.list = true;
            }
            Ok(())
        })?;
        Ok(found.map(|out| (touched, out)))
    }

    /// Одноразове жило лише в пам'яті попереднього розблокування: надіслати його вже нічим.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn fail_lost(&self) -> Result<(), StoreError> {
        let sql = "UPDATE tg_outbox SET failed = 1
                   WHERE space = ?1 AND content != 0 AND media IS NULL";
        self.conn.prepare(sql)?.execute([self.space])?;
        Ok(())
    }

    /// Право звертатись до чату; `None` — невідоме.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn hash(&self, chat: i64) -> Result<Option<i64>, StoreError> {
        let sql = "SELECT hash FROM tg_peer WHERE space = ?1 AND id = ?2";
        let mut s = self.conn.prepare(sql)?;
        let row = s.query_row([self.space, chat], |r| r.get(0));
        Ok(row.optional()?.flatten())
    }

    /// Прибирає ненадіслане. Його число — щоб і мережа його не надсилала.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn cancel(&mut self, chat: i64, id: i64) -> Result<Option<(Touched, i64)>, StoreError> {
        let mut random = None;
        let touched = self.write(0, |w| {
            random = w.queued(chat, id, false)?.map(|out| out.random);
            if random.is_some() {
                w.tx.prepare("DELETE FROM tg_outbox WHERE num = -?1")?
                    .execute([id])?;
                w.touched.gone.insert((chat, id));
                w.settling.insert(chat);
                w.touched.list = true;
                // Чату в списку вже немає, а тримало його лише ненадіслане.
                if w.known(chat)?.is_some_and(|dialog| dialog.top == 0) {
                    w.drop_dialog(chat)?;
                }
            }
            Ok(())
        })?;
        Ok(random.map(|random| (touched, random)))
    }

    /// Стирає повідомлення, чий строк минув, і каже, коли наступний.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn expire(&mut self, now: i32) -> Result<(Touched, Option<i32>), StoreError> {
        let next = |chats: &Self| {
            let next = "SELECT min(expires) FROM tg_message INDEXED BY tg_message_expires
                        WHERE expires IS NOT NULL AND space = ?1";
            chats
                .conn
                .query_row(next, [chats.space], |r| r.get::<_, Option<i32>>(0))
        };
        let first = next(self)?;
        if first.is_none_or(|first| first > now) {
            return Ok((Touched::default(), first));
        }
        let touched = self.write(0, |w| {
            let sql = "SELECT chat, id FROM tg_message INDEXED BY tg_message_expires
                       WHERE expires <= ?2 AND space = ?1 LIMIT ?3";
            let mut s = w.tx.prepare(sql)?;
            let rows = s.query_map(params![w.space, now, EXPIRED_MAX], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
            let dead: Vec<(i64, i32)> = rows.collect::<Result<_, _>>()?;
            dead.into_iter()
                .try_for_each(|(chat, id)| w.remove(chat, id))
        })?;
        Ok((touched, next(self)?))
    }

    /// Де ми в потоці подій; `None` — акаунт ще нічого не чув.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn sync_state(&self) -> Result<Option<SyncState>, StoreError> {
        let sql = "SELECT pts, qts, date, seq FROM tg_sync WHERE space = ?1";
        let state = self.conn.query_row(sql, [self.space], |r| {
            Ok(SyncState {
                pts: r.get(0)?,
                qts: r.get(1)?,
                date: r.get(2)?,
                seq: r.get(3)?,
            })
        });
        Ok(state.optional()?)
    }

    /// Усе, з чого починає мережа.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn snapshot(&self) -> Result<Snapshot, StoreError> {
        let listed = "SELECT listed FROM tg_sync WHERE space = ?1";
        let listed = self.conn.query_row(listed, [self.space], |r| r.get(0));
        Ok(Snapshot {
            state: self.sync_state()?,
            listed: listed.optional()?.unwrap_or(false),
            channels: self.all(
                "SELECT id, pts, behind FROM tg_channel WHERE space = ?1",
                |r| {
                    Ok(ChannelState {
                        chat: r.get(0)?,
                        pts: r.get(1)?,
                        behind: r.get(2)?,
                    })
                },
            )?,
            hashes: self.all(
                "SELECT id, hash FROM tg_peer WHERE space = ?1 AND hash IS NOT NULL",
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?,
            outbox: self.all(
                &format!("{QUEUED} WHERE space = ?1 AND failed = 0 ORDER BY num"),
                outgoing,
            )?,
            reads: self.all(
                "SELECT chat, read_in FROM tg_dialog WHERE space = ?1 AND read_in > told",
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?,
            opened: self.all("SELECT id FROM tg_opened WHERE space = ?1", |r| r.get(0))?,
            unhushed: self.unhushed()?,
            heard: self.all("SELECT chat, id FROM tg_heard WHERE space = ?1", |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?,
        })
    }

    pub(super) fn all<T>(
        &self,
        sql: &str,
        one: impl FnMut(&super::SqlRow<'_>) -> rusqlite::Result<T>,
    ) -> Result<Vec<T>, StoreError> {
        let mut s = self.conn.prepare(sql)?;
        let rows = s.query_map([self.space], one)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub(super) fn write(
        &mut self,
        layer: i32,
        work: impl FnOnce(&mut Writer<'_>) -> Result<(), StoreError>,
    ) -> Result<Touched, StoreError> {
        let tx = self.conn.transaction()?;
        let mut writer = Writer {
            tx: &tx,
            space: self.space,
            layer,
            touched: Touched::default(),
            settling: BTreeSet::new(),
        };
        work(&mut writer)?;
        writer.settle()?;
        let touched = writer.touched;
        tx.commit()?;
        Ok(touched)
    }
}

const QUEUED: &str =
    "SELECT random, chat, text, reply, content, detail, media, size, width, height,
        num, seconds, album, length, wave, cover
    FROM tg_outbox";

fn outgoing(r: &super::SqlRow<'_>) -> rusqlite::Result<Outgoing> {
    let content: u8 = r.get(4)?;
    let load = Load {
        content,
        name: r.get(5)?,
        media: r.get::<_, Option<i64>>(6)?.map(MediaId::from_raw),
        size: r.get::<_, i64>(7)?.try_into().unwrap_or(0),
        sides: (r.get(8)?, r.get(9)?),
        seconds: r.get(11)?,
        length: r.get(13)?,
        wave: r.get(14)?,
        cover: r.get(15)?,
    };
    Ok(Outgoing {
        num: r.get(10)?,
        random: r.get(0)?,
        chat: r.get(1)?,
        text: r.get(2)?,
        reply: r.get(3)?,
        load: (content != 0).then_some(load),
        album: r.get(12)?,
    })
}

/// Рядок `tg_dialog`, скільки треба для рішень.
pub(super) struct Known {
    top: i32,
    counted: i32,
    pub(super) read_in: i32,
    pub(super) unread: u32,
}

pub(super) struct Writer<'a> {
    pub(super) tx: &'a Transaction<'a>,
    pub(super) space: i64,
    layer: i32,
    pub(super) touched: Touched,
    /// Чати, де наприкінці треба звести час і лічильник.
    pub(super) settling: BTreeSet<i64>,
}

impl Writer<'_> {
    pub(super) fn one(&mut self, change: &Change) -> Result<(), StoreError> {
        match change {
            Change::State(state) => self.state(*state),
            Change::Channel(state) => {
                self.tx
                    .prepare(
                        "INSERT INTO tg_channel VALUES (?1, ?2, ?3, ?4)
                         ON CONFLICT DO UPDATE SET pts = excluded.pts, behind = excluded.behind",
                    )?
                    .execute(params![self.space, state.chat, state.pts, state.behind])?;
                Ok(())
            }
            Change::ChannelGone(chat) => {
                self.tx
                    .prepare("DELETE FROM tg_channel WHERE space = ?1 AND id = ?2")?
                    .execute([self.space, *chat])?;
                Ok(())
            }
            Change::Left(chat) => self.left(*chat),
            Change::Listed(all) => self.listed(all.as_deref()),
            Change::Peer(peer) => self.peer(peer),
            Change::Dialog(dialog) => self.told_dialog(dialog),
            Change::Top(message) => self.top(message),
            Change::New(message) => self.new_message(message),
            Change::Ring { chat, id, how } => self.ring(*chat, *id, *how),
            Change::Hush { whom, until } => self.hush(*whom, *until),
            Change::Edited(message) => {
                if self.joined(message.chat, message.id)?.is_some() {
                    self.rewrite(message)?;
                }
                Ok(())
            }
            Change::Deleted { channel, ids } => self.deleted(*channel, ids),
            Change::ReadIn { chat, upto, unread } => self.read_there(*chat, *upto, *unread),
            Change::ReadTold { chat, upto } => {
                self.update("told = max(told, ?3)", *chat, *upto)?;
                Ok(())
            }
            Change::ReadOut { chat, upto } => {
                if self.update("read_out = max(read_out, ?3)", *chat, *upto)? {
                    self.touched.headers.insert(*chat);
                    self.touched.list = true;
                }
                Ok(())
            }
            Change::Opened { ids, date } => self.opened(ids, *date),
            Change::OpenedHere(id) => {
                self.tx
                    .prepare("INSERT OR IGNORE INTO tg_opened VALUES (?1, ?2)")?
                    .execute(params![self.space, id])?;
                self.opened(&[*id], None)
            }
            Change::OpenedTold(id) => {
                self.tx
                    .prepare("DELETE FROM tg_opened WHERE space = ?1 AND id = ?2")?
                    .execute(params![self.space, id])?;
                Ok(())
            }
            Change::Heard { chat, ids } => {
                for id in ids {
                    self.heard(*chat, *id, true)?;
                }
                Ok(())
            }
            Change::HeardHere { chat, id } => {
                if self.heard(*chat, *id, false)? {
                    self.tx
                        .prepare("INSERT OR IGNORE INTO tg_heard VALUES (?1, ?2, ?3)")?
                        .execute(params![self.space, chat, id])?;
                }
                Ok(())
            }
            Change::HeardTold { chat, id } => {
                self.tx
                    .prepare("DELETE FROM tg_heard WHERE space = ?1 AND chat = ?2 AND id = ?3")?
                    .execute(params![self.space, chat, id])?;
                Ok(())
            }
            Change::Marked { chat, on } => self.flag("marked = ?3", *chat, i32::from(*on)),
            Change::Archived { chat, on } => {
                // Закріплення діє в межах списку, з якого чат щойно пішов.
                self.flag(
                    "pinned = iif(archived = ?3, pinned, 0), archived = ?3",
                    *chat,
                    i32::from(*on),
                )
            }
            Change::Pinned { chat, on } => self.pin(*chat, *on),
            Change::Pins { archived, order } => self.pins(*archived, order),
            Change::Page {
                chat,
                lo,
                next,
                messages,
            } => self.page(*chat, *lo, *next, messages),
            Change::Forget(chat) => self.forget(*chat),
            Change::Sent { random, id } => self.sent(*random, *id),
            Change::SendFailed { random } => {
                let mut s = self.tx.prepare(
                    "UPDATE tg_outbox SET failed = 1 WHERE space = ?1 AND random = ?2
                     RETURNING chat, num",
                )?;
                let failed: Option<(i64, i64)> = s
                    .query_row([self.space, *random], |r| Ok((r.get(0)?, r.get(1)?)))
                    .optional()?;
                if let Some((chat, num)) = failed {
                    self.show_queued(chat, num);
                }
                Ok(())
            }
            // Лише `apply_with`: протоколу секретних чатів база не знає.
            Change::Secret(_) => Ok(()),
        }
    }

    fn state(&self, state: SyncState) -> Result<(), StoreError> {
        self.tx
            .prepare(
                "INSERT INTO tg_sync VALUES (?1, ?2, ?3, ?4, ?5, 0)
                 ON CONFLICT DO UPDATE SET pts = excluded.pts, qts = excluded.qts,
                     date = excluded.date, seq = excluded.seq",
            )?
            .execute(params![
                self.space, state.pts, state.qts, state.date, state.seq
            ])?;
        Ok(())
    }

    /// Як [`state`](Self::state), але без того, за чим сервер шле новини секретних чатів: згода на
    /// чат приходить раз, і лише `date` каже, що її ще не бачили.
    pub(super) fn state_but_secrets(&self, state: SyncState) -> Result<(), StoreError> {
        let sql = "UPDATE tg_sync SET pts = ?2, seq = ?3 WHERE space = ?1";
        let mut s = self.tx.prepare(sql)?;
        if s.execute(params![self.space, state.pts, state.seq])? == 0 {
            self.state(state)?;
        }
        Ok(())
    }

    fn listed(&mut self, all: Option<&[i64]>) -> Result<(), StoreError> {
        self.tx
            .prepare("UPDATE tg_sync SET listed = ?2 WHERE space = ?1")?
            .execute(params![self.space, all.is_some()])?;
        self.touched.list = true;
        let Some(all) = all else {
            return Ok(());
        };
        let all: BTreeSet<i64> = all.iter().copied().collect();
        let known: Vec<i64> = self
            .tx
            .prepare("SELECT chat FROM tg_dialog WHERE space = ?1")?
            .query_map([self.space], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        // Про секретні чати сервер у списку не каже: вони живуть лише тут.
        known
            .into_iter()
            .filter(|chat| !all.contains(chat) && secret_id(*chat).is_none())
            .try_for_each(|chat| self.drop_dialog(chat))
    }

    fn peer(&mut self, peer: &Peer) -> Result<(), StoreError> {
        // Неповний об'єкт (`min`) не знає ні права звертатись, ні чи можна писати: повного він
        // не заступає. А повний заступає будь-який, якщо в ньому щось змінилось.
        let mut s = self.tx.prepare(
            "INSERT INTO tg_peer VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT DO UPDATE SET hash = excluded.hash, kind = excluded.kind,
                 title = excluded.title, flags = excluded.flags, layer = excluded.layer,
                 tl = excluded.tl
             WHERE (excluded.hash IS NOT NULL OR tg_peer.hash IS NULL)
                 AND (tl, hash, flags) IS NOT (excluded.tl, excluded.hash, excluded.flags)",
        )?;
        let changed = s.execute(params![
            self.space, peer.id, peer.hash, peer.kind, peer.title, peer.flags, self.layer, peer.tl
        ])?;
        if changed != 0 {
            self.touched.headers.insert(peer.id);
            self.touched.list = true;
            self.rename_secrets(peer)?;
        }
        Ok(())
    }

    /// Секретний чат зветься так само, як співрозмовник.
    fn rename_secrets(&mut self, peer: &Peer) -> Result<(), StoreError> {
        let sql = "UPDATE tg_peer SET title = ?3 WHERE space = ?1 AND title <> ?3 AND id IN
                       (SELECT chat FROM tg_secret WHERE space = ?1 AND user = ?2)
                   RETURNING id";
        let mut s = self.tx.prepare(sql)?;
        let rows = s.query_map(params![self.space, peer.id, peer.title], |r| r.get(0))?;
        for chat in rows {
            self.touched.headers.insert(chat?);
        }
        Ok(())
    }

    pub(super) fn known(&self, chat: i64) -> Result<Option<Known>, StoreError> {
        let mut s = self.tx.prepare(
            "SELECT top, counted, read_in, unread FROM tg_dialog WHERE space = ?1 AND chat = ?2",
        )?;
        let row = s.query_row([self.space, chat], |r| {
            Ok(Known {
                top: r.get(0)?,
                counted: r.get(1)?,
                read_in: r.get(2)?,
                unread: r.get(3)?,
            })
        });
        Ok(row.optional()?)
    }

    /// Рядок чату; немає — порожній, і про чат треба спитати сервер.
    fn dialog(&mut self, chat: i64) -> Result<Known, StoreError> {
        if let Some(known) = self.known(chat)? {
            return Ok(known);
        }
        self.tx
            .prepare("INSERT INTO tg_dialog VALUES (?1, ?2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0)")?
            .execute([self.space, chat])?;
        self.touched.unsure.insert(chat);
        self.touched.list = true;
        Ok(Known {
            top: 0,
            counted: 0,
            read_in: 0,
            unread: 0,
        })
    }

    /// `false` — чату немає.
    pub(super) fn update(&self, set: &str, chat: i64, value: i32) -> Result<bool, StoreError> {
        let sql = format!("UPDATE tg_dialog SET {set} WHERE space = ?1 AND chat = ?2");
        let mut s = self.tx.prepare(&sql)?;
        Ok(s.execute(params![self.space, chat, value])? != 0)
    }

    fn flag(&mut self, set: &str, chat: i64, value: i32) -> Result<(), StoreError> {
        self.touched.list |= self.update(set, chat, value)?;
        Ok(())
    }

    fn told_dialog(&mut self, new: &Dialog) -> Result<(), StoreError> {
        let chat = new.chat;
        if new.top == 0 {
            return self.drop_dialog(chat);
        }
        let old = self.dialog(chat)?;
        self.touched.unsure.remove(&chat);
        // Повідомлення, новіші за названі сервером, прийшли, поки він відповідав.
        let (highest, extra) = self
            .tx
            .prepare(
                "SELECT max(id), count(*) FILTER (WHERE out = 0 AND id > ?3 AND id > ?4)
             FROM tg_message WHERE space = ?1 AND chat = ?2",
            )?
            .query_row(params![self.space, chat, new.top, new.read_in], |r| {
                Ok((r.get::<_, Option<i32>>(0)?, r.get::<_, u32>(1)?))
            })?;
        self.tx
            .prepare(
                "UPDATE tg_dialog SET top = ?3, counted = ?4, read_in = ?5,
                     read_out = max(read_out, ?6), told = max(told, ?5), unread = ?7, marked = ?8,
                     archived = ?9
                 WHERE space = ?1 AND chat = ?2",
            )?
            .execute(params![
                self.space,
                chat,
                highest.unwrap_or(0).max(new.top),
                new.top,
                new.read_in,
                new.read_out,
                new.unread.saturating_add(extra),
                new.marked,
                new.archived,
            ])?;
        self.pin(chat, new.pinned)?;
        // Прочитане без зв'язку сервер ще не знає.
        if old.read_in > new.read_in {
            self.read_here(chat, old.read_in)?;
        }
        self.touched.headers.insert(chat);
        self.touched.list = true;
        self.settling.insert(chat);
        Ok(())
    }

    /// Прибирає чат, якого немає в списку. Історія лишилась би на диску назавжди й невидимою, тож
    /// забувається завжди, а сам рядок чекає, доки в чаті є ненадіслане: видно його лише тут.
    fn drop_dialog(&mut self, chat: i64) -> Result<(), StoreError> {
        self.touched.unsure.remove(&chat);
        let sql = "DELETE FROM tg_dialog WHERE space = ?1 AND chat = ?2 AND NOT EXISTS
                   (SELECT 1 FROM tg_outbox o WHERE o.space = ?1 AND o.chat = ?2)";
        if self.tx.prepare(sql)?.execute([self.space, chat])? == 0 {
            let sql =
                "UPDATE tg_dialog SET top = 0, counted = 0, unread = 0, marked = 0, pinned = 0
                       WHERE space = ?1 AND chat = ?2";
            self.tx.prepare(sql)?.execute([self.space, chat])?;
        }
        self.forget(Some(chat))
    }

    /// З чату вийшли: надсилати туди вже нічого.
    fn left(&mut self, chat: i64) -> Result<(), StoreError> {
        for sql in [
            "DELETE FROM tg_channel WHERE space = ?1 AND id = ?2",
            "DELETE FROM tg_outbox WHERE space = ?1 AND chat = ?2",
            "DELETE FROM tg_mute WHERE space = ?1 AND chat = ?2",
        ] {
            self.tx.prepare(sql)?.execute([self.space, chat])?;
        }
        self.drop_dialog(chat)
    }

    /// Текст, який цитує `m`. Процитованого тут немає — тексту не пишемо: воно може виявитись
    /// одноразовим, а тоді на диску лишився б його підпис (інваріант 15). Прийде — уривок
    /// візьметься з нього самого.
    fn quote<'m>(&self, m: &'m Message) -> Result<&'m str, StoreError> {
        let Some(origin) = m.reply.filter(|_| !m.quote.is_empty()) else {
            return Ok("");
        };
        let sql = "SELECT flags FROM tg_message WHERE space = ?1 AND chat = ?2 AND id = ?3";
        let mut s = self.tx.prepare(sql)?;
        let flags = s.query_row(params![self.space, m.chat, origin], |r| r.get::<_, u32>(0));
        let known = flags.optional()?;
        let lasting = known.is_some_and(|flags| flags & message_flags::ONE_TIME == 0);
        Ok(if lasting { &m.quote } else { "" })
    }

    fn pin(&mut self, chat: i64, on: bool) -> Result<(), StoreError> {
        // Щойно закріплений — перший; порядок решти сервер каже окремо.
        let set = "pinned = CASE WHEN ?3 = 0 THEN 0 WHEN pinned > 0 THEN pinned ELSE
                   (SELECT max(p.pinned) + 1 FROM tg_dialog p WHERE p.space = ?1) END";
        self.flag(set, chat, i32::from(on))
    }

    fn pins(&mut self, archived: bool, order: &[i64]) -> Result<(), StoreError> {
        self.tx
            .prepare("UPDATE tg_dialog SET pinned = 0 WHERE space = ?1 AND archived = ?2")?
            .execute(params![self.space, archived])?;
        for (rank, chat) in (1..).zip(order.iter().rev()) {
            self.update("pinned = ?3", *chat, rank)?;
        }
        self.touched.list = true;
        Ok(())
    }

    /// `joined` збереженого рядка; `None` — такого немає.
    fn joined(&self, chat: i64, id: i32) -> Result<Option<bool>, StoreError> {
        let mut s = self
            .tx
            .prepare("SELECT joined FROM tg_message WHERE space = ?1 AND chat = ?2 AND id = ?3")?;
        let row = s.query_row(params![self.space, chat, id], |r| r.get(0));
        Ok(row.optional()?)
    }

    /// Найближчий новіший збережений рядок.
    fn next(&self, chat: i64, id: i32) -> Result<Option<(i32, bool)>, StoreError> {
        let mut s = self.tx.prepare(
            "SELECT id, joined FROM tg_message WHERE space = ?1 AND chat = ?2 AND id > ?3
             ORDER BY id LIMIT 1",
        )?;
        let row = s.query_row(params![self.space, chat, id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        });
        Ok(row.optional()?)
    }

    fn highest(&self, chat: i64) -> Result<Option<i32>, StoreError> {
        let sql = "SELECT max(id) FROM tg_message WHERE space = ?1 AND chat = ?2";
        let mut s = self.tx.prepare(sql)?;
        Ok(s.query_row([self.space, chat], |r| r.get(0))?)
    }

    /// Прапорці й подробиця для запису. Відкрите одноразове сервер, який про це ще не знає чи склав
    /// відповідь раніше, називає новим: чуже вдруге не відкриється (`AUDIT.md` S74), а своє не
    /// стане «ще не відкритим» (U28).
    fn once(&self, m: &Message) -> Result<(u32, String), StoreError> {
        const NEW: u32 = message_flags::OPENABLE | message_flags::WHOLE;
        let spent = m.flags & !NEW | message_flags::SPENT;
        if m.flags & message_flags::UNHEARD != 0 {
            return Ok((self.unheard(m)?, m.detail.clone()));
        }
        if m.flags & message_flags::ONE_TIME == 0 {
            return Ok((m.flags, m.detail.clone()));
        }
        let sql = "SELECT flags, detail FROM tg_message WHERE space = ?1 AND chat = ?2 AND id = ?3
                       AND flags & ?4 != 0";
        let known: Option<(u32, String)> = self
            .tx
            .prepare(sql)?
            .query_row(
                params![self.space, m.chat, m.id, message_flags::ONE_TIME],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let openable = m.flags & message_flags::OPENABLE != 0;
        if let Some((flags, detail)) = known {
            // Рядки, записані до появи `SPENT`: фото, якого вже не можна було відкрити.
            let closed = openable && flags & message_flags::OPENABLE == 0;
            if closed || flags & message_flags::SPENT != 0 {
                return Ok((spent, detail));
            }
        }
        let sql = "SELECT EXISTS (SELECT 1 FROM tg_opened WHERE space = ?1 AND id = ?2)";
        if openable
            && self
                .tx
                .prepare(sql)?
                .query_row(params![self.space, m.id], |r| r.get(0))?
        {
            return Ok((spent, m.detail.clone()));
        }
        Ok((m.flags, m.detail.clone()))
    }

    /// Те саме про голосове: сервер, що ще не знає про прослухане, називає його новим. Своє, якого
    /// він щойно не бачив, у нас без позначки лише тому, що про неї ще ніхто не сказав.
    fn unheard(&self, m: &Message) -> Result<u32, StoreError> {
        let heard: bool = self
            .tx
            .prepare(
                "SELECT EXISTS (SELECT 1 FROM tg_heard WHERE space = ?1 AND chat = ?2 AND id = ?3)
                     OR EXISTS (SELECT 1 FROM tg_message
                                WHERE space = ?1 AND chat = ?2 AND id = ?3 AND file > 0
                                    AND flags & ?4 = 0)",
            )?
            .query_row(
                params![self.space, m.chat, m.id, message_flags::UNHEARD],
                |r| r.get(0),
            )?;
        Ok(if heard {
            m.flags & !message_flags::UNHEARD
        } else {
            m.flags
        })
    }

    fn insert(&mut self, m: &Message, joined: bool) -> Result<(), StoreError> {
        let (quote, (flags, detail)) = (self.quote(m)?, self.once(m)?);
        let (file, place) = m.file.as_ref().map(|f| (f.id, &f.place)).unzip();
        self.tx
            .prepare(
                "INSERT INTO tg_message (space, chat, id, date, sender, out, content, text,
                     detail, reply, quote, edited, expires, flags, joined, layer, tl, file, place,
                     album)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
                  ?18, ?19, ?20)",
            )?
            .execute(params![
                self.space, m.chat, m.id, m.date, m.sender, m.out, m.content, m.text, detail,
                m.reply, quote, m.edited, m.expires, flags, joined, self.layer, m.tl, file, place,
                m.album,
            ])?;
        self.touch(m.chat, m.id);
        Ok(())
    }

    fn rewrite(&mut self, m: &Message) -> Result<(), StoreError> {
        let (quote, (flags, detail)) = (self.quote(m)?, self.once(m)?);
        let (file, place) = m.file.as_ref().map(|f| (f.id, &f.place)).unzip();
        if let Some(file) = file {
            // Своє щойно надіслане: файл уже тут, а номер йому сервер дав лише тепер.
            self.tx
                .prepare(
                    "UPDATE OR REPLACE tg_file SET file = ?4 WHERE space = ?1 AND file =
                         (SELECT file FROM tg_message
                          WHERE space = ?1 AND chat = ?2 AND id = ?3 AND file < 0)",
                )?
                .execute(params![self.space, m.chat, m.id, file])?;
        }
        self.tx
            .prepare(
                "UPDATE tg_message SET date = ?4, sender = ?5, out = ?6, content = ?7, text = ?8,
                     detail = ?9, reply = ?10, quote = ?11, edited = ?12, expires = ?13,
                     flags = ?14, layer = ?15, tl = ?16, file = ?17, place = ?18, album = ?19
                 WHERE space = ?1 AND chat = ?2 AND id = ?3",
            )?
            .execute(params![
                self.space, m.chat, m.id, m.date, m.sender, m.out, m.content, m.text, detail,
                m.reply, quote, m.edited, m.expires, flags, self.layer, m.tl, file, place, m.album,
            ])?;
        self.touch(m.chat, m.id);
        Ok(())
    }

    fn enqueue(&mut self, new: &Outgoing, date: i32) -> Result<i64, StoreError> {
        self.dialog(new.chat)?;
        let load = new.load.as_ref();
        let (width, height) = load.map_or((0, 0), |load| load.sides);
        self.tx
            .prepare(
                "INSERT INTO tg_outbox (space, random, chat, text, reply, date, failed,
                     content, detail, media, size, width, height, seconds, album,
                     length, wave, cover)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14,
                     ?15, ?16, ?17)",
            )?
            .execute(params![
                self.space,
                new.random,
                new.chat,
                new.text,
                new.reply,
                date,
                load.map_or(0, |load| load.content),
                load.map_or("", |load| load.name.as_str()),
                load.and_then(|load| load.media).map(MediaId::get),
                load.map_or(0, |load| i64::try_from(load.size).unwrap_or(i64::MAX)),
                width,
                height,
                load.map_or(0, |load| load.seconds),
                new.album,
                load.map_or(0, |load| load.length),
                load.map_or(&[][..], |load| load.wave.as_slice()),
                load.map_or(&[][..], |load| load.cover.as_slice()),
            ])?;
        let num = self.tx.last_insert_rowid();
        self.show_queued(new.chat, num);
        Ok(num)
    }

    pub(super) fn touch(&mut self, chat: i64, id: i32) {
        self.touched.messages.entry((chat, id.into())).or_insert(0);
        self.touched.gone.remove(&(chat, id.into()));
        self.touched.list = true;
        self.settling.insert(chat);
    }

    fn show_queued(&mut self, chat: i64, num: i64) {
        self.touched
            .messages
            .insert((chat, num.saturating_neg()), 0);
        self.touched.list = true;
        self.settling.insert(chat);
    }

    fn top(&mut self, m: &Message) -> Result<(), StoreError> {
        if self.joined(m.chat, m.id)?.is_some() {
            return self.rewrite(m);
        }
        self.insert(m, false)
    }

    fn new_message(&mut self, m: &Message) -> Result<(), StoreError> {
        if self.joined(m.chat, m.id)?.is_some() {
            return self.rewrite(m);
        }
        let dialog = self.dialog(m.chat)?;
        let joined = match self.next(m.chat, m.id)? {
            // Усередині: діра лишається дірою, а суцільне — суцільним.
            Some((_, joined)) => joined,
            None => self.highest(m.chat)?.is_some_and(|id| id == dialog.top),
        };
        self.insert(m, joined)?;
        if m.id > dialog.top {
            self.update("top = ?3", m.chat, m.id)?;
        }
        if !m.out && m.id > dialog.read_in && m.id > dialog.counted {
            self.set_unread(m.chat, dialog.unread.saturating_add(1))?;
        }
        Ok(())
    }

    pub(super) fn set_unread(&mut self, chat: i64, unread: u32) -> Result<(), StoreError> {
        let sql = "UPDATE tg_dialog SET unread = ?3 WHERE space = ?1 AND chat = ?2";
        let mut s = self.tx.prepare(sql)?;
        s.execute(params![self.space, chat, unread])?;
        self.touched.headers.insert(chat);
        self.touched.list = true;
        Ok(())
    }

    fn deleted(&mut self, channel: Option<i64>, ids: &[i32]) -> Result<(), StoreError> {
        for id in ids {
            let chat = match channel {
                Some(chat) => Some(chat),
                None => self
                    .tx
                    .prepare(&format!(
                        "SELECT chat FROM tg_message INDEXED BY tg_message_common
                         WHERE space = ?1 AND id = ?2 AND chat > {CHANNELS_BELOW}"
                    ))?
                    .query_row(params![self.space, id], |r| r.get(0))
                    .optional()?,
            };
            if let Some(chat) = chat {
                self.remove(chat, *id)?;
            }
        }
        Ok(())
    }

    /// Перший названий час — остаточний: повторене його не міняє. А сказане без часу (порожнє фото)
    /// час іще доповнить.
    fn opened(&mut self, ids: &[i32], date: Option<i32>) -> Result<(), StoreError> {
        let date = date.map_or_else(String::new, |date| date.to_string());
        for id in ids {
            let chat = self
                .tx
                .prepare(&format!(
                    "UPDATE tg_message INDEXED BY tg_message_common SET
                         flags = flags & ~?4 | ?5,
                         detail = CASE WHEN out THEN ?6 ELSE detail END
                     WHERE space = ?1 AND id = ?2 AND chat > {CHANNELS_BELOW} AND flags & ?3 != 0
                         AND (flags & ?5 = 0 OR out AND detail = '' AND ?6 != '')
                     RETURNING chat"
                ))?
                .query_row(
                    params![
                        self.space,
                        id,
                        message_flags::ONE_TIME,
                        message_flags::OPENABLE | message_flags::WHOLE,
                        message_flags::SPENT,
                        date
                    ],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(chat) = chat {
                self.touch(chat, *id);
            }
            let sql = format!(
                "UPDATE tg_message INDEXED BY tg_message_common SET flags = flags & ~?3
                 WHERE space = ?1 AND id = ?2 AND chat > {CHANNELS_BELOW} AND flags & ?3 != 0
                 RETURNING chat"
            );
            let heard = params![self.space, id, message_flags::UNHEARD];
            let mut s = self.tx.prepare(&sql)?;
            let chat = s.query_row(heard, |r| r.get(0)).optional()?;
            drop(s);
            if let Some(chat) = chat {
                self.touch(chat, *id);
            }
        }
        Ok(())
    }

    /// Голосове прослухано; `ours` — чи й своє, тобто співрозмовником. `false` — нічого не
    /// змінилось.
    fn heard(&mut self, chat: i64, id: i32, ours: bool) -> Result<bool, StoreError> {
        let changed = self
            .tx
            .prepare(
                "UPDATE tg_message SET flags = flags & ~?4
                 WHERE space = ?1 AND chat = ?2 AND id = ?3 AND flags & ?4 != 0
                     AND (?5 OR NOT out)",
            )?
            .execute(params![self.space, chat, id, message_flags::UNHEARD, ours])?;
        if changed > 0 {
            self.touch(chat, id);
        }
        Ok(changed > 0)
    }

    pub(super) fn remove(&mut self, chat: i64, id: i32) -> Result<(), StoreError> {
        let next = self.next(chat, id)?;
        let row: Option<(bool, bool)> = self
            .tx
            .prepare(
                "DELETE FROM tg_message WHERE space = ?1 AND chat = ?2 AND id = ?3
                 RETURNING joined, out",
            )?
            .query_row(params![self.space, chat, id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()?;
        let Some((joined, out)) = row else {
            return Ok(());
        };
        if let (Some((next, true)), false) = (next, joined) {
            self.join(chat, next, false)?;
        }
        self.touched.messages.remove(&(chat, id.into()));
        self.touched.gone.insert((chat, id.into()));
        self.touched.list = true;
        self.settling.insert(chat);
        let Some(dialog) = self.known(chat)? else {
            return Ok(());
        };
        if !out && id > dialog.read_in {
            self.set_unread(chat, dialog.unread.saturating_sub(1))?;
        }
        if id >= dialog.top {
            let highest = self.highest(chat)?;
            self.update("top = ?3", chat, highest.unwrap_or(0))?;
            // Що тепер останнє, знаємо напевно, лише якщо пропуску перед видаленим не було.
            if (!joined || highest.is_none()) && secret_id(chat).is_none() {
                self.touched.unsure.insert(chat);
            }
        }
        Ok(())
    }

    fn join(&self, chat: i64, id: i32, joined: bool) -> Result<(), StoreError> {
        let mut s = self.tx.prepare(
            "UPDATE tg_message SET joined = ?4 WHERE space = ?1 AND chat = ?2 AND id = ?3",
        )?;
        s.execute(params![self.space, chat, id, joined])?;
        Ok(())
    }

    fn incoming(&self, chat: i64, after: i32, upto: i32) -> Result<u32, StoreError> {
        let mut s = self.tx.prepare(
            "SELECT count(*) FROM tg_message
             WHERE space = ?1 AND chat = ?2 AND id > ?3 AND id <= ?4 AND out = 0",
        )?;
        Ok(s.query_row(params![self.space, chat, after, upto], |r| r.get(0))?)
    }

    pub(super) fn read_here(&mut self, chat: i64, upto: i32) -> Result<bool, StoreError> {
        let Some(dialog) = self.known(chat)? else {
            return Ok(false);
        };
        // Більше за останнє прочитати не можна: інакше наступні зникли б із лічильника.
        let upto = upto.min(dialog.top);
        if upto <= dialog.read_in {
            return Ok(false);
        }
        let read = self.incoming(chat, dialog.read_in, upto)?;
        self.update("read_in = ?3, marked = 0", chat, upto)?;
        self.set_unread(chat, dialog.unread.saturating_sub(read))?;
        self.settling.insert(chat);
        Ok(true)
    }

    fn read_there(&mut self, chat: i64, upto: i32, unread: u32) -> Result<(), StoreError> {
        let Some(dialog) = self.known(chat)? else {
            return Ok(());
        };
        self.update("told = max(told, ?3)", chat, upto)?;
        // Прочитано далі, ніж каже сервер: його лічильник уже застарів.
        if upto >= dialog.read_in {
            self.update("read_in = ?3, counted = top", chat, upto)?;
            self.set_unread(chat, unread)?;
            self.settling.insert(chat);
        }
        Ok(())
    }

    fn page(
        &mut self,
        chat: i64,
        lo: i32,
        next: i32,
        messages: &[Message],
    ) -> Result<(), StoreError> {
        self.touched.pages.insert(chat);
        // Чого сервер у цьому проміжку не назвав, того вже немає.
        let kept: BTreeSet<i32> = messages.iter().map(|m| m.id).collect();
        let sql = "SELECT id FROM tg_message
                   WHERE space = ?1 AND chat = ?2 AND id >= ?3 AND id < ?4";
        let stored: Vec<i32> = self
            .tx
            .prepare(sql)?
            .query_map(params![self.space, chat, lo, next], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        for id in stored.into_iter().filter(|id| !kept.contains(id)) {
            self.remove(chat, id)?;
        }
        let lowest = kept.first().copied();
        // Від старіших: відповідь мусить застати те, що цитує.
        let mut messages: Vec<&Message> = messages.iter().collect();
        messages.sort_by_key(|m| m.id);
        for m in messages {
            if m.chat != chat || !(lo..next).contains(&m.id) {
                continue;
            }
            // Під найстаршим сторінки може бути діра, якщо це не початок чату.
            let joined = lo == 0 || Some(m.id) != lowest;
            if self.joined(chat, m.id)?.is_some() {
                self.rewrite(m)?;
                if joined {
                    self.join(chat, m.id, true)?;
                }
            } else {
                self.insert(m, joined)?;
            }
        }
        if lowest.is_some() || lo == 0 {
            self.join(chat, next, true)?;
        }
        if let Some(dialog) = self.known(chat)? {
            let highest = self.highest(chat)?.unwrap_or(0);
            if highest > dialog.top {
                self.update("top = ?3", chat, highest)?;
            }
            self.settling.insert(chat);
        }
        Ok(())
    }

    pub(super) fn forget(&mut self, chat: Option<i64>) -> Result<(), StoreError> {
        match chat {
            Some(chat) => {
                let sql = "DELETE FROM tg_message WHERE space = ?1 AND chat = ?2";
                self.tx.execute(sql, [self.space, chat])?;
            }
            None => {
                let sql = "DELETE FROM tg_message WHERE space = ?1 AND chat > ?2";
                self.tx.execute(sql, [self.space, CHANNELS_BELOW])?;
            }
        }
        self.touched.forgotten.insert(chat);
        self.touched.list = true;
        Ok(())
    }

    fn queued(&self, chat: i64, id: i64, failed: bool) -> Result<Option<Outgoing>, StoreError> {
        let sql = format!("{QUEUED} WHERE num = -?3 AND space = ?1 AND chat = ?2 AND failed >= ?4");
        let mut s = self.tx.prepare(&sql)?;
        let row = s.query_row(params![self.space, chat, id, failed], outgoing);
        Ok(row.optional()?)
    }

    fn sent(&mut self, random: i64, id: i32) -> Result<(), StoreError> {
        let mut s = self.tx.prepare(
            "DELETE FROM tg_outbox WHERE space = ?1 AND random = ?2
             RETURNING num, chat, text, reply, date, content, detail, media, size, album",
        )?;
        let row = s.query_row([self.space, random], |r| {
            let reply: i32 = r.get(3)?;
            let media: Option<i64> = r.get(7)?;
            let content: u8 = r.get(5)?;
            // Файл, якого на диску немає, — це одноразове.
            let once = content != 0 && media.is_none();
            let message = Message {
                chat: r.get(1)?,
                id,
                date: r.get(4)?,
                sender: 0,
                out: true,
                content,
                text: r.get(2)?,
                detail: r.get(6)?,
                reply: (reply != 0).then_some(reply),
                quote: String::new(),
                edited: false,
                expires: None,
                flags: if once {
                    message_flags::ONE_TIME | message_flags::WHOLE
                } else {
                    0
                },
                // Доки сервер не дав йому номера — від'ємний свій: таких у сервера не буває.
                file: media.map(|media| File {
                    id: media.saturating_neg(),
                    place: Vec::new(),
                }),
                // Свій номер альбому: серверів прийде з самим повідомленням.
                album: r.get(9)?,
                tl: Vec::new(),
            };
            let load: Option<(i64, i64)> = media.zip(r.get(8)?);
            Ok((r.get::<_, i64>(0)?, message, load))
        });
        // Прибране людиною, коли воно вже летіло, прийде звичайним повідомленням.
        let Some((num, message, load)) = row.optional()? else {
            return Ok(());
        };
        if id <= 0 {
            return Ok(());
        }
        // Саме повідомлення могло ще не прийти: з черги воно вже зникло, а бачити його треба.
        if self.joined(message.chat, id)?.is_none() {
            self.new_message(&message)?;
        }
        if let Some((media, size)) = load {
            // Своє фото вже тут: забирати його із сервера ще раз не треба.
            self.tx
                .prepare(
                    "INSERT OR IGNORE INTO tg_file (space, file, media, size, used)
                     SELECT ?1, file, ?4, ?5, ?6 FROM tg_message
                     WHERE space = ?1 AND chat = ?2 AND id = ?3 AND file IS NOT NULL",
                )?
                .execute(params![
                    self.space,
                    message.chat,
                    id,
                    media,
                    size,
                    message.date
                ])?;
        }
        let place = (message.chat, i64::from(id));
        self.touched.messages.insert(place, num.saturating_neg());
        self.touched.list = true;
        self.settling.insert(message.chat);
        Ok(())
    }

    /// Час і лічильник чатів, яких щось торкнулось. Суцільну від прочитаного до останнього
    /// історію рахуємо самі: число сервера могло розминутись із повідомленнями.
    fn settle(&mut self) -> Result<(), StoreError> {
        for chat in std::mem::take(&mut self.settling) {
            self.tx
                .prepare(
                    "UPDATE tg_dialog SET date = max(
                         coalesce((SELECT m.date FROM tg_message m WHERE m.space = ?1
                             AND m.chat = ?2 AND m.id = tg_dialog.top), 0),
                         coalesce((SELECT max(o.date) FROM tg_outbox o WHERE o.space = ?1
                             AND o.chat = ?2), 0),
                         coalesce((SELECT s.date FROM tg_secret s WHERE s.space = ?1
                             AND s.chat = ?2), 0))
                     WHERE space = ?1 AND chat = ?2",
                )?
                .execute([self.space, chat])?;
            let Some(dialog) = self.known(chat)? else {
                continue;
            };
            let sql = "SELECT count(*) FILTER (WHERE out = 0), coalesce(min(joined), 1),
                           coalesce(max(id), 0)
                       FROM tg_message WHERE space = ?1 AND chat = ?2 AND id > ?3";
            let (unread, whole, highest): (u32, bool, i32) = self
                .tx
                .prepare(sql)?
                .query_row(params![self.space, chat, dialog.read_in], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })?;
            let whole = whole && (highest == dialog.top || dialog.top <= dialog.read_in);
            if whole && unread != dialog.unread {
                self.set_unread(chat, unread)?;
            }
        }
        Ok(())
    }
}
