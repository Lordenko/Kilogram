//! Реакції, голоси, відкладене, реклама, картка чату, бізнес-боти й посилання очима UI. Частина
//! [`Book`].
//!
//! Нічого з цього в базі немає, крім самих реакцій, опитувань і захисту чату: реклама каже, що
//! людина читає, а відкладене — що вона пише, і після блокування від них не лишається й сліду.
//!
//! UI називає рекламу, відповіді й посилання лише номером: чим їх називає сервер і яка в них
//! адреса, він не знає (інваріант 17).

use std::collections::{HashMap, HashSet};

use kg_ipc::{
    AboutAsk, AdAct, AdInfo, AdList, AdPlace, AdReport, AdStep, BotBar, BotInfo, BotList, CardInfo,
    ChatKind, ChatRefusal, Content, DutyAsk, DutyNews, FactsInfo, FoundBot, Guard, LaterAsk,
    LaterList, LinkAsk, LinkInfo, LinkStep, MarkKind, MenuKind, Named, POLL_TEXT_MAX, PollAsk,
    Posted, ReactAct, Reacting, ReactionChoice, ReplyTo, ToUi, Trust, WHEN_ONLINE, unpack,
};
use kg_store::StoreError;
use kg_store::chats::{
    Chats, Header, Mark, Message, Poll, Room, Shown, Touched, peer_flags, poll_flags,
};

use super::acts::answering;
use super::links::{self, Target};
use super::{Answer, Book, Stamp, TEXT_MAX, View, clean, extra, fits, kind, talk};
use crate::net::reach::Command;
use crate::net::{
    self, ActWork, Ad, Allowed, Ballot, Connected, Connection, DutyTold, DutyWork, Full, Helper,
    Postponed, ReachWork, Work, channel_number, line, one_line,
};
use crate::secret::is_secret;

/// Скільки відповідь про рекламу дійсна (`api/sponsored-messages`).
const ADS_FRESH: i32 = 5 * 60;
/// Повних відомостей про чати в пам'яті.
const FULLS_MAX: usize = 50;
/// Скільки різних реакцій людина ставить на одне повідомлення: звичайна й преміальна. Стільки
/// каже сервер у `reactions_user_max_default` і `reactions_user_max_premium`.
const MINE_MAX: (usize, usize) = (1, 3);
/// Скільки різних реакцій буває під повідомленням: `reactions_uniq_max`.
const UNIQUE_MAX: usize = 11;
/// Про реакції скількох повідомлень перепитувати за раз.
const REFRESHED: u32 = 100;
/// Символів у питанні, у відповіді й у поясненні вікторини (`api/poll`).
const QUESTION_MAX: usize = 255;
const ANSWER_MAX: usize = 100;
const SOLUTION_MAX: usize = 200;

/// Чого хоче UI.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Errand {
    Choice {
        chat: i64,
        id: i64,
    },
    React {
        chat: i64,
        id: i64,
        on: bool,
        mark: Mark,
    },
    /// Порожньо — забрати голос.
    Vote {
        chat: i64,
        id: i64,
        answers: Vec<u8>,
    },
    ClosePoll {
        chat: i64,
        id: i64,
    },
    NewPoll(Box<Ballot>),
    Later(i64),
    SendLater(Box<Postponed>, ReplyTo),
    MoveLater {
        chat: i64,
        id: i32,
        date: i32,
    },
    SendNow {
        chat: i64,
        id: i32,
    },
    DropLater {
        chat: i64,
        id: i32,
    },
    Ad(u32, AdAct),
    Card(i64),
    Facts {
        chat: i64,
        id: i64,
    },
    Protect {
        chat: i64,
        on: bool,
    },
    Unprotect {
        chat: i64,
        id: i64,
        yes: bool,
    },
    Pause {
        chat: i64,
        on: bool,
    },
    Unmanage(i64),
    Manage {
        chat: i64,
        sure: bool,
    },
    Bots,
    FindBot(String),
    Connect(Box<Connection>),
    Disconnect(i64),
    Link {
        chat: i64,
        id: i64,
        at: u16,
        sure: bool,
    },
    Start(i64),
}

impl Errand {
    /// Кому сказати про відмову; 0 — чату тут немає.
    pub(super) fn chat(&self) -> i64 {
        match self {
            Self::Choice { chat, .. }
            | Self::React { chat, .. }
            | Self::Vote { chat, .. }
            | Self::ClosePoll { chat, .. }
            | Self::MoveLater { chat, .. }
            | Self::SendNow { chat, .. }
            | Self::DropLater { chat, .. }
            | Self::Facts { chat, .. }
            | Self::Protect { chat, .. }
            | Self::Unprotect { chat, .. }
            | Self::Pause { chat, .. }
            | Self::Link { chat, .. }
            | Self::Later(chat)
            | Self::Card(chat)
            | Self::Unmanage(chat)
            | Self::Manage { chat, .. }
            | Self::Disconnect(chat)
            | Self::Start(chat) => *chat,
            Self::NewPoll(new) => new.chat,
            Self::SendLater(new, _) => new.chat,
            Self::Connect(how) => how.bot,
            Self::Ad(..) | Self::Bots | Self::FindBot(_) => 0,
        }
    }

    /// Під яким номером UI чекає, чи взяв це сервер.
    pub(super) fn posting(&self) -> Option<u32> {
        match self {
            Self::NewPoll(new) => Some(new.number),
            Self::SendLater(new, _) => Some(new.number),
            _ => None,
        }
    }

    /// Чи `old`, яке ще чекає, уже ні до чого.
    pub(crate) fn replaces(&self, old: &Self) -> bool {
        match (self, old) {
            (Self::Choice { .. }, Self::Choice { .. })
            | (Self::Later(_), Self::Later(_))
            | (Self::Card(_), Self::Card(_))
            | (Self::Facts { .. }, Self::Facts { .. })
            | (Self::FindBot(_), Self::FindBot(_))
            | (Self::Bots, Self::Bots)
            | (Self::Link { .. }, Self::Link { .. }) => true,
            (Self::Protect { chat, .. }, Self::Protect { chat: old, .. })
            | (Self::Pause { chat, .. }, Self::Pause { chat: old, .. }) => chat == old,
            _ => false,
        }
    }
}

impl From<DutyAsk<'_>> for Errand {
    fn from(ask: DutyAsk<'_>) -> Self {
        match ask {
            DutyAsk::React { chat, id, act } => match act {
                ReactAct::Choice => Self::Choice { chat, id },
                ReactAct::Set(on, what) => Self::React {
                    chat,
                    id,
                    on,
                    mark: match what {
                        Reacting::Emoji(emoji) => Mark::Emoji(emoji.to_owned()),
                        Reacting::Custom(id) => Mark::Custom(id),
                    },
                },
            },
            DutyAsk::Poll(ask) => match ask {
                PollAsk::Vote { chat, id, answers } => Self::Vote {
                    chat,
                    id,
                    answers: answers.to_vec(),
                },
                PollAsk::Close { chat, id } => Self::ClosePoll { chat, id },
                PollAsk::New(new) => {
                    // Задовге назве `new_poll`: обрізане мовчки було б не тим, що питали.
                    let whole = |text: &str| one_line(text, POLL_TEXT_MAX);
                    let mut lines = new.text.split('\n').map(whole);
                    Self::NewPoll(Box::new(Ballot {
                        number: new.number,
                        chat: new.chat,
                        topic: new.topic,
                        random: 0,
                        flags: new.flags,
                        correct: new.correct,
                        solution: new.solution.trim().to_owned(),
                        question: lines.next().unwrap_or_default(),
                        answers: lines.collect(),
                    }))
                }
            },
            DutyAsk::Later(ask) => match ask {
                LaterAsk::Watch(chat) => Self::Later(chat),
                LaterAsk::Send {
                    number,
                    chat,
                    topic,
                    reply,
                    date,
                    marks,
                    text,
                } => Self::SendLater(
                    Box::new(Postponed {
                        number,
                        chat,
                        topic,
                        reply: 0,
                        quote: None,
                        random: 0,
                        date,
                        text: text.to_owned(),
                        marks: marks.to_vec(),
                    }),
                    reply,
                ),
                LaterAsk::Move { chat, id, date } => Self::MoveLater { chat, id, date },
                LaterAsk::Now { chat, id } => Self::SendNow { chat, id },
                LaterAsk::Delete { chat, id } => Self::DropLater { chat, id },
            },
            DutyAsk::Ad { ad, act } => Self::Ad(ad, act),
            DutyAsk::About(ask) => about(ask),
            DutyAsk::Link(LinkAsk::Mark { chat, id, at, sure }) => {
                Self::Link { chat, id, at, sure }
            }
            DutyAsk::Link(LinkAsk::Start(chat)) => Self::Start(chat),
        }
    }
}

