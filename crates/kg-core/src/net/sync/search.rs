//! Пошук: чати за іменем, повідомлення всюди чи в одному чаті, а для пошуку серед своїх — ще й
//! контакти. Частина [`Sync`].
//!
//! Знайдене в базу не пишеться: воно може бути з чужих чатів, яких людина ніколи не відкриє. Тож і
//! людей із нього ядро віддає поруч, а не записує.

use grammers_mtsender::RpcError;
use grammers_tl_types::{Deserializable, Serializable, enums, functions, types};
use kg_ipc::{ChatRefusal, SearchFilter};
use kg_store::chats::{Mark, Message, Peer, Room, peer_flags};

use super::talk::TalkAsk;
use super::{Answer, Kind, Sync, Told, read, refusal, wait};
use crate::net::{extra, parse};

/// Повідомлень на сторінку.
const PAGE: i32 = 50;
/// Чатів за іменем.
const NAMES: i32 = 20;
/// Більшого за це сервер на такий запит не дає, а кадр для UI не гумовий.
const FOUND_MAX: usize = 100;

/// Що шукати.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Search {
    /// Номер, який дав UI.
    pub(crate) number: u32,
    /// `None` — усюди.
    pub(crate) room: Option<Room>,
    pub(crate) filter: SearchFilter,
    pub(crate) query: String,
    /// Чиї повідомлення; 0 — усіх.
    pub(crate) from: i64,
    /// Не раніше й раніше за це, Unix; 0 — без межі.
    pub(crate) since: i32,
    pub(crate) until: i32,
    /// Серед відкритих дописів усього Telegram: запит — хештег.
    pub(crate) public: bool,
    /// З цим тегом у «Збереженому».
    pub(crate) tag: Option<Mark>,
    /// Чиє «Збережене»; 0 — усе.
    pub(crate) peer: i64,
}

impl Search {
    pub(crate) const fn new(number: u32, filter: SearchFilter, query: String) -> Self {
        Self {
            number,
            room: None,
            filter,
            query,
            from: 0,
            since: 0,
            until: 0,
            public: false,
            tag: None,
            peer: 0,
        }
    }

    /// Нема чого шукати: без слів сервер шукає лише за видом, автором, датою чи тегом, а всюди —
    /// лише за датою.
    pub(crate) fn is_empty(&self) -> bool {
        let dated = self.since != 0 || self.until != 0;
        let narrow = self.filter != SearchFilter::All || self.from != 0 || self.tag.is_some();
        let known = dated || (narrow && self.room.is_some());
        self.query.is_empty() && (self.public || !known)
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum SearchWork {
    Start(Search),
    More(u32),
    Stop,
}

/// Знайдене на одне питання.
#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct Found {
    pub(crate) number: u32,
    /// Ще не на все відповіли.
    pub(crate) loading: bool,
    pub(crate) more: bool,
    /// Скільки повідомлень усього; `None` — це не про повідомлення.
    pub(crate) total: Option<u32>,
    pub(crate) trouble: Option<ChatRefusal>,
    /// Чати й люди, про яких тут мова: у базі їх може й не бути.
    pub(crate) peers: Vec<Peer>,
    /// Чати за іменем і їхні публічні імена.
    pub(crate) chats: Vec<(i64, String, bool)>,
    pub(crate) messages: Vec<Message>,
}

impl std::fmt::Debug for Found {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Found(..)")
    }
}

/// Де ми в пошуку, який триває.
pub(super) struct Seeking {
    what: Search,
    names: bool,
    page: bool,
    /// Рейтинг чи дата, повідомлення й чат, після яких іде наступна сторінка.
    from: (i32, i32, i64),
    seen: usize,
    /// Є наступна сторінка: імена приходять після неї й мусять сказати те саме.
    more: bool,
}

#[derive(Default)]
pub(super) struct Searching {
    pub(super) now: Option<Seeking>,
    /// Контакти: `None` — ще не питали, `true` — треба.
    pub(super) contacts: Option<bool>,
}

