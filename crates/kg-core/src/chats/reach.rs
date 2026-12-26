//! Кнопки ботів, картки посилань, місця, контакти й коментарі очима UI (`ARCHITECTURE.md` §1.18).

use std::collections::HashMap;

use kg_ipc::{
    BoardInfo, COMMANDS_MAX, ChatKind, ChatRefusal, CommandInfo, CommandList, CommentsInfo,
    ContactInfo, DeedInfo, DutyNews, FILL_MAX, ForumAct, Gift, HINTS_MAX, Hint, HintKind, HintList,
    InlineAct, InlineItem, InlineList, InlineStep, JoinInfo, JoinStep, KeyInfo, KeyKind, Keys,
    LinkInfo, LinkStep, MediaKind, MenuKind, MessageReach, PeerWanted, PlaceInfo, PressStep,
    Pressed, ReachAsk, ReachNews, ReplyTo, SAVED_MAX, Said, SavedChat, SavedList, SavedTag, Thing,
    ToUi, WebCard, board_bits, consent, is_on_earth,
};
use kg_store::StoreError;
use kg_store::chats::{
    Change, Chats, Doc, Draft, Header, Mark, Outgoing, Peer, Reach, Room, Shown, Stock, Touched,
    Who, peer_flags,
};

use super::acts::answering;
use super::duty::{self, Consent};
use super::held::forgot;
use super::links::{self, Target};
use super::talk::is_whole;
use super::{
    Answer, Ask, Book, Stamp, TEXT_MAX, Talking, clean, excerpt, extra, join, kind, room_of,
};
use crate::net::reach::{Act, Board, Body, Card, Deed, Key, Rows};
use crate::net::{
    self, Asker, Button, Caller, Choice, Goods, Invited, Item, LAYER, Outcome, Question, ReachTold,
    ReachWork, Results, Saying, Thread, Work, cut, line,
};
use crate::secret::is_secret;

/// Кнопки, як їх видно: даних і адрес UI не дістає (інваріант 17).
fn keys(rows: &Rows) -> Keys {
    let key = |key: &Key| KeyInfo {
        text: key.text.clone(),
        kind: key.act.kind(),
        look: key.look,
    };
    rows.iter()
        .map(|row| row.iter().map(key).collect())
        .collect()
}

/// Скільки імен називає рядок списку: далі їх обріже ширина, а двісті рядків мусять улізти в кадр
/// (`AUDIT.md` C11).
const ROW_NAMES: usize = 3;

/// @ім'я бота: назвою його не кличуть.
fn called(bot: &Who) -> Option<String> {
    let (layer, tl) = &bot.bot;
    let known = net::acquaint(*layer, tl).filter(|bot| bot.user);
    known.map(|bot| bot.name).filter(|name| !name.is_empty())
}

/// Подія словами, які UI складе сам: імена тут — уже зі своєї бази.
fn happened(reach: &Reach, deed: Deed) -> DeedInfo {
    let name = |id: i64| reach.who.iter().find(|who| who.id == id);
    let names = deed.who.into_iter().filter_map(name);
    DeedInfo {
        kind: deed.kind,
        number: deed.number,
        text: deed.text,
        names: names.map(|who| who.title.clone()).collect(),
    }
}

/// Клавіатура бота, яка діє в розмові. Де теми показано одним чатом, діє найновіша з усіх.
fn board_in(db: &Chats<'_>, room: Room) -> Result<Option<kg_store::chats::Board>, StoreError> {
    let header = db.header(room.chat)?;
    db.board(room, header.is_some_and(|header| is_whole(&header, room)))
}

/// Те саме для рядка списку, де повідомлення — лише уривок.
pub(super) fn deed(last: &Shown) -> Option<DeedInfo> {
    let reach = &last.extra.reach;
    let mut deed = Body::decode(&reach.body).deed?;
    deed.who.truncate(ROW_NAMES);
    Some(happened(reach, deed))
}

/// Чого немає в більшості повідомлень; `None` — нічого з цього.
pub(super) fn reach(reach: &Reach) -> Option<Box<MessageReach>> {
    let body = Body::decode(&reach.body);
    let who = |id: i64| reach.who.iter().find(|who| who.id == id);
    let shown = MessageReach {
        keys: keys(&body.keys),
        card: Card::decode(&reach.card).map(|card| WebCard {
            site: card.site,
            title: card.title,
            text: card.text,
            url: card.shown,
            large: card.large,
            seconds: card.seconds,
        }),
        place: body.spot.map(|spot| PlaceInfo {
            lat: spot.lat,
            long: spot.long,
            title: spot.title,
            address: spot.address,
            until: spot.until,
        }),
        contact: body.person.map(|person| ContactInfo {
            known: who(person.user).is_some_and(|who| who.flags & peer_flags::CONTACT != 0),
            name: person.name,
            phone: person.phone,
            user: person.user,
        }),
        comments: reach.talk.map(|talk| CommentsInfo {
            count: talk.count,
            fresh: talk.top > talk.seen && talk.count > 0,
        }),
        deed: body.deed.map(|deed| happened(reach, deed)),
        via: who(body.via).and_then(called).unwrap_or_default(),
    };
    (shown != MessageReach::default()).then(|| Box::new(shown))
}

/// Імен ботів, про яких уже питали.
const CALLERS_MAX: usize = 100;
/// Найдовше набране після імені бота, символів: далі сервер однаково не слухає.
const QUESTION_MAX: usize = 256;
/// Карта, якою відкривається місце: без акаунта і без ключа. Адресу людина бачить до того.
const MAP: &str = "https://www.openstreetmap.org/";

/// Чого хоче UI від ботів, карток, запрошень і «Збереженого».
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Wanted {
    /// Повідомлення, котра кнопка і [`consent`].
    Press((i64, i64), u16, u8),
    Give((i64, i64), u16, Gift),
    Open {
        chat: i64,
        id: i64,
        what: Thing,
        sure: bool,
    },
    Inline {
        number: u32,
        chat: i64,
        text: String,
    },
    InlineAct(u32, InlineAct),
    Pick {
        number: u32,
        item: u16,
        room: Room,
        reply: ReplyTo,
        quiet: bool,
    },
    Hint {
        number: u32,
        room: Room,
        what: HintKind,
        text: String,
    },
    Say {
        number: u32,
        room: Room,
        reply: ReplyTo,
        what: Said,
    },
    Flat {
        chat: i64,
        on: bool,
    },
    Order {
        chat: i64,
        topics: Vec<i32>,
    },
    Saved(bool),
    Join(u32, bool),
}

impl From<ReachAsk<'_>> for Ask {
    fn from(ask: ReachAsk<'_>) -> Self {
        let wanted = match ask {
            ReachAsk::Press { chat, id, key, how } => Wanted::Press((chat, id), key, how),
            ReachAsk::Give {
                chat,
                id,
                key,
                what,
            } => Wanted::Give((chat, id), key, what),
            ReachAsk::Open {
                chat,
                id,
                what,
                sure,
            } => Wanted::Open {
                chat,
                id,
                what,
                sure,
            },
            ReachAsk::Inline { number, chat, text } => Wanted::Inline {
                number,
                chat,
                text: text.to_owned(),
            },
            ReachAsk::InlineAct { number, act } => Wanted::InlineAct(number, act),
            ReachAsk::Pick {
                number,
                item,
                chat,
                topic,
                reply,
                quiet,
            } => Wanted::Pick {
                number,
                item,
                room: Room { chat, topic },
                reply,
                quiet,
            },
            ReachAsk::Hint {
                number,
                chat,
                topic,
                what,
                text,
            } => Wanted::Hint {
                number,
                room: Room { chat, topic },
                what,
                text: line(text),
            },
            ReachAsk::Say {
                number,
                chat,
                topic,
                reply,
                what,
            } => Wanted::Say {
                number,
                room: Room { chat, topic },
                reply,
                what,
            },
            ReachAsk::Forum { chat, act } => match act {
                ForumAct::Flat(on) => Wanted::Flat { chat, on },
                ForumAct::Order(topics) => {
                    let topics = topics.all().filter_map(|id| id.try_into().ok());
                    Wanted::Order {
                        chat,
                        topics: topics.collect(),
                    }
                }
            },
            ReachAsk::Saved(on) => Wanted::Saved(on),
            ReachAsk::Join { number, yes } => Wanted::Join(number, yes),
            ReachAsk::Find(quest) => return Self::Talk(Talking::Search(quest.into())),
        };
        Self::Reach(Box::new(wanted))
    }
}

