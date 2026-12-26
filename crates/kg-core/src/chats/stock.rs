//! Панель стікерів, GIF і емодзі очима UI. Частина [`Book`].
//!
//! Спершу — те, що вже є в базі, а новіше покаже зміна, коли сервер відповість. Документи UI
//! називає номером: де вони на сервері, знає лише база (інваріант 17). Самих слів пошуку на диску
//! немає; знайдене лягає в базу під ключ, як і будь-який побачений стікер.

use std::collections::{BTreeMap, BTreeSet};

use kg_ipc::{
    ChatRefusal, Content, DOCS_MAX, DocInfo, Glyph, Glyphs, Keep, LIBRARY, MediaKind, PanelAsk,
    PanelNews, Place, ReplyTo, SETS_MAX, SetInfo, Tab, ToUi, USED_MAX,
};
use kg_store::StoreError;
use kg_store::chats::{
    Attached, Chats, Doc, File, List, Load, Outgoing, Pack, Room, Touched, doc_flags,
    message_flags, peer_flags, set_flags,
};

use super::acts::answering;
use super::{Answer, Book, FRAME, Stamp, fits, join};
use crate::net::{Kit, Origin, Query, Remote, StockTold, StockWork, Then, Work, line};
use crate::secret::is_secret;

/// Скільки перелік вважати свіжим: про зміни сервер каже й сам, але не після обриву.
const FRESH: i32 = 5 * 60;
/// Власних емодзі, на які чекає UI: далі це вже не читання чату.
const AWAITED_MAX: usize = 1000;

/// Чого хоче UI.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum StockAsk {
    /// Число — чи є Premium.
    Show(Tab, bool),
    Kit(i64),
    KitOf {
        chat: i64,
        id: i64,
    },
    Find {
        tab: Tab,
        more: bool,
        text: String,
    },
    Keep {
        what: Keep,
        chat: i64,
        id: i64,
        on: bool,
    },
    Post {
        room: Room,
        reply: ReplyTo,
        doc: i64,
        quiet: bool,
    },
    Emoji(Vec<i64>),
    /// Панель закрито; байти — [`Glyphs`].
    Used(Vec<u8>),
}

impl StockAsk {
    /// `None` — це не про базу: панель має й такі.
    pub(crate) fn of(ask: PanelAsk<'_>, premium: bool) -> Option<Self> {
        Some(match ask {
            PanelAsk::Show(tab) => Self::Show(tab, premium),
            PanelAsk::Set(id) => Self::Kit(id),
            PanelAsk::SetOf { chat, id } => Self::KitOf { chat, id },
            PanelAsk::Find { tab, more, text } => Self::Find {
                tab,
                more,
                text: line(text),
            },
            PanelAsk::Keep { what, chat, id, on } => Self::Keep { what, chat, id, on },
            PanelAsk::Post {
                chat,
                topic,
                reply,
                doc,
                quiet,
            } => Self::Post {
                room: Room { chat, topic },
                reply,
                doc,
                quiet,
            },
            PanelAsk::Emoji(ids) => Self::Emoji(ids.all().collect()),
            PanelAsk::Used(glyphs) => Self::Used(glyphs.bytes().to_vec()),
            PanelAsk::Paste | PanelAsk::Label { .. } => return None,
        })
    }

    /// Кому сказати про відмову. Решту каже сама панель.
    pub(super) const fn chat(&self) -> Option<i64> {
        match self {
            Self::Post { room, .. } => Some(room.chat),
            Self::Keep { chat, .. } if *chat != LIBRARY => Some(*chat),
            _ => None,
        }
    }

    /// Чи `old`, яке ще чекає, уже ні до чого.
    pub(crate) fn replaces(&self, old: &Self) -> bool {
        match (self, old) {
            (Self::Show(..), Self::Show(..))
            | (Self::Kit(_), Self::Kit(_))
            | (Self::KitOf { .. }, Self::KitOf { .. }) => true,
            // Узяте минулого разу ще не записано: воно не повторюється.
            (Self::Used(_), Self::Used(old)) => glyphs(old).is_empty(),
            // Панель закрито: усе, що вона просила, вже ні до чого.
            (Self::Used(_), old) => {
                matches!(old, Self::Show(..) | Self::Kit(_) | Self::Find { .. })
            }
            // Наступної сторінки просять і тоді, коли сам пошук ще в черзі.
            (Self::Find { more, .. }, Self::Find { more: old, .. }) => !more || *old,
            (
                Self::Keep { what, chat, id, .. },
                Self::Keep {
                    what: was,
                    chat: c,
                    id: i,
                    ..
                },
            ) => (what, chat, id) == (was, c, i),
            _ => false,
        }
    }
}