fn about(ask: AboutAsk<'_>) -> Errand {
    match ask {
        AboutAsk::Card(chat) => Errand::Card(chat),
        AboutAsk::Facts { chat, id } => Errand::Facts { chat, id },
        AboutAsk::Protect { chat, on } => Errand::Protect { chat, on },
        AboutAsk::Unprotect { chat, id, yes } => Errand::Unprotect { chat, id, yes },
        AboutAsk::Pause { chat, on } => Errand::Pause { chat, on },
        AboutAsk::Unmanage(chat) => Errand::Unmanage(chat),
        AboutAsk::Manage { chat, sure } => Errand::Manage { chat, sure },
        AboutAsk::Bots => Errand::Bots,
        AboutAsk::FindBot(name) => Errand::FindBot(line(name)),
        AboutAsk::Connect {
            bot,
            rights,
            who,
            chosen,
            chats,
        } => {
            let mut chosen_ones: Vec<i64> = chats.all().collect();
            let except = chosen_ones.split_off(usize::from(chosen).min(chosen_ones.len()));
            Errand::Connect(Box::new(Connection {
                bot,
                rights,
                who,
                chosen: chosen_ones,
                except,
            }))
        }
        AboutAsk::Disconnect(bot) => Errand::Disconnect(bot),
    }
}

/// Реклама одного чату.
struct Ads {
    /// Коли сервер її назвав, Unix.
    at: i32,
    between: u32,
    numbers: Vec<u32>,
}

/// Реклама, яку UI знає за номером.
struct Known {
    ad: Ad,
    seen: bool,
}

/// Посилання, на яке ще не відповів сервер.
struct Following {
    number: u32,
    ad: u32,
    url: String,
    topic: i32,
    post: i32,
    start: String,
}

/// Що з цього зараз показано.
#[derive(Default)]
pub(super) struct Duties {
    fulls: HashMap<i64, Full>,
    /// Чати, повних відомостей про які сервер не дав: більше їх не чекаємо.
    lost: HashSet<i64>,
    /// Чия картка чекає на них: про невдачу людина мусить почути.
    waits: Option<i64>,
    /// Чат, чию картку попросив UI, хоч сам чат і не відкритий.
    asked: Option<i64>,
    /// Що про картки вже сказано.
    told: HashMap<i64, CardInfo>,
    /// Чим узагалі можна реагувати; `true` — лише з Premium.
    marks: Option<Vec<(Mark, bool)>>,
    /// Кому показати вибір, коли сервер назве реакції.
    choice: Option<(i64, i64)>,
    /// Реакції, про які сервер ще не відповів. Наступна додається до них, а не до записаних
    /// (`AUDIT.md` C136).
    reacting: HashMap<(i64, i32), Vec<Mark>>,
    later: Option<(i64, Option<Vec<Message>>)>,
    bots: Option<Vec<Connected>>,
    ads: HashMap<i64, Ads>,
    known: HashMap<u32, Known>,
    /// Реклама останнього пошуку.
    found: Vec<u32>,
    numbered: u32,
    /// Варіанти скарги, як їх назвав сервер.
    options: Option<(u32, Vec<Vec<u8>>)>,
    following: Option<Following>,
    /// Адреса, про яку людину щойно спитали: її «так» — лише про цю (`AUDIT.md` S130).
    confirm: Option<String>,
    /// Мережа перепитує про реакції відкритого чату.
    watched: bool,
    /// Бот, якому посилання щось передає.
    start: Option<(i64, String)>,
}

impl Duties {
    fn number(&mut self) -> u32 {
        self.numbered = self.numbered.wrapping_add(1).max(1);
        self.numbered
    }

    fn know(&mut self, ads: Vec<Ad>) -> Vec<u32> {
        let mut numbers = Vec::with_capacity(ads.len());
        for ad in ads {
            let number = self.number();
            self.known.insert(number, Known { ad, seen: false });
            numbers.push(number);
        }
        numbers
    }

    /// Боти чату; `None` — ще не знаємо.
    pub(super) fn helpers(&self, chat: i64) -> Option<&[Helper]> {
        Some(&self.fulls.get(&chat)?.helpers)
    }

    /// Бот змінив команди чи меню; чат 0 — усюди, де він є.
    pub(super) fn helped(
        &mut self,
        chat: i64,
        bot: i64,
        menu: Option<MenuKind>,
        commands: Option<&[Command]>,
    ) {
        let fulls = self.fulls.iter_mut();
        let fulls = fulls.filter(|(known, _)| chat == 0 || **known == chat);
        for helper in fulls.flat_map(|(_, full)| &mut full.helpers) {
            if helper.bot != bot {
                continue;
            }
            if let Some(commands) = commands {
                helper.commands = commands.to_vec();
                // Меню «команди» — те саме, що самі команди: без них його немає.
                if helper.menu != MenuKind::App {
                    helper.menu = if commands.is_empty() {
                        MenuKind::None
                    } else {
                        MenuKind::Commands
                    };
                }
            }
            match menu {
                Some(MenuKind::Commands) if helper.commands.is_empty() => {
                    helper.menu = MenuKind::None;
                }
                Some(menu) => helper.menu = menu,
                None => {}
            }
        }
    }

    fn forget(&mut self, numbers: &[u32]) {
        for number in numbers {
            self.known.remove(number);
        }
    }
}

/// Чому адресу можна відкрити.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Consent {
    /// Її й так видно, або веде вона до самого Telegram.
    Plain,
    /// UI каже, що людина бачила її в питанні. Чи саме її — звіримо.
    Seen,
    /// Спершу спитати.
    None,
}

impl Consent {
    pub(super) const fn of(plain: bool, sure: bool) -> Self {
        match (plain, sure) {
            (true, _) => Self::Plain,
            (false, true) => Self::Seen,
            (false, false) => Self::None,
        }
    }
}

const fn told(news: DutyNews) -> ToUi {
    ToUi::Duty(news)
}

fn duty(work: DutyWork) -> Work {
    Work::Duty(work)
}

pub(super) fn link(step: LinkStep, ad: u32, url: &str) -> LinkInfo {
    LinkInfo {
        step,
        ad,
        url: url.to_owned(),
        chat: 0,
        topic: 0,
        at: 0,
    }
}

/// Частина тексту за місцем в одиницях UTF-16.
fn piece(text: &str, start: u16, len: u16) -> String {
    let units = text.encode_utf16().skip(start.into()).take(len.into());
    char::decode_utf16(units).filter_map(Result::ok).collect()
}

/// Чи стоїть адреса на видноті в тексті повідомлення: тоді людина її вже бачила.
pub(super) fn is_in_text(shown: &Shown, url: &str) -> bool {
    let marks = unpack(&shown.text, &shown.marks).unwrap_or_default();
    let mut seen = marks.iter().filter(|mark| mark.kind == MarkKind::Url);
    links::is_plain(url)
        && seen.any(|mark| {
            let text = piece(&shown.text, mark.start, mark.len);
            links::target(&text) == links::target(url)
        })
}

/// Чи буває в чаті реклама: у каналах і в ботів.
fn has_ads(header: &Header) -> bool {
    matches!(kind(header), ChatKind::Channel | ChatKind::Bot)
}

