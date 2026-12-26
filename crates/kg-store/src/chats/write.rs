//! Запис: зміни від сервера, черга надсилання, строки.

use super::stirs::STIRS;
use super::{
    BTreeSet, CHANNELS_BELOW, Change, ChannelState, Chats, Dialog, Draft, Extra, File, Forward,
    Load, MediaId, Message, NO_FACE, OUTBOX_MAX, OptionalExtension, Outgoing, Peer, Photo, Room,
    Snapshot, Stirs, StoreError, SyncState, Touched, Transaction, Waiting, message_flags, params,
    peer_flags, secret_id, topics::quote,
};

/// Стільки повідомлень зі строком стирає одна транзакція.
const EXPIRED_MAX: u32 = 500;

impl Chats<'_> {
    /// Записує зміни однією транзакцією. `layer` — шар сирих об'єктів.
    ///
    /// # Errors
    /// Помилка SQLite: не записано нічого.
    pub fn apply(&mut self, layer: i32, changes: &[Change]) -> Result<Touched, StoreError> {
        self.write(layer, |w| {
            in_turn(changes).try_for_each(|change| w.one(change))
        })
    }

    /// Відкрити чат, якого немає в списку: людину чи канал із пошуку. `peer` — хто це, якщо в базі
    /// його ще немає. `None` — звертатись до нього немає права. Переглянутий так само раніше
    /// забувається — окрім `beside`: від коментарів вертаються до допису.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn meet(
        &mut self,
        layer: i32,
        chat: i64,
        peer: Option<&Peer>,
        beside: i64,
    ) -> Result<Option<Touched>, StoreError> {
        let known = peer.is_some_and(|peer| peer.id == chat && peer.hash.is_some());
        if !known && self.hash(chat)?.is_none() {
            return Ok(None);
        }
        self.write(layer, |w| w.meet(chat, peer, beside)).map(Some)
    }

    /// Людина прочитала до `upto`. `false` — уже було прочитано.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn read_up_to(&mut self, room: Room, upto: i32) -> Result<(Touched, bool), StoreError> {
        let mut fresh = false;
        let touched = self.write(0, |w| {
            fresh = w.read_here(room, upto)?;
            if room.topic != 0 {
                w.show_room(room);
            }
            Ok(())
        })?;
        Ok((touched, fresh))
    }

    /// Ставить повідомлення в чергу, усі або жодного: половина альбому — уже інший альбом. `None` —
    /// черга повна. Набране в цій розмові вже надіслано: чернетки там більше немає.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn enqueue(
        &mut self,
        new: Vec<Outgoing>,
        date: i32,
    ) -> Result<Option<Waiting>, StoreError> {
        let mut taken = None;
        let touched = self.write(0, |w| {
            let waiting: usize = w.tx.query_row(
                "SELECT count(*) FROM tg_outbox WHERE space = ?1",
                [w.space],
                |r| r.get::<_, u32>(0),
            )? as usize;
            if waiting.saturating_add(new.len()) > OUTBOX_MAX as usize {
                return Ok(());
            }
            let mut queued = new;
            let mut empty = None;
            for out in &mut queued {
                empty = w.queue(out, date)?.or(empty);
            }
            taken = Some((queued, empty));
            Ok(())
        })?;
        Ok(taken.map(|(all, draft)| Waiting {
            touched,
            all,
            draft,
        }))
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
                w.tx.prepare_cached(
                    "UPDATE tg_outbox SET failed = 0, album = NULL WHERE num = -?1",
                )?
                .execute([id])?;
                w.show_queued(chat, id.saturating_neg(), out.later);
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
                   WHERE space = ?1 AND content != 0 AND media IS NULL AND source = 0";
        self.conn.prepare_cached(sql)?.execute([self.space])?;
        Ok(())
    }

    /// Право звертатись до чату; `None` — невідоме.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn hash(&self, chat: i64) -> Result<Option<i64>, StoreError> {
        let sql = "SELECT hash FROM tg_peer WHERE space = ?1 AND id = ?2";
        let mut s = self.conn.prepare_cached(sql)?;
        let row = s.query_row([self.space, chat], |r| r.get(0));
        Ok(row.optional()?.flatten())
    }

    /// Прибирає ненадіслане. Його число — щоб і мережа його не надсилала.
    ///
    /// # Errors
    /// Помилка SQLite.
    pub fn cancel(&mut self, chat: i64, ids: &[i64]) -> Result<(Touched, Vec<i64>), StoreError> {
        let mut randoms = Vec::new();
        let touched = self.write(0, |w| {
            for id in ids {
                let Some(out) = w.queued(chat, *id, false)? else {
                    continue;
                };
                randoms.push(out.random);
                w.tx.prepare_cached("DELETE FROM tg_outbox WHERE num = -?1")?
                    .execute([id])?;
                w.touched.gone.insert((chat, *id));
                if out.later != 0 {
                    w.touched.later.insert(chat);
                }
            }
            if !randoms.is_empty() {
                w.settle_all(chat)?;
                w.touched.list = true;
                // Чату в списку вже немає, а тримало його лише ненадіслане.
                let empty = w.known(chat)?.is_some_and(|dialog| dialog.top == 0);
                if empty && !w.is("guest", chat)? {
                    w.drop_dialog(chat)?;
                }
            }
            Ok(())
        })?;
        Ok((touched, randoms))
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
            let mut s = w.tx.prepare_cached(sql)?;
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
            topic_reads: self.all(
                "SELECT chat, id, read_in FROM tg_topic WHERE space = ?1 AND read_in > told",
                |r| {
                    let room = Room {
                        chat: r.get(0)?,
                        topic: r.get(1)?,
                    };
                    Ok((room, r.get(2)?))
                },
            )?,
            drafts: self.untold_drafts()?,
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
        let mut s = self.conn.prepare_cached(sql)?;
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

/// Зміни в тому порядку, у якому їх писати. «Відкрито» — останніми: у різниці сервер кладе їх перед
/// повідомленнями, про які йдеться, і без рядка в базі новина пропала б (`AUDIT.md` U28, C120).
pub(super) fn in_turn(changes: &[Change]) -> impl Iterator<Item = &Change> {
    let late = |change: &&Change| matches!(change, Change::Opened { .. } | Change::Heard { .. });
    let first = changes.iter().filter(move |change| !late(change));
    first.chain(changes.iter().filter(late))
}

const QUEUED: &str =
    "SELECT random, chat, text, reply, content, detail, media, size, width, height,
        num, seconds, album, length, wave, topic, marks, source, source_id, bare, cover, quiet,
        spoiler, doc,
        (SELECT d.place FROM tg_doc d WHERE d.space = tg_outbox.space AND d.id = doc),
        quote, quote_marks, quote_at, excerpt, edit, later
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
        cover: r.get(20)?,
        spoiler: r.get(22)?,
        doc: document(r.get(23)?, r.get(24)?),
    };
    let forward = Forward {
        chat: r.get(17)?,
        id: r.get(18)?,
        content,
        bare: r.get(19)?,
    };
    let forward = (forward.chat != 0).then_some(forward);
    Ok(Outgoing {
        num: r.get(10)?,
        random: r.get(0)?,
        chat: r.get(1)?,
        topic: r.get(15)?,
        text: r.get(2)?,
        marks: r.get(16)?,
        reply: r.get(3)?,
        quote: quote(r, 25)?.map(Box::new),
        excerpt: r.get(28)?,
        edit: r.get(29)?,
        load: (content != 0 && forward.is_none()).then_some(load),
        album: r.get(12)?,
        forward,
        quiet: r.get(21)?,
        later: r.get(30)?,
    })
}

/// Документ із черги; номер 0 — його там немає.
pub(super) fn document(id: i64, place: Option<Vec<u8>>) -> Option<File> {
    let place = place.unwrap_or_default();
    (id != 0).then_some(File { id, place })
}

/// Межі розмови, скільки треба для рішень.
pub(super) struct Known {
    top: i32,
    counted: i32,
    pub(super) read_in: i32,
    pub(super) unread: u32,
}

pub(super) struct Writer<'a> {
    pub(super) tx: &'a Transaction<'a>,
    pub(super) space: i64,
    pub(super) layer: i32,
    pub(super) touched: Touched,
    /// Розмови, де наприкінці треба звести час і лічильник.
    pub(super) settling: BTreeSet<Room>,
}