/// Що шукають.
struct Seek {
    query: Query,
    /// Звідки далі; `None` — відповіді ще немає.
    next: Option<String>,
    /// Чи вже щось показано: наступне — додати.
    shown: bool,
    /// Знайдене, яке ще не лягло в базу.
    docs: Vec<i64>,
    sets: Option<Vec<i64>>,
    /// Остання сторінка не прийшла, і про це сказано: «нічого не знайдено» було б неправдою.
    failed: bool,
}

/// Що з панелі показано і чого вона чекає.
#[derive(Default)]
pub(super) struct Stall {
    tab: Option<Tab>,
    /// Коли про перелік питали востаннє.
    asked: BTreeMap<List, i32>,
    /// Показаний набір.
    kit: Option<i64>,
    /// Повідомлення, про набір якого спитали: чат і номер. Екран чекає, доки не скажемо, який він.
    meets: Option<(i64, i64)>,
    /// Той набір, коли його вже знаємо.
    met: Option<i64>,
    seek: Option<Seek>,
    /// Пошуків від початку: відповідь на старий уже ні до чого.
    seeks: u32,
    /// Власні емодзі, про які сервер ще не відповів.
    emoji: BTreeSet<i64>,
    /// Набір, який беремо лише задля позначки в смузі наборів.
    covering: Option<i64>,
    /// Уже брали, відколи сторінку відкрито: порожній набір позначки не має ніколи.
    covered: BTreeSet<i64>,
}

/// Переліки сторінки. Перший — той, без якого вона порожня.
const fn lists(tab: Tab) -> &'static [List] {
    match tab {
        Tab::Emoji => &[List::Emoji],
        Tab::Stickers => &[List::Stickers, List::Recent, List::Faved],
        Tab::Gifs => &[List::Gifs],
    }
}

/// Чим сказати про невдачу з переліком.
const fn place(list: List) -> Place {
    match list {
        List::Recent | List::Stickers => Place::Recent,
        List::Faved => Place::Faved,
        List::Gifs => Place::Gifs,
        List::Emoji => Place::Emoji,
        List::Set(id) => Place::Set(id),
    }
}

fn glyphs(bytes: &[u8]) -> Vec<Glyph> {
    Glyphs::new(bytes).map(Glyphs::all).unwrap_or_default()
}

fn stock(work: StockWork) -> Work {
    Work::Stock(work)
}

fn failed(place: Place, why: ChatRefusal, wait: u32) -> ToUi {
    ToUi::Panel(PanelNews::Failed { place, why, wait })
}

fn kit(pack: &Pack) -> Kit {
    Kit {
        id: pack.id,
        hash: pack.hash,
        emoji: pack.flags & set_flags::EMOJI != 0,
    }
}

fn info(doc: Doc, kept: &BTreeSet<i64>) -> Option<DocInfo> {
    let remote = Remote::decode(doc.id, &doc.place)?;
    Some(DocInfo {
        id: doc.id,
        width: remote.sides.0,
        height: remote.sides.1,
        size: remote.size,
        kind: remote.kind,
        emoji: doc.emoji,
        tint: doc.flags & doc_flags::TINT != 0,
        premium: doc.flags & doc_flags::PREMIUM != 0,
        kept: kept.contains(&doc.id),
        tiny: remote.tiny,
    })
}

/// Документи — кадрами, які влазять.
fn tell_docs(place: Place, (start, end): (bool, bool), docs: Vec<DocInfo>) -> Vec<ToUi> {
    let mut frames: Vec<Vec<DocInfo>> = vec![Vec::new()];
    let mut size = 0;
    for doc in docs {
        let len = doc.wire_len();
        let full = frames.last().is_some_and(|frame| frame.len() >= DOCS_MAX);
        if !fits(len, &mut size, FRAME) || full {
            frames.push(Vec::new());
            size = len;
        }
        if let Some(frame) = frames.last_mut() {
            frame.push(doc);
        }
    }
    let last = frames.len().saturating_sub(1);
    let frames = frames.into_iter().enumerate().map(|(at, docs)| {
        ToUi::Panel(PanelNews::Docs {
            place,
            start: start && at == 0,
            end: end && at == last,
            docs,
        })
    });
    frames.collect()
}