fn later_shown(db: &Chats<'_>, m: &Message) -> Result<Shown, StoreError> {
    Ok(Shown {
        id: m.id.into(),
        topic: m.topic,
        date: m.date,
        sender: m.sender,
        author: db.title(m.sender)?,
        face: db.photo(m.sender)?,
        out: m.out,
        content: m.content,
        text: m.text.clone(),
        marks: m.marks.clone(),
        detail: m.detail.clone(),
        replacing: false,
        origin: m.origin.clone(),
        reply: None,
        edited: false,
        flags: m.flags,
        failed: false,
        file: None,
        album: m.album,
        extra: m.extra.clone(),
    })
}

impl Book {
    pub(super) fn errand(
        &mut self,
        db: &mut Chats<'_>,
        errand: Errand,
        stamp: Stamp,
    ) -> Result<Answer, StoreError> {
        let posting = errand.posting();
        let answer = self.perform(db, errand, stamp)?;
        // Пішло до мережі — скаже вона.
        let kept = answer.works.is_empty();
        Ok(answer.about_post(posting.filter(|_| kept)))
    }

    fn perform(
        &mut self,
        db: &mut Chats<'_>,
        errand: Errand,
        stamp: Stamp,
    ) -> Result<Answer, StoreError> {
        match errand {
            Errand::Choice { chat, id } => self.choose(db, chat, id, stamp.now),
            Errand::React { chat, id, on, mark } => self.react(db, (chat, id), on, mark, stamp.now),
            Errand::Vote { chat, id, answers } => vote(db, chat, id, &answers, stamp.now),
            Errand::ClosePoll { chat, id } => close_poll(db, chat, id, stamp.now),
            Errand::NewPoll(new) => new_poll(db, *new, stamp),
            Errand::Later(chat) => self.watch_later(db, chat, stamp.now),
            Errand::SendLater(new, reply) => send_later(db, *new, reply, stamp),
            Errand::MoveLater { chat, id, date } => {
                if date <= stamp.now {
                    return Ok(Answer::refuse(chat, ChatRefusal::Failed));
                }
                self.about_later(chat, id, DutyWork::MoveLater { chat, id, date })
            }
            Errand::SendNow { chat, id } => {
                self.about_later(chat, id, DutyWork::SendNow { chat, id })
            }
            // Файл, якого сервер іще не має.
            Errand::DropLater { chat, id } if id < 0 => {
                self.delete(db, chat, &[id.into()], false, stamp.now)
            }
            Errand::DropLater { chat, id } => {
                self.about_later(chat, id, DutyWork::DropLater { chat, id })
            }
            Errand::Ad(ad, act) => Ok(self.ad(ad, act)),
            Errand::Card(chat) => {
                if db.header(chat)?.is_none() || is_secret(chat) {
                    return Ok(Answer::refuse(chat, ChatRefusal::Gone));
                }
                self.duties.asked = Some(chat);
                self.duties.waits = Some(chat);
                self.duties.told.remove(&chat);
                self.look_up(db, chat)
            }
            Errand::Facts { chat, id } => facts(db, chat, id),
            Errand::Protect { chat, on } => {
                let may = self.card(db, chat)?.is_some_and(|card| card.can_guard);
                Ok(Answer::may(chat, may, || DutyWork::Protect {
                    chat,
                    on,
                    request: None,
                }))
            }
            Errand::Unprotect { chat, id, yes } => {
                let asked = |m: &Shown| {
                    m.content == Content::GuardAsked.code() && !m.out && m.detail != "1"
                };
                let request = i32::try_from(id).ok();
                let may = db.message(chat, id)?.as_ref().is_some_and(asked) && request.is_some();
                Ok(Answer::may(chat, may, || DutyWork::Protect {
                    chat,
                    on: !yes,
                    request,
                }))
            }
            Errand::Pause { chat, on } => {
                let managed = self.manages(chat);
                Ok(Answer::may(chat, managed, || DutyWork::Pause { chat, on }))
            }
            Errand::Unmanage(chat) => {
                let managed = self.manages(chat);
                Ok(Answer::may(chat, managed, || DutyWork::Unmanage(chat)))
            }
            Errand::Manage { chat, sure } => {
                let full = self.duties.fulls.get(&chat);
                let url = full.and_then(|full| Some(full.manager.as_ref()?.url.clone()));
                match url {
                    Some(url) => {
                        let consent = Consent::of(links::is_own(&url), sure);
                        self.follow(db, &url, 0, consent)
                    }
                    None => Ok(Answer::refuse(chat, ChatRefusal::Gone)),
                }
            }
            Errand::Bots => {
                let mut answer = Answer::default();
                answer.tell.push(self.bot_list(db, true, None)?);
                answer.works.push(duty(DutyWork::Bots));
                Ok(answer)
            }
            Errand::FindBot(name) => {
                let name = name.trim().trim_start_matches('@').to_owned();
                let mut answer = Answer::default();
                if name.is_empty() {
                    let found = Some((0, false));
                    answer.tell.push(self.bot_list(db, false, found)?);
                } else {
                    answer.works.push(duty(DutyWork::FindBot(name)));
                }
                Ok(answer)
            }
            Errand::Connect(how) => self.connect(db, *how),
            Errand::Disconnect(bot) => {
                let connected = |bots: &Vec<Connected>| bots.iter().any(|one| one.how.bot == bot);
                let known = self.duties.bots.as_ref().is_some_and(connected);
                Ok(Answer::may(bot, known, || DutyWork::Disconnect(bot)))
            }
            Errand::Link { chat, id, at, sure } => self.click(db, (chat, id), at, sure),
            Errand::Start(chat) => {
                let start = self.duties.start.take_if(|(bot, _)| *bot == chat);
                let Some((bot, param)) = start else {
                    return Ok(Answer::refuse(chat, ChatRefusal::Gone));
                };
                let random = stamp.random;
                let mut answer = Answer::default();
                let work = DutyWork::StartBot { bot, param, random };
                answer.works.push(duty(work));
                Ok(answer)
            }
        }
    }

    fn manages(&self, chat: i64) -> bool {
        let full = self.duties.fulls.get(&chat);
        full.is_some_and(|full| full.manager.is_some())
    }

    /// Що сказати й спитати про щойно відкритий чат.
    pub(super) fn opened_duty(
        &mut self,
        db: &Chats<'_>,
        header: &Header,
        now: i32,
    ) -> Result<Answer, StoreError> {
        let chat = header.chat;
        self.duties.later = None;
        if is_secret(chat) {
            return Ok(self.closed_duty());
        }
        self.duties.watched = true;
        let mut answer = self.look_up(db, chat)?;
        answer.works.push(duty(DutyWork::Watch(Some(chat))));
        if has_ads(header) {
            let fresh = |ads: &&Ads| now.saturating_sub(ads.at) < ADS_FRESH && now >= ads.at;
            if self.duties.ads.get(&chat).filter(fresh).is_some() {
                answer.tell.extend(self.ad_list(db, chat)?);
            } else {
                answer.works.push(duty(DutyWork::Ads(chat)));
            }
        }
        Ok(answer)
    }

    pub(super) fn closed_duty(&mut self) -> Answer {
        self.duties.later = None;
        if std::mem::take(&mut self.duties.watched) {
            Answer::from(DutyWork::Watch(None))
        } else {
            Answer::default()
        }
    }

    /// Картка, яка вже є, і запит про свіжу.
    fn look_up(&mut self, db: &Chats<'_>, chat: i64) -> Result<Answer, StoreError> {
        let mut answer = Answer::from(DutyWork::Full(chat));
        self.duties.told.remove(&chat);
        self.duties.lost.remove(&chat);
        answer.tell.extend(self.tell_card(db, chat)?);
        Ok(answer)
    }

