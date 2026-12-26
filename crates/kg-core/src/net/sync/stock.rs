//! Набори, улюблені, останні, збережені GIF, власні емодзі й пошук серед них. Частина [`Sync`].
//!
//! Усе, що сервер розповів, лягає в базу ([`Change::Stock`]): звідти й показують. Перелік просимо з
//! його хешем, тож незмінене сервер не шле. Знайдене несе сама новина — лише номерами: документи
//! лягають у базу поруч і можуть спізнитись.
//!
//! Посилання на файл старіє за кілька годин, а стікер надсилають саме ним. Свіже дає те місце,
//! звідки він узявся ([`Origin`]): набір, збережені GIF або повідомлення.

use std::collections::BTreeSet;

use grammers_mtsender::RpcError;
use grammers_tl_types::{Deserializable, Serializable, enums, functions, types};
use kg_ipc::{ChatRefusal, Content, DOCS_MAX, EMOJI_LEN, Keep, MediaKind, SETS_MAX, Tab};
use kg_store::chats::{
    Change, Doc, File, List, Listed, Outgoing, Pack, Stock, doc_flags, set_flags,
};

use super::{Held, Kind, Sync, Told, Work};
use crate::net::parse::{self, bare, line, one_line};
use crate::net::remote::{Kit, Remote};

/// Документів на сторінку пошуку.
const FOUND: i32 = 50;
/// Бот, у якого клієнти Telegram шукають GIF: `gif_search_username` у `help.getConfig`.
const GIF_BOT: &str = "gif";
/// Місце наступної сторінки каже чужий бот; довше — не його.
const NEXT_MAX: usize = 256;

/// Про що питати.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum StockWork {
    /// Перелік; число — його хеш із бази.
    List(List, i64),
    /// Вміст набору; число — редакція, яка вже є.
    Kit(Kit, i32),
    /// Власні емодзі за номерами.
    Emoji(Vec<i64>),
    /// Документи; про GIF — спершу хто на них відповідає.
    Find(Box<Query>),
    /// Набори: другим кроком, бо документи людина побачить раніше.
    Sets(Box<Query>),
    /// Разом із ботом, якого питати.
    Gifs(Box<Query>, i64),
    /// Лишити собі чи забрати. `last` — посилання вже свіже: удруге його не оновлювати.
    Keep {
        doc: Box<Remote>,
        origin: Origin,
        what: Keep,
        on: bool,
        last: bool,
    },
    KeepKit(Kit, bool),
    /// Свіже посилання на документ — і що з ним робити далі.
    Fresh {
        doc: Box<Remote>,
        origin: Origin,
        then: Then,
    },
}

/// Де взяти свіже посилання.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Origin {
    /// Там, звідки сам документ: у наборі чи серед збережених GIF.
    Own,
    /// У повідомленні: чат і номер.
    Message(i64, i32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Then {
    /// Надіслати повідомлення з цим числом.
    Send(i64),
    Keep(Keep, bool),
    /// Сказати, з якого він набору.
    Meet,
}

/// Пошук.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Query {
    /// Щоб упізнати відповідь.
    pub(crate) number: u32,
    pub(crate) tab: Tab,
    pub(crate) text: String,
    /// Звідки далі; порожнє — спочатку.
    pub(crate) from: String,
}

/// Чого в базі не буде.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum StockTold {
    /// Перелік змінився на іншому пристрої чи щойно тут: спитати знову, щойно він знадобиться.
    Stale(List),
    /// Знайдені документи. Самі вони лягають у базу поруч.
    Found {
        number: u32,
        docs: Vec<i64>,
        /// Звідки далі; порожнє — більше немає.
        next: String,
    },
    /// Знайдені набори.
    Sets { number: u32, sets: Vec<i64> },
    /// Набір, із якого стікер повідомлення; `None` — ні з якого.
    Met(Option<Kit>),
    /// Не вийшло.
    Failed {
        work: Box<StockWork>,
        why: ChatRefusal,
        wait: u32,
    },
}