impl Book {
    /// Переліки, від яких залежить показане. Набір із повідомлення показують і без панелі, а додано
    /// його чи ні, каже перелік своїх.
    fn shown_lists(&self) -> Vec<List> {
        let mut all = self.stall.tab.map_or(&[][..], lists).to_vec();
        if self.stall.kit.is_some() {
            let own = [List::Stickers, List::Emoji];
            all.extend(
                own.into_iter()
                    .filter(|list| self.stall.tab.is_none_or(|tab| !lists(tab).contains(list))),
            );
        }
        all
    }

    pub(super) fn stock(
        &mut self,
        db: &mut Chats<'_>,
        ask: StockAsk,
        stamp: Stamp,
    ) -> Result<Answer, StoreError> {
        match ask {
            StockAsk::Show(tab, premium) => self.show_tab(db, tab, premium, stamp.now),
            StockAsk::Kit(id) => self.show_kit(db, id),
            StockAsk::KitOf { chat, id } => self.meet_kit(db, (chat, id), stamp.now),
            StockAsk::Find { tab, more, text } => Ok(self.seek_stock(tab, more, text)),
            StockAsk::Keep { what, chat, id, on } => keep(db, what, (chat, id), on),
            StockAsk::Post {
                room,
                reply,
                doc,
                quiet,
            } => self.post_doc(db, room, (reply, doc, quiet), stamp),
            StockAsk::Emoji(ids) => self.name_emoji(db, &ids),
            StockAsk::Used(taken) => {
                self.stall.tab = None;
                self.stall.kit = None;
                self.stall.seek = None;
                self.stall.covering = None;
                // Дописуємо, а не замінюємо: UI міг закрити панель, ще не знаючи, що було раніше.
                let mut all = glyphs(&taken);
                if !all.is_empty() {
                    let was = glyphs(&db.used()?);
                    let was: Vec<_> = was.into_iter().filter(|old| !all.contains(old)).collect();
                    all.extend(was);
                    all.truncate(USED_MAX);
                    db.set_used(&Glyphs::pack(&all).unwrap_or(taken))?;
                }
                Ok(Answer::default())
            }
        }
    }

    fn show_tab(
        &mut self,
        db: &Chats<'_>,
        tab: Tab,
        premium: bool,
        now: i32,
    ) -> Result<Answer, StoreError> {
        self.stall.tab = Some(tab);
        self.stall.kit = None;
        self.stall.covering = None;
        self.stall.covered.clear();
        let mut answer = Answer::default();
        if tab == Tab::Emoji {
            let glyphs = glyphs(&db.used()?);
            // Власні серед них картинкою стають лише тоді, коли про них знаємо.
            let custom = glyphs.iter().filter_map(|glyph| match glyph {
                Glyph::Custom(id) => Some(*id),
                Glyph::Text(_) => None,
            });
            join(
                &mut answer,
                self.name_emoji(db, &custom.collect::<Vec<_>>())?,
            );
            let used = PanelNews::Used { premium, glyphs };
            answer.tell.insert(0, ToUi::Panel(used));
        }
        for list in lists(tab) {
            answer.tell.extend(self.tell_list(db, *list)?);
            answer.works.extend(self.ask_list(db, *list, now)?);
        }
        answer.works.extend(self.ask_cover(db)?);
        Ok(answer)
    }

    /// Перелік своїх наборів сервер дає без позначок: їх видно лише з самих наборів. Беремо по
    /// одному й лише поки сторінку відкрито, щоб решта прохань за ними не чекала.
    fn ask_cover(&mut self, db: &Chats<'_>) -> Result<Option<Work>, StoreError> {
        let own = match self.stall.tab {
            Some(Tab::Stickers) => List::Stickers,
            Some(Tab::Emoji) => List::Emoji,
            _ => return Ok(None),
        };
        if self.stall.covering.is_some() {
            return Ok(None);
        }
        let ids = db.listed(own)?.map(|known| known.ids).unwrap_or_default();
        let packs = db.packs(&ids)?;
        let bare = |pack: &&Pack| pack.cover == 0 && !self.stall.covered.contains(&pack.id);
        let Some(kit) = packs.iter().find(bare).map(kit) else {
            return Ok(None);
        };
        self.stall.covering = Some(kit.id);
        self.stall.covered.insert(kit.id);
        Ok(Some(stock(StockWork::Kit(kit, 0))))
    }

