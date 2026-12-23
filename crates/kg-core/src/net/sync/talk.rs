//! Теми, папки, закріплене, чернетки й пересилання: що про них спитати і що записати. Частина
//! [`Sync`]: черга, паузи й відмови в них спільні з повідомленнями.
//!
//! Списки (теми групи, закріплене, папки) вантажаться, коли їх уперше показують, і далі живуть
//! оновленнями. Папки й «без звуку» для видів чатів — на початку кожної синхронізації: оновлень про
//! них різниця може й не принести.

use std::collections::BTreeSet;

use grammers_mtsender::RpcError;
use grammers_tl_types::{Deserializable, Serializable, enums, functions, types};
use kg_ipc::ChatRefusal;
use kg_store::chats::{Change, Draft, Folder, Forward, GENERAL, Outgoing, Room, folder_flags};

use super::{Answer, Ask, Kind, Queued, SearchWork, Sync, Told, Work, read, wait};
use crate::net::marks;
use crate::net::parse::{self, bare};

/// Тем на сторінку.
const TOPICS: i32 = 100;
/// Закріплених повідомлень за раз. Старіших не видно (`AUDIT.md` D120).
const PINS: i32 = 100;
/// Папок: більше сервер не дозволяє нікому.
const FOLDERS_MAX: usize = 200;
/// Пересланих за один запит.
const FORWARDS: usize = 100;

/// Чого хоче людина від тем, папок і закріпленого.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum TalkWork {
    /// Завантажити список тем групи.
    Topics(i64),
    /// Перепитати про теми.
    TopicPeek(Vec<Room>),
    /// Завантажити закріплене в чаті.
    Pins(i64),
    Draft(Draft),
    /// Нова тема чи зміна наявної; у нової номера ще немає.
    Topic {
        room: Room,
        edit: TopicEdit,
    },
    Archive {
        chat: i64,
        on: bool,
    },
    PinChat {
        chat: i64,
        on: bool,
    },
    ChatOrder {
        archived: bool,
        order: Vec<i64>,
    },
    Pin {
        chat: i64,
        id: i32,
        on: bool,
        loud: bool,
        both: bool,
    },
    UnpinAll(Room),
    /// Папка, якою вона має стати; `tl` — якою була.
    Folder(Folder),
    FolderGone(i32),
    FolderOrder(Vec<i32>),
    Search(SearchWork),
    /// Приєднатись до каналу чи вийти з нього.
    Join {
        chat: i64,
        on: bool,
    },
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum TopicEdit {
    Create {
        title: String,
        color: i32,
        icon: i64,
        random: i64,
    },
    Rename {
        title: String,
        icon: i64,
    },
    Close(bool),
    Hide(bool),
    Pin(bool),
    Delete,
}

impl TalkWork {
    pub(super) const fn kind(&self) -> Kind {
        match self {
            Self::Topics(_) | Self::TopicPeek(_) | Self::Pins(_) => Kind::Topics,
            _ => Kind::Other,
        }
    }

    /// Чернетка чекає на зв'язок: людина її вже набрала й пішла.
    pub(super) const fn lasts(&self) -> bool {
        matches!(self, Self::Draft(_))
    }

    /// Чи `old` уже ні до чого.
    pub(super) fn replaces(&self, old: &Self) -> bool {
        match (self, old) {
            (Self::Draft(new), Self::Draft(old)) => new.room == old.room,
            (Self::Folder(new), Self::Folder(old)) => new.id == old.id,
            (
                Self::ChatOrder { archived, .. },
                Self::ChatOrder {
                    archived: before, ..
                },
            ) => archived == before,
            (Self::FolderOrder(_), Self::FolderOrder(_)) => true,
            _ => false,
        }
    }

    /// Чат, про який людині сказати «не вдалось»; 0 — це про папку, `None` — вона цього не просила.
    pub(super) const fn blames(&self) -> Option<i64> {
        match self {
            Self::Draft(_) | Self::TopicPeek(_) | Self::Pins(_) | Self::Search(_) => None,
            Self::Topics(chat)
            | Self::Archive { chat, .. }
            | Self::PinChat { chat, .. }
            | Self::Join { chat, .. }
            | Self::Pin { chat, .. } => Some(*chat),
            Self::Topic { room, .. } | Self::UnpinAll(room) => Some(room.chat),
            Self::ChatOrder { .. }
            | Self::Folder(_)
            | Self::FolderGone(_)
            | Self::FolderOrder(_) => Some(0),
        }
    }
}

