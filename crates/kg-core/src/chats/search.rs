//! Пошук очима UI. Частина [`Book`].
//!
//! Чати за назвою знаходимо самі й одразу, решту — сервер. Знайдені ним люди й канали лишаються в
//! пам'яті: у базу потрапляє лише той, чий чат відкрили.

use std::collections::{HashMap, HashSet};

use kg_ipc::{
    ChatKind, ChatRefusal, Content, Found, FoundChat, FoundMessage, QUERY_MAX, Quest, Reacting,
    SearchAsk, SearchFilter, TalkNews, ToUi, Trust, cover,
};
use kg_store::StoreError;
use kg_store::chats::{Chats, Mark, Message, Peer, Room, Touched, message_flags, peer_flags};

use super::{Answer, Book, content, duty, extra, room_of};
use crate::net::{self, DutyWork, LAYER, Search, SearchWork, TalkWork, Work, line};
use crate::secret::is_secret;

/// Своїх чатів за назвою.
const NAMES: usize = 30;
/// Незаписаних людей і каналів у пам'яті. Реклама йде в кожному каналі, а пошуку, який їх
/// забуває, може й не бути.
const MET_MAX: usize = 2000;
/// Символів перед знайденим словом: видно, про що мова.
const BEFORE: usize = 24;

/// Чого хоче людина.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Seek {
    Start(Search),
    More(u32),
    Stop,
}

impl From<SearchAsk<'_>> for Seek {
    fn from(ask: SearchAsk<'_>) -> Self {
        match ask {
            SearchAsk::Start {
                search,
                chat,
                topic,
                filter,
                query,
            } => Self::Start(Search {
                room: (chat != 0).then_some(Room { chat, topic }),
                ..Search::new(search, filter, line_of(query))
            }),
            SearchAsk::More(search) => Self::More(search),
            SearchAsk::Stop => Self::Stop,
        }
    }
}

impl From<Quest<'_>> for Seek {
    fn from(quest: Quest<'_>) -> Self {
        let room = Room {
            chat: quest.chat,
            topic: quest.topic,
        };
        Self::Start(Search {
            room: (quest.chat != 0).then_some(room),
            from: quest.from,
            since: quest.since,
            until: quest.until,
            public: quest.public,
            tag: quest.tag.map(|tag| match tag {
                Reacting::Emoji(emoji) => Mark::Emoji(emoji.to_owned()),
                Reacting::Custom(id) => Mark::Custom(id),
            }),
            ..Search::new(quest.search, quest.filter, line_of(quest.query))
        })
    }
}

fn line_of(query: &str) -> String {
    let query = query.trim();
    let end = query.floor_char_boundary(QUERY_MAX);
    query.get(..end).unwrap_or_default().to_owned()
}

/// Пошук, який показано.
#[derive(Default)]
pub(super) struct Seeking {
    now: Option<Now>,
    /// Кого назвав сервер: без цього знайдений чат не відкрити. Переживає кінець пошуку: чат
    /// відкривають, уже закривши його.
    met: HashMap<i64, Peer>,
}

impl Seeking {
    /// Повніший об'єкт сильніший за уривок, хоч би котрий прийшов другим.
    fn remember(&mut self, peers: Vec<Peer>) {
        for peer in peers {
            let known = self.met.get(&peer.id);
            if peer.hash.is_some() || known.is_none_or(|known| known.hash.is_none()) {
                self.met.insert(peer.id, peer);
            }
        }
    }
}

struct Now {
    number: u32,
    words: Vec<String>,
    names: bool,
    room: Option<Room>,
    loading: bool,
    more: bool,
    told: HashSet<i64>,
}

/// Слова запиту без великих літер.
fn words(query: &str) -> Vec<String> {
    let words = query.split_whitespace();
    words.map(str::to_lowercase).collect()
}