impl Wanted {
    /// Кому сказати про відмову; решта має власну відповідь ([`Self::missed`]).
    pub(super) const fn chat(&self) -> Option<i64> {
        match self {
            Self::Pick { room, .. } | Self::Say { room, .. } => Some(room.chat),
            Self::Flat { chat, .. } | Self::Order { chat, .. } => Some(*chat),
            _ => None,
        }
    }

    /// Під яким номером UI чекає, чи взяв це сервер.
    pub(super) const fn posting(&self) -> Option<u32> {
        match self {
            Self::Say { number, .. } => Some(*number),
            _ => None,
        }
    }

    /// Чи `old`, яке ще чекає, уже ні до чого.
    pub(crate) fn replaces(&self, old: &Self) -> bool {
        match (self, old) {
            (Self::Inline { .. }, Self::Inline { .. } | Self::InlineAct(..))
            | (Self::Hint { .. }, Self::Hint { .. })
            | (Self::Open { .. }, Self::Open { .. })
            | (Self::Saved(_), Self::Saved(_)) => true,
            (Self::Press(at, key, _), Self::Press(old, was, _)) => (at, key) == (old, was),
            (Self::Flat { chat, .. }, Self::Flat { chat: old, .. })
            | (Self::Order { chat, .. }, Self::Order { chat: old, .. }) => chat == old,
            _ => false,
        }
    }

    /// Що сказати, коли прохання не дійшло й до сховища: на нього чекає екран.
    pub(super) fn missed(&self) -> Option<ToUi> {
        Some(match self {
            Self::Press(at, key, _) | Self::Give(at, key, _) => {
                pressed(*at, *key, PressStep::Failed)
            }
            Self::Open { .. } => no_way(),
            Self::Inline { number, .. } | Self::InlineAct(number, _) => told(ReachNews::Inline(
                InlineList::empty(*number, InlineStep::Failed),
            )),
            Self::Hint { number, .. } => told(ReachNews::Hints(HintList {
                number: *number,
                hints: Vec::new(),
            })),
            Self::Join(number, true) => told(ReachNews::Invite(blank(*number, JoinStep::Failed))),
            _ => return None,
        })
    }
}

/// Кнопка, на яку людина мусить відповісти.
struct Asked {
    at: Button,
    /// Чого саме просила кнопка входу: доки людина думає, бот може підмінити її на іншу
    /// (`AUDIT.md` S220).
    login: Option<(String, i32)>,
    /// Сайт, який людина побачила на картці; порожній — ще не питали.
    site: String,
    /// Сайт уже готовий пустити: ось адреса. Її відкриє згода, а не сама кнопка.
    url: Option<String>,
    /// Згоду дано, і відповідь на неї в дорозі.
    sure: bool,
}

/// Чи веде адреса на той самий сайт, що його назвала картка.
pub(super) fn is_on(site: &str, url: &str) -> bool {
    let site = site.to_lowercase();
    links::host(url).is_some_and(|host| {
        let above = host.strip_suffix(&*site);
        !site.is_empty() && above.is_some_and(|above| above.is_empty() || above.ends_with('.'))
    })
}

/// Запит до inline-бота.
struct Inline {
    number: u32,
    chat: i64,
    name: String,
    text: String,
    /// Відповіді й номери знайденого в них: UI називає лише місце.
    found: Vec<(i64, String)>,
    next: String,
    loading: bool,
    /// Перша частина вже показана.
    shown: bool,
    /// Параметр кнопки над знайденим.
    start: Option<String>,
}

/// Запрошення, про яке питаємо людину.
struct Invitation {
    hash: String,
    info: JoinInfo,
}

/// Що показано про «Збережене».
#[derive(Default)]
struct Hoard {
    loading: bool,
    tags: Vec<(Mark, String, u32)>,
}

/// Що з цього зараз показано.
#[derive(Default)]
pub(super) struct Reaching {
    asked: Option<Asked>,
    /// Адреса, яку назвала сама відповідь на цю кнопку, і про неї спитали людину.
    named: Option<(Button, String)>,
    /// Допис, коментарі до якого відкривають.
    thread: Option<(i64, i32)>,
    /// Коментарі, які відкрили останніми, і допис, до якого вони.
    post: Option<(Room, (i64, i32))>,
    board: Option<BoardInfo>,
    inline: Option<Inline>,
    /// Хто відповідає на набране; `None` — хтось інший.
    callers: HashMap<String, Option<Caller>>,
    /// Боти, яких людина кликала раніше.
    bots: Option<Vec<Caller>>,
    /// Підказка, що чекає на них.
    hint: Option<(u32, String)>,
    invite: Option<Invitation>,
    hoard: Option<Hoard>,
}

/// Кнопка в нашому записі.
struct Found {
    at: Button,
    key: Key,
    room: Room,
    /// З клавіатури, а не з-під повідомлення.
    board: bool,
    /// Хто її прислав.
    bot: i64,
}

const fn told(news: ReachNews) -> ToUi {
    ToUi::Reach(news)
}

const fn pressed((chat, id): (i64, i64), key: u16, step: PressStep) -> ToUi {
    told(ReachNews::Pressed(Pressed {
        chat,
        id,
        key,
        step,
    }))
}

fn said(at: Button, step: PressStep) -> ToUi {
    pressed((at.chat, at.id.into()), at.key, step)
}

/// Йти нікуди.
fn no_way() -> ToUi {
    ToUi::Duty(DutyNews::Link(duty::link(LinkStep::Failed, 0, "")))
}

fn chat_link(chat: i64, topic: i32) -> ToUi {
    ToUi::Duty(DutyNews::Link(LinkInfo {
        chat,
        topic,
        ..duty::link(LinkStep::Chat, 0, "")
    }))
}

fn blank(number: u32, step: JoinStep) -> JoinInfo {
    JoinInfo {
        number,
        step,
        title: String::new(),
        about: String::new(),
        channel: false,
        members: 0,
        names: Vec::new(),
        request: false,
        trust: kg_ipc::Trust::None,
    }
}

impl Answer {
    fn say(told: ToUi) -> Self {
        Self {
            tell: vec![told],
            ..Self::default()
        }
    }
}

impl From<ReachWork> for Answer {
    fn from(work: ReachWork) -> Self {
        Self {
            works: vec![Work::Reach(work)],
            ..Self::default()
        }
    }
}

/// «@бот запит» → ім'я й запит. Без пробілу це ще просто згадка.
fn question(text: &str) -> Option<(String, String)> {
    let (name, rest) = text.strip_prefix('@')?.split_once(char::is_whitespace)?;
    let known = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let fits = (3..=32).contains(&name.len()) && name.chars().all(known);
    let rest = rest.trim_start().chars().take(QUESTION_MAX).collect();
    fits.then(|| (name.to_owned(), rest))
}