/// Що саме спитано.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::net) enum TalkAsk {
    Topics,
    TopicPeek(i64, Vec<i32>),
    Pins(i64),
    Folders,
    Scope(u8),
    /// Переслане одним запитом.
    Forward(Vec<u32>),
    /// Знайдені повідомлення; число — номер пошуку.
    Search(u32),
    /// Чати за іменем.
    Names(u32),
    Contacts,
}

/// Де ми у списку тем. Обірвалось — та сама сторінка ще раз.
struct Listing {
    chat: i64,
    /// Дата, повідомлення й тема, після яких іде наступна сторінка.
    from: (i32, i32, i32),
    seen: Vec<i32>,
    pinned: Vec<i32>,
}

/// Чого ще не спитано.
pub(super) struct Talk {
    forums: BTreeSet<i64>,
    listing: Option<Listing>,
    peeks: BTreeSet<Room>,
    pins: BTreeSet<i64>,
    folders: bool,
    scopes: BTreeSet<u8>,
}

impl Talk {
    pub(super) const fn new() -> Self {
        Self {
            forums: BTreeSet::new(),
            listing: None,
            peeks: BTreeSet::new(),
            pins: BTreeSet::new(),
            folders: false,
            scopes: BTreeSet::new(),
        }
    }

    pub(super) fn refresh(&mut self) {
        self.folders = true;
        self.scopes.extend([0, 1, 2]);
    }

    pub(super) fn peek(&mut self, room: Room) {
        self.peeks.insert(room);
    }

    fn drop_chat(&mut self, chat: i64) {
        self.forums.remove(&chat);
        self.pins.remove(&chat);
        self.peeks.retain(|room| room.chat != chat);
        self.listing.take_if(|listing| listing.chat == chat);
    }
}

/// Куди відповідають і в яку тему пишуть. Новий лист у тему — відповідь на її перше повідомлення, а
/// тему відповіді називають окремо, якщо це не «General» (`api/forum`).
pub(super) fn reply_to(topic: i32, reply: i32) -> Option<enums::InputReplyTo> {
    let inside = topic > GENERAL;
    let id = if reply == 0 && inside { topic } else { reply };
    (id != 0).then(|| {
        types::InputReplyToMessage {
            reply_to_msg_id: id,
            top_msg_id: (inside && id != topic).then_some(topic),
            reply_to_peer_id: None,
            quote_text: None,
            quote_entities: None,
            quote_offset: None,
            monoforum_peer_id: None,
            todo_item_id: None,
            poll_option: None,
            quote_rich: None,
        }
        .into()
    })
}

/// Чи можна переслати разом: сервер бере одне джерело, одне місце й один вигляд на запит.
fn together(a: &Outgoing, b: &Outgoing) -> bool {
    let same = |a: Forward, b: Forward| (a.chat, a.bare) == (b.chat, b.bare);
    let forwards = a.forward.zip(b.forward).is_some_and(|(a, b)| same(a, b));
    forwards && (a.chat, a.topic) == (b.chat, b.topic)
}

impl Sync {
    /// Те, що треба спитати, але не в черзі: `false` — це звичайна робота.
    pub(super) fn add_talk(&mut self, work: &TalkWork) -> bool {
        match work {
            TalkWork::Topics(chat) => {
                let loads = |listing: &Listing| listing.chat == *chat;
                if !self.talk.listing.as_ref().is_some_and(loads) {
                    self.talk.forums.insert(*chat);
                }
            }
            TalkWork::TopicPeek(rooms) => self.talk.peeks.extend(rooms),
            TalkWork::Pins(chat) => {
                self.talk.pins.insert(*chat);
            }
            TalkWork::Search(work) => self.search(work),
            work => {
                self.works
                    .retain(|q| !matches!(&q.work, Work::Talk(old) if work.replaces(old)));
                return false;
            }
        }
        true
    }

    /// Чи чекає ще зміна цієї папки; `None` — будь-якої.
    fn folder_waits(&self, id: Option<i32>) -> bool {
        self.works.iter().any(|queued| match &queued.work {
            Work::Talk(TalkWork::Folder(Folder { id: own, .. }) | TalkWork::FolderGone(own)) => {
                id.is_none_or(|id| id == *own)
            }
            _ => false,
        })
    }

    /// Не вийшло, а в базі вже так, як хотіла людина: що є насправді, скаже сервер.
    pub(super) fn talk_refused(&mut self, work: &TalkWork) {
        if matches!(work, TalkWork::Folder(_) | TalkWork::FolderGone(_)) {
            self.talk.folders = true;
        }
    }