    /// Картка, якщо про неї ще не сказано саме це.
    fn tell_card(&mut self, db: &Chats<'_>, chat: i64) -> Result<Option<ToUi>, StoreError> {
        let Some(card) = self.card(db, chat)? else {
            return Ok(None);
        };
        if self.duties.told.get(&chat) == Some(&card) {
            return Ok(None);
        }
        if self.duties.told.len() >= FULLS_MAX {
            self.duties.told.clear();
        }
        self.duties.told.insert(chat, card.clone());
        Ok(Some(told(DutyNews::Card(Box::new(card)))))
    }

    fn card(&self, db: &Chats<'_>, chat: i64) -> Result<Option<CardInfo>, StoreError> {
        let Some(header) = db.header(chat)? else {
            return Ok(None);
        };
        let known = db.raw_peer(chat)?;
        let known = known.and_then(|(layer, tl)| net::acquaint(layer, &tl));
        let known = known.unwrap_or_default();
        let full = self.duties.fulls.get(&chat);
        let kind = kind(&header);
        let guard = match (kind, full.map(|full| full.guards)) {
            _ if header.flags & peer_flags::PROTECTED == 0 => Guard::Off,
            (ChatKind::Person, Some((true, _))) => Guard::Mine,
            // Хто саме, ще не сказано: своїм чужий захист не називаємо.
            (ChatKind::Person | ChatKind::Bot, _) => Guard::Theirs,
            _ => Guard::Chat,
        };
        let can_guard = match kind {
            // Зняти свій захист чи попросити зняти чужий можна й без Premium.
            ChatKind::Person => {
                !known.support && full.is_some() && (guard != Guard::Off || is_premium(db)?)
            }
            ChatKind::Group | ChatKind::Channel => header.flags & peer_flags::OWNER != 0,
            _ => false,
        };
        let bot = match full.and_then(|full| full.manager.as_ref()) {
            Some(manager) => Some(BotBar {
                bot: manager.bot,
                name: db.title(manager.bot)?,
                can_reply: manager.can_reply,
                paused: manager.paused,
            }),
            None => None,
        };
        let dc = full.map_or(0, |full| full.dc);
        let dc = if known.dc == 0 { dc } else { known.dc };
        Ok(Some(CardInfo {
            chat,
            kind,
            loading: full.is_none() && !self.duties.lost.contains(&chat),
            name: known.name,
            about: full.map_or_else(String::new, |full| full.about.clone()),
            members: full
                .map(|full| full.members)
                .filter(|members| *members > 0)
                .unwrap_or(known.members),
            dc: u8::try_from(dc).unwrap_or(0),
            trust: extra::trust(header.flags),
            risk: full.is_some_and(|full| full.risk),
            guard,
            can_guard,
            // Файл, який ще не дійшов, сервер відкладеним не назве, а побачити його більше ніде.
            later: full.is_some_and(|full| full.later) || !db.outbox_later(chat)?.is_empty(),
            bot,
        }))
    }

    /// Показує, що змінилось у картках.
    pub(super) fn show_duty(
        &mut self,
        db: &Chats<'_>,
        touched: &Touched,
        now: i32,
    ) -> Result<Vec<ToUi>, StoreError> {
        let mut tell = Vec::new();
        for chat in &touched.later {
            let mut any = !db.outbox_later(*chat)?.is_empty();
            if let Some((shown, list)) = &self.duties.later
                && shown == chat
            {
                any |= list.as_ref().is_some_and(|list| !list.is_empty());
                tell.extend(self.later_list(db, now)?);
                self.has_later(*chat, any);
            } else if any {
                self.has_later(*chat, true);
            }
            tell.extend(self.retell(db, *chat)?);
        }
        let open = self.open.as_ref().map(|open| open.room.chat);
        for chat in [open, self.duties.asked.filter(|asked| Some(*asked) != open)] {
            if let Some(chat) = chat
                && touched.headers.contains(&chat)
                && !is_secret(chat)
            {
                tell.extend(self.tell_card(db, chat)?);
            }
        }
        Ok(tell)
    }

    fn choose(
        &mut self,
        db: &Chats<'_>,
        chat: i64,
        id: i64,
        now: i32,
    ) -> Result<Answer, StoreError> {
        let full = self.duties.fulls.contains_key(&chat);
        if self.duties.marks.is_some() && (full || !is_there(db, chat, id)?) {
            let mut answer = Answer::default();
            answer.tell.push(self.choice(db, chat, id, now)?);
            return Ok(answer);
        }
        self.duties.choice = Some((chat, id));
        let mut answer = Answer::default();
        if self.duties.marks.is_none() {
            answer.works.push(duty(DutyWork::Marks));
        }
        if !full {
            answer.works.push(duty(DutyWork::Full(chat)));
        }
        Ok(answer)
    }

    /// Вибір, на який чекав UI, якщо тепер уже все відомо.
    fn chosen(&mut self, db: &Chats<'_>, now: i32) -> Result<Option<ToUi>, StoreError> {
        let ready = |(chat, _): &mut (i64, i64)| {
            self.duties.marks.is_some() && self.duties.fulls.contains_key(chat)
        };
        let Some((chat, id)) = self.duties.choice.take_if(ready) else {
            return Ok(None);
        };
        self.choice(db, chat, id, now).map(Some)
    }

    fn choice(&self, db: &Chats<'_>, chat: i64, id: i64, now: i32) -> Result<ToUi, StoreError> {
        let (limit, marks) = self.allowed(db, chat, id, now)?;
        Ok(told(DutyNews::Choice(ReactionChoice {
            chat,
            id,
            limit: u16::try_from(limit).unwrap_or(u16::MAX),
            marks: marks.iter().map(extra::mark).collect(),
        })))
    }

    /// Скільки реакцій можна поставити на повідомлення і які саме.
    fn allowed(
        &self,
        db: &Chats<'_>,
        chat: i64,
        id: i64,
        now: i32,
    ) -> Result<(usize, Vec<Mark>), StoreError> {
        let premium = is_premium(db)?;
        let limit = if premium { MINE_MAX.1 } else { MINE_MAX.0 };
        let nothing = Ok((limit, Vec::new()));
        let Some((_, shown)) = there(db, chat, id, now)? else {
            return nothing;
        };
        let Some(full) = self.duties.fulls.get(&chat) else {
            return nothing;
        };
        // Без Premium преміальних сервер не візьме.
        let usual = self.duties.marks.iter().flatten();
        let usual = usual.filter(|(_, paid)| premium || !paid);
        let usual = usual.map(|(mark, _)| mark.clone()).collect();
        let marks = match &full.allowed {
            Allowed::None => return nothing,
            Allowed::All(_) => usual,
            Allowed::Some(some) => some.clone(),
        };
        // Нової вже не додати, а до наявної приєднатись можна.
        let unique = match full.unique {
            0 => UNIQUE_MAX,
            unique => unique.into(),
        };
        let there: Vec<&Mark> = shown.extra.reactions.iter().map(|one| &one.mark).collect();
        if there.len() >= unique {
            let marks = marks.into_iter().filter(|mark| there.contains(&mark));
            return Ok((limit, marks.collect()));
        }
        Ok((limit, marks))
    }

    /// Нова — в кінець: сервер чекає їх у тому порядку, у якому їх ставили.
    fn react(
        &mut self,
        db: &Chats<'_>,
        (chat, id): (i64, i64),
        on: bool,
        mark: Mark,
        now: i32,
    ) -> Result<Answer, StoreError> {
        let refuse = |why| Ok(Answer::refuse(chat, why));
        let Some((id, shown)) = there(db, chat, id, now)? else {
            return refuse(ChatRefusal::Gone);
        };
        let mut mine = match self.duties.reacting.get(&(chat, id)) {
            Some(asked) => asked.clone(),
            None => own_reactions(&shown),
        };
        if mine.contains(&mark) == on {
            return Ok(Answer::default());
        }
        if on {
            let known = shown.extra.reactions.iter().any(|one| one.mark == mark);
            let (limit, allowed) = self.allowed(db, chat, id.into(), now)?;
            // Чужу реакцію повторити можна, хоч би список дозволених ще не прийшов.
            if !known && !allowed.contains(&mark) {
                return refuse(ChatRefusal::Forbidden);
            }
            mine.push(mark);
            let extra = mine.len().saturating_sub(limit);
            mine.drain(..extra);
        } else {
            mine.retain(|own| *own != mark);
        }
        self.duties.reacting.insert((chat, id), mine.clone());
        let marks = mine;
        Ok(Answer::from(DutyWork::React { chat, id, marks }))
    }