/// Хештеги тексту без знаку. Самі цифри — не хештег: так пишуть номери.
fn tags(text: &str) -> impl Iterator<Item = &str> {
    text.split('#').skip(1).filter_map(|rest| {
        let known = |c: char| c.is_alphanumeric() || c == '_';
        let end = rest.find(|c| !known(c)).unwrap_or(rest.len());
        let tag = rest.get(..end)?;
        tag.contains(|c: char| known(c) && !c.is_numeric())
            .then_some(tag)
    })
}

/// Ім'я й решта: сервер зберігає їх окремо, а в повідомленні вони разом.
fn split_name(name: &str) -> (String, String) {
    let (first, last) = name.trim().split_once(' ').unwrap_or((name.trim(), ""));
    (first.to_owned(), last.trim().to_owned())
}

fn map_link(lat: i32, long: i32) -> String {
    let degrees = |all: i32| {
        let sign = if all < 0 { "-" } else { "" };
        let all = all.unsigned_abs();
        format!("{sign}{}.{:06}", all / 1_000_000, all % 1_000_000)
    };
    let (lat, long) = (degrees(lat), degrees(long));
    format!("{MAP}?mlat={lat}&mlon={long}#map=16/{lat}/{long}")
}

impl Book {
    pub(super) fn reach_for(
        &mut self,
        db: &mut Chats<'_>,
        wanted: Wanted,
        stamp: Stamp,
    ) -> Result<Answer, StoreError> {
        let posting = wanted.posting();
        let answer = self.fulfil(db, wanted, stamp)?;
        let kept = answer.works.is_empty();
        Ok(answer.about_post(posting.filter(|_| kept)))
    }

    fn fulfil(
        &mut self,
        db: &mut Chats<'_>,
        wanted: Wanted,
        stamp: Stamp,
    ) -> Result<Answer, StoreError> {
        match wanted {
            Wanted::Press(at, key, how) => match self.key(db, at, key)? {
                Some(found) => self.press(db, found, how, stamp),
                None => Ok(Answer::say(pressed(at, key, PressStep::Failed))),
            },
            Wanted::Give(at, key, what) => match self.key(db, at, key)? {
                Some(found) => self.give(db, &found, what, stamp),
                None => Ok(Answer::say(pressed(at, key, PressStep::Failed))),
            },
            Wanted::Open {
                chat,
                id,
                what,
                sure,
            } => self.open_thing(db, (chat, id), what, sure),
            Wanted::Inline { number, chat, text } => self.typed(db, number, chat, &text),
            Wanted::InlineAct(number, act) => self.inline_act(db, number, act),
            Wanted::Pick {
                number,
                item,
                room,
                reply,
                quiet,
            } => {
                let room = match duty::writes(db, room)? {
                    Ok(room) => room,
                    Err(why) => return Ok(Answer::refuse(room.chat, why)),
                };
                let inline = self.reaching.inline.as_ref();
                let inline = inline.filter(|inline| inline.number == number);
                let Some((query, id)) = inline.and_then(|i| i.found.get(usize::from(item))) else {
                    return Ok(Answer::refuse(room.chat, ChatRefusal::Gone));
                };
                let to = match answering(db, room.chat, reply)? {
                    Ok(to) => to,
                    Err(why) => return Ok(Answer::refuse(room.chat, why)),
                };
                let choice = Choice {
                    room,
                    reply: to.reply,
                    quote: to.quote,
                    quiet,
                    random: stamp.random,
                    query: *query,
                    id: id.clone(),
                };
                self.reaching.inline = None;
                // Набрана назва бота своє відслужила: інакше вона лишилась би чернеткою в списку
                // (`AUDIT.md` C225).
                let nothing = Draft {
                    room,
                    text: String::new(),
                    marks: Vec::new(),
                    reply: 0,
                    quote: None,
                    date: stamp.now,
                };
                let mut answer = Answer::from(ReachWork::Pick(Box::new(choice)));
                let empty = self.draft(db, nothing, ReplyTo::default(), stamp.now)?;
                join(&mut answer, empty);
                Ok(answer)
            }
            Wanted::Hint {
                number,
                room,
                what,
                text,
            } => self.hint(db, number, room, what, text),
            Wanted::Say {
                number,
                room,
                reply,
                what,
            } => say(db, Asker::Number(number), room, reply, what, stamp),
            Wanted::Flat { chat, on } => {
                let forum = db.header(chat)?;
                let forum = forum.is_some_and(|header| header.flags & peer_flags::FORUM != 0);
                if !forum {
                    return Ok(Answer::refuse(chat, ChatRefusal::Gone));
                }
                Ok(ReachWork::Flat { chat, on }.into())
            }
            Wanted::Order { chat, topics } => {
                let header = db.header(chat)?;
                let manages = |header: Header| header.flags & peer_flags::ALL_TOPICS != 0;
                if !header.is_some_and(manages) {
                    return Ok(Answer::refuse(chat, ChatRefusal::Forbidden));
                }
                // Порядок — лише тих, що закріплені: інакше перетягування закріпило б і чужу тему.
                for topic in &topics {
                    let room = Room {
                        chat,
                        topic: *topic,
                    };
                    if !db.topic(room)?.is_some_and(|topic| topic.pinned) {
                        return Ok(Answer::refuse(chat, ChatRefusal::Gone));
                    }
                }
                Ok(ReachWork::Order { chat, topics }.into())
            }
            Wanted::Saved(false) => {
                self.reaching.hoard = None;
                Ok(Answer::default())
            }
            Wanted::Saved(true) => {
                let tags = self.reaching.hoard.take().map(|hoard| hoard.tags);
                self.reaching.hoard = Some(Hoard {
                    loading: true,
                    tags: tags.unwrap_or_default(),
                });
                let mut answer = Answer::default();
                answer.tell.extend(self.saved_list(db)?);
                answer.works = [ReachWork::Saved, ReachWork::Tags].map(Work::Reach).into();
                Ok(answer)
            }
            Wanted::Join(number, yes) => Ok(self.join_in(number, yes)),
        }
    }

    /// Кнопка з нашого запису: UI називає лише її місце.
    fn key(
        &self,
        db: &Chats<'_>,
        (chat, id): (i64, i64),
        key: u16,
    ) -> Result<Option<Found>, StoreError> {
        let Some(at) = i32::try_from(id).ok().filter(|id| *id > 0) else {
            return Ok(None);
        };
        let at = Button { chat, id: at, key };
        let open = self.open.as_ref().map(|open| open.room);
        let open = open.filter(|room| room.chat == chat);
        let shown = db.message(chat, id)?;
        if let Some(shown) = &shown {
            let body = Body::decode(&shown.extra.reach.body);
            if let Some(key) = body.key(key) {
                let topic = shown.topic;
                return Ok(Some(Found {
                    at,
                    key: key.clone(),
                    room: open.unwrap_or(Room { chat, topic }),
                    board: false,
                    bot: if body.via == 0 {
                        shown.sender
                    } else {
                        body.via
                    },
                }));
            }
        }
        let room = open.unwrap_or_else(|| chat.into());
        let board = board_in(db, room)?.filter(|board| board.id == at.id);
        let board = board.and_then(|board| Board::decode(&board.body));
        Ok(board
            .and_then(|board| board.key(key).cloned())
            .map(|key| Found {
                at,
                key,
                room,
                board: true,
                bot: shown.map_or(chat, |shown| shown.sender),
            }))
    }