// Що людина шукає й чим користується, у лог не йде (інваріант 8).
impl std::fmt::Debug for StockTold {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("StockTold(..)")
    }
}

impl StockWork {
    pub(super) const fn kind(&self) -> Kind {
        match self {
            // Без нього стоїть повідомлення, яке людина вже надіслала.
            Self::Fresh {
                then: Then::Send(_),
                ..
            } => Kind::Send,
            Self::Keep { .. } | Self::KeepKit(..) | Self::Fresh { .. } => Kind::Other,
            Self::Find(_) | Self::Sets(_) | Self::Gifs(..) => Kind::Seek,
            _ => Kind::Stock,
        }
    }

    /// Чи чекає зв'язку: надіслане людина вже бачить у чаті.
    pub(super) const fn lasts(&self) -> bool {
        matches!(
            self,
            Self::Fresh {
                then: Then::Send(_),
                ..
            }
        )
    }

    /// Чи `old` уже ні до чого.
    pub(super) fn replaces(&self, old: &Self) -> bool {
        match (self, old) {
            (Self::List(new, _), Self::List(old, _)) => new == old,
            (Self::Kit(new, _), Self::Kit(old, _)) => new.id == old.id,
            (Self::Find(new), Self::Find(old) | Self::Sets(old) | Self::Gifs(old, _)) => {
                new.number != old.number
            }
            (
                Self::Keep {
                    doc,
                    what,
                    last: false,
                    ..
                },
                Self::Keep {
                    doc: old,
                    what: was,
                    ..
                },
            ) => (doc.file, what) == (old.file, was),
            (Self::KeepKit(new, _), Self::KeepKit(old, _)) => new.id == old.id,
            _ => false,
        }
    }
}