    /// Питає про перелік, якщо давно не питали.
    fn ask_list(
        &mut self,
        db: &Chats<'_>,
        list: List,
        now: i32,
    ) -> Result<Option<Work>, StoreError> {
        let fresh = |at: &i32| (0..FRESH).contains(&now.saturating_sub(*at));
        if self.stall.asked.get(&list).is_some_and(fresh) {
            return Ok(None);
        }
        self.stall.asked.insert(list, now);
        let hash = db.listed(list)?.map_or(0, |known| known.hash);
        Ok(Some(stock(StockWork::List(list, hash))))
    }

    /// Перелік, який уже є в базі; `None` — сервер його ще не називав.
    fn tell_list(&self, db: &Chats<'_>, list: List) -> Result<Vec<ToUi>, StoreError> {
        let Some(known) = db.listed(list)? else {
            return Ok(Vec::new());
        };
        let tab = match list {
            List::Stickers => Tab::Stickers,
            List::Emoji => Tab::Emoji,
            _ => {
                let docs = self.infos(db, &known.ids)?;
                return Ok(tell_docs(place(list), (true, true), docs));
            }
        };
        let packs = db.packs(&known.ids)?;
        let sets = packs.iter().map(|pack| set_info(pack, true)).collect();
        Ok(vec![ToUi::Panel(PanelNews::Sets {
            tab,
            found: false,
            sets,
        })])
    }

    fn infos(&self, db: &Chats<'_>, ids: &[i64]) -> Result<Vec<DocInfo>, StoreError> {
        let mut kept = BTreeSet::new();
        for list in [List::Faved, List::Gifs] {
            kept.extend(db.listed(list)?.into_iter().flat_map(|known| known.ids));
        }
        let docs = db.docs(ids)?.into_iter();
        Ok(docs.filter_map(|doc| info(doc, &kept)).collect())
    }

    fn show_kit(&mut self, db: &Chats<'_>, id: i64) -> Result<Answer, StoreError> {
        self.stall.kit = Some(id);
        let mut answer = Answer::default();
        let Some(pack) = db.packs(&[id])?.pop() else {
            answer
                .tell
                .push(failed(Place::Set(id), ChatRefusal::Gone, 0));
            return Ok(answer);
        };
        let known = db.listed(List::Set(id))?;
        if let Some(known) = &known {
            let docs = self.infos(db, &known.ids)?;
            answer
                .tell
                .extend(tell_docs(Place::Set(id), (true, true), docs));
        }
        // Якої редакції набір, каже перелік своїх: незмінене вдруге не беремо.
        let have = known.and_then(|known| i32::try_from(known.hash).ok());
        if have != Some(pack.version) {
            let work = StockWork::Kit(kit(&pack), have.unwrap_or(0));
            answer.works.push(stock(work));
        }
        Ok(answer)
    }

    /// Набір, із якого стікер повідомлення.
    fn meet_kit(
        &mut self,
        db: &Chats<'_>,
        (chat, id): (i64, i64),
        now: i32,
    ) -> Result<Answer, StoreError> {
        let mut answer = Answer::default();
        self.stall.meets = Some((chat, id));
        self.stall.met = None;
        if (chat, id) == (0, 0) {
            answer.works.push(stock(StockWork::Kit(Kit::TOPICS, 0)));
            return Ok(answer);
        }
        match attached(db, chat, id)? {
            Some(Remote { kit: Some(kit), .. }) => return self.show_met(db, kit, now),
            // Записане давніше набору не називає: його знає саме повідомлення.
            Some(remote) => answer.works.push(stock(StockWork::Fresh {
                doc: Box::new(remote),
                origin: Origin::Message(chat, i32::try_from(id).unwrap_or(0)),
                then: Then::Meet,
            })),
            None => answer.tell.push(self.unmet(ChatRefusal::Gone, 0)),
        }
        Ok(answer)
    }

    /// Набору не показати.
    fn unmet(&mut self, why: ChatRefusal, wait: u32) -> ToUi {
        (self.stall.meets, self.stall.met) = (None, None);
        failed(Place::Set(0), why, wait)
    }