    fn press(
        &mut self,
        db: &mut Chats<'_>,
        found: Found,
        how: u8,
        stamp: Stamp,
    ) -> Result<Answer, StoreError> {
        let at = found.at;
        let say = |step| Ok(Answer::say(said(at, step)));
        let sure = how & consent::SURE != 0;
        let step = match found.key.act {
            Act::Text => return self.push_text(db, &found, stamp),
            // Пароль від акаунта боту передають лише разом із цим натисканням, а форми для нього
            // ще немає (`AUDIT.md` D220).
            Act::Data { password: true, .. } => PressStep::Later(KeyKind::Data),
            Act::Data { data, .. } => {
                // Бот назвав адресу, і людина її щойно побачила. Згода — лише про адресу цієї
                // кнопки: за мить до неї могла озватись інша (`AUDIT.md` S222).
                if !sure {
                    return Ok(ReachWork::Press { at, data }.into());
                }
                match self.named_by(at) {
                    Some(url) => return self.follow(db, &url, 0, Consent::Seen),
                    None => PressStep::Failed,
                }
            }
            Act::Url(url) => {
                // Напис на кнопці — не адреса: чужу показуємо завжди.
                let own = !matches!(links::target(&url), Target::Site(_));
                return self.follow(db, &url, 0, Consent::of(own, sure));
            }
            Act::Login { url, button } => return self.log_in(db, at, &url, button, how),
            Act::Inline { query, here } => match self.caller_name(db, found.bot)? {
                Some(name) => PressStep::Fill(cut(format!("@{name} {query}"), FILL_MAX), !here),
                None => PressStep::Failed,
            },
            // У групі номер чи місце побачив би не лише бот. Таких кнопок там і не буває.
            Act::Phone | Act::Place if self.named(db, at.chat)?.0 != ChatKind::Bot => {
                PressStep::Failed
            }
            Act::Phone => {
                let bot = self.await_consent(db, &found)?;
                PressStep::AskPhone { bot }
            }
            Act::Place => {
                let bot = self.await_consent(db, &found)?;
                PressStep::AskPlace { bot }
            }
            Act::Peer { whom, .. } => {
                let bot = self.await_consent(db, &found)?;
                PressStep::AskPeer { bot, whom }
            }
            Act::Poll(quiz) => PressStep::Poll(quiz),
            Act::Copy(text) => PressStep::Copy(text),
            Act::Person(id) => return Ok(Answer::say(chat_link(id, 0))),
            Act::App | Act::Pay | Act::Game => PressStep::Later(found.key.act.kind()),
            Act::Off => PressStep::Failed,
        };
        say(step)
    }

    /// Кнопка клавіатури — це повідомлення з її написом. У групі — відповіддю: інакше бот не знав би,
    /// чиє воно.
    fn push_text(
        &mut self,
        db: &mut Chats<'_>,
        found: &Found,
        stamp: Stamp,
    ) -> Result<Answer, StoreError> {
        let at = found.at;
        let Ok((text, marks)) = clean(&found.key.text, &[], TEXT_MAX) else {
            return Ok(Answer::say(said(at, PressStep::Failed)));
        };
        let out = Outgoing {
            num: 0,
            random: stamp.random,
            chat: at.chat,
            topic: found.room.topic,
            text,
            marks,
            reply: group_reply(db, at)?,
            quote: None,
            excerpt: String::new(),
            edit: 0,
            load: None,
            album: None,
            forward: None,
            quiet: false,
            later: 0,
        };
        let mut answer = self.send(db, found.room, vec![out], stamp.now)?;
        if answer.works.is_empty() {
            answer.tell.push(said(at, PressStep::Failed));
            return Ok(answer);
        }
        answer.tell.push(said(at, PressStep::Done));
        answer.tell.extend(self.used(db, found)?);
        Ok(answer)
    }

    /// Ботові відповіли словами, а не кнопкою: клавіатура, яка на це чекала, своє відслужила.
    pub(super) fn answered_board(
        &mut self,
        db: &mut Chats<'_>,
        room: Room,
        said: &[Outgoing],
    ) -> Result<Option<ToUi>, StoreError> {
        // Відкладеного бот іще не чув.
        if said.iter().all(|out| out.later != 0) {
            return Ok(None);
        }
        let Some(kept) = board_in(db, room)?.filter(|kept| !kept.used) else {
            return Ok(None);
        };
        let flags = Board::decode(&kept.body).map_or(0, |board| board.flags);
        let answers = said.iter().any(|out| out.reply == kept.id);
        if (answers || flags & board_bits::REPLY != 0) && db.use_board(room.chat, kept.id)? {
            return self.tell_board(db);
        }
        Ok(None)
    }

    /// Клавіатурою скористались: одноразова після цього ховається.
    fn used(&mut self, db: &mut Chats<'_>, found: &Found) -> Result<Option<ToUi>, StoreError> {
        if found.board && db.use_board(found.at.chat, found.at.id)? {
            return self.tell_board(db);
        }
        Ok(None)
    }

    /// Спершу питаємо людину. Кому все це піде — повертаємо.
    fn await_consent(&mut self, db: &Chats<'_>, found: &Found) -> Result<String, StoreError> {
        self.reaching.asked = Some(Asked {
            at: found.at,
            login: None,
            site: String::new(),
            url: None,
            sure: false,
        });
        Ok(self.named(db, found.bot)?.1)
    }

    /// Адреса, про яку спитали у відповідь саме на цю кнопку.
    fn named_by(&mut self, at: Button) -> Option<String> {
        let named = self.reaching.named.take_if(|(button, _)| *button == at);
        named.map(|(_, url)| url)
    }

    /// Адресу назвав бот чи сайт, а не повідомлення: чужу людина спершу бачить.
    fn ask_named(&mut self, db: &Chats<'_>, at: Button, url: String) -> Result<Answer, StoreError> {
        let own = !matches!(links::target(&url), Target::Site(_));
        let mut answer = self.follow(db, &url, 0, Consent::of(own, false))?;
        answer.tell.push(said(at, PressStep::Done));
        self.reaching.named = Some((at, url));
        Ok(answer)
    }

    fn log_in(
        &mut self,
        db: &Chats<'_>,
        at: Button,
        url: &str,
        button: i32,
        how: u8,
    ) -> Result<Answer, StoreError> {
        let has = |bit| how & bit != 0;
        let asked = self.reaching.asked.take_if(|asked| asked.at == at);
        if has(consent::PLAIN) {
            // Людина бачила сайт, але не адресу: про неї ще спитаємо.
            let seen = if has(consent::SURE) {
                Consent::Seen
            } else {
                Consent::None
            };
            self.reaching.named = Some((at, url.to_owned()));
            return self.follow(db, url, 0, seen);
        }
        let login = (url.to_owned(), button);
        // Згода — лише про ту кнопку й той сайт, які людина бачила.
        let agreed = asked.filter(|asked| {
            has(consent::SURE) && asked.login.as_ref() == Some(&login) && !asked.site.is_empty()
        });
        match agreed {
            Some(Asked { url: Some(url), .. }) => Ok(self.go(&url, 0, Consent::Plain)),
            Some(asked) => {
                self.reaching.asked = Some(Asked {
                    sure: true,
                    ..asked
                });
                Ok(ReachWork::Enter {
                    at,
                    button,
                    write: has(consent::WRITE),
                    phone: has(consent::PHONE),
                }
                .into())
            }
            None => {
                // Згода без питання — це згода з показаною адресою.
                if let Some(url) = self.named_by(at).filter(|_| has(consent::SURE)) {
                    return self.follow(db, &url, 0, Consent::Seen);
                }
                self.reaching.asked = Some(Asked {
                    at,
                    login: Some(login),
                    site: String::new(),
                    url: None,
                    sure: false,
                });
                Ok(ReachWork::Login { at, button }.into())
            }
        }
    }

    /// @ім'я бота, якого кличе кнопка.
    fn caller_name(&self, db: &Chats<'_>, bot: i64) -> Result<Option<String>, StoreError> {
        let known = db.raw_peer(bot)?;
        let known = known.and_then(|(layer, tl)| net::acquaint(layer, &tl));
        let name = known.filter(|bot| bot.user).map(|bot| bot.name);
        Ok(name.filter(|name| !name.is_empty()))
    }