    /// Сказане в розмові робить її чернетку зайвою: стирає її й сервер.
    pub(super) fn sent_draft(&mut self, out: &Outgoing) {
        if out.is_typed() {
            let (chat, topic) = (out.chat, out.topic);
            let same = |room: Room| room == Room { chat, topic };
            self.works
                .retain(|q| !matches!(&q.work, Work::Talk(TalkWork::Draft(old)) if same(old.room)));
        }
    }

    pub(super) fn leave_talk(&mut self, chat: i64) {
        self.talk.drop_chat(chat);
    }

    pub(super) fn next_talk(&mut self) -> Option<(Ask, Vec<u8>)> {
        let (ask, body) = self
            .next_topics()
            .or_else(|| self.next_topic_peek())
            .or_else(|| self.next_pins())
            .or_else(|| self.next_folders())?;
        Some((Ask::Talk(ask), body))
    }

    fn next_topics(&mut self) -> Option<(TalkAsk, Vec<u8>)> {
        loop {
            if self.talk.listing.is_none() {
                let chat = self.talk.forums.pop_first()?;
                self.talk.listing = Some(Listing {
                    chat,
                    from: (0, 0, 0),
                    seen: Vec::new(),
                    pinned: Vec::new(),
                });
            }
            let listing = self.talk.listing.as_ref()?;
            let (chat, (offset_date, offset_id, offset_topic)) = (listing.chat, listing.from);
            if let Some(peer) = self.input(chat) {
                let request = functions::messages::GetForumTopics {
                    peer,
                    q: None,
                    icon_emoji_id: None,
                    closed: None,
                    offset_date,
                    offset_id,
                    offset_topic,
                    limit: TOPICS,
                };
                return Some((TalkAsk::Topics, request.to_bytes()));
            }
            self.no_topics(ChatRefusal::Gone);
        }
    }

    fn next_topic_peek(&mut self) -> Option<(TalkAsk, Vec<u8>)> {
        loop {
            let chat = self.talk.peeks.first()?.chat;
            if let Some(peer) = self.input(chat) {
                let of_chat = self.talk.peeks.iter().filter(|room| room.chat == chat);
                let topics: Vec<i32> = of_chat.map(|room| room.topic).take(100).collect();
                let request = functions::messages::GetForumTopicsById {
                    peer,
                    topics: topics.clone(),
                };
                return Some((TalkAsk::TopicPeek(chat, topics), request.to_bytes()));
            }
            self.talk.peeks.retain(|room| room.chat != chat);
        }
    }

    fn next_pins(&mut self) -> Option<(TalkAsk, Vec<u8>)> {
        loop {
            let chat = *self.talk.pins.first()?;
            if let Some(peer) = self.input(chat) {
                let request = functions::messages::Search {
                    peer,
                    q: String::new(),
                    from_id: None,
                    saved_peer_id: None,
                    saved_reaction: None,
                    top_msg_id: None,
                    filter: enums::MessagesFilter::InputMessagesFilterPinned,
                    min_date: 0,
                    max_date: 0,
                    offset_id: 0,
                    add_offset: 0,
                    limit: PINS,
                    max_id: 0,
                    min_id: 0,
                    hash: 0,
                };
                return Some((TalkAsk::Pins(chat), request.to_bytes()));
            }
            self.talk.pins.remove(&chat);
        }
    }

    fn next_folders(&self) -> Option<(TalkAsk, Vec<u8>)> {
        // Поки зміна в дорозі, сервер назвав би те, що було до неї.
        if self.talk.folders && !self.folder_waits(None) {
            let request = functions::messages::GetDialogFilters {};
            return Some((TalkAsk::Folders, request.to_bytes()));
        }
        let scope = *self.talk.scopes.first()?;
        let peer = match scope {
            0 => enums::InputNotifyPeer::InputNotifyUsers,
            1 => enums::InputNotifyPeer::InputNotifyChats,
            _ => enums::InputNotifyPeer::InputNotifyBroadcasts,
        };
        let request = functions::account::GetNotifySettings { peer };
        Some((TalkAsk::Scope(scope), request.to_bytes()))
    }