const fn filter(filter: SearchFilter) -> enums::MessagesFilter {
    use enums::MessagesFilter as F;
    match filter {
        SearchFilter::All => F::InputMessagesFilterEmpty,
        SearchFilter::Media => F::InputMessagesFilterPhotoVideo,
        SearchFilter::Files => F::InputMessagesFilterDocument,
        SearchFilter::Links => F::InputMessagesFilterUrl,
        SearchFilter::Voice => F::InputMessagesFilterRoundVoice,
        SearchFilter::Music => F::InputMessagesFilterMusic,
    }
}

/// Публічне ім'я: своє чи перше з куплених.
fn name(own: Option<&String>, more: Option<&Vec<enums::Username>>) -> String {
    let bought = || {
        let mut active = more?.iter().filter_map(|name| match name {
            enums::Username::Username(name) if name.active => Some(&name.username),
            enums::Username::Username(_) => None,
        });
        active.next()
    };
    own.or_else(bought)
        .map(|name| parse::line(name))
        .unwrap_or_default()
}

impl Sync {
    pub(super) fn search(&mut self, work: &SearchWork) {
        match work {
            SearchWork::Start(what) => {
                let everywhere = what.room.is_none();
                let names = everywhere
                    && !what.public
                    && what.filter == SearchFilter::All
                    && !what.query.is_empty();
                if names && self.searching.contacts.is_none() {
                    self.searching.contacts = Some(true);
                }
                self.searching.now = Some(Seeking {
                    what: what.clone(),
                    names,
                    page: true,
                    from: (0, 0, 0),
                    seen: 0,
                    more: false,
                });
            }
            SearchWork::More(number) => {
                if let Some(now) = self.seeking(*number) {
                    now.page = true;
                }
            }
            SearchWork::Stop => self.searching.now = None,
        }
    }

    fn seeking(&mut self, number: u32) -> Option<&mut Seeking> {
        let now = self.searching.now.as_mut();
        now.filter(|now| now.what.number == number)
    }

    /// Зв'язку немає: людина чекає на відповідь зараз, а не колись.
    pub(super) fn search_offline(&mut self) {
        let waits = |now: &mut Seeking| now.names || now.page;
        if let Some(now) = self.searching.now.take_if(waits) {
            self.told.push(Told::Found(Box::new(Found {
                number: now.what.number,
                trouble: Some(ChatRefusal::Offline),
                ..Found::default()
            })));
        }
    }

    pub(super) fn next_search(&mut self) -> Option<(TalkAsk, Vec<u8>)> {
        if let Some(now) = &self.searching.now {
            let what = &now.what;
            if now.page {
                if let Some(body) = self.search_page(now) {
                    return Some((TalkAsk::Search(what.number), body));
                }
                let number = what.number;
                self.search_failed(number, ChatRefusal::Gone);
                return None;
            }
            if now.names {
                let q = what.query.clone();
                let body = functions::contacts::Search {
                    broadcasts: false,
                    bots: false,
                    q,
                    limit: NAMES,
                };
                return Some((TalkAsk::Names(what.number), body.to_bytes()));
            }
        }
        (self.searching.contacts == Some(true)).then(|| {
            let body = functions::contacts::GetContacts { hash: 0 };
            (TalkAsk::Contacts, body.to_bytes())
        })
    }