    /// Людина погодилась дати боту те, про що він просив.
    fn give(
        &mut self,
        db: &mut Chats<'_>,
        found: &Found,
        what: Gift,
        stamp: Stamp,
    ) -> Result<Answer, StoreError> {
        let at = found.at;
        let failed = || Ok(Answer::say(said(at, PressStep::Failed)));
        // Без питання згоди не буває.
        let asked = self.reaching.asked.take_if(|asked| asked.at == at);
        if asked.is_none() || is_secret(at.chat) {
            return failed();
        }
        let reply = i64::from(group_reply(db, at)?).into();
        let asker = Asker::Button(at);
        let mut answer = match (&found.key.act, what) {
            (Act::Phone, Gift::Phone) => {
                say(db, asker, found.room, reply, Said::Contact(0), stamp)?
            }
            (Act::Place, Gift::Place(lat, long)) => {
                say(db, asker, found.room, reply, Said::Place(lat, long), stamp)?
            }
            (Act::Peer { button, whom }, Gift::Peer(peer)) => {
                let (kind, _) = self.named(db, peer)?;
                let fits = match whom {
                    PeerWanted::Person => matches!(kind, ChatKind::Person | ChatKind::Bot),
                    PeerWanted::Group => kind == ChatKind::Group,
                    PeerWanted::Channel => kind == ChatKind::Channel,
                };
                if !fits || is_secret(peer) {
                    return failed();
                }
                let button = *button;
                ReachWork::Peer { at, button, peer }.into()
            }
            _ => return failed(),
        };
        if answer.works.is_empty() {
            return failed();
        }
        answer.tell.extend(self.used(db, found)?);
        Ok(answer)
    }

    fn open_thing(
        &mut self,
        db: &Chats<'_>,
        (chat, id): (i64, i64),
        what: Thing,
        sure: bool,
    ) -> Result<Answer, StoreError> {
        let gone = || Ok(Answer::say(no_way()));
        let Some(shown) = db.message(chat, id)? else {
            return gone();
        };
        let Ok(id) = i32::try_from(id) else {
            return gone();
        };
        let reach = &shown.extra.reach;
        let body = || Body::decode(&reach.body);
        match what {
            Thing::Card => match Card::decode(&reach.card) {
                Some(card) => {
                    // Картка каже лише те, що про себе пише сам сайт. Адресу людина бачила, тільки
                    // якщо вона стоїть у тексті (`AUDIT.md` S221).
                    let own = !matches!(links::target(&card.url), Target::Site(_));
                    let seen = own || duty::is_in_text(&shown, &card.url);
                    self.follow(db, &card.url, 0, Consent::of(seen, sure))
                }
                None => gone(),
            },
            Thing::Place => match body().spot {
                Some(spot) => {
                    let url = map_link(spot.lat, spot.long);
                    self.follow(db, &url, 0, Consent::of(false, sure))
                }
                None => gone(),
            },
            Thing::Contact => match body().person.filter(|person| person.user != 0) {
                Some(person) => {
                    let (first, last) = split_name(&person.name);
                    Ok(ReachWork::Befriend {
                        chat,
                        id,
                        user: person.user,
                        first,
                        last,
                        phone: person.phone,
                    }
                    .into())
                }
                None => gone(),
            },
            Thing::Comments if reach.talk.is_some() => {
                self.reaching.thread = Some((chat, id));
                Ok(ReachWork::Thread { chat, id }.into())
            }
            Thing::Comments => gone(),
        }
    }

    /// У полі набрано щось нове.
    fn typed(
        &mut self,
        db: &Chats<'_>,
        number: u32,
        chat: i64,
        text: &str,
    ) -> Result<Answer, StoreError> {
        // Ботові дістався б уривок розмови, якої сервер не бачить.
        let asked = question(text).filter(|_| !is_secret(chat));
        let Some((name, text)) = asked else {
            let was = self.reaching.inline.take().is_some();
            return Ok(if was {
                Answer::say(told(ReachNews::Inline(InlineList::empty(
                    number,
                    InlineStep::None,
                ))))
            } else {
                Answer::default()
            });
        };
        self.reaching.inline = Some(Inline {
            number,
            chat,
            name: name.clone(),
            text,
            found: Vec::new(),
            next: String::new(),
            loading: false,
            shown: false,
            start: None,
        });
        if self.reaching.callers.contains_key(&name.to_lowercase()) {
            return self.question(db);
        }
        Ok(ReachWork::Bot(number, name).into())
    }

    fn caller(&self) -> Option<&Caller> {
        let inline = self.reaching.inline.as_ref()?;
        let name = inline.name.to_lowercase();
        self.reaching.callers.get(&name)?.as_ref()
    }

    /// Бота вже знаємо: спитати його — або спершу людину.
    fn question(&mut self, db: &Chats<'_>) -> Result<Answer, StoreError> {
        let Some(caller) = self.caller().cloned() else {
            let number = self.reaching.inline.take().map(|inline| inline.number);
            return Ok(match number {
                Some(number) => Answer::say(told(ReachNews::Inline(InlineList::empty(
                    number,
                    InlineStep::None,
                )))),
                None => Answer::default(),
            });
        };
        if !db.trusts_bot(caller.id)? {
            return Ok(self.inline_told(InlineStep::Ask, Vec::new()));
        }
        let Some(inline) = &mut self.reaching.inline else {
            return Ok(Answer::default());
        };
        inline.loading = true;
        let ask = Question {
            number: inline.number,
            bot: caller.id,
            chat: inline.chat,
            text: inline.text.clone(),
            from: inline.next.clone(),
        };
        let first = !inline.shown;
        let mut answer = if first {
            self.inline_told(InlineStep::Loading, Vec::new())
        } else {
            Answer::default()
        };
        answer
            .works
            .push(Work::Reach(ReachWork::Query(Box::new(ask))));
        Ok(answer)
    }

    fn inline_told(&self, step: InlineStep, items: Vec<InlineItem>) -> Answer {
        let Some(inline) = &self.reaching.inline else {
            return Answer::default();
        };
        let caller = self.caller();
        Answer::say(told(ReachNews::Inline(InlineList {
            // Саме @ім'я: назву бот вигадує сам, і в ній може стояти чуже.
            bot: inline.name.clone(),
            hint: caller.map(|bot| bot.hint.clone()).unwrap_or_default(),
            start: !inline.shown,
            more: !inline.next.is_empty(),
            items,
            ..InlineList::empty(inline.number, step)
        })))
    }

    fn inline_act(
        &mut self,
        db: &Chats<'_>,
        number: u32,
        act: InlineAct,
    ) -> Result<Answer, StoreError> {
        let inline = self.reaching.inline.as_ref();
        let Some(inline) = inline.filter(|inline| inline.number == number) else {
            return Ok(Answer::default());
        };
        let Some(bot) = self.caller().map(|bot| bot.id) else {
            return Ok(Answer::default());
        };
        match act {
            InlineAct::More if inline.loading || inline.next.is_empty() => Ok(Answer::default()),
            InlineAct::More => self.question(db),
            // Згода — лише про того бота, про якого спитали: його назвало ядро, а не UI.
            InlineAct::Trust => {
                db.trust_bot(bot)?;
                self.question(db)
            }
            InlineAct::Button => {
                let Some(param) = inline.start.clone() else {
                    return Ok(Answer::say(no_way()));
                };
                Ok(Answer::say(self.offer_start(bot, param)))
            }
        }
    }