    fn show_met(&mut self, db: &Chats<'_>, kit: Kit, now: i32) -> Result<Answer, StoreError> {
        self.stall.met = Some(kit.id);
        let mut answer = Answer::default();
        answer.tell.extend(self.tell_met(db)?);
        if self.stall.met.is_some() {
            answer.works.push(stock(StockWork::Kit(kit, 0)));
        }
        // Чи є він у людини, каже перелік, а його могли ще й не питати.
        let own = if kit.emoji {
            List::Emoji
        } else {
            List::Stickers
        };
        answer.works.extend(self.ask_list(db, own, now)?);
        Ok(answer)
    }

    fn tell_met(&mut self, db: &Chats<'_>) -> Result<Option<ToUi>, StoreError> {
        let Some(id) = self.stall.met else {
            return Ok(None);
        };
        let Some(pack) = db.packs(&[id])?.pop() else {
            return Ok(None);
        };
        (self.stall.meets, self.stall.met) = (None, None);
        let info = set_info(&pack, is_own(db, &pack)?);
        Ok(Some(ToUi::Panel(PanelNews::SetIs(info))))
    }

    fn seek_stock(&mut self, tab: Tab, more: bool, text: String) -> Answer {
        let mut answer = Answer::default();
        if more {
            let same = |seek: &&mut Seek| seek.query.tab == tab && seek.query.text == text;
            let seek = self.stall.seek.as_mut().filter(same);
            // Відповіді ще чекаємо, або далі нічого немає.
            let next = seek.as_ref().and_then(|seek| seek.next.clone());
            if let (Some(seek), Some(next)) = (seek, next.filter(|next| !next.is_empty())) {
                (seek.next, seek.failed) = (None, false);
                seek.query.from = next;
                let work = StockWork::Find(Box::new(seek.query.clone()));
                answer.works.push(stock(work));
            }
            return answer;
        }
        self.stall.seek = None;
        self.stall.seeks = self.stall.seeks.wrapping_add(1);
        if text.is_empty() {
            return answer;
        }
        let query = Query {
            number: self.stall.seeks,
            tab,
            text,
            from: String::new(),
        };
        answer
            .works
            .push(stock(StockWork::Find(Box::new(query.clone()))));
        self.stall.seek = Some(Seek {
            query,
            next: None,
            shown: false,
            docs: Vec::new(),
            sets: None,
            failed: false,
        });
        answer
    }

    /// Показує знайдене, щойно воно в базі: новина про нього могла прийти й раніше.
    fn tell_found(&mut self, db: &Chats<'_>) -> Result<Vec<ToUi>, StoreError> {
        let mut tell = Vec::new();
        let Some(seek) = &self.stall.seek else {
            return Ok(tell);
        };
        let tab = seek.query.tab;
        let docs = match &seek.next {
            Some(_) => self.infos(db, &seek.docs)?,
            None => Vec::new(),
        };
        let packs = db.packs(seek.sets.as_deref().unwrap_or_default())?;
        let mut sets = Vec::new();
        for pack in &packs {
            sets.push(set_info(pack, is_own(db, pack)?));
        }
        let Some(seek) = &mut self.stall.seek else {
            return Ok(tell);
        };
        let whole = seek.docs.len() == docs.len() && !seek.failed;
        if let Some(next) = &seek.next
            && whole
            && (!seek.docs.is_empty() || !seek.shown)
        {
            let ends = (!seek.shown, next.is_empty());
            tell.extend(tell_docs(Place::Found(tab), ends, docs));
            seek.shown = true;
            seek.docs.clear();
        }
        if seek
            .sets
            .as_ref()
            .is_some_and(|ids| ids.len() == sets.len())
        {
            seek.sets = None;
            tell.push(ToUi::Panel(PanelNews::Sets {
                tab,
                found: true,
                sets,
            }));
        }
        Ok(tell)
    }

    /// Власні емодзі: про незнайомі питає сервер.
    fn name_emoji(&mut self, db: &Chats<'_>, ids: &[i64]) -> Result<Answer, StoreError> {
        let mut answer = Answer::default();
        if ids.is_empty() {
            return Ok(answer);
        }
        let docs = self.infos(db, ids)?;
        let known: BTreeSet<i64> = docs.iter().map(|doc| doc.id).collect();
        if !docs.is_empty() {
            answer
                .tell
                .extend(tell_docs(Place::Emoji, (true, true), docs));
        }
        if self.stall.emoji.len() > AWAITED_MAX {
            self.stall.emoji.clear();
        }
        let unknown = ids.iter().filter(|id| !known.contains(id)).copied();
        let unknown: Vec<i64> = unknown.collect();
        self.stall.emoji.extend(&unknown);
        for some in unknown.chunks(DOCS_MAX) {
            answer.works.push(stock(StockWork::Emoji(some.to_vec())));
        }
        Ok(answer)
    }