    pub(super) fn talked(&mut self, ask: TalkAsk, answer: Result<Vec<u8>, RpcError>) {
        match ask {
            TalkAsk::Topics => self.topics(read(answer)),
            TalkAsk::TopicPeek(chat, topics) => self.topics_peeked(chat, &topics, read(answer)),
            TalkAsk::Pins(chat) => match read(answer) {
                Ok(found) => {
                    self.talk.pins.remove(&chat);
                    if let Some((messages, _)) = self.unpacked(found) {
                        let messages = messages.iter().filter_map(|m| parse::message(m, self.me));
                        let messages = messages.collect();
                        self.changes.push(Change::AllPinned { chat, messages });
                    }
                }
                Err(Some(e)) if is_final(&e) => {
                    self.talk.pins.remove(&chat);
                }
                Err(e) => self.trouble(Kind::Topics, e.as_ref()),
            },
            TalkAsk::Folders => match read::<enums::messages::DialogFilters>(answer) {
                Ok(_) if self.folder_waits(None) => {}
                Ok(enums::messages::DialogFilters::Filters(d)) => {
                    self.talk.folders = false;
                    let known = d.filters.iter().take(FOLDERS_MAX);
                    let known = known.filter_map(|f| parse::server_folder(f, self.me));
                    let mut all: Vec<Folder> = known.collect();
                    if all.iter().all(|folder| folder.id != 0) {
                        all.insert(0, parse::folder(&enums::DialogFilter::Default, self.me));
                    }
                    self.changes.push(Change::Folders(all));
                }
                Err(Some(e)) if is_final(&e) => self.talk.folders = false,
                Err(e) => self.trouble(Kind::Topics, e.as_ref()),
            },
            TalkAsk::Scope(scope) => match read::<enums::PeerNotifySettings>(answer) {
                Ok(settings) => {
                    self.talk.scopes.remove(&scope);
                    let until = parse::muted(&settings).unwrap_or(0);
                    self.changes.push(Change::ScopeMuted { scope, until });
                }
                Err(Some(e)) if is_final(&e) => {
                    self.talk.scopes.remove(&scope);
                }
                Err(e) => self.trouble(Kind::Topics, e.as_ref()),
            },
            TalkAsk::Forward(numbers) => self.forwarded(&numbers, answer),
            TalkAsk::Search(number) => self.searched(number, read(answer)),
            TalkAsk::Names(number) => self.found_names(number, read(answer)),
            TalkAsk::Contacts => self.contacts(answer),
        }
    }

    /// Списку тем не буде.
    fn no_topics(&mut self, why: ChatRefusal) {
        if let Some(listing) = self.talk.listing.take() {
            self.refuse(&Work::Talk(TalkWork::Topics(listing.chat)), why, 0);
        }
    }

    fn topics(&mut self, answer: Answer<enums::messages::ForumTopics>) {
        let found = match answer {
            Ok(enums::messages::ForumTopics::Topics(found)) => found,
            Err(Some(e)) if is_final(&e) => return self.no_topics(super::refusal(&e)),
            Err(e) => {
                self.trouble(Kind::Topics, e.as_ref());
                // Відповіді не розібрати: повтор дасть те саме.
                return e.map_or_else(|| self.no_topics(ChatRefusal::Failed), drop);
            }
        };
        // Чат покинули, поки сервер думав.
        let Some(mut listing) = self.talk.listing.take() else {
            return;
        };
        let count = usize::try_from(found.count).unwrap_or(0);
        let by_creation = found.order_by_create_date;
        let chat = listing.chat;
        let known = listing.seen.len();
        let mut last = None;
        for (id, pinned, date, top) in self.learn_topics(chat, found) {
            if !listing.seen.contains(&id) {
                listing.seen.push(id);
                listing.pinned.extend(pinned.then_some(id));
            }
            last = Some((if by_creation { date.0 } else { date.1 }, top, id));
        }
        let whole = listing.seen.len() >= count || listing.seen.len() == known;
        if let Some(last) = last.filter(|_| !whole) {
            listing.from = last;
            self.talk.listing = Some(listing);
            return;
        }
        let (all, order) = (listing.seen, listing.pinned);
        self.changes.push(Change::Topics { chat, all });
        self.changes.push(Change::TopicPins { chat, order });
    }

    /// Записує названі теми. Повертає номер, чи закріплена, дати (створення й останнього
    /// повідомлення) і саме повідомлення.
    fn learn_topics(
        &mut self,
        chat: i64,
        found: types::messages::ForumTopics,
    ) -> Vec<(i32, bool, (i32, i32), i32)> {
        self.peers(&found.users, &found.chats);
        if let Some(id) = bare(chat).filter(|_| found.pts > 0) {
            self.channel_is_at(id, found.pts);
        }
        let messages = found.messages.iter();
        let tops: Vec<_> = messages
            .filter_map(|m| parse::message(m, self.me))
            .filter(|m| m.chat == chat)
            .collect();
        let dates: Vec<(i32, i32)> = tops.iter().map(|m| (m.id, m.date)).collect();
        self.changes.extend(tops.into_iter().map(Change::Top));
        let mut named = Vec::new();
        for raw in &found.topics {
            let enums::ForumTopic::Topic(t) = raw else {
                continue;
            };
            let said = dates.iter().find(|(id, _)| *id == t.top_message);
            let said = said.map_or(t.date, |(_, date)| *date);
            named.push((t.id, t.pinned, (t.date, said), t.top_message));
            if let Some((topic, draft)) = parse::topic(chat, raw) {
                self.changes.push(Change::Topic(topic));
                self.changes.push(Change::Draft(draft));
            }
        }
        named
    }