    fn hint(
        &mut self,
        db: &Chats<'_>,
        number: u32,
        room: Room,
        what: HintKind,
        text: String,
    ) -> Result<Answer, StoreError> {
        let answer = |hints| {
            let list = HintList { number, hints };
            Ok(Answer::say(told(ReachNews::Hints(list))))
        };
        if is_secret(room.chat) {
            return answer(Vec::new());
        }
        match what {
            HintKind::People => {
                let group = db.header(room.chat)?;
                let group = group.filter(|header| kind(header) == ChatKind::Group);
                match group {
                    Some(header) => {
                        let room = room_of(db, &header, room)?;
                        Ok(ReachWork::People { number, room, text }.into())
                    }
                    None => answer(Vec::new()),
                }
            }
            HintKind::Tags => {
                let begins = text.to_lowercase();
                let all = db.hashtagged(room.chat)?;
                // Свої — раніше за чужі.
                let (own, theirs): (Vec<_>, Vec<_>) = all.iter().partition(|(out, _)| *out);
                let mut hints: Vec<Hint> = Vec::new();
                for tag in own.iter().chain(&theirs).flat_map(|(_, text)| tags(text)) {
                    let low = tag.to_lowercase();
                    let known = hints.iter().any(|hint| hint.title.to_lowercase() == low);
                    if hints.len() < HINTS_MAX && low.starts_with(&begins) && !known {
                        hints.push(Hint {
                            chat: 0,
                            title: line(tag),
                            name: String::new(),
                            photo: 0,
                        });
                    }
                }
                answer(hints)
            }
            HintKind::Bots => match &self.reaching.bots {
                Some(bots) => answer(bot_hints(db, bots, &text)?),
                None => {
                    self.reaching.hint = Some((number, text));
                    Ok(ReachWork::Bots.into())
                }
            },
        }
    }

    fn join_in(&mut self, number: u32, yes: bool) -> Answer {
        let invite = self.reaching.invite.as_mut();
        let Some(invite) = invite.filter(|invite| invite.info.number == number) else {
            // Запізніле «так»: запрошення вже інше.
            return if yes {
                Answer::say(told(ReachNews::Invite(blank(number, JoinStep::Failed))))
            } else {
                Answer::default()
            };
        };
        if !yes {
            self.reaching.invite = None;
            return Answer::default();
        }
        if invite.info.step == JoinStep::Paid {
            return Answer::say(told(ReachNews::Invite(invite.info.clone())));
        }
        ReachWork::Join(number, invite.hash.clone()).into()
    }

    /// Посилання кличе в чат: спершу дізнатись, у який.
    pub(super) fn invited(&mut self, number: u32, hash: String) -> Answer {
        self.reaching.invite = Some(Invitation {
            hash: hash.clone(),
            info: blank(number, JoinStep::Ask),
        });
        ReachWork::Check(number, hash).into()
    }

    /// Розмову закрито: питання, запрошення й набране боту були про неї.
    pub(super) fn closed_reach(&mut self) {
        let now = &mut self.reaching;
        (now.asked, now.named) = (None, None);
        (now.board, now.inline, now.hint) = (None, None, None);
    }

    /// Що сказати про щойно відкриту розмову.
    pub(super) fn opened_reach(
        &mut self,
        db: &Chats<'_>,
        chat: i64,
    ) -> Result<Vec<ToUi>, StoreError> {
        self.closed_reach();
        let mut tell = Vec::new();
        if !is_secret(chat) {
            tell.extend(self.tell_board(db)?);
            tell.extend(self.commands(chat));
        }
        Ok(tell)
    }

    /// Клавіатура відкритої розмови, якщо про неї ще не сказано саме це.
    fn tell_board(&mut self, db: &Chats<'_>) -> Result<Option<ToUi>, StoreError> {
        let Some(room) = self.open.as_ref().map(|open| open.room) else {
            return Ok(None);
        };
        let kept = board_in(db, room)?;
        let board = kept.as_ref().and_then(|kept| Board::decode(&kept.body));
        let blank = BoardInfo {
            chat: room.chat,
            topic: room.topic,
            id: 0,
            flags: 0,
            hint: String::new(),
            keys: Vec::new(),
        };
        let now = kept.zip(board).map_or_else(
            || blank.clone(),
            |(kept, board)| BoardInfo {
                id: kept.id.into(),
                flags: board.flags | if kept.used { board_bits::USED } else { 0 },
                hint: board.hint,
                keys: keys(&board.keys),
                ..blank.clone()
            },
        );
        // Порожню теж кажемо: в UI з минулого разу могла лишитись та, якої вже немає.
        if self.reaching.board.as_ref() == Some(&now) {
            return Ok(None);
        }
        self.reaching.board = Some(now.clone());
        Ok(Some(told(ReachNews::Board(now))))
    }

    /// Команди ботів чату; `None` — ще не знаємо або їх немає.
    pub(super) fn commands(&self, chat: i64) -> Option<ToUi> {
        let helpers = self.duties.helpers(chat)?;
        let all = helpers.iter().flat_map(|helper| {
            helper.commands.iter().map(|command| CommandInfo {
                command: command.name.clone(),
                about: command.about.clone(),
                bot: helper.name.clone(),
            })
        });
        // Кнопка меню є лише в розмові з самим ботом.
        let menu = helpers.iter().find(|helper| helper.bot == chat);
        Some(told(ReachNews::Commands(CommandList {
            chat,
            menu: menu.map_or(MenuKind::None, |helper| helper.menu),
            commands: all.take(COMMANDS_MAX).collect(),
        })))
    }

    /// Показує, що змінилось.
    pub(super) fn show_reach(
        &mut self,
        db: &Chats<'_>,
        touched: &Touched,
    ) -> Result<Vec<ToUi>, StoreError> {
        let mut tell = Vec::new();
        let open = self.open.as_ref().map(|open| open.room);
        if let Some(room) = open
            && (touched.boards.iter().any(|board| board.chat == room.chat)
                || touched.gone.iter().any(|(chat, _)| *chat == room.chat)
                || forgot(touched, room.chat))
        {
            tell.extend(self.tell_board(db)?);
        }
        if self.reaching.hoard.is_some()
            && let Some(own) = db.only(ChatKind::Saved.code())?
            && (touched.topics.contains(&own) || forgot(touched, own))
        {
            tell.extend(self.saved_list(db)?);
        }
        Ok(tell)
    }

    fn saved_list(&self, db: &Chats<'_>) -> Result<Option<ToUi>, StoreError> {
        let Some(hoard) = &self.reaching.hoard else {
            return Ok(None);
        };
        let chat = db.only(ChatKind::Saved.code())?.unwrap_or(0);
        let most = u16::try_from(SAVED_MAX).unwrap_or(u16::MAX);
        let (_, rows) = db.topics(chat, 0, most, true)?;
        let mut chats = Vec::with_capacity(rows.len());
        for row in rows.into_iter().filter(|row| row.peer != 0) {
            let (kind, title) = self.named(db, row.peer)?;
            chats.push(SavedChat {
                topic: row.topic.room.topic,
                from: row.peer,
                kind,
                title,
                photo: db.photo(row.peer)?,
                pinned: row.topic.pinned,
                date: row.last.as_ref().map_or(0, |last| last.date),
                text: row
                    .last
                    .as_ref()
                    .map(|last| excerpt(last).1)
                    .unwrap_or_default(),
            });
        }
        let tags = hoard.tags.iter().map(|(mark, title, count)| {
            let (emoji, custom) = match mark {
                Mark::Emoji(emoji) => (emoji.clone(), 0),
                Mark::Custom(id) => (String::new(), *id),
                Mark::Paid => (String::new(), 0),
            };
            SavedTag {
                emoji,
                custom,
                title: title.clone(),
                count: *count,
            }
        });
        let tags = tags.filter(|tag| tag.custom != 0 || !tag.emoji.is_empty());
        Ok(Some(told(ReachNews::Saved(SavedList {
            chat,
            loading: hoard.loading,
            premium: duty::is_premium(db)?,
            tags: tags.collect(),
            chats,
        }))))
    }