    /// Надсилає те, що на сервері вже є: вивантажувати нема чого.
    fn post_doc(
        &mut self,
        db: &mut Chats<'_>,
        room: Room,
        (reply, id, quiet): (ReplyTo, i64, bool),
        stamp: Stamp,
    ) -> Result<Answer, StoreError> {
        // Співрозмовник у секретному чаті взяв би файл лише зашифрованим (`AUDIT.md` D241).
        if is_secret(room.chat) {
            return Ok(Answer::refuse(room.chat, ChatRefusal::Forbidden));
        }
        let doc = db.docs(&[id])?.pop();
        let remote = doc
            .as_ref()
            .and_then(|doc| Remote::decode(doc.id, &doc.place));
        let (Some(doc), Some(remote)) = (doc, remote) else {
            return Ok(Answer::refuse(room.chat, ChatRefusal::Gone));
        };
        let load = Load {
            content: doc.content,
            name: String::new(),
            media: None,
            size: remote.size,
            sides: remote.sides,
            seconds: 0,
            length: remote.seconds,
            wave: Vec::new(),
            cover: Vec::new(),
            doc: Some(File {
                id: doc.id,
                place: doc.place,
            }),
            spoiler: false,
        };
        let to = match answering(db, room.chat, reply)? {
            Ok(to) => to,
            Err(why) => return Ok(Answer::refuse(room.chat, why)),
        };
        let out = Outgoing {
            num: 0,
            random: stamp.random,
            chat: room.chat,
            topic: room.topic,
            text: String::new(),
            marks: Vec::new(),
            reply: to.reply,
            quote: to.quote,
            excerpt: to.excerpt,
            edit: 0,
            load: Some(load),
            album: None,
            forward: None,
            quiet,
            later: 0,
        };
        self.send(db, room, vec![out], stamp.now)
    }

    /// Що змінилось у показаному.
    pub(super) fn show_stock(
        &mut self,
        db: &Chats<'_>,
        touched: &Touched,
    ) -> Result<Answer, StoreError> {
        if touched.docs.is_empty() && touched.packs.is_empty() && touched.lists.is_empty() {
            return Ok(Answer::default());
        }
        let mut tell = Vec::new();
        let faved = touched.lists.contains(&List::Faved);
        for list in &self.shown_lists() {
            let own = matches!(list, List::Stickers | List::Emoji);
            let named = own && {
                let known = db.listed(*list)?.map(|known| known.ids).unwrap_or_default();
                known.iter().any(|id| touched.packs.contains(id))
            };
            // Серед нещодавніх видно, які з них улюблені.
            let marked = faved && *list == List::Recent;
            if touched.lists.contains(list) || named || marked {
                tell.extend(self.tell_list(db, *list)?);
            }
        }
        if let Some(id) = self.stall.kit
            && (faved || touched.lists.contains(&List::Set(id)))
            && let Some(known) = db.listed(List::Set(id))?
        {
            let docs = self.infos(db, &known.ids)?;
            tell.extend(tell_docs(Place::Set(id), (true, true), docs));
        }
        tell.extend(self.tell_met(db)?);
        tell.extend(self.tell_found(db)?);
        let came: Vec<i64> = self
            .stall
            .emoji
            .intersection(&touched.docs)
            .copied()
            .collect();
        if !came.is_empty() {
            self.stall.emoji.retain(|id| !touched.docs.contains(id));
            let docs = self.infos(db, &came)?;
            tell.extend(tell_docs(Place::Emoji, (true, true), docs));
        }
        let came = |id: &mut i64| touched.lists.contains(&List::Set(*id));
        self.stall.covering.take_if(came);
        Ok(Answer {
            tell,
            works: self.ask_cover(db)?.into_iter().collect(),
            ..Answer::default()
        })
    }