    fn watch_later(&mut self, db: &Chats<'_>, chat: i64, now: i32) -> Result<Answer, StoreError> {
        self.duties.later = None;
        if chat == 0 {
            return Ok(Answer::default());
        }
        if is_secret(chat) || db.header(chat)?.is_none() {
            return Ok(Answer::refuse(chat, ChatRefusal::Gone));
        }
        self.duties.later = Some((chat, None));
        let mut answer = Answer::from(DutyWork::Later(chat));
        answer.tell.extend(self.later_list(db, now)?);
        Ok(answer)
    }

    fn later_list(&self, db: &Chats<'_>, now: i32) -> Result<Option<ToUi>, StoreError> {
        let Some((chat, messages)) = &self.duties.later else {
            return Ok(None);
        };
        let Some(header) = db.header(*chat)? else {
            return Ok(None);
        };
        let (view, mut size) = (View::new(&header, now), 0);
        // Файли, яких сервер іще не має, — першими: з ними, може, треба щось робити.
        let mut all = db.outbox_later(*chat)?;
        for m in messages.iter().flatten() {
            all.push(later_shown(db, m)?);
        }
        let mut shown = Vec::new();
        for m in &all {
            let message = kg_ipc::Message {
                // Чого відкладене ще не вміє: воно живе у своєму списку, а не в історії.
                can_edit: false,
                can_forward: false,
                can_pin: false,
                ..view.message(m)
            };
            if !fits(message.wire_len(), &mut size, super::FRAME) {
                break;
            }
            shown.push(message);
        }
        Ok(Some(told(DutyNews::Later(LaterList {
            chat: *chat,
            loading: messages.is_none(),
            messages: shown,
        }))))
    }

    /// Відкладене міняємо лише те, яке показали.
    fn about_later(&self, chat: i64, id: i32, work: DutyWork) -> Result<Answer, StoreError> {
        let later = self
            .duties
            .later
            .as_ref()
            .filter(|(shown, _)| *shown == chat);
        let mut messages = later
            .iter()
            .flat_map(|(_, messages)| messages.iter().flatten());
        let known = messages.any(|m| m.id == id);
        Ok(if known {
            Answer::from(work)
        } else {
            Answer::refuse(chat, ChatRefusal::Gone)
        })
    }

    fn ad_info(&self, db: &Chats<'_>, number: u32) -> Result<Option<AdInfo>, StoreError> {
        let Some(Known { ad, .. }) = self.duties.known.get(&number) else {
            return Ok(None);
        };
        let title = if ad.chat == 0 {
            ad.title.clone()
        } else {
            self.named(db, ad.chat)?.1
        };
        Ok(Some(AdInfo {
            ad: number,
            recommended: ad.recommended,
            can_report: ad.can_report,
            title,
            text: ad.text.clone(),
            marks: unpack(&ad.text, &ad.marks).unwrap_or_default(),
            button: ad.button.clone(),
            sponsor: ad.sponsor.clone(),
            more: ad.more.clone(),
            color: ad.color,
            chat: ad.chat,
            trust: match ad.chat {
                0 => Trust::None,
                chat => self.trusted(db, chat)?,
            },
        }))
    }

    fn ad_infos(&self, db: &Chats<'_>, numbers: &[u32]) -> Result<Vec<AdInfo>, StoreError> {
        let (mut infos, mut size) = (Vec::with_capacity(numbers.len()), 0);
        for number in numbers {
            let Some(info) = self.ad_info(db, *number)? else {
                continue;
            };
            if !fits(info.wire_len(), &mut size, super::FRAME) {
                break;
            }
            infos.push(info);
        }
        Ok(infos)
    }

    fn ad_list(&self, db: &Chats<'_>, chat: i64) -> Result<Option<ToUi>, StoreError> {
        let Some(ads) = self.duties.ads.get(&chat) else {
            return Ok(None);
        };
        let bot = db
            .header(chat)?
            .is_some_and(|header| kind(&header) == ChatKind::Bot);
        Ok(Some(told(DutyNews::Ads(AdList {
            chat,
            place: if bot { AdPlace::Bar } else { AdPlace::Post },
            between: ads.between,
            ads: self.ad_infos(db, &ads.numbers)?,
        }))))
    }

    fn ad(&mut self, number: u32, act: AdAct) -> Answer {
        let mut answer = Answer::default();
        let gone = |step| {
            let report = AdReport {
                ad: number,
                step,
                title: String::new(),
                options: Vec::new(),
            };
            told(DutyNews::Report(report))
        };
        let Some(known) = self.duties.known.get_mut(&number) else {
            if matches!(act, AdAct::Report(_)) {
                answer.tell.push(gone(AdStep::Expired));
            }
            return answer;
        };
        let random = known.ad.random.clone();
        match act {
            AdAct::Seen => {
                // Показ — один, хоч скільки разів людина прогорне повз.
                if !std::mem::replace(&mut known.seen, true) {
                    answer.works.push(duty(DutyWork::AdSeen(random)));
                }
            }
            AdAct::Click { media, full } => {
                answer.works.push(duty(DutyWork::AdClick {
                    random,
                    media,
                    full,
                }));
                let (chat, url) = (known.ad.chat, known.ad.url.clone());
                if chat == 0 {
                    let consent = Consent::of(links::is_own(&url), false);
                    join(&mut answer, self.go(&url, number, consent));
                } else {
                    let step = LinkStep::Chat;
                    let there = LinkInfo {
                        chat,
                        ..link(step, number, "")
                    };
                    answer.tell.push(told(DutyNews::Link(there)));
                }
            }
            AdAct::Go => {
                let url = known.ad.url.clone();
                return self.go(&url, number, Consent::Seen);
            }
            AdAct::Report(option) => {
                if !known.ad.can_report {
                    answer.tell.push(gone(AdStep::Failed));
                    return answer;
                }
                let option = match option {
                    None => Some(Vec::new()),
                    Some(option) => {
                        let ours = self.duties.options.as_ref();
                        let ours = ours.filter(|(ad, _)| *ad == number);
                        ours.and_then(|(_, all)| all.get(usize::from(option)).cloned())
                    }
                };
                match option {
                    Some(option) => answer.works.push(duty(DutyWork::AdReport {
                        ad: number,
                        random,
                        option,
                    })),
                    None => answer.tell.push(gone(AdStep::Failed)),
                }
            }
        }
        answer
    }

    /// Натиснули на мітку повідомлення.
    fn click(
        &mut self,
        db: &Chats<'_>,
        (chat, id): (i64, i64),
        at: u16,
        sure: bool,
    ) -> Result<Answer, StoreError> {
        let failed = || {
            let mut answer = Answer::default();
            let info = link(LinkStep::Failed, 0, "");
            answer.tell.push(told(DutyNews::Link(info)));
            answer
        };
        let Some(shown) = db.message(chat, id)? else {
            return Ok(failed());
        };
        let marks = unpack(&shown.text, &shown.marks).unwrap_or_default();
        let Some(mark) = marks.get(usize::from(at)) else {
            return Ok(failed());
        };
        let text = piece(&shown.text, mark.start, mark.len);
        match mark.kind {
            MarkKind::Link => {
                let same = links::target(&text) == links::target(&mark.detail);
                let own = !matches!(links::target(&mark.detail), Target::Site(_));
                let plain = own || (same && links::is_plain(&mark.detail));
                self.follow(db, &mark.detail, 0, Consent::of(plain, sure))
            }
            MarkKind::Url => {
                let site = match links::target(&text) {
                    Target::Site(url) => links::is_plain(&url),
                    _ => true,
                };
                self.follow(db, &text, 0, Consent::of(site, sure))
            }
            MarkKind::Mention => {
                let name = text.trim_start_matches('@');
                let url = format!("https://t.me/{name}");
                self.follow(db, &url, 0, Consent::Plain)
            }
            MarkKind::Phone => {
                let number = self.duties.number();
                self.duties.following = Some(Following {
                    number,
                    ad: 0,
                    url: String::new(),
                    topic: 0,
                    post: 0,
                    start: String::new(),
                });
                let phone = text.chars().filter(char::is_ascii_digit).collect();
                let mut answer = Answer::default();
                let work = ReachWork::Phone(number, phone);
                answer.works.push(Work::Reach(work));
                Ok(answer)
            }
            MarkKind::Person => {
                let mut answer = Answer::default();
                let info = LinkInfo {
                    chat: mark.number,
                    ..link(LinkStep::Chat, 0, "")
                };
                answer.tell.push(told(DutyNews::Link(info)));
                Ok(answer)
            }
            _ => Ok(failed()),
        }
    }