    /// Відповідь сервера чи бота.
    pub(super) fn heard_reach(
        &mut self,
        db: &mut Chats<'_>,
        news: ReachTold,
        now: i32,
    ) -> Result<Answer, StoreError> {
        match news {
            ReachTold::Pressed(at, outcome) => self.outcome(db, at, outcome),
            ReachTold::Helper {
                chat,
                bot,
                menu,
                commands,
            } => {
                self.duties.helped(chat, bot, menu, commands.as_deref());
                let open = self.open.as_ref().map(|open| open.room.chat);
                let about = open.filter(|open| chat == 0 || *open == chat);
                Ok(about
                    .and_then(|chat| self.commands(chat))
                    .map(Answer::say)
                    .unwrap_or_default())
            }
            ReachTold::Thread { thread, peers } => self.threaded(db, *thread, peers, now),
            ReachTold::NoThread { chat, id } => {
                let waits = self.reaching.thread.take_if(|post| *post == (chat, id));
                Ok(waits.map(|_| Answer::say(no_way())).unwrap_or_default())
            }
            ReachTold::Befriended { chat, id, done } => {
                if !done {
                    return Ok(Answer::refuse(chat, ChatRefusal::Failed));
                }
                // Сам запис змінила відповідь сервера, а «вже в контактах» стоїть і тут.
                let mut touched = Touched::default();
                touched.messages.insert((chat, id.into()), 0);
                self.show(db, touched, now)
            }
            ReachTold::Saved(_) => {
                if let Some(hoard) = &mut self.reaching.hoard {
                    hoard.loading = false;
                }
                let list = self.saved_list(db)?;
                Ok(list.map(Answer::say).unwrap_or_default())
            }
            ReachTold::Tags(tags) => {
                if let (Some(hoard), Some(tags)) = (&mut self.reaching.hoard, tags) {
                    hoard.tags = tags;
                    let list = self.saved_list(db)?;
                    return Ok(list.map(Answer::say).unwrap_or_default());
                }
                Ok(Answer::default())
            }
            ReachTold::TagsStale if self.reaching.hoard.is_some() => Ok(ReachWork::Tags.into()),
            ReachTold::TagsStale => Ok(Answer::default()),
            ReachTold::Invite {
                number,
                what,
                peers,
            } => {
                self.meet_all(peers);
                Ok(self.answered_invite(number, what))
            }
            ReachTold::Bot {
                number,
                bot,
                peers,
                sure,
            } => {
                self.meet_all(peers);
                let inline = self.reaching.inline.as_ref();
                let Some(inline) = inline.filter(|inline| inline.number == number) else {
                    return Ok(Answer::default());
                };
                if !sure {
                    let failed = self.inline_told(InlineStep::Failed, Vec::new());
                    return Ok(failed);
                }
                let name = inline.name.to_lowercase();
                if self.reaching.callers.len() >= CALLERS_MAX {
                    self.reaching.callers.clear();
                }
                self.reaching.callers.insert(name, bot);
                self.question(db)
            }
            ReachTold::Results(number, results) => self.found_inline(db, number, results, now),
            ReachTold::People { number, who, peers } => {
                self.meet_all(peers);
                let mut hints = Vec::with_capacity(who.len());
                for (chat, title, name) in who {
                    let photo = db.photo(chat)?;
                    hints.push(Hint {
                        chat,
                        title,
                        name,
                        photo,
                    });
                }
                let list = HintList { number, hints };
                Ok(Answer::say(told(ReachNews::Hints(list))))
            }
            ReachTold::Bots { bots, peers } => {
                self.meet_all(peers);
                let hint = self.reaching.hint.take();
                let answer = match hint {
                    Some((number, text)) => {
                        let hints = bot_hints(db, &bots, &text)?;
                        Answer::say(told(ReachNews::Hints(HintList { number, hints })))
                    }
                    None => Answer::default(),
                };
                // Порожньо буває й від збою: наступного разу спитаємо знову.
                self.reaching.bots = Some(bots).filter(|bots| !bots.is_empty());
                Ok(answer)
            }
        }
    }

    fn outcome(
        &mut self,
        db: &Chats<'_>,
        at: Button,
        outcome: Outcome,
    ) -> Result<Answer, StoreError> {
        let here = self.open.as_ref().map(|open| open.room.chat) == Some(at.chat);
        let asked = self.reaching.asked.take_if(|asked| asked.at == at);
        let place = (at.chat, i64::from(at.id));
        let step = match outcome {
            Outcome::Done => PressStep::Done,
            Outcome::Says(text, true) => PressStep::Alert(text),
            Outcome::Says(text, false) => PressStep::Toast(text),
            // Людина вже в іншому чаті: відкрити зараз щось тут було б несподіванкою.
            Outcome::Url(..) | Outcome::Plain if !here => PressStep::Done,
            // Людина вже натиснула іншу кнопку: питання про цю їй ні до чого.
            Outcome::Url(_, true) | Outcome::Login { .. } if asked.is_none() => PressStep::Done,
            Outcome::Url(url, true) => {
                if let Some(asked) = asked.as_ref().filter(|asked| asked.sure) {
                    if !is_on(&asked.site, &url) {
                        // Погоджувались на інший сайт.
                        return self.ask_named(db, at, url);
                    }
                    let mut answer = self.go(&url, 0, Consent::Plain);
                    answer.tell.push(said(at, PressStep::Done));
                    return Ok(answer);
                }
                // Сайт уже готовий пустити, але про це людину ще не питали.
                let Some(domain) = links::host(&url) else {
                    return Ok(Answer::say(said(at, PressStep::Failed)));
                };
                let bot = self.key(db, place, at.key)?.map_or(0, |found| found.bot);
                self.reaching.asked = asked.map(|asked| Asked {
                    site: domain.clone(),
                    url: Some(url),
                    ..asked
                });
                PressStep::AskLogin {
                    bot: self.named(db, bot)?.1,
                    domain,
                    write: false,
                    phone: false,
                }
            }
            Outcome::Url(url, false) => return self.ask_named(db, at, url),
            Outcome::Login {
                bot,
                domain,
                write,
                phone,
            } => {
                self.reaching.asked = asked.map(|asked| Asked {
                    site: domain.clone(),
                    ..asked
                });
                PressStep::AskLogin {
                    bot,
                    domain,
                    write,
                    phone,
                }
            }
            Outcome::Plain => {
                let found = self.key(db, place, at.key)?;
                let Some(Act::Login { url, .. }) = found.map(|found| found.key.act) else {
                    return Ok(Answer::say(said(at, PressStep::Failed)));
                };
                return self.ask_named(db, at, url);
            }
            Outcome::Later => PressStep::Later(KeyKind::Login),
            Outcome::Failed => PressStep::Failed,
        };
        Ok(Answer::say(said(at, step)))
    }