/// Чи підходить назва: кожне слово запиту починає якесь її слово.
fn fits_name(title: &str, words: &[String]) -> bool {
    let title = title.to_lowercase();
    let parts = || title.split(|c: char| !c.is_alphanumeric());
    let begins = |word: &String| {
        title.starts_with(word.as_str()) || parts().any(|part| part.starts_with(word.as_str()))
    };
    !words.is_empty() && words.iter().all(begins)
}

/// Шматок тексту біля першого знайденого слова.
fn near(text: &str, words: &[String]) -> String {
    // Мала літера буває довшою за велику, тож шукаємо за номерами символів, а не байтів.
    let lower: Vec<char> = text
        .chars()
        .map(|c| c.to_lowercase().next().unwrap_or(c))
        .collect();
    let find = |word: &String| {
        let word: Vec<char> = word.chars().collect();
        let mut places = lower.windows(word.len().max(1));
        places.position(|part| part == word.as_slice())
    };
    let at = words.iter().filter_map(find).min().unwrap_or(0);
    let skip = at.saturating_sub(BEFORE);
    if skip == 0 {
        return line(text);
    }
    let rest: String = text.chars().skip(skip).collect();
    // З цілого слова, якщо воно почалось до знайденого.
    let word = rest
        .char_indices()
        .take(BEFORE)
        .find(|(_, c)| c.is_whitespace());
    let rest = word.map_or(rest.as_str(), |(at, _)| rest.get(at..).unwrap_or_default());
    line(&format!("…{}", rest.trim_start()))
}

const fn silent(number: u32) -> Found {
    Found {
        search: number,
        loading: false,
        more: false,
        total: 0,
        trouble: None,
        chats: Vec::new(),
        messages: Vec::new(),
    }
}

fn told(found: Found) -> ToUi {
    ToUi::Talk(TalkNews::Found(found))
}

impl Book {
    pub(super) fn seek(&mut self, db: &Chats<'_>, seek: Seek) -> Result<Answer, StoreError> {
        let mut answer = Answer::default();
        let work = match seek {
            Seek::Start(mut what) => {
                self.seeking.now = None;
                let mut found = silent(what.number);
                let whole = what.filter == SearchFilter::All && !what.public;
                if what.is_empty() {
                    answer.tell.push(told(found));
                    return Ok(answer);
                }
                if let Some(room) = &mut what.room {
                    let header = db.header(room.chat)?;
                    let why = match &header {
                        None => Some(ChatRefusal::Gone),
                        // Секретні чати сервер шукати не може, а індексу для них немає.
                        Some(_) if is_secret(room.chat) => Some(ChatRefusal::Forbidden),
                        Some(_) => None,
                    };
                    if why.is_some() {
                        found.trouble = why;
                        answer.tell.push(told(found));
                        return Ok(answer);
                    }
                    // Групу з темами шукають і всю: тоді теми не названо.
                    if let Some(header) = header.filter(|_| room.topic != 0) {
                        *room = room_of(db, &header, *room)?;
                    }
                    if what.tag.is_some() && !duty::is_premium(db)? {
                        found.trouble = Some(ChatRefusal::Forbidden);
                        answer.tell.push(told(found));
                        return Ok(answer);
                    }
                    what.peer = db.saved_from(*room)?;
                }
                self.seeking.met.clear();
                self.seeking.now = Some(Now {
                    number: what.number,
                    words: words(&what.query),
                    names: whole && what.room.is_none(),
                    room: what.room,
                    loading: true,
                    more: false,
                    told: HashSet::new(),
                });
                found.chats = self.names(db)?;
                found.loading = true;
                answer.tell.push(told(found));
                // Оплачені результати — між своїми й рештою (`api/sponsored-messages`).
                if whole && what.room.is_none() {
                    let paid = DutyWork::AdPeers(what.number, what.query.clone());
                    answer.works.push(Work::Duty(paid));
                }
                SearchWork::Start(what)
            }
            Seek::More(number) => SearchWork::More(number),
            Seek::Stop => {
                self.seeking.now = None;
                SearchWork::Stop
            }
        };
        answer.works.push(Work::Talk(TalkWork::Search(work)));
        Ok(answer)
    }