    /// Іде за адресою. Свої чати шукаємо й у базі: каналу без імені сервер за номером не знайде.
    pub(super) fn follow(
        &mut self,
        db: &Chats<'_>,
        url: &str,
        ad: u32,
        consent: Consent,
    ) -> Result<Answer, StoreError> {
        if let Target::Private {
            channel,
            topic,
            post,
        } = links::target(url)
        {
            let chat = channel_number(channel);
            let known = match chat {
                Some(chat) => db.header(chat)?.is_some(),
                None => false,
            };
            let step = if known {
                LinkStep::Chat
            } else {
                LinkStep::Failed
            };
            let mut answer = Answer::default();
            answer.tell.push(told(DutyNews::Link(LinkInfo {
                chat: chat.filter(|_| known).unwrap_or(0),
                topic,
                at: post.into(),
                ..link(step, ad, url)
            })));
            return Ok(answer);
        }
        Ok(self.go(url, ad, consent))
    }

    pub(super) fn go(&mut self, url: &str, ad: u32, consent: Consent) -> Answer {
        let mut answer = Answer::default();
        // Доки людина думала, повідомлення могли відредагувати: тоді питаємо про нову адресу.
        let asked = self.duties.confirm.take().is_some_and(|asked| asked == url);
        let sure = consent == Consent::Plain || (consent == Consent::Seen && asked);
        let step = match links::target(url) {
            Target::Site(url) if sure => {
                answer.open = Some(link(LinkStep::Opened, ad, &url));
                return answer;
            }
            Target::Site(_) => {
                self.duties.confirm = Some(url.to_owned());
                LinkStep::Confirm
            }
            Target::Name {
                name,
                topic,
                post,
                start,
            } => {
                let number = self.duties.number();
                self.duties.following = Some(Following {
                    number,
                    ad,
                    url: url.to_owned(),
                    topic,
                    post,
                    start,
                });
                return Answer::from(DutyWork::Resolve(number, name));
            }
            Target::Invite(hash) => {
                let number = self.duties.number();
                return self.invited(number, hash);
            }
            // Що за папка, скаже сервер: відповідь — `ActNews::Invited`.
            Target::Folder(slug) => {
                answer.works.push(Work::Act(ActWork::Invited(slug)));
                return answer;
            }
            Target::Private { .. } | Target::Bad => LinkStep::Failed,
            Target::Unsupported => LinkStep::Unsupported,
        };
        answer.tell.push(told(DutyNews::Link(link(step, ad, url))));
        answer
    }

    fn bot_list(
        &self,
        db: &Chats<'_>,
        loading: bool,
        found: Option<(i64, bool)>,
    ) -> Result<ToUi, StoreError> {
        let named = |all: &[i64]| -> Result<Vec<Named>, StoreError> {
            all.iter()
                .map(|chat| {
                    Ok(Named {
                        chat: *chat,
                        title: self.named(db, *chat)?.1,
                    })
                })
                .collect()
        };
        let mut bots = Vec::new();
        for one in self.duties.bots.iter().flatten() {
            bots.push(BotInfo {
                bot: one.how.bot,
                name: self.named(db, one.how.bot)?.1,
                trust: self.trusted(db, one.how.bot)?,
                rights: one.how.rights,
                who: one.how.who,
                chosen: named(&one.how.chosen)?,
                except: named(&one.how.except)?,
                whole: one.whole,
                date: one.date,
                device: one.device.clone(),
                location: one.location.clone(),
            });
        }
        let found = match found {
            Some((bot, business)) => Some(FoundBot {
                bot,
                name: self.named(db, bot)?.1,
                trust: self.trusted(db, bot)?,
                business,
            }),
            None => None,
        };
        Ok(told(DutyNews::Bots(BotList {
            loading,
            bots,
            found,
        })))
    }

    /// Кого бот не бачить, ядро знає не завжди: урізаний перелік прибрав би решту з винятків.
    fn connect(&self, db: &Chats<'_>, how: Connection) -> Result<Answer, StoreError> {
        let mut bots = self.duties.bots.iter().flatten();
        if bots.any(|one| one.how.bot == how.bot && !one.whole) {
            return Ok(Answer::refuse(how.bot, ChatRefusal::TooMany));
        }
        connect(db, how)
    }