    fn topics_peeked(
        &mut self,
        chat: i64,
        topics: &[i32],
        answer: Answer<enums::messages::ForumTopics>,
    ) {
        match answer {
            Ok(enums::messages::ForumTopics::Topics(found)) => {
                let gone = found.topics.iter().filter_map(|topic| match topic {
                    enums::ForumTopic::Deleted(t) => Some(t.id),
                    enums::ForumTopic::Topic(_) => None,
                });
                let gone = gone.map(|topic| Change::TopicGone(Room { chat, topic }));
                self.changes.extend(gone);
                self.learn_topics(chat, found);
            }
            Err(Some(e)) if !is_final(&e) => return self.trouble(Kind::Topics, Some(&e)),
            Err(_) => {}
        }
        for topic in topics {
            self.talk.peeks.remove(&Room {
                chat,
                topic: *topic,
            });
        }
    }

    /// Переслане за один запит: ця робота й наступні такі самі в тому ж чаті.
    pub(super) fn forward(&self, index: usize) -> Option<(Ask, Vec<u8>)> {
        let mut group: Vec<(u32, &Outgoing)> = Vec::new();
        for queued in self.works.iter().skip(index) {
            let Work::Send(out) = &queued.work else {
                continue;
            };
            match group.first() {
                Some((_, first)) if first.chat != out.chat => continue,
                Some((_, first)) if !together(first, out) || queued.after.is_some() => break,
                _ => group.push((queued.number, out)),
            }
            if group.len() >= FORWARDS {
                break;
            }
        }
        let (_, first) = *group.first()?;
        let forward = first.forward?;
        let ids = group.iter().filter_map(|(_, out)| Some(out.forward?.id));
        let request = functions::messages::ForwardMessages {
            silent: false,
            background: false,
            with_my_score: false,
            drop_author: forward.bare != kg_ipc::Bare::Whole.code(),
            drop_media_captions: forward.bare == kg_ipc::Bare::Caption.code(),
            noforwards: false,
            allow_paid_floodskip: false,
            from_ephemeral: false,
            from_peer: self.input(forward.chat)?,
            id: ids.collect(),
            random_id: group.iter().map(|(_, out)| out.random).collect(),
            to_peer: self.input(first.chat)?,
            top_msg_id: (first.topic > GENERAL).then_some(first.topic),
            reply_to: None,
            schedule_date: None,
            schedule_repeat_period: None,
            send_as: None,
            quick_reply_shortcut: None,
            effect: None,
            video_timestamp: None,
            allow_paid_stars: None,
            suggested_post: None,
        };
        let numbers = group.iter().map(|(number, _)| *number).collect();
        Some((Ask::Talk(TalkAsk::Forward(numbers)), request.to_bytes()))
    }

    fn forwarded(&mut self, numbers: &[u32], answer: Result<Vec<u8>, RpcError>) {
        // Ті, чий номер уже прийшов з оновленням, із черги зникли самі.
        let (group, rest): (Vec<Queued>, _) = std::mem::take(&mut self.works)
            .into_iter()
            .partition(|q| numbers.contains(&q.number));
        self.works = rest.into();
        let body = match answer {
            Ok(body) => body,
            Err(error) => {
                for queued in group {
                    self.worked(queued, Err(error.clone()));
                }
                // Людині — одна відмова, а не сто.
                self.told.dedup();
                return;
            }
        };
        let updates = match enums::Updates::from_bytes(&body) {
            Ok(enums::Updates::Updates(u)) => u.updates,
            Ok(enums::Updates::Combined(u)) => u.updates,
            _ => return self.reconnected(),
        };
        let named = |random: i64| {
            let is_it = |u: &enums::Update| matches!(u, enums::Update::MessageId(u) if u.random_id == random);
            updates.iter().any(is_it)
        };
        // Видаленого тим часом сервер мовчки не пересилає.
        for queued in group {
            if let Work::Send(out) = &queued.work
                && !named(out.random)
            {
                self.fail(&queued.work, ChatRefusal::Gone);
            }
        }
        self.told.dedup();
    }