    fn search_page(&self, now: &Seeking) -> Option<Vec<u8>> {
        let (rate, offset_id, chat) = now.from;
        let what = &now.what;
        let (q, filter) = (what.query.clone(), filter(what.filter));
        if what.public {
            let request = functions::channels::SearchPosts {
                hashtag: Some(q.trim_start_matches('#').to_owned()),
                query: None,
                offset_rate: rate,
                offset_peer: self.input(chat).unwrap_or(enums::InputPeer::Empty),
                offset_id,
                limit: PAGE,
                // За гроші не шукаємо: хештег безплатний.
                allow_paid_stars: None,
            };
            return Some(request.to_bytes());
        }
        let Some(room) = what.room else {
            let request = functions::messages::SearchGlobal {
                broadcasts_only: false,
                groups_only: false,
                users_only: false,
                folder_id: None,
                community: None,
                q,
                filter,
                min_date: what.since,
                max_date: what.until,
                offset_rate: rate,
                offset_peer: self.input(chat).unwrap_or(enums::InputPeer::Empty),
                offset_id,
                limit: PAGE,
            };
            return Some(request.to_bytes());
        };
        let request = functions::messages::Search {
            peer: self.input(room.chat)?,
            q,
            from_id: match what.from {
                0 => None,
                from => Some(self.input(from)?),
            },
            saved_peer_id: match what.peer {
                0 => None,
                peer => Some(self.input(peer)?),
            },
            saved_reaction: what.tag.as_ref().map(|tag| vec![extra::reaction(tag)]),
            // Номер розмови «Збереженого» — наш: сервер знає її за тим, звідки збережено.
            top_msg_id: (room.topic != 0 && what.peer == 0).then_some(room.topic),
            filter,
            min_date: what.since,
            max_date: what.until,
            offset_id,
            add_offset: 0,
            limit: PAGE,
            max_id: 0,
            min_id: 0,
            hash: 0,
        };
        Some(request.to_bytes())
    }

    /// Чати й люди зі знайденого: у чергу запису вони не йдуть, а звертатись до них уже можна.
    pub(super) fn met(&mut self, users: &[enums::User], chats: &[enums::Chat]) -> Vec<Peer> {
        let users = users.iter().filter_map(parse::user);
        let peers: Vec<_> = users.chain(chats.iter().filter_map(parse::chat)).collect();
        for peer in &peers {
            let Some(hash) = peer.hash else {
                continue;
            };
            self.hashes.insert(peer.id, hash);
            if peer.flags & peer_flags::HIDDEN != 0 && !self.was_in(peer.id) {
                self.hidden.insert(peer.id);
            }
        }
        peers
    }

    pub(super) fn search_failed(&mut self, number: u32, why: ChatRefusal) {
        let Some(now) = self.seeking(number) else {
            return;
        };
        (now.names, now.page) = (false, false);
        self.told.push(Told::Found(Box::new(Found {
            number,
            trouble: Some(why),
            ..Found::default()
        })));
    }

    /// Повторювати пошук сам собою не будемо: людина за цей час уже набрала інше.
    fn search_trouble(&mut self, number: u32, error: Option<&RpcError>) {
        let why = if let Some(pause) = error.and_then(wait) {
            self.pause(Kind::Search, pause);
            ChatRefusal::TooMany
        } else {
            error.map_or(ChatRefusal::Failed, refusal)
        };
        self.search_failed(number, why);
    }

    pub(super) fn searched(&mut self, number: u32, answer: Answer<enums::messages::Messages>) {
        use enums::messages::Messages;
        if self.seeking(number).is_none() {
            return;
        }
        let (messages, users, chats, count, rate) = match answer {
            Ok(Messages::Messages(m)) => (m.messages, m.users, m.chats, None, None),
            Ok(Messages::Slice(m)) => (m.messages, m.users, m.chats, Some(m.count), m.next_rate),
            Ok(Messages::ChannelMessages(m)) => (m.messages, m.users, m.chats, Some(m.count), None),
            Ok(Messages::NotModified(_)) => return self.search_trouble(number, None),
            Err(error) => return self.search_trouble(number, error.as_ref()),
        };
        let peers = self.met(&users, &chats);
        let me = self.me;
        let named = messages.len();
        let messages: Vec<_> = messages
            .iter()
            .take(FOUND_MAX)
            .filter_map(|m| parse::message(m, me))
            .collect();
        let Some(now) = self.seeking(number) else {
            return;
        };
        now.page = false;
        now.seen = now.seen.saturating_add(named);
        let count = count.and_then(|count| usize::try_from(count).ok());
        let count = count.unwrap_or(now.seen);
        let last = messages.last();
        let next = last.map(|m| (rate.unwrap_or(m.date), m.id, m.chat));
        let more = named > 0 && now.seen < count && next.is_some_and(|next| next != now.from);
        now.from = next.unwrap_or(now.from);
        now.more = more;
        let loading = now.names;
        self.told.push(Told::Found(Box::new(Found {
            number,
            loading,
            more,
            total: Some(u32::try_from(count).unwrap_or(u32::MAX)),
            peers,
            messages,
            ..Found::default()
        })));
    }