    /// Відповідь сервера, якої в базі немає.
    pub(super) fn heard_duty(
        &mut self,
        db: &Chats<'_>,
        news: DutyTold,
        now: i32,
    ) -> Result<Answer, StoreError> {
        let mut answer = Answer::default();
        match news {
            DutyTold::Marks(marks) => {
                // Порожнє — збій: наступного разу спитаємо знову, а цей вибір лишиться порожнім, хоч би
                // чого чат дозволяв.
                if marks.is_empty() {
                    if let Some((chat, id)) = self.duties.choice.take() {
                        answer.tell.push(self.choice(db, chat, id, now)?);
                    }
                } else {
                    self.duties.marks = Some(marks);
                    answer.tell.extend(self.chosen(db, now)?);
                }
            }
            DutyTold::Stale(chat) => {
                answer.works.extend(self.recount(db, chat)?);
                let open = self.open.as_ref().filter(|open| open.room.chat == chat);
                if let Some(open) = open {
                    let ids = db.reacted(chat, (open.first, open.last), REFRESHED)?;
                    if !ids.is_empty() {
                        answer.works.push(duty(DutyWork::Reacted { chat, ids }));
                    }
                }
            }
            DutyTold::Reacted { chat, id, marks } => {
                // Відповідь на попереднє прохання: новіше ще в дорозі.
                if self.duties.reacting.get(&(chat, id)) == Some(&marks) {
                    self.duties.reacting.remove(&(chat, id));
                }
            }
            DutyTold::Posted { number, why } => {
                answer
                    .tell
                    .push(told(DutyNews::Posted(Posted { number, why })));
            }
            DutyTold::Later { chat, messages } => {
                if let Some((shown, list)) = &mut self.duties.later
                    && *shown == chat
                {
                    if messages.is_none() {
                        answer = Answer::refuse(chat, ChatRefusal::Failed);
                    }
                    let mut messages = messages.unwrap_or_default();
                    // Порядку сервер не обіцяє, а нове стає в чергу за часом.
                    messages.sort_by_key(|m| (m.date, m.id));
                    *list = Some(messages);
                    answer.tell.extend(self.later_list(db, now)?);
                }
            }
            DutyTold::LaterNew(message) => {
                self.has_later(message.chat, true);
                if let Some((chat, Some(list))) = &mut self.duties.later
                    && *chat == message.chat
                {
                    list.retain(|old| old.id != message.id);
                    let after = |m: &Message| (m.date, m.id) > (message.date, message.id);
                    let place = list.iter().position(after).unwrap_or(list.len());
                    list.insert(place, *message.clone());
                    answer.tell.extend(self.later_list(db, now)?);
                }
                answer.tell.extend(self.retell(db, message.chat)?);
            }
            DutyTold::LaterGone { chat, ids } => {
                if let Some((shown, Some(list))) = &mut self.duties.later
                    && *shown == chat
                {
                    list.retain(|m| !ids.contains(&m.id));
                    let any = !list.is_empty() || !db.outbox_later(chat)?.is_empty();
                    self.has_later(chat, any);
                    answer.tell.extend(self.later_list(db, now)?);
                }
                answer.tell.extend(self.retell(db, chat)?);
            }
            DutyTold::Full { chat, full } => {
                let waits = self.duties.waits.take_if(|waits| *waits == chat).is_some();
                if let Some(full) = full {
                    let more = self.dressed(db, chat, (full.online, &full.dress))?;
                    super::join(&mut answer, more);
                    if self.duties.fulls.len() >= FULLS_MAX {
                        self.duties.fulls.clear();
                    }
                    self.duties.fulls.insert(chat, *full);
                    answer.tell.extend(self.retell(db, chat)?);
                    if self
                        .open
                        .as_ref()
                        .is_some_and(|open| open.room.chat == chat)
                    {
                        answer.tell.extend(self.commands(chat));
                    }
                    answer.tell.extend(self.chosen(db, now)?);
                } else {
                    if waits {
                        answer = Answer::refuse(chat, ChatRefusal::Failed);
                    }
                    if self.duties.lost.len() >= FULLS_MAX {
                        self.duties.lost.clear();
                    }
                    self.duties.lost.insert(chat);
                    answer.tell.extend(self.retell(db, chat)?);
                    let ours = |(waits, _): &mut (i64, i64)| *waits == chat;
                    if let Some((chat, id)) = self.duties.choice.take_if(ours) {
                        answer.tell.push(self.choice(db, chat, id, now)?);
                    }
                }
            }
            DutyTold::Managed { chat, manager } => {
                if let Some(full) = self.duties.fulls.get_mut(&chat) {
                    full.manager = manager;
                }
                answer.tell.extend(self.retell(db, chat)?);
            }
            DutyTold::Guarded(chat) => {
                if self.shows_card(chat) {
                    answer.works.push(duty(DutyWork::Full(chat)));
                }
            }
            DutyTold::Bots { bots, peers } => {
                self.meet_all(peers);
                if bots.is_none() {
                    answer = Answer::refuse(0, ChatRefusal::Failed);
                }
                self.duties.bots = bots.or_else(|| self.duties.bots.take());
                answer.tell.push(self.bot_list(db, false, None)?);
            }
            DutyTold::FoundBot {
                bot,
                business,
                peers,
            } => {
                self.meet_all(peers);
                let found = Some((bot, business));
                answer.tell.push(self.bot_list(db, false, found)?);
            }
            DutyTold::Ads {
                chat,
                between,
                ads,
                peers,
            } => {
                self.meet_all(peers);
                if let Some(old) = self.duties.ads.remove(&chat) {
                    self.duties.forget(&old.numbers);
                }
                let stale = |ads: &Ads| now.saturating_sub(ads.at) >= ADS_FRESH;
                let gone: Vec<_> = self.duties.ads.extract_if(|_, ads| stale(ads)).collect();
                for (_, ads) in gone {
                    self.duties.forget(&ads.numbers);
                }
                let numbers = self.duties.know(ads);
                let ads = Ads {
                    at: now,
                    between,
                    numbers,
                };
                self.duties.ads.insert(chat, ads);
                if self
                    .open
                    .as_ref()
                    .is_some_and(|open| open.room.chat == chat)
                {
                    answer.tell.extend(self.ad_list(db, chat)?);
                }
            }
            DutyTold::AdPeers { number, ads, peers } => {
                if self.is_seeking(number) {
                    self.meet_all(peers);
                    let old = std::mem::take(&mut self.duties.found);
                    self.duties.forget(&old);
                    self.duties.found = self.duties.know(ads);
                    let ads = self.ad_infos(db, &self.duties.found)?;
                    answer.tell.push(told(DutyNews::Ads(AdList {
                        chat: 0,
                        place: AdPlace::Search,
                        between: 0,
                        ads,
                    })));
                }
            }
            DutyTold::AdReport {
                ad,
                step,
                title,
                options,
            } => {
                let (options, codes) = options.into_iter().unzip();
                self.duties.options = Some((ad, codes));
                if step == AdStep::Hidden {
                    self.duties.ads.clear();
                }
                answer.tell.push(told(DutyNews::Report(AdReport {
                    ad,
                    step,
                    title,
                    options,
                })));
            }
            DutyTold::Resolved {
                number,
                chat,
                peers,
            } => {
                let waits = |following: &mut Following| following.number == number;
                let Some(to) = self.duties.following.take_if(waits) else {
                    return Ok(answer);
                };
                let bot = |chat: i64| {
                    peers
                        .iter()
                        .any(|p| p.id == chat && p.kind == ChatKind::Bot.code())
                };
                let starts = !to.start.is_empty() && chat.is_some_and(bot);
                self.meet_all(peers);
                let step = match chat {
                    None => LinkStep::Failed,
                    Some(_) if starts => LinkStep::Start,
                    Some(_) => LinkStep::Chat,
                };
                if starts {
                    self.duties.start = chat.map(|chat| (chat, to.start));
                }
                answer.tell.push(told(DutyNews::Link(LinkInfo {
                    chat: chat.unwrap_or(0),
                    topic: to.topic,
                    at: to.post.into(),
                    ..link(step, to.ad, &to.url)
                })));
            }
        }
        Ok(answer)
    }

    pub(super) fn shows_card(&self, chat: i64) -> bool {
        let open = self.open.as_ref().map(|open| open.room.chat);
        open == Some(chat) || self.duties.asked == Some(chat)
    }

    /// Перейти до бота, якому є що передати.
    pub(super) fn offer_start(&mut self, bot: i64, param: String) -> ToUi {
        let step = if param.is_empty() {
            LinkStep::Chat
        } else {
            self.duties.start = Some((bot, param));
            LinkStep::Start
        };
        told(DutyNews::Link(LinkInfo {
            chat: bot,
            ..link(step, 0, "")
        }))
    }

    fn retell(&mut self, db: &Chats<'_>, chat: i64) -> Result<Option<ToUi>, StoreError> {
        if self.shows_card(chat) {
            self.tell_card(db, chat)
        } else {
            Ok(None)
        }
    }

    fn has_later(&mut self, chat: i64, any: bool) {
        if let Some(full) = self.duties.fulls.get_mut(&chat) {
            full.later = any;
        }
    }

    /// Чого чекали від попередньої синхронізації.
    pub(super) fn unanswered_duty(&mut self) -> Vec<Work> {
        // Прохання пропали разом із нею: рахувати їх зробленими не можна.
        self.duties.reacting.clear();
        let mut works = Vec::new();
        if let Some(open) = &self.open {
            let chat = open.room.chat;
            if !is_secret(chat) {
                works.push(DutyWork::Watch(Some(chat)));
                if !self.duties.fulls.contains_key(&chat) {
                    works.push(DutyWork::Full(chat));
                }
            }
        }
        if let Some((chat, None)) = &self.duties.later {
            works.push(DutyWork::Later(*chat));
        }
        works.into_iter().map(duty).collect()
    }
}

impl From<DutyWork> for Answer {
    fn from(work: DutyWork) -> Self {
        let mut answer = Self::default();
        answer.works.push(duty(work));
        answer
    }
}

impl Answer {
    fn may(chat: i64, may: bool, work: impl FnOnce() -> DutyWork) -> Self {
        if may {
            Self::from(work())
        } else {
            Self::refuse(chat, ChatRefusal::Forbidden)
        }
    }
}

fn join(answer: &mut Answer, more: Answer) {
    super::join(answer, more);
}

/// Чи в нас Premium: від цього залежить, скільки реакцій можна поставити й чи можна захистити чат.
pub(super) fn is_premium(db: &Chats<'_>) -> Result<bool, StoreError> {
    let own = db.raw_own(ChatKind::Saved.code())?;
    let own = own.and_then(|(layer, tl)| net::acquaint(layer, &tl));
    Ok(own.is_some_and(|own| own.premium))
}