    pub(super) fn talk_request(&self, work: &TalkWork) -> Option<Vec<u8>> {
        Some(match work {
            TalkWork::Draft(draft) => functions::messages::SaveDraft {
                no_webpage: !self.duty.previews,
                invert_media: false,
                reply_to: reply_to(draft.room.topic, draft.reply),
                peer: self.input(draft.room.chat)?,
                message: draft.text.clone(),
                entities: marks::said(&draft.text, &draft.marks, |user| self.user(user)),
                media: None,
                effect: None,
                suggested_post: None,
                rich_message: None,
            }
            .to_bytes(),
            TalkWork::Topic { room, edit } => self.topic_request(*room, edit)?,
            TalkWork::Archive { chat, on } => functions::folders::EditPeerFolders {
                folder_peers: vec![
                    types::InputFolderPeer {
                        peer: self.input(*chat)?,
                        folder_id: i32::from(*on),
                    }
                    .into(),
                ],
            }
            .to_bytes(),
            TalkWork::PinChat { chat, on } => functions::messages::ToggleDialogPin {
                pinned: *on,
                peer: self.input_dialog(*chat)?,
            }
            .to_bytes(),
            TalkWork::ChatOrder { archived, order } => functions::messages::ReorderPinnedDialogs {
                force: true,
                folder_id: i32::from(*archived),
                order: order
                    .iter()
                    .filter_map(|chat| self.input_dialog(*chat))
                    .collect(),
            }
            .to_bytes(),
            TalkWork::Pin {
                chat,
                id,
                on,
                loud,
                both,
            } => functions::messages::UpdatePinnedMessage {
                silent: !loud,
                unpin: !on,
                pm_oneside: *on && !both,
                peer: self.input(*chat)?,
                id: *id,
            }
            .to_bytes(),
            TalkWork::UnpinAll(room) => functions::messages::UnpinAllMessages {
                peer: self.input(room.chat)?,
                top_msg_id: (room.topic != 0).then_some(room.topic),
                saved_peer_id: None,
            }
            .to_bytes(),
            TalkWork::Folder(folder) => functions::messages::UpdateDialogFilter {
                id: folder.id,
                filter: Some(self.filter(folder)),
            }
            .to_bytes(),
            TalkWork::FolderGone(id) => functions::messages::UpdateDialogFilter {
                id: *id,
                filter: None,
            }
            .to_bytes(),
            // Про папки лише цього пристрою сервер не знає.
            TalkWork::FolderOrder(order) => functions::messages::UpdateDialogFiltersOrder {
                order: order.iter().copied().filter(|id| *id >= 0).collect(),
            }
            .to_bytes(),
            TalkWork::Join { chat, on: true } => functions::channels::JoinChannel {
                for_news: false,
                channel: self.input_channel(*chat)?,
            }
            .to_bytes(),
            TalkWork::Join { chat, on: false } => functions::channels::LeaveChannel {
                channel: self.input_channel(*chat)?,
            }
            .to_bytes(),
            // Ці в черзі не бувають.
            TalkWork::Topics(_)
            | TalkWork::TopicPeek(_)
            | TalkWork::Pins(_)
            | TalkWork::Search(_) => return None,
        })
    }

    fn input_dialog(&self, chat: i64) -> Option<enums::InputDialogPeer> {
        let peer = self.input(chat)?;
        Some(types::InputDialogPeer { peer }.into())
    }

    fn topic_request(&self, room: Room, edit: &TopicEdit) -> Option<Vec<u8>> {
        let peer = self.input(room.chat)?;
        let topic_id = room.topic;
        let blank = |peer| functions::messages::EditForumTopic {
            peer,
            topic_id,
            title: None,
            icon_emoji_id: None,
            closed: None,
            hidden: None,
        };
        Some(match edit {
            TopicEdit::Create {
                title,
                color,
                icon,
                random,
            } => functions::messages::CreateForumTopic {
                title_missing: false,
                peer,
                title: title.clone(),
                icon_color: (*color != 0).then_some(*color),
                icon_emoji_id: (*icon != 0).then_some(*icon),
                random_id: *random,
                send_as: None,
            }
            .to_bytes(),
            TopicEdit::Rename { title, icon } => functions::messages::EditForumTopic {
                title: Some(title.clone()),
                // Значка-емодзі в «General» немає, і назвати його — помилка.
                icon_emoji_id: (topic_id != GENERAL).then_some(*icon),
                ..blank(peer)
            }
            .to_bytes(),
            TopicEdit::Close(on) => functions::messages::EditForumTopic {
                closed: Some(*on),
                ..blank(peer)
            }
            .to_bytes(),
            TopicEdit::Hide(on) => functions::messages::EditForumTopic {
                hidden: Some(*on),
                ..blank(peer)
            }
            .to_bytes(),
            TopicEdit::Pin(on) => functions::messages::UpdatePinnedForumTopic {
                peer,
                topic_id,
                pinned: *on,
            }
            .to_bytes(),
            TopicEdit::Delete => functions::messages::DeleteTopicHistory {
                peer,
                top_msg_id: topic_id,
            }
            .to_bytes(),
        })
    }