/// Документ для бази; `None` — показати його нічим.
pub(crate) fn doc(remote: &Remote, raw: &types::Document) -> Option<Doc> {
    let content = match remote.kind {
        MediaKind::Sticker | MediaKind::Vector | MediaKind::Clip => Content::Sticker,
        MediaKind::Gif => Content::Animation,
        _ => return None,
    };
    let (mut emoji, mut flags) = (String::new(), 0);
    for attribute in &raw.attributes {
        match attribute {
            enums::DocumentAttribute::Sticker(a) => emoji = one_line(&a.alt, EMOJI_LEN),
            enums::DocumentAttribute::CustomEmoji(a) => {
                emoji = one_line(&a.alt, EMOJI_LEN);
                if a.text_color {
                    flags |= doc_flags::TINT;
                }
                if !a.free {
                    flags |= doc_flags::PREMIUM;
                }
            }
            _ => {}
        }
    }
    // Стікер із ефектом на весь екран — лише для Premium (`api/stickers`).
    let effect =
        |size: &enums::VideoSize| matches!(size, enums::VideoSize::Size(s) if s.r#type == "f");
    if raw.video_thumbs.iter().flatten().any(effect) {
        flags |= doc_flags::PREMIUM;
    }
    Some(Doc {
        id: remote.file,
        content: content.code(),
        place: remote.encode()?,
        emoji,
        flags,
    })
}

/// Кожен — раз: UI чекає, доки в базі буде стільки ж, скільки номерів.
fn docs(raw: &[enums::Document]) -> Vec<Doc> {
    let mut seen = BTreeSet::new();
    let one = |document: &enums::Document| {
        let remote = Remote::document(document)?;
        match document {
            enums::Document::Document(raw) => doc(&remote, raw),
            enums::Document::Empty(_) => None,
        }
    };
    raw.iter()
        .filter_map(one)
        .filter(|doc| seen.insert(doc.id))
        .take(DOCS_MAX)
        .collect()
}

fn ids(docs: &[Doc]) -> Vec<i64> {
    docs.iter().map(|doc| doc.id).collect()
}

fn pack(set: &enums::StickerSet, cover: i64) -> Pack {
    let enums::StickerSet::Set(set) = set;
    Pack {
        id: set.id,
        hash: set.access_hash,
        version: set.hash,
        title: line(&set.title),
        count: u32::try_from(set.count).unwrap_or(0),
        flags: if set.emojis { set_flags::EMOJI } else { 0 },
        cover: set.thumb_document_id.unwrap_or(cover),
    }
}

/// Перелік, який сервер назвав цілим.
fn whole(list: List, hash: i64, docs: Vec<Doc>) -> Stock {
    Stock {
        lists: vec![Listed {
            list,
            hash,
            ids: ids(&docs),
        }],
        docs,
        packs: Vec::new(),
    }
}

/// Перелік порожній: з нульовим хешем сервер каже про такий «не змінився».
fn unchanged(list: List, hash: i64) -> Stock {
    if hash == 0 {
        whole(list, 0, Vec::new())
    } else {
        Stock::default()
    }
}

fn sets(list: List, hash: i64, body: &[u8]) -> Option<Stock> {
    let all = match enums::messages::AllStickers::from_bytes(body).ok()? {
        enums::messages::AllStickers::Stickers(all) => all,
        enums::messages::AllStickers::NotModified => return Some(unchanged(list, hash)),
    };
    let packs = all.sets.iter().take(SETS_MAX).map(|set| pack(set, 0));
    let packs: Vec<_> = packs.collect();
    Some(Stock {
        lists: vec![Listed {
            list,
            hash: all.hash,
            ids: packs.iter().map(|pack| pack.id).collect(),
        }],
        docs: Vec::new(),
        packs,
    })
}

fn list(list: List, hash: i64, body: &[u8]) -> Option<Stock> {
    let (new, raw) = match list {
        List::Recent => match enums::messages::RecentStickers::from_bytes(body).ok()? {
            enums::messages::RecentStickers::Stickers(r) => (r.hash, r.stickers),
            enums::messages::RecentStickers::NotModified => return Some(unchanged(list, hash)),
        },
        List::Faved => match enums::messages::FavedStickers::from_bytes(body).ok()? {
            enums::messages::FavedStickers::Stickers(r) => (r.hash, r.stickers),
            enums::messages::FavedStickers::NotModified => return Some(unchanged(list, hash)),
        },
        List::Gifs => match enums::messages::SavedGifs::from_bytes(body).ok()? {
            enums::messages::SavedGifs::Gifs(r) => (r.hash, r.gifs),
            enums::messages::SavedGifs::NotModified => return Some(unchanged(list, hash)),
        },
        List::Stickers | List::Emoji => return sets(list, hash, body),
        List::Set(_) => return None,
    };
    Some(whole(list, new, docs(&raw)))
}

fn kit(body: &[u8]) -> Option<Stock> {
    let set = match enums::messages::StickerSet::from_bytes(body).ok()? {
        enums::messages::StickerSet::Set(set) => set,
        enums::messages::StickerSet::NotModified => return Some(Stock::default()),
    };
    let docs = docs(&set.documents);
    let pack = pack(&set.set, docs.first().map_or(0, |doc| doc.id));
    let mut stock = whole(List::Set(pack.id), pack.version.into(), docs);
    stock.packs.push(pack);
    Some(stock)
}

/// Знайдений набір разом із документом, яким його позначити.
fn covered(found: &enums::StickerSetCovered) -> (Pack, Option<Doc>) {
    use enums::StickerSetCovered as C;
    let (set, cover) = match found {
        C::Covered(c) => (&c.set, Some(&c.cover)),
        C::StickerSetMultiCovered(c) => (&c.set, c.covers.first()),
        C::StickerSetFullCovered(c) => (&c.set, c.documents.first()),
        C::StickerSetNoCovered(c) => (&c.set, None),
    };
    let cover = cover.and_then(|cover| docs(std::slice::from_ref(cover)).pop());
    (pack(set, cover.as_ref().map_or(0, |doc| doc.id)), cover)
}

/// Чим спитати про свіже посилання, коли повідомлення з ним немає.
fn origin(remote: &Remote) -> Vec<u8> {
    use functions::messages;
    match remote.kit {
        Some(kit) if kit.emoji => messages::GetCustomEmojiDocuments {
            document_id: vec![remote.file],
        }
        .to_bytes(),
        Some(kit) => messages::GetStickerSet {
            stickerset: kit.input(),
            hash: 0,
        }
        .to_bytes(),
        None if remote.kind == MediaKind::Gif => messages::GetSavedGifs { hash: 0 }.to_bytes(),
        None => messages::GetFavedStickers { hash: 0 }.to_bytes(),
    }
}

/// Документи з відповіді на [`origin`].
fn came(remote: &Remote, body: &[u8]) -> Vec<enums::Document> {
    let all = match remote.kit {
        Some(kit) if kit.emoji => Vec::from_bytes(body).ok(),
        Some(_) => match enums::messages::StickerSet::from_bytes(body) {
            Ok(enums::messages::StickerSet::Set(set)) => Some(set.documents),
            _ => None,
        },
        None if remote.kind == MediaKind::Gif => match enums::messages::SavedGifs::from_bytes(body)
        {
            Ok(enums::messages::SavedGifs::Gifs(gifs)) => Some(gifs.gifs),
            _ => None,
        },
        None => match enums::messages::FavedStickers::from_bytes(body) {
            Ok(enums::messages::FavedStickers::Stickers(faved)) => Some(faved.stickers),
            _ => None,
        },
    };
    all.unwrap_or_default()
}

/// Вміст повідомлення: документ, який на сервері вже є.
pub(super) fn ready(out: &Outgoing) -> Option<Held> {
    let load = out.load.as_ref()?;
    let File { id, place } = load.doc.as_ref()?;
    let remote = Remote::decode(*id, place)?;
    Some(held(&remote, load.spoiler))
}

fn held(remote: &Remote, spoiler: bool) -> Held {
    Held::Media(Box::new(
        types::InputMediaDocument {
            spoiler,
            id: remote.input(),
            video_cover: None,
            video_timestamp: None,
            ttl_seconds: None,
            query: None,
        }
        .into(),
    ))
}

impl Sync {
    /// Готує роботу до черги: те, що вона заступає, з черги зникає.
    pub(super) fn stock(&mut self, work: StockWork) -> StockWork {
        self.works
            .retain(|q| !matches!(&q.work, Work::Stock(old) if work.replaces(old)));
        match (work, self.gif_bot) {
            (StockWork::Find(query), Some(bot)) if query.tab == Tab::Gifs => {
                StockWork::Gifs(query, bot)
            }
            (work, _) => work,
        }
    }

    /// Чи оновлення каже, що якийсь перелік уже не той.
    pub(super) fn overhear_stock(&mut self, update: &enums::Update) -> bool {
        use enums::Update as U;
        let stale: &[List] = match update {
            U::NewStickerSet(_) => &[List::Stickers, List::Emoji],
            U::StickerSets(u) if u.emojis => &[List::Emoji],
            U::StickerSetsOrder(u) if u.emojis => &[List::Emoji],
            U::StickerSets(_) | U::StickerSetsOrder(_) => &[List::Stickers],
            U::SavedGifs => &[List::Gifs],
            U::RecentStickers => &[List::Recent],
            U::FavedStickers => &[List::Faved],
            _ => return false,
        };
        for list in stale {
            self.tell_stock(StockTold::Stale(*list));
        }
        true
    }

    fn tell_stock(&mut self, told: StockTold) {
        self.told.push(Told::Stock(Box::new(told)));
    }

    pub(super) fn stock_request(&self, work: &StockWork) -> Option<Vec<u8>> {
        use functions::{contacts, messages};
        Some(match work {
            StockWork::List(list, hash) => match list {
                List::Recent => messages::GetRecentStickers {
                    attached: false,
                    hash: *hash,
                }
                .to_bytes(),
                List::Faved => messages::GetFavedStickers { hash: *hash }.to_bytes(),
                List::Gifs => messages::GetSavedGifs { hash: *hash }.to_bytes(),
                List::Stickers => messages::GetAllStickers { hash: *hash }.to_bytes(),
                List::Emoji => messages::GetEmojiStickers { hash: *hash }.to_bytes(),
                List::Set(_) => return None,
            },
            StockWork::Kit(kit, version) => messages::GetStickerSet {
                stickerset: kit.input(),
                hash: *version,
            }
            .to_bytes(),
            StockWork::Emoji(ids) => messages::GetCustomEmojiDocuments {
                document_id: ids.clone(),
            }
            .to_bytes(),
            StockWork::Find(query) => match query.tab {
                Tab::Gifs => contacts::ResolveUsername {
                    username: GIF_BOT.into(),
                    referer: None,
                }
                .to_bytes(),
                tab => messages::SearchStickers {
                    emojis: tab == Tab::Emoji,
                    q: query.text.clone(),
                    emoticon: String::new(),
                    lang_code: Vec::new(),
                    offset: query.from.parse().unwrap_or(0),
                    limit: FOUND,
                    hash: 0,
                }
                .to_bytes(),
            },
            StockWork::Gifs(query, bot) => messages::GetInlineBotResults {
                bot: self.user(*bot)?,
                // Де саме людина шукає, чужому ботові знати нема чого.
                peer: enums::InputPeer::Empty,
                geo_point: None,
                query: query.text.clone(),
                offset: query.from.clone(),
            }
            .to_bytes(),
            StockWork::Sets(query) => {
                let (exclude_featured, q, hash) = (false, query.text.clone(), 0);
                if query.tab == Tab::Emoji {
                    messages::SearchEmojiStickerSets {
                        exclude_featured,
                        q,
                        hash,
                    }
                    .to_bytes()
                } else {
                    messages::SearchStickerSets {
                        exclude_featured,
                        q,
                        hash,
                    }
                    .to_bytes()
                }
            }
            StockWork::Keep { doc, what, on, .. } => match what {
                Keep::Sticker => messages::FaveSticker {
                    id: doc.input(),
                    unfave: !on,
                }
                .to_bytes(),
                Keep::Gif => messages::SaveGif {
                    id: doc.input(),
                    unsave: !on,
                }
                .to_bytes(),
                Keep::Set => return None,
            },
            StockWork::KeepKit(kit, true) => messages::InstallStickerSet {
                stickerset: kit.input(),
                archived: false,
            }
            .to_bytes(),
            StockWork::KeepKit(kit, false) => messages::UninstallStickerSet {
                stickerset: kit.input(),
            }
            .to_bytes(),
            StockWork::Fresh {
                origin: Origin::Message(chat, id),
                ..
            } => {
                let id = vec![types::InputMessageId { id: *id }.into()];
                match self.input_channel(*chat) {
                    Some(channel) => functions::channels::GetMessages { channel, id }.to_bytes(),
                    None if bare(*chat).is_some() => return None,
                    None => messages::GetMessages { id }.to_bytes(),
                }
            }
            StockWork::Fresh { doc, .. } => origin(doc),
        })
    }

    /// Сервер відповів.
    pub(super) fn stock_done(&mut self, work: &StockWork, body: &[u8]) {
        let done = match work {
            StockWork::List(which, hash) => {
                list(*which, *hash, body).map(|stock| self.learnt(stock))
            }
            StockWork::Kit(asked, _) => kit(body).map(|stock| {
                let met = stock.packs.first().map(|pack| Kit {
                    id: pack.id,
                    hash: pack.hash,
                    emoji: true,
                });
                self.learnt(stock);
                if *asked == Kit::TOPICS {
                    self.tell_stock(StockTold::Met(met));
                }
            }),
            StockWork::Emoji(_) => Vec::from_bytes(body).ok().map(|raw: Vec<_>| {
                self.learnt(Stock {
                    docs: docs(&raw),
                    ..Stock::default()
                });
            }),
            StockWork::Find(query) if query.tab == Tab::Gifs => self.met_bot(query, body),
            StockWork::Find(query) => self.found_stickers(query, body),
            StockWork::Gifs(query, _) => self.found_gifs(query, body),
            StockWork::Sets(query) => self.found_sets(query, body),
            StockWork::Keep { what, .. } => {
                let list = match what {
                    Keep::Gif => List::Gifs,
                    Keep::Sticker | Keep::Set => List::Faved,
                };
                self.tell_stock(StockTold::Stale(list));
                Some(())
            }
            StockWork::KeepKit(kit, _) => {
                let list = if kit.emoji {
                    List::Emoji
                } else {
                    List::Stickers
                };
                self.tell_stock(StockTold::Stale(list));
                Some(())
            }
            StockWork::Fresh { doc, origin, then } => self.freshened(doc, *origin, *then, body),
        };
        if done.is_none() {
            self.stock_failed(work, ChatRefusal::Failed, 0);
        }
    }

    fn learnt(&mut self, stock: Stock) {
        if stock != Stock::default() {
            self.changes.push(Change::Stock(Box::new(stock)));
        }
    }

    fn found(&mut self, query: &Query, docs: Vec<Doc>, next: String) {
        let ids = ids(&docs);
        self.learnt(Stock {
            docs,
            ..Stock::default()
        });
        self.tell_stock(StockTold::Found {
            number: query.number,
            docs: ids,
            next,
        });
    }

    fn found_stickers(&mut self, query: &Query, body: &[u8]) -> Option<()> {
        let (docs, next) = match enums::messages::FoundStickers::from_bytes(body).ok()? {
            enums::messages::FoundStickers::Stickers(f) => (docs(&f.stickers), f.next_offset),
            enums::messages::FoundStickers::NotModified(f) => (Vec::new(), f.next_offset),
        };
        // Без жодного нового документа наступна сторінка була б та сама.
        let next = next.filter(|_| !docs.is_empty());
        self.found(
            query,
            docs,
            next.map(|next| next.to_string()).unwrap_or_default(),
        );
        if query.from.is_empty() {
            self.add(Work::Stock(StockWork::Sets(Box::new(query.clone()))));
        }
        Some(())
    }

    fn found_sets(&mut self, query: &Query, body: &[u8]) -> Option<()> {
        let all = match enums::messages::FoundStickerSets::from_bytes(body).ok()? {
            enums::messages::FoundStickerSets::Sets(found) => found.sets,
            enums::messages::FoundStickerSets::NotModified => Vec::new(),
        };
        let found = all.iter().take(SETS_MAX).map(covered);
        let (packs, covers): (Vec<Pack>, Vec<Option<Doc>>) = found.unzip();
        let mut seen = BTreeSet::new();
        let sets = packs.iter().map(|pack| pack.id);
        let sets = sets.filter(|id| seen.insert(*id)).collect();
        self.learnt(Stock {
            docs: covers.into_iter().flatten().collect(),
            packs,
            lists: Vec::new(),
        });
        let number = query.number;
        self.tell_stock(StockTold::Sets { number, sets });
        Some(())
    }

    fn met_bot(&mut self, query: &Query, body: &[u8]) -> Option<()> {
        let enums::contacts::ResolvedPeer::Peer(found) =
            enums::contacts::ResolvedPeer::from_bytes(body).ok()?;
        self.peers(&found.users, &found.chats);
        let bot = parse::number(&found.peer).filter(|bot| self.user(*bot).is_some())?;
        self.gif_bot = Some(bot);
        let work = StockWork::Gifs(Box::new(query.clone()), bot);
        self.add(Work::Stock(work));
        Some(())
    }

    fn found_gifs(&mut self, query: &Query, body: &[u8]) -> Option<()> {
        let enums::messages::BotResults::Results(found) =
            enums::messages::BotResults::from_bytes(body).ok()?;
        let raw = found.results.into_iter().filter_map(|result| match result {
            enums::BotInlineResult::BotInlineMediaResult(result) => result.document,
            // Це адреса чужого сайту: туди ми не ходимо (інваріант 9).
            enums::BotInlineResult::Result(_) => None,
        });
        let docs = docs(&raw.collect::<Vec<_>>());
        let next = found.next_offset.unwrap_or_default();
        let stuck = docs.is_empty() || next == query.from || next.len() > NEXT_MAX;
        self.found(query, docs, if stuck { String::new() } else { next });
        Some(())
    }

    /// Документ зі свіжим посиланням: далі — те, заради чого його шукали.
    fn freshened(&mut self, old: &Remote, from: Origin, then: Then, body: &[u8]) -> Option<()> {
        let raw = match from {
            Origin::Own => came(old, body),
            Origin::Message(..) => {
                let found = enums::messages::Messages::from_bytes(body).ok()?;
                let messages = self.unpacked(found)?.0;
                let media = messages.into_iter().filter_map(|message| match message {
                    enums::Message::Message(m) => m.media,
                    _ => None,
                });
                let documents = media.filter_map(|media| match media {
                    enums::MessageMedia::Document(d) => d.document,
                    _ => None,
                });
                documents.collect()
            }
        };
        let fresh = raw.iter().filter_map(Remote::document);
        let fresh = fresh.into_iter().find(|remote| remote.file == old.file)?;
        // Решта набору прийшла теж свіжою: наступний стікер із нього вже не спіткнеться.
        if from == Origin::Own {
            self.learnt(Stock {
                docs: docs(&raw),
                ..Stock::default()
            });
        }
        match then {
            Then::Send(random) => {
                let queued = self.sending(random)?;
                let spoiler = match &queued.work {
                    Work::Send(out) => out.load.as_ref().is_some_and(|load| load.spoiler),
                    _ => false,
                };
                queued.file = Some(held(&fresh, spoiler));
            }
            Then::Keep(what, on) => self.add(Work::Stock(StockWork::Keep {
                doc: Box::new(fresh),
                origin: from,
                what,
                on,
                last: true,
            })),
            Then::Meet => self.tell_stock(StockTold::Met(fresh.kit)),
        }
        Some(())
    }

    /// Посилання застаріло: спершу свіже. `true` — запит уже стоїть.
    pub(super) fn stock_refused(&mut self, work: &StockWork, error: &RpcError) -> bool {
        let StockWork::Keep {
            doc,
            origin,
            what,
            on,
            last: false,
        } = work
        else {
            return false;
        };
        if !error.name.starts_with("FILE_REFERENCE_") {
            return false;
        }
        self.add(Work::Stock(StockWork::Fresh {
            doc: doc.clone(),
            origin: *origin,
            then: Then::Keep(*what, *on),
        }));
        true
    }

    /// Те саме для повідомлення з документом: воно чекає на своєму місці.
    pub(super) fn renew(&mut self, out: &Outgoing) -> bool {
        let doc = out.load.as_ref().and_then(|load| load.doc.as_ref());
        let Some(doc) = doc.and_then(|File { id, place }| Remote::decode(*id, place)) else {
            return false;
        };
        self.push(Work::Stock(StockWork::Fresh {
            doc: Box::new(doc),
            origin: Origin::Own,
            then: Then::Send(out.random),
        }));
        true
    }

    pub(super) fn stock_failed(&mut self, work: &StockWork, why: ChatRefusal, wait: u32) {
        if let StockWork::Fresh {
            then: Then::Send(random),
            ..
        } = work
        {
            // Сервер попросив зачекати: робота лишилась у черзі.
            if wait == 0 {
                self.add(Work::NotUploaded(*random));
            }
            return;
        }
        let work = Box::new(work.clone());
        self.tell_stock(StockTold::Failed { work, why, wait });
    }
}