fn is_there(db: &Chats<'_>, chat: i64, id: i64) -> Result<bool, StoreError> {
    Ok(id > 0 && !is_secret(chat) && db.message(chat, id)?.is_some())
}

/// Повідомлення, яке є на сервері: на інші ні реагувати, ні голосувати.
fn there(
    db: &Chats<'_>,
    chat: i64,
    id: i64,
    _now: i32,
) -> Result<Option<(i32, Shown)>, StoreError> {
    if id <= 0 || is_secret(chat) {
        return Ok(None);
    }
    let shown = db.message(chat, id)?;
    Ok(i32::try_from(id).ok().zip(shown))
}

fn vote(
    db: &Chats<'_>,
    chat: i64,
    id: i64,
    answers: &[u8],
    now: i32,
) -> Result<Answer, StoreError> {
    let refuse = |why| Ok(Answer::refuse(chat, why));
    let Some((id, shown)) = there(db, chat, id, now)? else {
        return refuse(ChatRefusal::Gone);
    };
    let Some(poll) = shown.extra.poll else {
        return refuse(ChatRefusal::Gone);
    };
    let voted = poll.is_voted();
    let may = !extra::is_closed(&poll, now)
        && if answers.is_empty() {
            voted && extra::is_free(&poll)
        } else {
            !voted && (answers.len() == 1 || poll.flags & poll_flags::MULTIPLE != 0)
        };
    if !may {
        return refuse(ChatRefusal::Forbidden);
    }
    let options = answers.iter().map(|answer| {
        let answer = poll.answers.get(usize::from(*answer));
        answer.map(|answer| answer.option.clone())
    });
    match options.collect::<Option<Vec<_>>>() {
        Some(options) => Ok(Answer::from(DutyWork::Vote { chat, id, options })),
        None => refuse(ChatRefusal::Gone),
    }
}

fn close_poll(db: &Chats<'_>, chat: i64, id: i64, now: i32) -> Result<Answer, StoreError> {
    let refuse = |why| Ok(Answer::refuse(chat, why));
    let Some((id, shown)) = there(db, chat, id, now)? else {
        return refuse(ChatRefusal::Gone);
    };
    let mine = |poll: &Poll| shown.out || poll.flags & poll_flags::MINE != 0;
    let open =
        shown.extra.poll.as_ref().is_some_and(|poll| {
            mine(poll) && !extra::is_closed(poll, now) && shown.origin.is_none()
        });
    if !open {
        return refuse(ChatRefusal::Forbidden);
    }
    let raw = db.raw(chat, id.into())?;
    match raw.and_then(|(layer, tl)| net::poll_of(layer, &tl)) {
        Some(poll) => Ok(Answer::from(DutyWork::ClosePoll { chat, id, poll })),
        None => refuse(ChatRefusal::Failed),
    }
}

/// Чи можна тут писати й куди саме.
pub(super) fn writes(db: &Chats<'_>, room: Room) -> Result<Result<Room, ChatRefusal>, StoreError> {
    let Some(header) = db.header(room.chat)? else {
        return Ok(Err(ChatRefusal::Gone));
    };
    let room = talk::room_of(db, &header, room)?;
    let may = !is_secret(room.chat)
        && talk::place(db, room)?.is_some_and(|place| place.flags & peer_flags::WRITE != 0);
    Ok(if may {
        Ok(room)
    } else {
        Err(ChatRefusal::Forbidden)
    })
}

fn new_poll(db: &Chats<'_>, mut new: Ballot, stamp: Stamp) -> Result<Answer, StoreError> {
    let (chat, topic) = (new.chat, new.topic);
    let refuse = |why| Ok(Answer::refuse(chat, why));
    let room = match writes(db, Room { chat, topic })? {
        Ok(room) => room,
        Err(why) => return refuse(why),
    };
    // Самому собі й удвох із людиною опитувань сервер не бере, а з ботом — бере.
    let lonely = db
        .header(chat)?
        .is_some_and(|header| matches!(kind(&header), ChatKind::Person));
    if lonely {
        return refuse(ChatRefusal::Forbidden);
    }
    let long = |text: &str, max| text.chars().count() > max;
    if long(&new.question, QUESTION_MAX)
        || long(&new.solution, SOLUTION_MAX)
        || new.answers.iter().any(|answer| long(answer, ANSWER_MAX))
    {
        return refuse(ChatRefusal::TooLong);
    }
    if new.question.is_empty() || new.answers.iter().any(String::is_empty) {
        return refuse(ChatRefusal::Failed);
    }
    new.topic = room.topic;
    new.random = stamp.random;
    Ok(Answer::from(DutyWork::NewPoll(Box::new(new))))
}

fn send_later(
    db: &Chats<'_>,
    mut new: Postponed,
    reply: ReplyTo,
    stamp: Stamp,
) -> Result<Answer, StoreError> {
    let (chat, topic) = (new.chat, new.topic);
    let refuse = |why| Ok(Answer::refuse(chat, why));
    let room = match writes(db, Room { chat, topic })? {
        Ok(room) => room,
        Err(why) => return refuse(why),
    };
    let person = db
        .header(chat)?
        .is_some_and(|header| kind(&header) == ChatKind::Person);
    if new.date <= stamp.now || (new.date == WHEN_ONLINE && !person) {
        return refuse(ChatRefusal::Failed);
    }
    match clean(&new.text, &new.marks, TEXT_MAX) {
        Ok((text, _)) if text.is_empty() => return refuse(ChatRefusal::Failed),
        Ok((text, marks)) => (new.text, new.marks) = (text, marks),
        Err(why) => return refuse(why),
    }
    match answering(db, chat, reply)? {
        Ok(to) => (new.reply, new.quote) = (to.reply, to.quote.map(|quote| *quote)),
        Err(why) => return refuse(why),
    }
    new.topic = room.topic;
    new.random = stamp.random;
    Ok(Answer::from(DutyWork::SendLater(Box::new(new))))
}

/// Свої реакції в тому порядку, у якому їх ставили. Зірок ця версія не ставить і не забирає: це
/// гроші.
fn own_reactions(shown: &Shown) -> Vec<Mark> {
    let all = shown.extra.reactions.iter();
    let mut mine: Vec<_> = all.filter_map(|one| Some((one.mine?, &one.mark))).collect();
    mine.sort_by_key(|(order, _)| *order);
    let mine = mine.into_iter().map(|(_, mark)| mark);
    mine.filter(|mark| **mark != Mark::Paid).cloned().collect()
}

/// Права називає людина, і всі до одного: чого ядро не розуміє, того не підключить.
fn connect(db: &Chats<'_>, how: Connection) -> Result<Answer, StoreError> {
    let header = db.raw_peer(how.bot)?;
    let known = header.and_then(|(layer, tl)| net::acquaint(layer, &tl));
    if !known.is_some_and(|bot| bot.business) {
        return Ok(Answer::refuse(how.bot, ChatRefusal::Forbidden));
    }
    let people = how.chosen.iter().chain(&how.except);
    let people: Vec<i64> = people.copied().collect();
    for person in people {
        let person = db.raw_peer(person)?;
        let person = person.and_then(|(layer, tl)| net::acquaint(layer, &tl));
        if !person.is_some_and(|person| person.user) {
            return Ok(Answer::refuse(how.bot, ChatRefusal::Gone));
        }
    }
    Ok(Answer::from(DutyWork::Connect(Box::new(how))))
}

fn facts(db: &Chats<'_>, chat: i64, id: i64) -> Result<Answer, StoreError> {
    let Some(shown) = db.message(chat, id)? else {
        return Ok(Answer::refuse(chat, ChatRefusal::Gone));
    };
    let raw = db.raw(chat, id)?;
    let known = raw.and_then(|(layer, tl)| net::facts(layer, &tl));
    let mut answer = Answer::default();
    answer.tell.push(told(DutyNews::Facts(FactsInfo {
        chat,
        id,
        from: shown.sender,
        date: shown.date,
        ..known.unwrap_or_default()
    })));
    Ok(answer)
}