    /// Свої чати й контакти за назвою, яких іще не названо.
    fn names(&mut self, db: &Chats<'_>) -> Result<Vec<FoundChat>, StoreError> {
        let Some(now) = self.seeking.now.as_mut().filter(|now| now.names) else {
            return Ok(Vec::new());
        };
        let found = db.named(|title| fits_name(title, &now.words), NAMES)?;
        let fresh = found.into_iter().filter(|chat| now.told.insert(chat.chat));
        let chats = fresh.map(|chat| FoundChat {
            chat: chat.chat,
            kind: ChatKind::from_code(chat.kind).unwrap_or(ChatKind::Person),
            title: chat.title,
            name: String::new(),
            known: true,
            trust: extra::trust(chat.flags),
            photo: chat.face,
        });
        Ok(chats.collect())
    }

    /// Прийшли контакти: серед них теж могли шукати.
    pub(super) fn contacts_came(&mut self, db: &Chats<'_>) -> Result<Option<ToUi>, StoreError> {
        let chats = self.names(db)?;
        let now = self.seeking.now.as_ref().filter(|_| !chats.is_empty());
        Ok(now.map(|now| {
            told(Found {
                loading: now.loading,
                more: now.more,
                chats,
                ..silent(now.number)
            })
        }))
    }

    pub(super) fn found(
        &mut self,
        db: &Chats<'_>,
        found: net::Found,
    ) -> Result<Option<ToUi>, StoreError> {
        if !self.is_seeking(found.number) {
            return Ok(None);
        }
        self.seeking.remember(found.peers);
        let Some(now) = &mut self.seeking.now else {
            return Ok(None);
        };
        (now.loading, now.more) = (found.loading, found.more);
        let mut news = Found {
            loading: found.loading,
            more: found.more,
            total: found.total.unwrap_or(0),
            trouble: found.trouble,
            ..silent(found.number)
        };
        for (chat, name, own) in found.chats {
            if !now.told.insert(chat) {
                continue;
            }
            if let Some(peer) = self.seeking.met.get(&chat) {
                news.chats.push(FoundChat {
                    chat,
                    kind: ChatKind::from_code(peer.kind).unwrap_or(ChatKind::Person),
                    title: line(&peer.title),
                    name,
                    known: own,
                    // Саме тут на чужий канал і натрапляють: позначка — ще до відкриття (F304).
                    trust: extra::trust(peer.flags),
                    // Кого в базі немає, того й фото просити нікуди: ключа до нього в ній теж немає.
                    photo: if own { db.photo(chat)? } else { 0 },
                });
            }
        }
        let words = std::mem::take(&mut now.words);
        let messages = found.messages.iter().map(|m| self.hit(db, m, &words));
        news.messages = messages.collect::<Result<_, _>>()?;
        if let Some(now) = &mut self.seeking.now {
            now.words = words;
        }
        Ok(Some(told(news)))
    }

    /// Кого назвав сервер поза пошуком: у рекламі чи за посиланням.
    pub(super) fn meet_all(&mut self, peers: Vec<Peer>) {
        if self.seeking.met.len() >= MET_MAX {
            self.seeking.met.clear();
        }
        self.seeking.remember(peers);
    }

    pub(super) fn is_seeking(&self, number: u32) -> bool {
        let now = self.seeking.now.as_ref();
        now.is_some_and(|now| now.number == number)
    }

    /// Вид і назва того, кого може не бути в базі.
    pub(super) fn named(&self, db: &Chats<'_>, id: i64) -> Result<(ChatKind, String), StoreError> {
        if let Some(peer) = self.seeking.met.get(&id) {
            let kind = ChatKind::from_code(peer.kind).unwrap_or(ChatKind::Person);
            return Ok((kind, line(&peer.title)));
        }
        let kind = db
            .header(id)?
            .map_or(ChatKind::Person, |header| super::kind(&header));
        Ok((kind, line(&db.title(id)?)))
    }