    /// Папка для сервера: те, чого ми не показуємо (колір, оформлення назви), лишається, як було.
    fn filter(&self, new: &Folder) -> enums::DialogFilter {
        use enums::DialogFilter as F;
        let old = F::from_bytes(&new.tl).unwrap_or(F::Default);
        let named: Vec<&enums::InputPeer> = match &old {
            F::Default => Vec::new(),
            F::Filter(f) => [&f.pinned_peers, &f.include_peers, &f.exclude_peers]
                .into_iter()
                .flatten()
                .collect(),
            F::Chatlist(f) => [&f.pinned_peers, &f.include_peers]
                .into_iter()
                .flatten()
                .collect(),
        };
        let peer = |chat: i64| {
            if chat == self.me {
                return Some(enums::InputPeer::PeerSelf);
            }
            // Чату може вже не бути в нас, але в папці він лишається.
            let same = |peer: &&&enums::InputPeer| parse::input_number(peer, self.me) == Some(chat);
            let old = || named.iter().find(same).map(|peer| (*peer).clone());
            self.input(chat).or_else(old)
        };
        let peers = |wanted: fn(i32) -> bool| -> Vec<enums::InputPeer> {
            let mut chats: Vec<_> = new.chats.iter().filter(|(_, how)| wanted(*how)).collect();
            chats.sort_by_key(|(_, how)| std::cmp::Reverse(*how));
            chats
                .into_iter()
                .filter_map(|(chat, _)| peer(*chat))
                .collect()
        };
        let title = |old: Option<&enums::TextWithEntities>| match old {
            Some(enums::TextWithEntities::Entities(old)) if parse::line(&old.text) == new.title => {
                old.clone().into()
            }
            _ => types::TextWithEntities {
                text: new.title.clone(),
                entities: Vec::new(),
            }
            .into(),
        };
        let emoticon = (!new.emoticon.is_empty()).then(|| new.emoticon.clone());
        let (pinned, others) = (peers(|how| how > 0), peers(|how| how == 0));
        let out = peers(|how| how < 0);
        if let F::Chatlist(old) = old {
            return types::DialogFilterChatlist {
                title: title(Some(&old.title)),
                emoticon,
                pinned_peers: pinned,
                include_peers: others,
                ..old
            }
            .into();
        }
        let old = match old {
            F::Filter(old) => Some(old),
            _ => None,
        };
        let on = |flag| new.flags & flag != 0;
        types::DialogFilter {
            contacts: on(folder_flags::CONTACTS),
            non_contacts: on(folder_flags::STRANGERS),
            groups: on(folder_flags::GROUPS),
            broadcasts: on(folder_flags::BROADCASTS),
            bots: on(folder_flags::BOTS),
            exclude_muted: on(folder_flags::NO_MUTED),
            exclude_read: on(folder_flags::NO_READ),
            exclude_archived: on(folder_flags::NO_ARCHIVED),
            title_noanimate: old.as_ref().is_some_and(|old| old.title_noanimate),
            id: new.id,
            title: title(old.as_ref().map(|old| &old.title)),
            emoticon,
            color: old.as_ref().and_then(|old| old.color),
            pinned_peers: pinned,
            include_peers: others,
            exclude_peers: out,
        }
        .into()
    }