    pub(super) fn heard_stock(
        &mut self,
        db: &Chats<'_>,
        told: StockTold,
        now: i32,
    ) -> Result<Answer, StoreError> {
        let mut answer = Answer::default();
        match told {
            StockTold::Stale(list) => {
                self.stall.asked.remove(&list);
                if self.shown_lists().contains(&list) {
                    answer.works.extend(self.ask_list(db, list, now)?);
                }
            }
            StockTold::Found { number, docs, next } => {
                let same = |seek: &&mut Seek| seek.query.number == number;
                if let Some(seek) = self.stall.seek.as_mut().filter(same) {
                    (seek.docs, seek.next) = (docs, Some(next));
                    answer.tell.extend(self.tell_found(db)?);
                }
            }
            StockTold::Sets { number, sets } => {
                let same = |seek: &&mut Seek| seek.query.number == number;
                if let Some(seek) = self.stall.seek.as_mut().filter(same) {
                    seek.sets = Some(sets);
                    answer.tell.extend(self.tell_found(db)?);
                }
            }
            StockTold::Met(kit) => match kit {
                Some(kit) => answer = self.show_met(db, kit, now)?,
                None => answer.tell.push(self.unmet(ChatRefusal::Gone, 0)),
            },
            StockTold::Failed { work, why, wait } => {
                answer.tell.extend(self.stock_failed(db, *work, why, wait)?);
            }
        }
        Ok(answer)
    }

    fn stock_failed(
        &mut self,
        db: &Chats<'_>,
        work: StockWork,
        why: ChatRefusal,
        wait: u32,
    ) -> Result<Option<ToUi>, StoreError> {
        let refused = |chat| ToUi::ChatRefused {
            chat,
            why,
            wait,
            edit: 0,
        };
        Ok(Some(match work {
            StockWork::List(list, _) => {
                self.stall.asked.remove(&list);
                // Старе вже на екрані: казати, що нового не дізнались, нема чого.
                if db.listed(list)?.is_some() {
                    return Ok(None);
                }
                failed(place(list), why, wait)
            }
            StockWork::Kit(Kit::TOPICS, _) => return Ok(Some(self.unmet(why, wait))),
            StockWork::Kit(kit, _) => {
                let met = self.stall.met == Some(kit.id);
                if met {
                    (self.stall.meets, self.stall.met) = (None, None);
                }
                if self.stall.covering == Some(kit.id) {
                    self.stall.covering = None;
                    // Людина про цей набір не питала. Не дали одного — не просимо й решти.
                    if !met && self.stall.kit != Some(kit.id) {
                        return Ok(None);
                    }
                }
                failed(Place::Set(kit.id), why, wait)
            }
            StockWork::Emoji(ids) => {
                for id in ids {
                    self.stall.emoji.remove(&id);
                }
                failed(Place::Emoji, why, wait)
            }
            StockWork::Find(query) | StockWork::Gifs(query, _) => {
                let same = |seek: &&mut Seek| seek.query.number == query.number;
                let Some(seek) = self.stall.seek.as_mut().filter(same) else {
                    return Ok(None);
                };
                // Гортнуть ще раз — спитаємо звідти ж.
                (seek.next, seek.failed) = (Some(query.from), true);
                failed(Place::Found(query.tab), why, wait)
            }
            // Документи знайдено й показано: без наборів пошук теж пошук.
            StockWork::Sets(_) => return Ok(None),
            StockWork::Keep { origin, what, .. }
            | StockWork::Fresh {
                origin,
                then: Then::Keep(what, _),
                ..
            } => match (origin, what) {
                (Origin::Message(chat, _), _) => refused(chat),
                (Origin::Own, Keep::Gif) => failed(Place::Gifs, why, wait),
                (Origin::Own, _) => failed(Place::Faved, why, wait),
            },
            StockWork::KeepKit(kit, _) => failed(Place::Set(kit.id), why, wait),
            StockWork::Fresh {
                then: Then::Meet, ..
            } => self.unmet(why, wait),
            StockWork::Fresh { .. } => return Ok(None),
        }))
    }