    pub(super) fn found_names(&mut self, number: u32, answer: Answer<enums::contacts::Found>) {
        let Some(now) = self.seeking(number) else {
            return;
        };
        now.names = false;
        let (loading, more) = (now.page, now.more);
        let found = match answer {
            Ok(enums::contacts::Found::Found(found)) => found,
            // Закоротке ім'я — не біда: повідомлення за ним шукаються.
            Err(error) => {
                if let Some(pause) = error.as_ref().and_then(wait) {
                    self.pause(Kind::Search, pause);
                }
                types::contacts::Found {
                    my_results: Vec::new(),
                    results: Vec::new(),
                    chats: Vec::new(),
                    users: Vec::new(),
                }
            }
        };
        let names = found.users.iter().filter_map(|user| match user {
            enums::User::User(u) => Some((u.id, name(u.username.as_ref(), u.usernames.as_ref()))),
            enums::User::Empty(_) => None,
        });
        let channels = found.chats.iter().filter_map(|chat| match chat {
            enums::Chat::Channel(c) => {
                let id = parse::channel_number(c.id)?;
                Some((id, name(c.username.as_ref(), c.usernames.as_ref())))
            }
            _ => None,
        });
        let names: std::collections::HashMap<i64, String> = names.chain(channels).collect();
        let peers = self.met(&found.users, &found.chats);
        let mut chats: Vec<(i64, String, bool)> = Vec::new();
        let own = found.my_results.iter().map(|peer| (peer, true));
        let others = found.results.iter().map(|peer| (peer, false));
        for (peer, own) in own.chain(others).take(FOUND_MAX) {
            let Some(chat) = parse::number(peer) else {
                continue;
            };
            if chats.iter().all(|(known, ..)| *known != chat) {
                chats.push((chat, names.get(&chat).cloned().unwrap_or_default(), own));
            }
        }
        self.told.push(Told::Found(Box::new(Found {
            number,
            loading,
            more,
            peers,
            chats,
            ..Found::default()
        })));
    }

    /// Контакти: їхніх імен `contacts.search` не шукає, це справа клієнта.
    pub(super) fn contacts(&mut self, answer: Result<Vec<u8>, RpcError>) {
        self.searching.contacts = Some(false);
        match read::<enums::contacts::Contacts>(answer) {
            Ok(enums::contacts::Contacts::Contacts(all)) => {
                self.peers(&all.users, &[]);
                self.told.push(Told::Contacts);
            }
            Ok(enums::contacts::Contacts::NotModified) => {}
            // Наступний пошук спитає знову.
            Err(_) => self.searching.contacts = None,
        }
    }

    /// Приєднались: далі про чат розкаже він сам.
    pub(super) fn joined(&mut self, chat: i64, body: &[u8]) -> Result<(), ChatRefusal> {
        use enums::messages::ChatInviteJoinResult as Joined;
        match Joined::from_bytes(body) {
            Ok(Joined::Ok(done)) => {
                self.heard(vec![super::UpdatesLike::Updates(done.updates)]);
                self.hidden.remove(&chat);
                self.peeks.insert(chat);
                Ok(())
            }
            // Бот цього чату хоче спершу поговорити у своєму вікні, а вікон ботів тут немає.
            Ok(Joined::WebView(_)) => Err(ChatRefusal::Forbidden),
            Err(_) => {
                self.reconnected();
                self.peeks.insert(chat);
                Ok(())
            }
        }
    }
}