    /// Сервер зробив. `true` — лише частину: просити ще.
    pub(super) fn talk_done(&mut self, work: &TalkWork, body: &[u8]) -> bool {
        match work {
            TalkWork::Draft(draft) => self.changes.push(Change::DraftTold {
                room: draft.room,
                date: draft.date,
            }),
            TalkWork::Topic { room, edit } => match edit {
                // Нову назве її перше повідомлення.
                TopicEdit::Create { .. } => {}
                TopicEdit::Pin(on) => {
                    let (room, on) = (*room, *on);
                    self.changes.push(Change::TopicPinned { room, on });
                }
                TopicEdit::Delete => {
                    if self.erased(room.chat, body) {
                        return true;
                    }
                    self.changes.push(Change::TopicGone(*room));
                }
                TopicEdit::Rename { .. } | TopicEdit::Close(_) | TopicEdit::Hide(_) => {
                    self.talk.peek(*room);
                }
            },
            TalkWork::Archive { chat, on } => {
                let (chat, on) = (*chat, *on);
                self.changes.push(Change::Archived { chat, on });
            }
            TalkWork::PinChat { chat, on } => {
                let (chat, on) = (*chat, *on);
                self.changes.push(Change::Pinned { chat, on });
            }
            TalkWork::ChatOrder { archived, order } => self.changes.push(Change::Pins {
                archived: *archived,
                order: order.clone(),
            }),
            TalkWork::Pin { chat, id, on, .. } => self.changes.push(Change::PinnedMessages {
                chat: *chat,
                ids: vec![*id],
                on: *on,
            }),
            TalkWork::UnpinAll(room) => return self.erased(room.chat, body),
            // Уже змінена знову: далі відповість та зміна.
            TalkWork::Folder(Folder { id, .. }) | TalkWork::FolderGone(id)
                if self.folder_waits(Some(*id)) => {}
            TalkWork::Folder(folder) => {
                let filter = self.filter(folder);
                let folder = parse::folder(&filter, self.me);
                self.changes.push(Change::Folder(folder));
            }
            TalkWork::FolderGone(id) => self.changes.push(Change::FolderGone(*id)),
            TalkWork::FolderOrder(order) => {
                self.changes.push(Change::FolderOrder(order.clone()));
            }
            TalkWork::Join { chat, on: true } => {
                if let Err(why) = self.joined(*chat, body) {
                    self.refuse(&Work::Talk(work.clone()), why, 0);
                }
            }
            // Про вихід скажуть оновлення з відповіді.
            TalkWork::Join { .. }
            | TalkWork::Topics(_)
            | TalkWork::TopicPeek(_)
            | TalkWork::Pins(_)
            | TalkWork::Search(_) => {}
        }
        false
    }

    /// Сервер стер частину історії: що саме, скаже різниця. `true` — стер не все.
    fn erased(&mut self, chat: i64, body: &[u8]) -> bool {
        let Ok(enums::messages::AffectedHistory::History(done)) =
            enums::messages::AffectedHistory::from_bytes(body)
        else {
            self.reconnected();
            return false;
        };
        match bare(chat) {
            Some(id) => self.channel_is_at(id, done.pts),
            None => self.reconnected(),
        }
        done.offset > 0
    }

    /// Сервер відмовив назавжди. Чернетки він уже не візьме, тож і нагадувати про неї ні до чого.
    pub(super) fn talk_failed(&mut self, work: &TalkWork) {
        if let TalkWork::Draft(draft) = work {
            self.changes.push(Change::DraftTold {
                room: draft.room,
                date: draft.date,
            });
        }
    }

    /// Оновлення, які нічого в базі не міняють або про які треба перепитати. `true` — це воно.
    pub(super) fn overhear(&mut self, update: &enums::Update) -> bool {
        match update {
            enums::Update::DialogFilters => self.talk.folders = true,
            enums::Update::PinnedForumTopics(u) if u.order.is_none() => {
                // Порядку не сказано: перечитати весь список.
                let chat = parse::number(&u.peer);
                self.talk.forums.extend(chat);
            }
            enums::Update::ServiceNotification(u) => {
                let text = parse::cut(u.message.clone(), kg_ipc::SHOWN_MESSAGE_MAX);
                let (marks, _) = marks::heard(&text, Some(&u.entities));
                self.told.push(Told::Notice(Notice {
                    popup: u.popup,
                    text,
                    marks,
                }));
            }
            update => {
                let Some((room, who, act)) = parse::typing(update) else {
                    return false;
                };
                // Про себе людина й так знає.
                if who != self.me && !self.hidden.contains(&room.chat) {
                    let same = |told: &Told| matches!(told, Told::Typing { room: r, who: w, .. } if (*r, *w) == (room, who));
                    self.told.retain(|told| !same(told));
                    if self.told.len() < TOLD_MAX {
                        self.told.push(Told::Typing { room, who, act });
                    }
                }
            }
        }
        true
    }
}

/// Скільки сказаного чекає разом: «набирає» старіє швидше, ніж устигають прочитати.
const TOLD_MAX: usize = 200;

/// Сповіщення від самого Telegram.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Notice {
    pub(crate) popup: bool,
    pub(crate) text: String,
    pub(crate) marks: Vec<u8>,
}

impl std::fmt::Debug for Notice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Notice(..)")
    }
}

/// Повторювати немає сенсу: сервер відмовив у самому проханні.
fn is_final(error: &RpcError) -> bool {
    wait(error).is_none() && (400..500).contains(&error.code)
}