    /// Чого чекали від попередньої синхронізації.
    pub(super) fn unanswered_stock(
        &mut self,
        db: &Chats<'_>,
        now: i32,
    ) -> Result<Vec<Work>, StoreError> {
        // Про зміни, що сталися без зв'язку, сервер сам уже не скаже.
        self.stall.asked.clear();
        self.stall.covering = None;
        let mut works = Vec::new();
        for list in self.stall.tab.map_or(&[][..], lists) {
            works.extend(self.ask_list(db, *list, now)?);
        }
        if let Some(id) = self.stall.kit {
            works.extend(self.show_kit(db, id)?.works);
        }
        if let Some(of) = self.stall.meets {
            works.extend(self.meet_kit(db, of, now)?.works);
        }
        if let Some(seek) = &self.stall.seek
            && seek.next.is_none()
        {
            works.push(stock(StockWork::Find(Box::new(seek.query.clone()))));
        }
        let emoji: Vec<i64> = self.stall.emoji.iter().copied().collect();
        for some in emoji.chunks(DOCS_MAX) {
            works.push(stock(StockWork::Emoji(some.to_vec())));
        }
        works.extend(self.ask_cover(db)?);
        Ok(works)
    }
}

fn is_own(db: &Chats<'_>, pack: &Pack) -> Result<bool, StoreError> {
    let list = if pack.flags & set_flags::EMOJI != 0 {
        List::Emoji
    } else {
        List::Stickers
    };
    let own = db.listed(list)?.map(|known| known.ids).unwrap_or_default();
    Ok(own.iter().take(SETS_MAX).any(|id| *id == pack.id))
}

fn set_info(pack: &Pack, added: bool) -> SetInfo {
    SetInfo {
        id: pack.id,
        title: pack.title.clone(),
        count: pack.count,
        added,
        emoji: pack.flags & set_flags::EMOJI != 0,
        cover: pack.cover,
    }
}

/// Файл повідомлення, якщо сервер віддав би його й без самого повідомлення.
fn attached(db: &Chats<'_>, chat: i64, id: i64) -> Result<Option<Remote>, StoreError> {
    if is_secret(chat) {
        return Ok(None);
    }
    let shown = db.message(chat, id)?;
    let file = match shown.and_then(|shown| shown.file) {
        Some(Attached::There { file, .. }) => Some(file),
        _ => None,
    };
    Ok(file.and_then(|file| Remote::decode(file.id, &file.place)))
}

/// Лишає собі чи забирає. Стікер і GIF — і з повідомлення, набір — лише показаний.
fn keep(
    db: &Chats<'_>,
    what: Keep,
    (chat, id): (i64, i64),
    on: bool,
) -> Result<Answer, StoreError> {
    let mut answer = Answer::default();
    if what == Keep::Set {
        match db.packs(&[id])?.first() {
            Some(pack) => answer.works.push(stock(StockWork::KeepKit(kit(pack), on))),
            None => answer
                .tell
                .push(failed(Place::Set(id), ChatRefusal::Gone, 0)),
        }
        return Ok(answer);
    }
    let (remote, origin) = if chat == LIBRARY {
        let doc = db.docs(&[id])?.pop();
        let remote = doc.and_then(|doc| Remote::decode(doc.id, &doc.place));
        (remote, Origin::Own)
    } else {
        let number = i32::try_from(id).unwrap_or(0);
        if on && is_guarded(db, chat, id)? {
            return Ok(Answer::refuse(chat, ChatRefusal::Forbidden));
        }
        (attached(db, chat, id)?, Origin::Message(chat, number))
    };
    let fits = |remote: &Remote| match what {
        Keep::Gif => remote.kind == MediaKind::Gif,
        _ => matches!(
            remote.kind,
            MediaKind::Sticker | MediaKind::Vector | MediaKind::Clip
        ),
    };
    let Some(doc) = remote.filter(fits) else {
        if chat == LIBRARY {
            answer.tell.push(failed(Place::Faved, ChatRefusal::Gone, 0));
            return Ok(answer);
        }
        return Ok(Answer::refuse(chat, ChatRefusal::Gone));
    };
    answer.works.push(stock(StockWork::Keep {
        doc: Box::new(doc),
        origin,
        what,
        on,
        last: false,
    }));
    Ok(answer)
}

/// Чи заборонено це зберігати: анімація в «збережених GIF» — та сама копія (інваріант 15), і стікер
/// теж: без набору він — будь-яка картинка.
fn is_guarded(db: &Chats<'_>, chat: i64, id: i64) -> Result<bool, StoreError> {
    let header = db.header(chat)?;
    let shown = db.message(chat, id)?;
    let own = shown.is_some_and(|shown| {
        shown.flags & message_flags::PROTECTED != 0 || shown.content == Content::OneTime.code()
    });
    Ok(own || header.is_none_or(|header| header.flags & peer_flags::PROTECTED != 0))
}