impl Writer<'_> {
    pub(super) fn one(&mut self, change: &Change) -> Result<(), StoreError> {
        match change {
            Change::State(state) => self.state(*state),
            Change::Channel(state) => {
                self.tx
                    .prepare_cached(
                        "INSERT INTO tg_channel VALUES (?1, ?2, ?3, ?4)
                         ON CONFLICT DO UPDATE SET pts = excluded.pts, behind = excluded.behind",
                    )?
                    .execute(params![self.space, state.chat, state.pts, state.behind])?;
                Ok(())
            }
            Change::ChannelGone(chat) => {
                self.tx
                    .prepare_cached("DELETE FROM tg_channel WHERE space = ?1 AND id = ?2")?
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
                if self.has(message.chat, message.id)? {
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
                    self.show_room((*chat).into());
                }
                Ok(())
            }
            Change::Opened { ids, date } => self.opened(ids, *date),
            Change::OpenedHere(id) => {
                self.tx
                    .prepare_cached("INSERT OR IGNORE INTO tg_opened VALUES (?1, ?2)")?
                    .execute(params![self.space, id])?;
                self.opened(&[*id], None)
            }
            Change::OpenedTold(id) => {
                self.tx
                    .prepare_cached("DELETE FROM tg_opened WHERE space = ?1 AND id = ?2")?
                    .execute(params![self.space, id])?;
                Ok(())
            }
            Change::Heard { chat, ids } => {
                for id in ids {
                    self.heard(*chat, *id, true)?;
                    self.seen(*chat, *id)?;
                }
                Ok(())
            }
            Change::HeardHere { chat, id } | Change::SeenHere { chat, id } => {
                // Прослухане голосове — ще й побачена в ньому згадка: сервер їх не розрізняє.
                let heard =
                    matches!(change, Change::HeardHere { .. }) && self.heard(*chat, *id, false)?;
                if self.seen(*chat, *id)? || heard {
                    self.tx
                        .prepare_cached("INSERT OR IGNORE INTO tg_heard VALUES (?1, ?2, ?3)")?
                        .execute(params![self.space, chat, id])?;
                }
                Ok(())
            }
            Change::HeardTold { chat, id } => {
                self.tx
                    .prepare_cached(
                        "DELETE FROM tg_heard WHERE space = ?1 AND chat = ?2 AND id = ?3",
                    )?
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
                room,
                lo,
                next,
                messages,
            } => self.page(*room, *lo, *next, messages),
            Change::Forget(chat) => self.forget(*chat),
            Change::Sent { random, id } => self.sent(*random, *id),
            Change::SendFailed { random } => {
                let mut s = self.tx.prepare_cached(
                    "UPDATE tg_outbox SET failed = 1 WHERE space = ?1 AND random = ?2
                     RETURNING chat, num, later",
                )?;
                let place = |r: &super::SqlRow<'_>| Ok((r.get(0)?, r.get(1)?, r.get(2)?));
                let failed: Option<(i64, i64, i32)> =
                    s.query_row([self.space, *random], place).optional()?;
                if let Some((chat, num, later)) = failed {
                    self.show_queued(chat, num, later);
                }
                Ok(())
            }
            // Лише `apply_with`: протоколу секретних чатів база не знає.
            Change::Secret(_) => Ok(()),
            Change::Renamed { id, title } => self.renamed(*id, title),
            Change::Topic(topic) => self.topic(topic),
            Change::Topics { chat, all } => self.all_topics(*chat, all),
            Change::TopicGone(room) => self.topic_gone(*room),
            Change::TopicStale(room) => self.topic_stale(*room),
            Change::TopicPinned { room, on } => self.topic_pinned(*room, *on),
            Change::TopicPins { chat, order } => self.topic_pins(*chat, order),
            Change::TopicRead { room, upto } => self.topic_read(*room, *upto),
            Change::TopicReadTold { room, upto } => {
                self.update("told = max(told, ?3)", *room, *upto)?;
                // Прочитане ще до того, як сервер назвав теми, тут досі непрочитане.
                if self.read_here(*room, *upto)? {
                    self.show_room(*room);
                }
                Ok(())
            }
            Change::TopicReadOut { room, upto } => {
                if self.update("read_out = max(read_out, ?3)", *room, *upto)? {
                    self.show_room(*room);
                }
                Ok(())
            }
            Change::Reactions {
                chat,
                id,
                min,
                all,
                fresh,
            } => self.reacted(*chat, *id, (*min, all), *fresh),
            Change::Guarded { chat, on } => self.guarded(*chat, *on),
            Change::Detail {
                chat,
                id,
                content,
                detail,
            } => self.detail((*chat, *id), *content, detail),
            Change::Poll { id, poll, votes } => self.polled(*id, poll.as_ref(), votes),
            Change::Draft(draft) => self.server_draft(draft),
            Change::DraftTold { room, date } => self.draft_told(*room, *date),
            Change::PinnedMessages { chat, ids, on } => self.pinned_messages(*chat, ids, *on),
            Change::AllPinned { chat, messages } => self.all_pinned(*chat, messages),
            Change::TopicHush { room, until } => self.topic_hush(*room, *until),
            Change::Folders(all) => self.all_folders(all),
            Change::Folder(folder) => self.folder(folder),
            Change::FolderGone(id) => self.folder_gone(*id),
            Change::Stock(stock) => self.stock(stock),
            Change::Paged { page, card, file } => self.paged(*page, card, file.as_ref()),
            Change::Talked {
                chat,
                id,
                count,
                top,
                seen,
            } => self.talked((*chat, *id), *count, (*top, *seen)),
            Change::Flat { chat, on } => self.flatten(*chat, *on),
            Change::Saved { chat, all, whole } => self.all_saved(*chat, all, *whole),
            Change::FolderOrder(order) => self.folder_order(order),
            Change::Tags(on) => self.tags(*on),
            Change::AllLooked { room, mentions } => self.all_looked(*room, *mentions),
            Change::Lives { chat, seconds } => self.lives(*chat, *seconds),
            Change::Cleared(chat) => self.cleared(*chat),
            Change::Replaced { random, kept } => self.replaced(*random, *kept),
        }
    }

    fn state(&self, state: SyncState) -> Result<(), StoreError> {
        self.tx
            .prepare_cached(
                "INSERT INTO tg_sync (space, pts, qts, date, seq, listed)
                 VALUES (?1, ?2, ?3, ?4, ?5, 0)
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
        let mut s = self.tx.prepare_cached(sql)?;
        if s.execute(params![self.space, state.pts, state.seq])? == 0 {
            self.state(state)?;
        }
        Ok(())
    }

    fn listed(&mut self, all: Option<&[i64]>) -> Result<(), StoreError> {
        self.tx
            .prepare_cached("UPDATE tg_sync SET listed = ?2 WHERE space = ?1")?
            .execute(params![self.space, all.is_some()])?;
        self.touched.list = true;
        let Some(all) = all else {
            return Ok(());
        };
        let all: BTreeSet<i64> = all.iter().copied().collect();
        let known: Vec<i64> = self
            .tx
            .prepare_cached("SELECT chat FROM tg_dialog WHERE space = ?1")?
            .query_map([self.space], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        for chat in known.into_iter().filter(|chat| !all.contains(chat)) {
            // Про секретні чати сервер у списку не каже: вони живуть лише тут. Чату, відкритого з
            // пошуку, у ньому теж нема, а людина його саме читає.
            if secret_id(chat).is_none() && !self.is("guest", chat)? {
                self.drop_dialog(chat)?;
            }
        }
        Ok(())
    }

    fn peer(&mut self, peer: &Peer) -> Result<(), StoreError> {
        let was = self.is_forum(peer.id)?;
        let face = match peer.face {
            Some(photo) if !photo.sure && self.knows(peer.id)? => None,
            face => face,
        };
        // Неповний об'єкт (`min`) не знає ні права звертатись, ні чи можна писати: повного він
        // не заступає. А повний заступає будь-який, якщо в ньому щось змінилось.
        let mut s = self.tx.prepare_cached(
            "INSERT INTO tg_peer VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT DO UPDATE SET hash = excluded.hash, kind = excluded.kind,
                 title = excluded.title, flags = excluded.flags | (flags & ?9),
                 layer = excluded.layer, tl = excluded.tl
             WHERE (excluded.hash IS NOT NULL OR tg_peer.hash IS NULL)
                 AND (tl, hash, flags & ~?9) IS NOT (excluded.tl, excluded.hash, excluded.flags)",
        )?;
        let changed = s.execute(params![
            self.space,
            peer.id,
            peer.hash,
            peer.kind,
            peer.title,
            peer.flags,
            self.layer,
            peer.tl,
            peer_flags::GUARDED
        ])?;
        if changed != 0 {
            self.show_room(peer.id.into());
            self.rename_secrets(peer.id, &peer.title)?;
            self.renew_forum(peer.id, was)?;
        }
        if let Some(photo) = face {
            self.face(peer.id, photo)?;
        }
        Ok(())
    }

    fn knows(&self, peer: i64) -> Result<bool, StoreError> {
        let sql = "SELECT EXISTS (SELECT 1 FROM tg_peer WHERE space = ?1 AND id = ?2)";
        let mut s = self.tx.prepare_cached(sql)?;
        Ok(s.query_row([self.space, peer], |r| r.get(0))?)
    }

    /// У співрозмовника таке фото. Інше, ніж було, — стара картинка зникає.
    fn face(&mut self, peer: i64, new: Photo) -> Result<(), StoreError> {
        let sql = "SELECT photo FROM tg_face WHERE space = ?1 AND peer = ?2";
        let row = self
            .tx
            .prepare_cached(sql)?
            .query_row([self.space, peer], |r| r.get(0));
        let old: i64 = row.optional()?.unwrap_or(0);
        if new.id == 0 {
            let sql = "DELETE FROM tg_face WHERE space = ?1 AND peer = ?2";
            self.tx.prepare_cached(sql)?.execute([self.space, peer])?;
        } else {
            let sql = "INSERT INTO tg_face (space, peer, photo, dc, hash)
                       VALUES (?1, ?2, ?3, ?4, coalesce(?5, 0))
                       ON CONFLICT DO UPDATE SET photo = excluded.photo, dc = excluded.dc,
                           hash = coalesce(?5, hash), used = iif(photo = excluded.photo, used, 0),
                           size = iif(photo = excluded.photo, size, 0),
                           data = iif(photo = excluded.photo, data, NULL)
                       WHERE (photo, dc, hash)
                           IS NOT (excluded.photo, excluded.dc, coalesce(?5, hash))";
            let place = params![self.space, peer, new.id, new.dc, new.hash];
            self.tx.prepare_cached(sql)?.execute(place)?;
        }
        if old != new.id {
            self.show_room(peer.into());
            let sql = "SELECT chat FROM tg_secret WHERE space = ?1 AND user = ?2";
            let mut s = self.tx.prepare_cached(sql)?;
            let rows = s.query_map([self.space, peer], |r| r.get(0))?;
            for chat in rows {
                self.touched.headers.insert(chat?);
            }
        }
        Ok(())
    }

    fn guarded(&mut self, chat: i64, on: bool) -> Result<(), StoreError> {
        let sql = "UPDATE tg_peer SET flags = CASE ?3 WHEN 0 THEN flags & ~?4 ELSE flags | ?4 END
                   WHERE space = ?1 AND id = ?2 AND (flags & ?4 <> 0) <> ?3";
        let mut s = self.tx.prepare_cached(sql)?;
        if s.execute(params![self.space, chat, on, peer_flags::GUARDED])? != 0 {
            self.show_room(chat.into());
        }
        Ok(())
    }

    fn detail(
        &mut self,
        (chat, id): (i64, i32),
        content: u8,
        detail: &str,
    ) -> Result<(), StoreError> {
        let sql = "UPDATE tg_message SET detail = ?5
                   WHERE space = ?1 AND chat = ?2 AND id = ?3 AND content = ?4 AND detail <> ?5";
        let mut s = self.tx.prepare_cached(sql)?;
        if s.execute(params![self.space, chat, id, content, detail])? != 0 {
            self.touch(chat, id);
        }
        Ok(())
    }

    /// Нове ім'я людини. Сирий об'єкт лишається старим: повний прийде разом із наступною відповіддю.
    fn renamed(&mut self, id: i64, title: &str) -> Result<(), StoreError> {
        let sql = "UPDATE tg_peer SET title = ?3 WHERE space = ?1 AND id = ?2 AND title <> ?3";
        if self
            .tx
            .prepare_cached(sql)?
            .execute(params![self.space, id, title])?
            != 0
        {
            self.show_room(id.into());
            self.rename_secrets(id, title)?;
        }
        Ok(())
    }

    /// Секретний чат зветься так само, як співрозмовник.
    fn rename_secrets(&mut self, id: i64, title: &str) -> Result<(), StoreError> {
        let sql = "UPDATE tg_peer SET title = ?3 WHERE space = ?1 AND title <> ?3 AND id IN
                       (SELECT chat FROM tg_secret WHERE space = ?1 AND user = ?2)
                   RETURNING id";
        let mut s = self.tx.prepare_cached(sql)?;
        let rows = s.query_map(params![self.space, id, title], |r| r.get(0))?;
        for chat in rows {
            self.touched.headers.insert(chat?);
        }
        Ok(())
    }

    pub(super) fn known(&self, room: impl Into<Room>) -> Result<Option<Known>, StoreError> {
        let room = room.into();
        let (table, only) = room.bounds(3);
        let mut s = self.tx.prepare_cached(&format!(
            "SELECT top, counted, read_in, unread FROM {table} WHERE space = ?1 AND chat = ?2{only}"
        ))?;
        let row = s.query_row(params![self.space, room.chat, room.topic], |r| {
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
    pub(super) fn dialog(&mut self, chat: i64) -> Result<Known, StoreError> {
        if let Some(known) = self.known(chat)? {
            return Ok(known);
        }
        self.new_dialog(chat)?;
        self.touched.unsure.insert(chat);
        self.touched.list = true;
        Ok(Known {
            top: 0,
            counted: 0,
            read_in: 0,
            unread: 0,
        })
    }

    /// Чат, якого немає в списку, відкрили: попередній такий уже ні до чого, а про цей треба
    /// спитати сервер.
    fn meet(&mut self, chat: i64, peer: Option<&Peer>, beside: i64) -> Result<(), StoreError> {
        let others: Vec<i64> = self
            .tx
            .prepare_cached(
                "SELECT chat FROM tg_dialog
                 WHERE space = ?1 AND guest = 1 AND chat NOT IN (?2, ?3)",
            )?
            .query_map([self.space, chat, beside], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        others
            .into_iter()
            .try_for_each(|old| self.drop_dialog(old))?;
        if let Some(peer) = peer {
            self.peer(peer)?;
        }
        self.new_dialog(chat)?;
        self.update("guest = ?3", chat, 1)?;
        self.touched.unsure.insert(chat);
        Ok(())
    }

    pub(super) fn new_dialog(&self, chat: i64) -> Result<(), StoreError> {
        self.tx
            .prepare_cached(
                "INSERT OR IGNORE INTO tg_dialog (space, chat, top, counted, read_in, read_out,
                     told, unread, marked, pinned, archived, date)
                 VALUES (?1, ?2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0)",
            )?
            .execute([self.space, chat])?;
        Ok(())
    }

    /// `false` — розмови немає.
    pub(super) fn update(
        &self,
        set: &str,
        room: impl Into<Room>,
        value: i32,
    ) -> Result<bool, StoreError> {
        let room = room.into();
        let (table, only) = room.bounds(4);
        let sql = format!("UPDATE {table} SET {set} WHERE space = ?1 AND chat = ?2{only}");
        let mut s = self.tx.prepare_cached(&sql)?;
        Ok(s.execute(params![self.space, room.chat, value, room.topic])? != 0)
    }

    fn flag(&mut self, set: &str, chat: i64, value: i32) -> Result<(), StoreError> {
        self.touched.list |= self.update(set, chat, value)?;
        Ok(())
    }

    fn told_dialog(&mut self, new: &Dialog) -> Result<(), StoreError> {
        let chat = new.chat;
        if new.top == 0 {
            // З новою людиною ще ні слова: писати їй можна, а в списку її немає.
            if self.is("guest", chat)? {
                self.touched.unsure.remove(&chat);
                self.update("blank = ?3", chat, 1)?;
                self.show_room(chat.into());
                return Ok(());
            }
            return self.drop_dialog(chat);
        }
        let old = self.dialog(chat)?;
        self.touched.unsure.remove(&chat);
        // Повідомлення, новіші за названі сервером, прийшли, поки він відповідав.
        let (highest, extra, stirs) = self
            .tx
            .prepare_cached(
                "SELECT max(id), count(*) FILTER (WHERE out = 0 AND id > ?3 AND id > ?4),
                     count(*) FILTER (WHERE id > ?3 AND flags & ?5 <> 0),
                     count(*) FILTER (WHERE id > ?3 AND flags & ?6 <> 0)
             FROM tg_message WHERE space = ?1 AND chat = ?2",
            )?
            .query_row(
                params![
                    self.space,
                    chat,
                    new.top,
                    new.read_in,
                    message_flags::MENTION,
                    message_flags::STIRRED
                ],
                |r| {
                    let later = Stirs {
                        mentions: r.get(2)?,
                        reactions: r.get(3)?,
                    };
                    Ok((r.get::<_, Option<i32>>(0)?, r.get::<_, u32>(1)?, later))
                },
            )?;
        self.tx
            .prepare_cached(
                "UPDATE tg_dialog SET top = ?3, counted = ?4, read_in = ?5,
                     read_out = max(read_out, ?6), told = max(told, ?5), unread = ?7, marked = ?8,
                     archived = ?9, blank = 0, mentions = ?11, reactions = ?12, lives = ?13,
                     guest = guest AND EXISTS (SELECT 1 FROM tg_peer p
                         WHERE p.space = ?1 AND p.id = ?2 AND p.flags & ?10 <> 0)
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
                super::peer_flags::HIDDEN,
                new.stirs.mentions.saturating_add(stirs.mentions),
                new.stirs.reactions.saturating_add(stirs.reactions),
                new.lives,
            ])?;
        self.pin(chat, new.pinned)?;
        // Прочитане без зв'язку сервер ще не знає.
        if old.read_in > new.read_in {
            self.read_here(chat.into(), old.read_in)?;
        }
        self.show_room(chat.into());
        self.settling.insert(chat.into());
        Ok(())
    }

    fn is(&self, what: &'static str, chat: i64) -> Result<bool, StoreError> {
        let sql = format!("SELECT {what} FROM tg_dialog WHERE space = ?1 AND chat = ?2");
        let row = self
            .tx
            .prepare_cached(&sql)?
            .query_row([self.space, chat], |r| r.get(0));
        Ok(row.optional()?.unwrap_or(false))
    }

    /// Прибирає чат, якого немає в списку. Історія лишилась би на диску назавжди й невидимою, тож
    /// забувається завжди, а сам рядок чекає, доки в чаті є ненадіслане: видно його лише тут.
    fn drop_dialog(&mut self, chat: i64) -> Result<(), StoreError> {
        self.touched.unsure.remove(&chat);
        let sql = "DELETE FROM tg_dialog WHERE space = ?1 AND chat = ?2 AND NOT EXISTS
                   (SELECT 1 FROM tg_outbox o WHERE o.space = ?1 AND o.chat = ?2)";
        if self.tx.prepare_cached(sql)?.execute([self.space, chat])? == 0 {
            let sql =
                "UPDATE tg_dialog SET top = 0, counted = 0, unread = 0, marked = 0, pinned = 0,
                           mentions = 0, reactions = 0, scene = x''
                       WHERE space = ?1 AND chat = ?2";
            self.tx.prepare_cached(sql)?.execute([self.space, chat])?;
        }
        for sql in [
            "DELETE FROM tg_draft WHERE space = ?1 AND chat = ?2",
            // Чату з ботом немає — немає й сліду, що його кликали: спитаємо знову.
            "DELETE FROM tg_inline WHERE space = ?1 AND bot = ?2",
        ] {
            self.tx.prepare_cached(sql)?.execute([self.space, chat])?;
        }
        // Забрана картинка каже, що людину бачили: чату з нею вже немає — немає й картинки.
        let sql = format!(
            "{NO_FACE} WHERE space = ?1 AND peer = ?2
                 AND NOT EXISTS (SELECT 1 FROM tg_dialog WHERE space = ?1 AND chat = ?2)
                 AND NOT EXISTS (SELECT 1 FROM tg_secret WHERE space = ?1 AND user = ?2)"
        );
        self.tx.prepare_cached(&sql)?.execute([self.space, chat])?;
        self.forget(Some(chat))?;
        self.drop_threads(chat)
    }

    /// З чату вийшли: надсилати туди вже нічого.
    fn left(&mut self, chat: i64) -> Result<(), StoreError> {
        for sql in [
            "DELETE FROM tg_channel WHERE space = ?1 AND id = ?2",
            "DELETE FROM tg_outbox WHERE space = ?1 AND chat = ?2",
            "DELETE FROM tg_mute WHERE space = ?1 AND chat = ?2",
        ] {
            self.tx.prepare_cached(sql)?.execute([self.space, chat])?;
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
        Ok(if self.lasts(m.chat, origin)? {
            &m.quote
        } else {
            ""
        })
    }

    /// Чи повідомлення тут і не одноразове: лише з такого на диск може лягти уривок.
    pub(super) fn lasts(&self, chat: i64, id: i32) -> Result<bool, StoreError> {
        let sql = "SELECT flags FROM tg_message WHERE space = ?1 AND chat = ?2 AND id = ?3";
        let mut s = self.tx.prepare_cached(sql)?;
        let flags = s.query_row(params![self.space, chat, id], |r| r.get::<_, u32>(0));
        let known = flags.optional()?;
        Ok(known.is_some_and(|flags| flags & message_flags::ONE_TIME == 0))
    }

    /// Стерте не живе далі фрагментом у ненадісланому й у чернетках. Без `id` — усе в чаті.
    pub(super) fn unquote(&mut self, chat: i64, id: Option<i32>) -> Result<(), StoreError> {
        for sql in [
            "UPDATE tg_outbox SET quote = '', quote_marks = x'', quote_at = 0, excerpt = ''
             WHERE space = ?1 AND chat = ?2 AND (?3 IS NULL OR reply = ?3)
                 AND (quote <> '' OR excerpt <> '')",
            "UPDATE tg_draft SET quote = '', quote_marks = x'', quote_at = 0
             WHERE space = ?1 AND chat = ?2 AND (?3 IS NULL OR reply = ?3) AND quote <> ''",
        ] {
            let mut s = self.tx.prepare_cached(sql)?;
            s.execute(params![self.space, chat, id])?;
        }
        Ok(())
    }

    fn pin(&mut self, chat: i64, on: bool) -> Result<(), StoreError> {
        // Щойно закріплений — перший; порядок решти сервер каже окремо.
        let set = "pinned = CASE WHEN ?3 = 0 THEN 0 WHEN pinned > 0 THEN pinned ELSE
                   (SELECT max(p.pinned) + 1 FROM tg_dialog p WHERE p.space = ?1) END";
        self.flag(set, chat, i32::from(on))
    }

    /// Порядок закріплених. Секретних чатів сервер не називає: вони лишаються на своїх місцях, хіба
    /// що порядок назвала сама людина.
    fn pins(&mut self, archived: bool, order: &[i64]) -> Result<(), StoreError> {
        let mut order = order.to_vec();
        let sql = "SELECT chat FROM tg_dialog
                   WHERE space = ?1 AND archived = ?2 AND pinned > 0 ORDER BY pinned DESC, chat";
        let old: Vec<i64> = self
            .tx
            .prepare_cached(sql)?
            .query_map(params![self.space, archived], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        for (at, chat) in old.into_iter().enumerate() {
            if super::secret_id(chat).is_some() && !order.contains(&chat) {
                order.insert(at.min(order.len()), chat);
            }
        }
        self.tx
            .prepare_cached("UPDATE tg_dialog SET pinned = 0 WHERE space = ?1 AND archived = ?2")?
            .execute(params![self.space, archived])?;
        for (rank, chat) in (1..).zip(order.iter().rev()) {
            self.update("pinned = ?3", *chat, rank)?;
        }
        self.touched.list = true;
        Ok(())
    }

    /// Чи збережено таке повідомлення.
    pub(super) fn has(&self, chat: i64, id: i32) -> Result<bool, StoreError> {
        let sql =
            "SELECT EXISTS (SELECT 1 FROM tg_message WHERE space = ?1 AND chat = ?2 AND id = ?3)";
        let mut s = self.tx.prepare_cached(sql)?;
        Ok(s.query_row(params![self.space, chat, id], |r| r.get(0))?)
    }

    /// Найближчий новіший збережений рядок розмови.
    fn next(&self, room: Room, id: i32) -> Result<Option<(i32, bool)>, StoreError> {
        let mut s = self.tx.prepare_cached(&format!(
            "SELECT id, {} FROM tg_message WHERE space = ?1 AND chat = ?2 AND id > ?3{}
             ORDER BY id LIMIT 1",
            room.joined(),
            room.only(4)
        ))?;
        let row = s.query_row(params![self.space, room.chat, id, room.topic], |r| {
            Ok((r.get(0)?, r.get(1)?))
        });
        Ok(row.optional()?)
    }

    fn highest(&self, room: Room) -> Result<Option<i32>, StoreError> {
        let sql = format!(
            "SELECT max(id) FROM tg_message WHERE space = ?1 AND chat = ?2{}",
            room.only(3)
        );
        let mut s = self.tx.prepare_cached(&sql)?;
        let place = params![self.space, room.chat, room.topic];
        Ok(s.query_row(place, |r| r.get(0))?)
    }

    /// Розмови, до яких належить повідомлення: чат і, якщо в ньому є теми, тема.
    fn rooms(&self, m: &Message) -> Result<(Room, Option<Room>), StoreError> {
        let chat = m.chat;
        let saved = m.extra.reach.saved;
        let topic = if saved != 0 {
            self.saved(chat, saved)?
        } else {
            let topic = self.room(Room {
                chat,
                topic: m.topic,
            })?;
            let is_open = |topic| self.is_thread(Room { chat, topic });
            let thread = m.extra.reach.thread;
            // Поза темами розмова буває лише з коментарів, а допис, під яким вони, — її початок.
            if topic.topic != 0 || chat >= CHANNELS_BELOW {
                topic.topic
            } else if is_open(thread)? {
                thread
            } else if is_open(m.id)? {
                m.id
            } else {
                0
            }
        };
        Ok((chat.into(), (topic != 0).then_some(Room { chat, topic })))
    }

    /// Прапорці й подробиця для запису. Відкрите одноразове сервер, який про це ще не знає чи склав
    /// відповідь раніше, називає новим: чуже вдруге не відкриється (`AUDIT.md` S74), а своє не
    /// стане «ще не відкритим» (U28).
    fn once(&self, m: &Message) -> Result<(u32, String), StoreError> {
        const NEW: u32 = message_flags::OPENABLE | message_flags::WHOLE;
        let now = self.unseen_in(m)?;
        let spent = now & !NEW | message_flags::SPENT;
        if now & message_flags::UNHEARD != 0 {
            return Ok((self.unheard(m, now)?, m.detail.clone()));
        }
        if now & message_flags::ONE_TIME == 0 {
            return Ok((now, m.detail.clone()));
        }
        let sql = "SELECT flags, detail FROM tg_message WHERE space = ?1 AND chat = ?2 AND id = ?3
                       AND flags & ?4 != 0";
        let known: Option<(u32, String)> = self
            .tx
            .prepare_cached(sql)?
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
                .prepare_cached(sql)?
                .query_row(params![self.space, m.id], |r| r.get(0))?
        {
            return Ok((spent, m.detail.clone()));
        }
        Ok((now, m.detail.clone()))
    }

    /// Те саме про голосове: сервер, що ще не знає про прослухане, називає його новим. Своє, якого
    /// він щойно не бачив, у нас без позначки лише тому, що про неї ще ніхто не сказав. У черзі
    /// «побачено» своє буває лише через реакцію на нього: співрозмовник його ще не слухав.
    fn unheard(&self, m: &Message, flags: u32) -> Result<u32, StoreError> {
        let heard: bool = self
            .tx
            .prepare_cached(
                "SELECT NOT ?5 AND EXISTS (SELECT 1 FROM tg_heard
                                           WHERE space = ?1 AND chat = ?2 AND id = ?3)
                     OR EXISTS (SELECT 1 FROM tg_message
                                WHERE space = ?1 AND chat = ?2 AND id = ?3 AND file > 0
                                    AND flags & ?4 = 0)",
            )?
            .query_row(
                params![self.space, m.chat, m.id, message_flags::UNHEARD, m.out],
                |r| r.get(0),
            )?;
        Ok(if heard {
            flags & !message_flags::UNHEARD
        } else {
            flags
        })
    }

    /// `joined` і `threaded` — чи немає пропуску перед ним у чаті й у його темі.
    fn insert(&mut self, m: &Message, joined: bool, threaded: bool) -> Result<(), StoreError> {
        let (quote, (flags, detail)) = (self.quote(m)?, self.once(m)?);
        let (file, place) = m.file.as_ref().map(|f| (f.id, &f.place)).unzip();
        let (origin, name) = m.origin.as_ref().map(|o| (o.peer, &o.name)).unzip();
        let topic = self.rooms(m)?.1.map_or(0, |room| room.topic);
        self.tx
            .prepare_cached(
                "INSERT INTO tg_message (space, chat, id, date, sender, out, content, text,
                     detail, reply, quote, edited, expires, flags, joined, layer, tl, file, place,
                     album, topic, threaded, marks, origin, origin_name)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
                  ?18, ?19, ?20, ?21, ?22, ?23, ?24, coalesce(?25, ''))",
            )?
            .execute(params![
                self.space, m.chat, m.id, m.date, m.sender, m.out, m.content, m.text, detail,
                m.reply, quote, m.edited, m.expires, flags, joined, self.layer, m.tl, file, place,
                m.album, topic, threaded, m.marks, origin, name,
            ])?;
        self.extra(m)?;
        self.reach(m, topic)?;
        if flags & message_flags::PINNED != 0 {
            self.touched.pins.insert(m.chat);
        }
        self.touch(m.chat, m.id);
        self.settle_topic(m.chat, topic);
        Ok(())
    }

    fn rewrite(&mut self, m: &Message) -> Result<(), StoreError> {
        let (quote, (flags, detail)) = (self.quote(m)?, self.once(m)?);
        let (file, place) = m.file.as_ref().map(|f| (f.id, &f.place)).unzip();
        let (origin, name) = m.origin.as_ref().map(|o| (o.peer, &o.name)).unzip();
        let sql = "SELECT flags FROM tg_message WHERE space = ?1 AND chat = ?2 AND id = ?3";
        let old: u32 = self
            .tx
            .prepare_cached(sql)?
            .query_row(params![self.space, m.chat, m.id], |r| r.get(0))?;
        if (old ^ flags) & message_flags::PINNED != 0 {
            self.touched.pins.insert(m.chat);
        }
        // Коментарі до допису могли відкрити вже після того, як повідомлення тут з'явилось.
        let topic = self.rooms(m)?.1.map_or(0, |room| room.topic);
        if let Some(file) = file {
            // Своє щойно надіслане: файл уже тут, а номер йому сервер дав лише тепер.
            self.tx
                .prepare_cached(
                    "UPDATE OR REPLACE tg_file SET file = ?4 WHERE space = ?1 AND file =
                         (SELECT file FROM tg_message
                          WHERE space = ?1 AND chat = ?2 AND id = ?3 AND file < 0)",
                )?
                .execute(params![self.space, m.chat, m.id, file])?;
        }
        self.tx
            .prepare_cached(
                "UPDATE tg_message SET date = ?4, sender = ?5, out = ?6, content = ?7, text = ?8,
                     detail = ?9, reply = ?10, quote = ?11, edited = ?12, expires = ?13,
                     flags = ?14, layer = ?15, tl = ?16, file = ?17, place = ?18, album = ?19,
                     marks = ?20, origin = ?21, origin_name = coalesce(?22, ''),
                     threaded = iif(topic = ?23, threaded, id = ?23), topic = ?23
                 WHERE space = ?1 AND chat = ?2 AND id = ?3",
            )?
            .execute(params![
                self.space, m.chat, m.id, m.date, m.sender, m.out, m.content, m.text, detail,
                m.reply, quote, m.edited, m.expires, flags, self.layer, m.tl, file, place, m.album,
                m.marks, origin, name, topic,
            ])?;
        self.extra(m)?;
        self.reach(m, topic)?;
        self.touch(m.chat, m.id);
        if (old ^ flags) & STIRS != 0 {
            // Доки сервер відповість, побачене вже не лічимо.
            self.stir((m.chat, topic), old & !flags, -1)?;
            self.doubt_stirs(m.chat, topic);
        }
        self.settle_topic(m.chat, topic);
        Ok(())
    }

    pub(super) fn touch(&mut self, chat: i64, id: i32) {
        self.touched.messages.entry((chat, id.into())).or_insert(0);
        self.touched.gone.remove(&(chat, id.into()));
        self.touched.list = true;
        self.settling.insert(chat.into());
    }

    fn settle_topic(&mut self, chat: i64, topic: i32) {
        if topic != 0 {
            self.settling.insert(Room { chat, topic });
            self.touched.topics.insert(chat);
        }
    }

    /// Чат і всі його теми: у котрій із них що змінилось, уже не дізнатись.
    fn settle_all(&mut self, chat: i64) -> Result<(), StoreError> {
        self.settling.insert(chat.into());
        let topics: Vec<i32> = self
            .tx
            .prepare_cached("SELECT id FROM tg_topic WHERE space = ?1 AND chat = ?2")?
            .query_map([self.space, chat], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        for topic in topics {
            self.settle_topic(chat, topic);
        }
        Ok(())
    }

    fn queue(&mut self, out: &mut Outgoing, date: i32) -> Result<Option<Draft>, StoreError> {
        self.dialog(out.chat)?;
        // Написали — чат уже свій. Відкладене ще можна й передумати.
        if out.later == 0 {
            self.update("guest = ?3", out.chat, 0)?;
        }
        let room = self.room(Room {
            chat: out.chat,
            topic: out.topic,
        })?;
        out.topic = room.topic;
        let (load, forward) = (out.load.as_ref(), out.forward);
        let quote = out.quote.as_deref().cloned().unwrap_or_default();
        let (width, height) = load.map_or((0, 0), |load| load.sides);
        let content = forward.map_or(load.map_or(0, |load| load.content), |f| f.content);
        self.tx
            .prepare_cached(
                "INSERT INTO tg_outbox (space, random, chat, text, reply, date, failed,
                     content, detail, media, size, width, height, topic, marks, source, source_id,
                     bare, seconds, album, length, wave, cover, quiet, spoiler, doc, quote,
                     quote_marks, quote_at, excerpt, edit, later)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16,
                     ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30, ?31)",
            )?
            .execute(params![
                self.space,
                out.random,
                out.chat,
                out.text,
                out.reply,
                date,
                content,
                load.map_or("", |load| load.name.as_str()),
                load.and_then(|load| load.media).map(MediaId::get),
                load.map_or(0, |load| i64::try_from(load.size).unwrap_or(i64::MAX)),
                width,
                height,
                room.topic,
                out.marks,
                forward.map_or(0, |f| f.chat),
                forward.map_or(0, |f| f.id),
                forward.map_or(0, |f| f.bare),
                load.map_or(0, |load| load.seconds),
                out.album,
                load.map_or(0, |load| load.length),
                load.map_or(&[][..], |load| load.wave.as_slice()),
                load.map_or(&[][..], |load| load.cover.as_slice()),
                out.quiet,
                load.is_some_and(|load| load.spoiler),
                load.and_then(|load| load.doc.as_ref())
                    .map_or(0, |doc| doc.id),
                quote.text,
                quote.marks,
                quote.at,
                out.excerpt,
                out.edit,
                out.later,
            ])?;
        out.num = self.tx.last_insert_rowid();
        if out.edit != 0 {
            // Це ще не повідомлення: видно лише, що файл у старому замінюється.
            self.touch(out.chat, out.edit);
            return Ok(None);
        }
        // З текстом чернетку сервер стирає сам (`clear_draft`). Файл же йде й годину, і за цей час
        // набирають нове: стерли б його. Тож про підпис кажемо одразу й окремо.
        let mut empty = None;
        if out.load.is_none() && out.is_typed() {
            self.drop_draft(room)?;
        } else if out.is_typed() {
            empty = self.empty_draft(room, date)?;
        }
        self.show_queued(out.chat, out.num, out.later);
        self.settle_topic(room.chat, room.topic);
        Ok(empty)
    }

    fn show_queued(&mut self, chat: i64, num: i64, later: i32) {
        if later != 0 {
            self.touched.later.insert(chat);
            return;
        }
        self.touched
            .messages
            .insert((chat, num.saturating_neg()), 0);
        self.touched.list = true;
        self.settling.insert(chat.into());
    }

    /// Повідомлення, про сусідів якого нічого не відомо.
    pub(super) fn top(&mut self, m: &Message) -> Result<(), StoreError> {
        if self.has(m.chat, m.id)? {
            return self.rewrite(m);
        }
        self.insert(m, false, false)
    }

    /// Чи немає пропуску перед новим повідомленням розмови, останнє в якій — `top`.
    fn attached(&self, room: Room, id: i32, top: i32) -> Result<bool, StoreError> {
        Ok(match self.next(room, id)? {
            // Усередині: діра лишається дірою, а суцільне — суцільним.
            Some((_, joined)) => joined,
            None => match self.highest(room)? {
                Some(highest) => highest == top,
                // Сервер сказав, що тут ще ні слова: це — перше.
                None => room.topic == 0 && top == 0 && self.is("blank", room.chat)?,
            },
        })
    }

    fn new_message(&mut self, m: &Message) -> Result<(), StoreError> {
        if self.has(m.chat, m.id)? {
            return self.rewrite(m);
        }
        let (chat, topic) = self.rooms(m)?;
        let dialog = self.dialog(m.chat)?;
        let joined = self.attached(chat, m.id, dialog.top)?;
        let known = match topic {
            Some(room) => self.known(room)?.map(|known| (room, known)),
            None => None,
        };
        let threaded = match &known {
            Some((room, known)) => self.attached(*room, m.id, known.top)?,
            None => false,
        };
        // Тема починається із самого повідомлення про неї: старіших у ній немає.
        let starts = topic.is_some_and(|room| room.topic == m.id);
        self.insert(m, joined, threaded || starts)?;
        self.follow(chat, &dialog, m)?;
        self.welcome(m.chat)?;
        match (known, topic) {
            (Some((room, known)), _) => self.follow(room, &known, m)?,
            (None, Some(room)) => self.topic_stale(room)?,
            (None, None) => {}
        }
        Ok(())
    }

    /// Чат, знайдений пошуком, ожив: тепер він такий самий, як решта, і наступний знайдений його не
    /// заступить. Канал, де нас немає, лишається лише переглянутим.
    fn welcome(&self, chat: i64) -> Result<(), StoreError> {
        let sql = "UPDATE tg_dialog SET guest = 0 WHERE space = ?1 AND chat = ?2 AND guest = 1
                       AND NOT EXISTS (SELECT 1 FROM tg_peer p
                           WHERE p.space = ?1 AND p.id = ?2 AND p.flags & ?3 <> 0)";
        let place = params![self.space, chat, super::peer_flags::HIDDEN];
        self.tx.prepare_cached(sql)?.execute(place)?;
        Ok(())
    }

    /// Нове повідомлення рухає кінець розмови й лічильник.
    fn follow(&mut self, room: Room, known: &Known, m: &Message) -> Result<(), StoreError> {
        if m.id > known.top {
            self.update("top = ?3", room, m.id)?;
        }
        if !m.out && m.id > known.read_in && m.id > known.counted {
            self.set_unread(room, known.unread.saturating_add(1))?;
        }
        if m.id > known.counted {
            self.stirred(room, m.flags)?;
        }
        Ok(())
    }

    pub(super) fn set_unread(
        &mut self,
        room: impl Into<Room>,
        unread: u32,
    ) -> Result<(), StoreError> {
        let room = room.into();
        let (table, only) = room.bounds(4);
        let sql = format!("UPDATE {table} SET unread = ?3 WHERE space = ?1 AND chat = ?2{only}");
        let mut s = self.tx.prepare_cached(&sql)?;
        s.execute(params![self.space, room.chat, unread, room.topic])?;
        self.show_room(room);
        Ok(())
    }

    fn deleted(&mut self, channel: Option<i64>, ids: &[i32]) -> Result<(), StoreError> {
        for id in ids {
            let chat = match channel {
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
                .prepare_cached(&format!(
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
            let mut s = self.tx.prepare_cached(&sql)?;
            let chat = s.query_row(heard, |r| r.get(0)).optional()?;
            drop(s);
            if let Some(chat) = chat {
                self.touch(chat, *id);
            }
            self.seen_common(*id)?;
        }
        Ok(())
    }

    /// Голосове прослухано; `ours` — чи й своє, тобто співрозмовником. `false` — нічого не
    /// змінилось.
    fn heard(&mut self, chat: i64, id: i32, ours: bool) -> Result<bool, StoreError> {
        let changed = self
            .tx
            .prepare_cached(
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
        let sql = "SELECT topic, joined, threaded, out, flags FROM tg_message
                   WHERE space = ?1 AND chat = ?2 AND id = ?3";
        let row: Option<(i32, bool, bool, bool, u32)> = self
            .tx
            .prepare_cached(sql)?
            .query_row(params![self.space, chat, id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .optional()?;
        let Some((topic, joined, threaded, out, flags)) = row else {
            return Ok(());
        };
        self.stir((chat, topic), flags, -1)?;
        let whole = Room::from(chat);
        let room = Room { chat, topic };
        let rooms = [
            Some((whole, joined)),
            (topic != 0).then_some((room, threaded)),
        ];
        for (room, joined) in rooms.into_iter().flatten() {
            if let (Some((next, true)), false) = (self.next(room, id)?, joined) {
                self.join(room, next, false)?;
            }
        }
        self.tx
            .prepare_cached("DELETE FROM tg_message WHERE space = ?1 AND chat = ?2 AND id = ?3")?
            .execute(params![self.space, chat, id])?;
        self.unquote(chat, Some(id))?;
        self.touched.messages.remove(&(chat, id.into()));
        self.touched.gone.insert((chat, id.into()));
        self.touched.list = true;
        if flags & message_flags::PINNED != 0 {
            self.touched.pins.insert(chat);
        }
        self.settling.insert(whole);
        if topic == id && topic != super::GENERAL {
            // Разом із першим повідомленням зникає й сама тема, а «General» починається не з нього.
            self.lose(whole, joined, id, out)?;
            return self.topic_gone(room);
        }
        self.settle_topic(chat, topic);
        for (room, joined) in rooms.into_iter().flatten() {
            self.lose(room, joined, id, out)?;
        }
        Ok(())
    }

    /// Видалене з розмови міняє її лічильник і, може, кінець. `joined` — чи не було перед ним
    /// пропуску.
    fn lose(&mut self, room: Room, joined: bool, id: i32, out: bool) -> Result<(), StoreError> {
        let Some(known) = self.known(room)? else {
            return Ok(());
        };
        if !out && id > known.read_in {
            self.set_unread(room, known.unread.saturating_sub(1))?;
        }
        if id >= known.top {
            let highest = self.highest(room)?;
            self.update("top = ?3", room, highest.unwrap_or(0))?;
            // Що тепер останнє, знаємо напевно, лише якщо пропуску перед видаленим не було.
            if (!joined || highest.is_none()) && secret_id(room.chat).is_none() {
                if room.topic == 0 {
                    self.touched.unsure.insert(room.chat);
                } else {
                    self.touched.unsure_topics.insert(room);
                }
            }
        }
        Ok(())
    }

    fn join(&self, room: Room, id: i32, joined: bool) -> Result<(), StoreError> {
        let mut s = self.tx.prepare_cached(&format!(
            "UPDATE tg_message SET {} = ?4 WHERE space = ?1 AND chat = ?2 AND id = ?3{}",
            room.joined(),
            room.only(5)
        ))?;
        s.execute(params![self.space, room.chat, id, joined, room.topic])?;
        Ok(())
    }

    fn incoming(&self, room: Room, after: i32, upto: i32) -> Result<u32, StoreError> {
        let mut s = self.tx.prepare_cached(&format!(
            "SELECT count(*) FROM tg_message
             WHERE space = ?1 AND chat = ?2 AND id > ?3 AND id <= ?4 AND out = 0{}",
            room.only(5)
        ))?;
        let place = params![self.space, room.chat, after, upto, room.topic];
        Ok(s.query_row(place, |r| r.get(0))?)
    }

    pub(super) fn read_here(&mut self, room: Room, upto: i32) -> Result<bool, StoreError> {
        let Some(known) = self.known(room)? else {
            return Ok(false);
        };
        // Більше за останнє прочитати не можна: інакше наступні зникли б із лічильника.
        let upto = upto.min(known.top);
        if upto <= known.read_in {
            return Ok(false);
        }
        let read = self.incoming(room, known.read_in, upto)?;
        self.update("read_in = ?3", room, upto)?;
        if room.topic == 0 {
            self.update("marked = ?3", room, 0)?;
        }
        self.set_unread(room, known.unread.saturating_sub(read))?;
        self.settling.insert(room);
        Ok(true)
    }

    fn read_there(&mut self, chat: i64, upto: i32, unread: u32) -> Result<(), StoreError> {
        if self.has_topics(chat)? {
            // Так сервер каже про групу з темами загалом, а межі в неї свої в кожної теми.
            self.touched.unsure.insert(chat);
            let topic = super::GENERAL;
            return self.topic_read(Room { chat, topic }, upto);
        }
        let Some(dialog) = self.known(chat)? else {
            return Ok(());
        };
        self.update("told = max(told, ?3)", chat, upto)?;
        // Прочитано далі, ніж каже сервер: його лічильник уже застарів.
        if upto >= dialog.read_in {
            self.update("read_in = ?3, counted = top", chat, upto)?;
            self.set_unread(chat, unread)?;
            self.settling.insert(chat.into());
        }
        Ok(())
    }

    fn page(
        &mut self,
        room: Room,
        lo: i32,
        next: i32,
        messages: &[Message],
    ) -> Result<(), StoreError> {
        let chat = room.chat;
        // Від старіших: відповідь мусить застати те, що цитує.
        let mut named: Vec<(&Message, Room)> = Vec::new();
        for m in messages {
            let own = self.rooms(m)?.1.unwrap_or_else(|| chat.into());
            // Сторінка теми нічого не каже про решту чату.
            if m.chat == chat && (lo..next).contains(&m.id) && (room.topic == 0 || own == room) {
                named.push((m, own));
            }
        }
        named.sort_by_key(|(m, _)| m.id);
        // Чого сервер у цьому проміжку не назвав, того вже немає.
        let kept: BTreeSet<i32> = named.iter().map(|(m, _)| m.id).collect();
        let sql = format!(
            "SELECT id FROM tg_message
             WHERE space = ?1 AND chat = ?2 AND id >= ?3 AND id < ?4{}",
            room.only(5)
        );
        let stored: Vec<i32> = self
            .tx
            .prepare_cached(&sql)?
            .query_map(params![self.space, chat, lo, next, room.topic], |r| {
                r.get(0)
            })?
            .collect::<Result<_, _>>()?;
        // Допису, під яким коментарі, сервер серед них не називає.
        let start = if self.is_thread(room)? { room.topic } else { 0 };
        for id in stored {
            if !kept.contains(&id) && id != start {
                self.remove(chat, id)?;
            }
        }
        // Під найстаршим сторінки може бути діра, якщо це не початок. Сторінка всього чату суцільна
        // й для кожної його теми, а сторінка теми про чат не каже нічого.
        let mut seen: BTreeSet<Room> = BTreeSet::new();
        for (m, own) in named {
            let first = seen.insert(room);
            let first_own = if own == room { first } else { seen.insert(own) };
            let joined = room.topic == 0 && (lo == 0 || !first);
            let threaded = own.topic != 0 && (lo == 0 || !first_own || own.topic == m.id);
            if self.has(chat, m.id)? {
                self.rewrite(m)?;
                if joined {
                    self.join(chat.into(), m.id, true)?;
                }
                if threaded {
                    self.join(own, m.id, true)?;
                }
            } else {
                // Усередині суцільного шматка чату воно його не рве.
                let inside = matches!(self.next(chat.into(), m.id)?, Some((_, true)));
                self.insert(m, joined || inside, threaded)?;
            }
        }
        if !kept.is_empty() || lo == 0 {
            self.join(room, next, true)?;
        }
        if let Some(known) = self.known(room)? {
            let highest = self.highest(room)?.unwrap_or(0);
            if highest > known.top {
                self.update("top = ?3", room, highest)?;
            }
            self.settling.insert(room);
        }
        Ok(())
    }

    pub(super) fn forget(&mut self, chat: Option<i64>) -> Result<(), StoreError> {
        match chat {
            Some(chat) => {
                for sql in [
                    "DELETE FROM tg_message WHERE space = ?1 AND chat = ?2",
                    // Коментарі й «Збережене» — окремі розмови з місцем і чернеткою, а не список, який
                    // сервер назве наново.
                    "DELETE FROM tg_topic WHERE space = ?1 AND chat = ?2 AND flags & 8 = 0",
                    "UPDATE tg_dialog SET topics = 0, pins = 0, blank = 0
                     WHERE space = ?1 AND chat = ?2",
                ] {
                    self.tx.execute(sql, [self.space, chat])?;
                }
                self.touched.topics.insert(chat);
            }
            None => {
                for sql in [
                    "DELETE FROM tg_message WHERE space = ?1 AND chat > ?2",
                    "UPDATE tg_dialog SET pins = 0, blank = 0 WHERE space = ?1 AND chat > ?2",
                ] {
                    self.tx.execute(sql, [self.space, CHANNELS_BELOW])?;
                }
            }
        }
        self.touched.forgotten.insert(chat);
        self.touched.list = true;
        Ok(())
    }

    fn queued(&self, chat: i64, id: i64, failed: bool) -> Result<Option<Outgoing>, StoreError> {
        let sql = format!("{QUEUED} WHERE num = -?3 AND space = ?1 AND chat = ?2 AND failed >= ?4");
        let mut s = self.tx.prepare_cached(&sql)?;
        let row = s.query_row(params![self.space, chat, id, failed], outgoing);
        Ok(row.optional()?)
    }

    fn sent(&mut self, random: i64, id: i32) -> Result<(), StoreError> {
        let mut s = self.tx.prepare_cached(
            "DELETE FROM tg_outbox WHERE space = ?1 AND random = ?2
             RETURNING num, chat, text, reply, date, content, detail, media, size, topic, marks,
                 source, bare, album, excerpt, later",
        )?;
        let row = s.query_row([self.space, random], |r| {
            let reply: i32 = r.get(3)?;
            let media: Option<i64> = r.get(7)?;
            let content: u8 = r.get(5)?;
            let forwarded = r.get::<_, i64>(11)? != 0;
            // Файл, якого на диску немає, — це одноразове. Пересилати такі не можна.
            let once = content != 0 && media.is_none() && !forwarded;
            let message = Message {
                chat: r.get(1)?,
                id,
                topic: r.get(9)?,
                date: r.get(4)?,
                sender: 0,
                out: true,
                content,
                text: r.get(2)?,
                marks: r.get(10)?,
                detail: r.get(6)?,
                origin: None,
                reply: (reply != 0).then_some(reply),
                quote: r.get(14)?,
                edited: false,
                expires: None,
                flags: if once {
                    message_flags::ONE_TIME | message_flags::WHOLE
                } else if forwarded && r.get::<_, u8>(12)? == 0 {
                    message_flags::FORWARDED
                } else {
                    0
                },
                // Доки сервер не дав йому номера — від'ємний свій: таких у сервера не буває.
                file: media.map(|media| File {
                    id: media.saturating_neg(),
                    place: Vec::new(),
                }),
                extra: Extra::default(),
                // Свій номер альбому: серверів прийде з самим повідомленням.
                album: r.get(13)?,
                tl: Vec::new(),
            };
            let load: Option<(i64, i64)> = media.zip(r.get(8)?);
            Ok((r.get::<_, i64>(0)?, message, load, r.get::<_, i32>(15)?))
        });
        // Прибране людиною, коли воно вже летіло, прийде звичайним повідомленням.
        let Some((num, message, load, later)) = row.optional()? else {
            return Ok(());
        };
        if later != 0 {
            // Номер — серед відкладених, а не в історії: туди воно стане, коли прийде час.
            self.touched.later.insert(message.chat);
            let empty = self.known(message.chat)?.is_some_and(|d| d.top == 0);
            if empty && !self.is("guest", message.chat)? {
                self.drop_dialog(message.chat)?;
            }
            return Ok(());
        }
        if id <= 0 {
            return Ok(());
        }
        // Саме повідомлення могло ще не прийти: з черги воно вже зникло, а бачити його треба.
        if !self.has(message.chat, id)? {
            self.new_message(&message)?;
        }
        if let Some((media, size)) = load {
            // Своє фото вже тут: забирати його із сервера ще раз не треба.
            self.tx
                .prepare_cached(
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
                    super::files::day(message.date)
                ])?;
        }
        let place = (message.chat, i64::from(id));
        self.touched.messages.insert(place, num.saturating_neg());
        self.touched.list = true;
        self.settling.insert(message.chat.into());
        self.settle_topic(message.chat, message.topic);
        Ok(())
    }

    /// Час і лічильник розмов, яких щось торкнулось. Суцільну від прочитаного до останнього
    /// історію рахуємо самі: число сервера могло розминутись із повідомленнями. Теми — перші: з них
    /// складається лічильник групи.
    fn settle(&mut self) -> Result<(), StoreError> {
        let mut rooms = std::mem::take(&mut self.settling);
        let chats: Vec<Room> = rooms.iter().map(|room| room.chat.into()).collect();
        rooms.extend(chats);
        let mut rooms: Vec<Room> = rooms.into_iter().collect();
        rooms.sort_by_key(|room| room.topic == 0);
        for room in rooms {
            let (table, only) = room.bounds(3);
            self.tx
                .prepare_cached(&format!(
                    "UPDATE {table} SET date = max(
                         coalesce((SELECT m.date FROM tg_message m WHERE m.space = ?1
                             AND m.chat = ?2 AND m.id = {table}.top), 0),
                         coalesce((SELECT max(o.date) FROM tg_outbox o WHERE o.space = ?1
                             AND o.chat = ?2 AND o.edit = 0 AND o.later = 0{}), 0),
                         coalesce((SELECT r.date FROM tg_draft r WHERE r.space = ?1
                             AND r.chat = ?2 AND r.topic = ?3 AND r.text <> ''), 0),
                         coalesce((SELECT s.date FROM tg_secret s WHERE s.space = ?1
                             AND s.chat = ?2), 0))
                     WHERE space = ?1 AND chat = ?2{only}",
                    room.only(3)
                ))?
                .execute(params![self.space, room.chat, room.topic])?;
            let Some(known) = self.known(room)? else {
                continue;
            };
            if room.topic == 0 && self.has_topics(room.chat)? {
                let sql = "SELECT coalesce(sum(unread), 0) FROM tg_topic
                           WHERE space = ?1 AND chat = ?2";
                let unread: u32 = self
                    .tx
                    .prepare_cached(sql)?
                    .query_row([self.space, room.chat], |r| r.get(0))?;
                if unread != known.unread {
                    self.set_unread(room, unread)?;
                }
                continue;
            }
            let sql = format!(
                "SELECT count(*) FILTER (WHERE out = 0), coalesce(min({}), 1),
                     coalesce(max(id), 0)
                 FROM tg_message WHERE space = ?1 AND chat = ?2 AND id > ?3{}",
                room.joined(),
                room.only(4)
            );
            let (unread, whole, highest): (u32, bool, i32) =
                self.tx.prepare_cached(&sql)?.query_row(
                    params![self.space, room.chat, known.read_in, room.topic],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )?;
            let whole = whole && (highest == known.top || known.top <= known.read_in);
            if whole && unread != known.unread {
                self.set_unread(room, unread)?;
            }
        }
        Ok(())
    }
}