    /// Сервер назвав, де коментарі. Групи, де вони, людина може й не мати в списку.
    fn threaded(
        &mut self,
        db: &mut Chats<'_>,
        thread: Thread,
        peers: Vec<Peer>,
        now: i32,
    ) -> Result<Answer, StoreError> {
        let waits = self.reaching.thread.take_if(|post| *post == thread.post);
        if waits.is_none() {
            return Ok(Answer::default());
        }
        let room = thread.room;
        self.meet_all(peers);
        let mut answer = Answer::default();
        if let Some(touched) = self.meet(db, room.chat, thread.post.0)? {
            join(&mut answer, self.show(db, touched, now)?);
        }
        if db.header(room.chat)?.is_none() {
            answer.tell.push(no_way());
            return Ok(answer);
        }
        let pages = thread.messages.into_iter().map(|message| Change::Page {
            room: room.chat.into(),
            lo: message.id,
            next: message.id.saturating_add(1),
            messages: vec![message],
        });
        let pages: Vec<Change> = pages.collect();
        let touched = db.apply(LAYER, &pages)?;
        join(&mut answer, self.show(db, touched, now)?);
        let name = db.title(thread.post.0)?;
        let counts = (thread.top, thread.seen, thread.unread);
        let touched = db.open_thread(room, &name, counts)?;
        self.reaching.post = Some((room, thread.post));
        join(&mut answer, self.show(db, touched, now)?);
        answer.tell.push(chat_link(room.chat, room.topic));
        Ok(answer)
    }

    /// Коментарі прочитано — і під дописом вони вже не нові. З іншого пристрою про це каже сервер, а
    /// про прочитане тут не скаже ніхто (`AUDIT.md` U226).
    pub(super) fn read_comments(
        &mut self,
        db: &mut Chats<'_>,
        room: Room,
        seen: i32,
        now: i32,
    ) -> Result<Answer, StoreError> {
        let Some((_, (chat, id))) = self.reaching.post.filter(|(kept, _)| *kept == room) else {
            return Ok(Answer::default());
        };
        let read = Change::Talked {
            chat,
            id,
            count: None,
            top: 0,
            seen,
        };
        let touched = db.apply(LAYER, &[read])?;
        self.show(db, touched, now)
    }

    fn answered_invite(&mut self, number: u32, what: Invited) -> Answer {
        let mine = |invite: &mut Invitation| invite.info.number == number;
        let Some(mut invite) = self.reaching.invite.take_if(mine) else {
            return Answer::default();
        };
        invite.info.step = match what {
            Invited::Chat(chat) => return Answer::say(chat_link(chat, 0)),
            Invited::Ask(found) => {
                let flags = [
                    (found.scam, peer_flags::SCAM),
                    (found.fake, peer_flags::FAKE),
                    (found.verified, peer_flags::VERIFIED),
                ];
                let flags = flags.into_iter().filter(|(on, _)| *on);
                let step = if found.paid {
                    JoinStep::Paid
                } else {
                    JoinStep::Ask
                };
                invite.info = JoinInfo {
                    number,
                    step,
                    title: found.title,
                    about: found.about,
                    channel: found.channel,
                    members: found.members,
                    names: found.names,
                    request: found.request,
                    trust: extra::trust(flags.fold(0, |all, (_, flag)| all | flag)),
                };
                step
            }
            Invited::Requested => JoinStep::Requested,
            Invited::Expired => JoinStep::Expired,
            Invited::Full => JoinStep::Full,
            Invited::Later => JoinStep::Later,
            Invited::Failed => JoinStep::Failed,
        };
        let info = invite.info.clone();
        // Відповісти можна й після невдачі: ту саму кнопку натиснуть ще раз.
        self.reaching.invite = Some(invite);
        Answer::say(told(ReachNews::Invite(info)))
    }

    fn found_inline(
        &mut self,
        db: &mut Chats<'_>,
        number: u32,
        results: Option<Box<Results>>,
        now: i32,
    ) -> Result<Answer, StoreError> {
        let inline = self.reaching.inline.as_mut();
        let Some(inline) = inline.filter(|inline| inline.number == number) else {
            return Ok(Answer::default());
        };
        inline.loading = false;
        let Some(results) = results else {
            return Ok(self.inline_told(InlineStep::Failed, Vec::new()));
        };
        inline.next = results.next;
        let (mut items, mut docs) = (Vec::new(), Vec::new());
        for item in results.items {
            inline.found.push((results.query, item.id.clone()));
            let (item, doc) = inline_item(item);
            items.push(item);
            docs.extend(doc);
        }
        let button = results.button.map(|(text, param)| {
            inline.start = Some(param);
            text
        });
        // Спершу в базу: картинку просять за номером, а де вона, знає лише запис.
        let stock = Change::Stock(Box::new(Stock {
            docs,
            ..Stock::default()
        }));
        let touched = db.apply(LAYER, &[stock])?;
        let mut answer = self.show(db, touched, now)?;
        let mut list = self.inline_told(InlineStep::Ready, items);
        for told in &mut list.tell {
            if let ToUi::Reach(ReachNews::Inline(list)) = told {
                list.gallery = results.gallery;
                list.button = button.clone().unwrap_or_default();
            }
        }
        if let Some(inline) = &mut self.reaching.inline {
            inline.shown = true;
        }
        join(&mut answer, list);
        Ok(answer)
    }
}

/// Знайдене ботом, як його видно, і файл, який до нього йде.
fn inline_item(item: Item) -> (InlineItem, Option<Doc>) {
    let (doc, remote) = item.doc.unzip();
    let remote = remote.as_ref();
    let shown = InlineItem {
        title: item.title,
        about: item.about,
        doc: doc.as_ref().map_or(0, |doc| doc.id),
        kind: remote.map_or(MediaKind::Picture, |file| file.kind),
        width: remote.map_or(0, |file| file.sides.0),
        height: remote.map_or(0, |file| file.sides.1),
        seconds: remote.map_or(0, |file| file.seconds),
        tiny: item.tiny,
    };
    (shown, doc)
}

/// На яке повідомлення відповідає натиснуте: удвох із ботом і так ясно.
fn group_reply(db: &Chats<'_>, at: Button) -> Result<i32, StoreError> {
    let header = db.header(at.chat)?;
    let group = header.is_some_and(|header| kind(&header) == ChatKind::Group);
    Ok(if group { at.id } else { 0 })
}

fn bot_hints(db: &Chats<'_>, bots: &[Caller], text: &str) -> Result<Vec<Hint>, StoreError> {
    let begins = text.to_lowercase();
    let fits = |bot: &&Caller| {
        !bot.name.is_empty()
            && (bot.name.to_lowercase().starts_with(&begins)
                || bot.title.to_lowercase().starts_with(&begins))
    };
    let mut hints = Vec::new();
    for bot in bots.iter().filter(fits).take(HINTS_MAX) {
        hints.push(Hint {
            chat: bot.id,
            title: bot.title.clone(),
            name: bot.name.clone(),
            photo: db.photo(bot.id)?,
        });
    }
    Ok(hints)
}

/// Місце чи контакт. Телефон — свій або того, чий номер нам і так відомий.
fn say(
    db: &Chats<'_>,
    asker: Asker,
    room: Room,
    reply: ReplyTo,
    what: Said,
    stamp: Stamp,
) -> Result<Answer, StoreError> {
    let refuse = |why| Ok(Answer::refuse(room.chat, why));
    let to = match duty::writes(db, room)? {
        Ok(room) => room,
        Err(why) => return refuse(why),
    };
    let what = match what {
        Said::Place(lat, long) if is_on_earth(lat, long) => Goods::Place(lat, long),
        Said::Place(..) => return refuse(ChatRefusal::Failed),
        Said::Contact(user) => {
            let raw = if user == 0 {
                db.raw_own(ChatKind::Saved.code())?
            } else {
                db.raw_peer(user)?
            };
            let card = raw.and_then(|(layer, tl)| net::phone_card(layer, &tl));
            let Some((phone, first, last)) = card else {
                return refuse(ChatRefusal::Forbidden);
            };
            Goods::Person { phone, first, last }
        }
    };
    let answered = match answering(db, room.chat, reply)? {
        Ok(to) => to,
        Err(why) => return refuse(why),
    };
    Ok(ReachWork::Say(Box::new(Saying {
        asker,
        room: to,
        reply: answered.reply,
        quote: answered.quote,
        random: stamp.random,
        what,
    }))
    .into())
}