    /// Що про нього каже Telegram.
    pub(super) fn trusted(&self, db: &Chats<'_>, id: i64) -> Result<Trust, StoreError> {
        let flags = match self.seeking.met.get(&id) {
            Some(peer) => peer.flags,
            None => db.flags(id)?,
        };
        Ok(extra::trust(flags))
    }

    /// У якій розмові чату відкрити знайдене: у темі, якщо чат ними й показують, а в гілці — лише
    /// коли в ній і шукали.
    fn whose(&self, db: &Chats<'_>, m: &Message) -> Result<i32, StoreError> {
        let within = self.seeking.now.as_ref().and_then(|now| now.room);
        let within = within.filter(|room| room.chat == m.chat);
        if let Some(room) = within.filter(|room| room.topic != 0) {
            return Ok(room.topic);
        }
        let forum = db.header(m.chat)?.is_none_or(|header| {
            header.flags & (peer_flags::FORUM | peer_flags::FLAT) == peer_flags::FORUM
        });
        Ok(if forum { m.topic } else { 0 })
    }

    fn hit(
        &self,
        db: &Chats<'_>,
        m: &Message,
        words: &[String],
    ) -> Result<FoundMessage, StoreError> {
        let (kind, title) = self.named(db, m.chat)?;
        let shows = kind == ChatKind::Group && !m.out && m.flags & message_flags::SERVICE == 0;
        let content = content(m.content);
        let text = match content {
            Content::OneTime => String::new(),
            _ if m.text.is_empty() => line(&m.detail),
            _ => near(&cover(&m.text, &m.marks), words),
        };
        Ok(FoundMessage {
            chat: m.chat,
            topic: self.whose(db, m)?,
            id: m.id.into(),
            kind,
            title,
            author: if shows && m.sender != 0 {
                self.named(db, m.sender)?.1
            } else {
                String::new()
            },
            out: m.out,
            content,
            text,
            date: m.date,
        })
    }

    /// Чат, якого немає в списку: щойно знайдений, контакт чи автор повідомлення в групі.
    pub(super) fn meet(
        &self,
        db: &mut Chats<'_>,
        chat: i64,
        beside: i64,
    ) -> Result<Option<Touched>, StoreError> {
        if is_secret(chat) || db.header(chat)?.is_some() {
            return Ok(None);
        }
        db.meet(LAYER, chat, self.seeking.met.get(&chat), beside)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_found_by_the_beginnings_of_its_words() {
        let fits = |title, query| fits_name(title, &words(query));
        for query in ["ол", "КОВ", "ков ол", "олена коваль"] {
            assert!(fits("Олена Коваль", query), "{query}");
        }
        for query in ["лена", "ол кос", ""] {
            assert!(!fits("Олена Коваль", query), "{query}");
        }
        assert!(fits("Збори (робота)", "роб"));
        assert!(fits("@home", "@h"));
    }

    #[test]
    fn an_excerpt_begins_near_the_word() {
        let near = |text: &str, query: &str| near(text, &words(query));
        assert_eq!(near("привіт усім", "УСІМ"), "привіт усім");
        let long = format!("{} про потрібне й далі", "слово ".repeat(30));
        let found = near(&long, "потр");
        assert!(found.starts_with("…слово") && found.contains("потрібне й далі"));
        assert!(near(&"а".repeat(500), "немає").starts_with('а'));
        // Велика «İ» малою — два символи: шукати по байтах тут не можна.
        assert!(near(&format!("{} ключ", "İ".repeat(60)), "ключ").ends_with("ключ"));
        assert_eq!(near("", "слово"), "");
    }
}
