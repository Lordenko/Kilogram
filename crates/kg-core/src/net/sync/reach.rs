//! Кнопки ботів, inline-боти, запрошення, коментарі, підказки й «Збережене» (`ARCHITECTURE.md`
//! §1.18). Частина [`Sync`].
//!
//! На кнопку й на набране після імені бота відповідає сам бот, часом за десять секунд. Чати чекати
//! його не мусять, тож такі запити йдуть поруч із рештою ([`Sync::post_asides`]), і повторювати їх
//! після обриву не можна: удруге натиснута кнопка — це друге замовлення.

use std::time::{Duration, Instant};

use grammers_mtsender::{InvocationError, RpcError};
use grammers_tl_types::{Deserializable, Serializable, enums, functions, types};
use kg_ipc::{
    ChatRefusal, Content, HINTS_MAX, INLINE_MAX, LINE_MAX, MenuKind, SAVED_MAX, TAGS_MAX,
    TOAST_MAX, URL_MAX,
};
use kg_store::chats::{Change, Doc, Mark, Message, Peer, Quote, Room};
use tokio::sync::oneshot::error::TryRecvError;

use super::talk::reply_to;
use super::{DutyTold, Kind, Sync, Told, Work, later, stock};
use crate::net::link::{self, Link};
use crate::net::parse::{self, cut, line, one_line};
use crate::net::reach::{self, Command, Invite, title};
use crate::net::remote::Remote;
use crate::net::{extra, facts};

/// Скільки чекати на бота: сам сервер здається раніше.
const PATIENCE: Duration = Duration::from_secs(30);
/// Скільки ботів водночас: людині вистачить, а зламаному UI сервера не засипати (`AUDIT.md` S91).
const FLIGHTS_MAX: usize = 8;
/// Місце наступної частини й номер знайденого вигадує бот; довше за це — не його.
const TOKEN_MAX: usize = 256;
/// Розмов «Збереженого» за раз.
const SAVED: i32 = 100;
/// Учасників за раз.
const PEOPLE: i32 = 30;

/// Котра це кнопка.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Button {
    pub(crate) chat: i64,
    pub(crate) id: i32,
    /// Котра в повідомленні.
    pub(crate) key: u16,
}

/// Хто чекає на відповідь, чи пішло надіслане.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Asker {
    /// Екран, під цим номером.
    Number(u32),
    Button(Button),
}

/// Що надсилають, крім тексту й файлів.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Goods {
    Person {
        phone: String,
        first: String,
        last: String,
    },
    /// Мільйонні частки градуса.
    Place(i32, i32),
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Saying {
    pub(crate) asker: Asker,
    pub(crate) room: Room,
    pub(crate) reply: i32,
    pub(crate) quote: Option<Box<Quote>>,
    pub(crate) random: i64,
    pub(crate) what: Goods,
}

/// Набране після імені бота.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Question {
    pub(crate) number: u32,
    pub(crate) bot: i64,
    pub(crate) chat: i64,
    pub(crate) text: String,
    /// Звідки далі; порожнє — від початку.
    pub(crate) from: String,
}

/// Вибране зі знайденого ботом.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Choice {
    pub(crate) room: Room,
    pub(crate) reply: i32,
    pub(crate) quote: Option<Box<Quote>>,
    pub(crate) quiet: bool,
    pub(crate) random: i64,
    pub(crate) query: i64,
    pub(crate) id: String,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum ReachWork {
    Press {
        at: Button,
        data: Vec<u8>,
    },
    /// Що сайт хоче знати, перш ніж пустити.
    Login {
        at: Button,
        button: i32,
    },
    Enter {
        at: Button,
        button: i32,
        write: bool,
        phone: bool,
    },
    Peer {
        at: Button,
        button: i32,
        peer: i64,
    },
    Say(Box<Saying>),
    /// Де коментарі до допису.
    Thread {
        chat: i64,
        id: i32,
    },
    /// Додати людину з повідомлення до контактів.
    Befriend {
        chat: i64,
        id: i32,
        user: i64,
        first: String,
        last: String,
        phone: String,
    },
    Flat {
        chat: i64,
        on: bool,
    },
    Order {
        chat: i64,
        topics: Vec<i32>,
    },
    /// Розмови «Збереженого».
    Saved,
    Tags,
    Check(u32, String),
    Join(u32, String),
    /// Чий це телефон; число — щоб упізнати відповідь.
    Phone(u32, String),
    /// Хто цей бот і чи відповідає він на набране.
    Bot(u32, String),
    Query(Box<Question>),
    Pick(Box<Choice>),
    People {
        number: u32,
        room: Room,
        text: String,
    },
    /// Боти, яких людина кликала в полі.
    Bots,
}

/// Чим скінчилось натискання.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Outcome {
    Done,
    /// `true` — треба, щоб людина прочитала.
    Says(String, bool),
    /// Відкрити: її дав сервер. `true` — вхід уже підтверджено.
    Url(String, bool),
    /// Сайт хоче, щоб людина ввійшла.
    Login {
        bot: String,
        domain: String,
        write: bool,
        phone: bool,
    },
    /// Входити не треба: просто відкрити адресу кнопки.
    Plain,
    /// Ще не вміємо.
    Later,
    Failed,
}

/// Бот чату і що він уміє.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Helper {
    pub(crate) bot: i64,
    /// @ім'я без знаку.
    pub(crate) name: String,
    pub(crate) menu: MenuKind,
    pub(crate) commands: Vec<Command>,
}

/// Гілка коментарів, як її назвав сервер.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Thread {
    pub(crate) post: (i64, i32),
    /// Допис у групі: з нього гілка й починається.
    pub(crate) room: Room,
    pub(crate) top: i32,
    pub(crate) seen: i32,
    pub(crate) unread: u32,
    pub(crate) messages: Vec<Message>,
}

/// Одне зі знайденого ботом.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Item {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) about: String,
    pub(crate) doc: Option<(Doc, Remote)>,
    pub(crate) tiny: Vec<u8>,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Results {
    pub(crate) query: i64,
    /// Порожнє — далі немає.
    pub(crate) next: String,
    pub(crate) gallery: bool,
    /// Кнопка над знайденим: напис і параметр боту.
    pub(crate) button: Option<(String, String)>,
    pub(crate) items: Vec<Item>,
}

/// Бот, якого кличуть просто в полі.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Caller {
    pub(crate) id: i64,
    pub(crate) title: String,
    pub(crate) name: String,
    /// Що написати в порожньому полі.
    pub(crate) hint: String,
}

/// Чим скінчилось запрошення.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Invited {
    /// Ось він: людина вже там.
    Chat(i64),
    Ask(Box<Invite>),
    Requested,
    Expired,
    Full,
    Later,
    Failed,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum ReachTold {
    Pressed(Button, Outcome),
    /// Боти чату змінили команди чи меню; `None` — цього не сказано.
    Helper {
        /// 0 — у всіх чатах із цим ботом.
        chat: i64,
        bot: i64,
        menu: Option<MenuKind>,
        commands: Option<Vec<Command>>,
    },
    Thread {
        thread: Box<Thread>,
        peers: Vec<Peer>,
    },
    /// Коментарів не показати.
    NoThread {
        chat: i64,
        id: i32,
    },
    Befriended {
        chat: i64,
        id: i32,
        done: bool,
    },
    /// Розмови «Збереженого» вже на записі; `false` — не вийшло.
    Saved(bool),
    /// Теги: чим позначено, як названо і скільки.
    Tags(Option<Vec<(Mark, String, u32)>>),
    /// Теги змінились.
    TagsStale,
    Invite {
        number: u32,
        what: Invited,
        peers: Vec<Peer>,
    },
    Bot {
        number: u32,
        /// `None` — він не відповідає на набране.
        bot: Option<Caller>,
        peers: Vec<Peer>,
        /// `false` — про нього нічого не дізнались.
        sure: bool,
    },
    /// `None` — не відповів.
    Results(u32, Option<Box<Results>>),
    /// Людина, її назва й @ім'я.
    People {
        number: u32,
        who: Vec<(i64, String, String)>,
        peers: Vec<Peer>,
    },
    Bots {
        bots: Vec<Caller>,
        peers: Vec<Peer>,
    },
}

// Хто з ким і про що говорить із ботом, журналу не стосується (інваріант 8).
impl std::fmt::Debug for ReachTold {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ReachTold(..)")
    }
}

/// Запит, що летить поруч із рештою.
struct Flight {
    number: u32,
    by: Instant,
    answer: link::Answer,
}

/// Що з цього [`Sync`] пам'ятає сам.
#[derive(Default)]
pub(super) struct Reach {
    flights: Vec<Flight>,
    /// Розмови «Збереженого», які вже назвав сервер: чиє, останнє й чи закріплено.
    saved: Vec<(i64, i32, bool)>,
    /// Останнє з них — від нього йде наступна частина.
    from: Option<(i32, i32, i64)>,
}

impl ReachWork {
    pub(super) const fn kind(&self) -> Kind {
        match self {
            Self::Press { .. } | Self::Login { .. } | Self::Enter { .. } | Self::Peer { .. } => {
                Kind::Press
            }
            Self::Query(_) | Self::People { .. } | Self::Bots => Kind::Inline,
            // На імена, телефони й запрошення сервер скупий, а решта через них не чекає.
            Self::Bot(..) | Self::Phone(..) | Self::Check(..) | Self::Join(..) => Kind::Names,
            Self::Saved | Self::Tags => Kind::Topics,
            _ => Kind::Other,
        }
    }

    /// Відповідає бот, а не сервер. Удруге такого не питають.
    pub(super) const fn is_aside(&self) -> bool {
        matches!(
            self,
            Self::Press { .. }
                | Self::Login { .. }
                | Self::Enter { .. }
                | Self::Peer { .. }
                | Self::Query(_)
        )
    }

    /// Чи `old` уже ні до чого.
    pub(super) fn replaces(&self, old: &Self) -> bool {
        match (self, old) {
            (Self::Query(_) | Self::Bot(..), Self::Query(_) | Self::Bot(..))
            | (Self::People { .. }, Self::People { .. })
            | (Self::Bots, Self::Bots)
            | (Self::Saved, Self::Saved)
            | (Self::Tags, Self::Tags)
            | (Self::Check(..), Self::Check(..))
            | (Self::Phone(..), Self::Phone(..))
            | (Self::Thread { .. }, Self::Thread { .. }) => true,
            (Self::Flat { chat, .. }, Self::Flat { chat: old, .. })
            | (Self::Order { chat, .. }, Self::Order { chat: old, .. }) => chat == old,
            // Двічі натиснута кнопка — те саме бажання, поки перше ще не полетіло.
            (Self::Press { at, .. }, Self::Press { at: old, .. }) => at == old,
            _ => false,
        }
    }

    /// Під яким номером UI чекає, чи взяв це сервер.
    pub(super) fn posting(&self) -> Option<u32> {
        match self {
            Self::Say(say) => match say.asker {
                Asker::Number(number) => Some(number),
                Asker::Button(_) => None,
            },
            _ => None,
        }
    }

    /// Чат, про який людині сказати «не вдалось».
    pub(super) fn blamed(&self) -> Option<i64> {
        match self {
            Self::Flat { chat, .. } | Self::Order { chat, .. } => Some(*chat),
            Self::Pick(choice) => Some(choice.room.chat),
            Self::Say(say) => matches!(say.asker, Asker::Number(_)).then_some(say.room.chat),
            _ => None,
        }
    }

    /// Що сказати, коли цього вже не зроблять. `None` — про це каже чат ([`Self::blamed`]) або не
    /// чекає ніхто.
    pub(crate) fn lost(&self, why: ChatRefusal) -> Option<Told> {
        let told = match self {
            Self::Say(say) => return Some(said(say.asker, Some(why))),
            Self::Thread { chat, id } => ReachTold::NoThread {
                chat: *chat,
                id: *id,
            },
            Self::Befriend { chat, id, .. } => ReachTold::Befriended {
                chat: *chat,
                id: *id,
                done: false,
            },
            Self::Saved => ReachTold::Saved(false),
            Self::Tags => ReachTold::Tags(None),
            Self::Check(number, _) | Self::Join(number, _) => ReachTold::Invite {
                number: *number,
                what: Invited::Failed,
                peers: Vec::new(),
            },
            Self::Phone(number, _) => {
                return Some(Told::Duty(Box::new(DutyTold::Resolved {
                    number: *number,
                    chat: None,
                    peers: Vec::new(),
                })));
            }
            Self::Bot(number, _) => ReachTold::Bot {
                number: *number,
                bot: None,
                peers: Vec::new(),
                sure: false,
            },
            Self::Query(question) => ReachTold::Results(question.number, None),
            Self::People { number, .. } => ReachTold::People {
                number: *number,
                who: Vec::new(),
                peers: Vec::new(),
            },
            Self::Bots => ReachTold::Bots {
                bots: Vec::new(),
                peers: Vec::new(),
            },
            Self::Flat { .. } | Self::Order { .. } | Self::Pick(_) => return None,
            Self::Press { at, .. }
            | Self::Login { at, .. }
            | Self::Enter { at, .. }
            | Self::Peer { at, .. } => ReachTold::Pressed(*at, Outcome::Failed),
        };
        Some(Told::Reach(Box::new(told)))
    }
}

/// Відповідь тому, хто надсилав.
fn said(asker: Asker, why: Option<ChatRefusal>) -> Told {
    match asker {
        Asker::Number(number) => Told::Duty(Box::new(DutyTold::Posted { number, why })),
        Asker::Button(at) => {
            let outcome = match why {
                None => Outcome::Done,
                Some(_) => Outcome::Failed,
            };
            Told::Reach(Box::new(ReachTold::Pressed(at, outcome)))
        }
    }
}

/// Бот і його команди.
pub(super) fn helper(raw: &enums::BotInfo, of: i64, users: &[enums::User]) -> Option<Helper> {
    let enums::BotInfo::Info(raw) = raw;
    let bot = match raw.user_id {
        Some(id) => reach_user(id)?,
        None => of,
    };
    let name = users.iter().find_map(|user| match user {
        enums::User::User(u) if reach_user(u.id) == Some(bot) => {
            Some(facts::name(u.username.as_ref(), u.usernames.as_ref()))
        }
        _ => None,
    });
    let commands = reach::commands(raw.commands.as_deref().unwrap_or_default());
    Some(Helper {
        bot,
        name: name.unwrap_or_default(),
        menu: menu(raw.menu_button.as_ref(), !commands.is_empty()),
        commands,
    })
}

fn reach_user(id: i64) -> Option<i64> {
    parse::user_number(id)
}

/// Що відкриває кнопка меню. Адреси застосунку UI не бачить: відкрити його ще не вміємо.
const fn menu(button: Option<&enums::BotMenuButton>, commands: bool) -> MenuKind {
    match button {
        Some(enums::BotMenuButton::Button(_)) => MenuKind::App,
        _ if commands => MenuKind::Commands,
        _ => MenuKind::None,
    }
}

fn caller(user: &enums::User) -> Option<Caller> {
    let enums::User::User(u) = user else {
        return None;
    };
    let hint = u.bot_inline_placeholder.as_ref().filter(|_| u.bot)?;
    Some(Caller {
        id: parse::user_number(u.id)?,
        title: title(u),
        name: facts::name(u.username.as_ref(), u.usernames.as_ref()),
        hint: line(hint),
    })
}

/// Картинка знайденого — тим самим записом, що й документ панелі: просять її так само.
fn plain(remote: Remote) -> Option<(Doc, Remote)> {
    let doc = Doc {
        id: remote.file,
        content: Content::Photo.code(),
        place: remote.encode()?,
        emoji: String::new(),
        flags: 0,
    };
    Some((doc, remote))
}

/// Знайдене ботом. Адрес чужих сайтів тут немає: їх сервер дає лише для показу (інваріант 9).
fn item(raw: &enums::BotInlineResult) -> Option<Item> {
    use enums::BotInlineResult as R;
    let words = |text: &Option<String>| text.as_deref().map(line).unwrap_or_default();
    let (id, title, about, doc, tiny) = match raw {
        R::Result(raw) => {
            let thumb = raw.thumb.as_ref().or(raw.content.as_ref());
            let doc = thumb.and_then(Remote::linked).and_then(plain);
            (
                &raw.id,
                words(&raw.title),
                words(&raw.description),
                doc,
                None,
            )
        }
        R::BotInlineMediaResult(raw) => {
            let document = raw.document.as_ref();
            let remote = document.and_then(Remote::document);
            let own = match document {
                Some(enums::Document::Document(document)) => remote
                    .as_ref()
                    .and_then(|remote| stock::doc(remote, document)),
                _ => None,
            };
            let tiny = remote.as_ref().map(|remote| remote.tiny.clone());
            let doc = match own {
                Some(doc) => remote.map(|remote| (doc, remote)),
                None => raw.photo.as_ref().and_then(Remote::photo).and_then(plain),
            };
            let tiny = doc.as_ref().map(|(_, remote)| remote.tiny.clone()).or(tiny);
            (
                &raw.id,
                words(&raw.title),
                words(&raw.description),
                doc,
                tiny,
            )
        }
    };
    (id.len() <= TOKEN_MAX).then(|| Item {
        id: id.clone(),
        title,
        about,
        doc,
        tiny: tiny.unwrap_or_default(),
    })
}

fn results(question: &Question, body: &[u8]) -> Option<Results> {
    let enums::messages::BotResults::Results(found) =
        enums::messages::BotResults::from_bytes(body).ok()?;
    let items: Vec<Item> = found
        .results
        .iter()
        .take(INLINE_MAX)
        .filter_map(item)
        .collect();
    let next = found.next_offset.unwrap_or_default();
    let stuck = items.is_empty() || next == question.from || next.len() > TOKEN_MAX;
    Some(Results {
        query: found.query_id,
        next: if stuck { String::new() } else { next },
        gallery: found.gallery,
        button: found.switch_pm.and_then(|switch| {
            let enums::InlineBotSwitchPm::Pm(switch) = switch;
            let known = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-');
            let param = switch.start_param;
            (param.len() <= 64 && param.chars().all(known)).then(|| (line(&switch.text), param))
        }),
        items,
    })
}

/// Відповідь бота на кнопку.
fn callback(body: &[u8]) -> Outcome {
    let Ok(enums::messages::BotCallbackAnswer::Answer(answer)) =
        enums::messages::BotCallbackAnswer::from_bytes(body)
    else {
        return Outcome::Failed;
    };
    if let Some(url) = answer.url {
        return if url.len() <= URL_MAX {
            Outcome::Url(url, false)
        } else {
            Outcome::Failed
        };
    }
    match answer.message.filter(|text| !text.is_empty()) {
        Some(text) => Outcome::Says(cut(text, TOAST_MAX), answer.alert),
        None => Outcome::Done,
    }
}

/// Чого хоче сайт.
fn entrance(body: &[u8]) -> Outcome {
    use enums::UrlAuthResult as R;
    match R::from_bytes(body) {
        // Звірити код чи дати гаманець ця версія не вміє.
        Ok(R::Request(ask)) if ask.match_codes.is_some() || ask.request_wallet => Outcome::Later,
        Ok(R::Request(ask)) => Outcome::Login {
            bot: match &ask.bot {
                enums::User::User(u) => title(u),
                enums::User::Empty(_) => String::new(),
            },
            domain: one_line(&ask.domain, LINE_MAX),
            write: ask.request_write_access,
            phone: ask.request_phone_number,
        },
        Ok(R::Accepted(done)) => match done.url {
            Some(url) if url.len() <= URL_MAX => Outcome::Url(url, true),
            Some(_) => Outcome::Failed,
            None => Outcome::Done,
        },
        Ok(R::Default) => Outcome::Plain,
        Err(_) => Outcome::Failed,
    }
}

impl Sync {
    pub(super) fn add_reach(&mut self, work: &ReachWork) {
        if matches!(work, ReachWork::Saved) {
            (self.reach.saved, self.reach.from) = (Vec::new(), None);
        }
        let old = |q: &super::Queued| matches!(&q.work, Work::Reach(old) if work.replaces(old));
        let stale: Vec<u32> = self
            .works
            .iter()
            .filter(|q| old(q))
            .map(|q| q.number)
            .collect();
        // Кнопку, яку вже натиснуто, другий дотик не скасовує: на відповідь іще чекають.
        let flies = |number: &u32| self.reach.flights.iter().any(|f| f.number == *number);
        let kept = matches!(work, ReachWork::Press { .. });
        self.works
            .retain(|q| !stale.contains(&q.number) || (kept && flies(&q.number)));
        if !kept {
            self.reach.flights.retain(|f| !stale.contains(&f.number));
        }
    }

    /// Надсилає те, на що відповідає бот, і розбирає, що прийшло.
    pub(in crate::net) fn post_asides(&mut self, link: &mut Link) {
        self.land();
        while let Some((number, body)) = self.next_aside() {
            match link.post(body) {
                Ok(answer) => self.fly(number, answer),
                Err(_) => self.ground(number, None),
            }
        }
    }

    /// Запит полетів: удруге його вже не питають.
    pub(super) fn fly(&mut self, number: u32, answer: link::Answer) {
        self.reach.flights.push(Flight {
            number,
            by: later(PATIENCE),
            answer,
        });
    }

    fn land(&mut self) {
        let now = Instant::now();
        for mut flight in std::mem::take(&mut self.reach.flights) {
            match flight.answer.try_recv() {
                Ok(answer) => self.ground(flight.number, Some(answer)),
                Err(TryRecvError::Empty) if now < flight.by => self.reach.flights.push(flight),
                Err(TryRecvError::Empty | TryRecvError::Closed) => self.ground(flight.number, None),
            }
        }
    }

    /// Відповіли; `None` — і не відповідять.
    pub(super) fn ground(&mut self, number: u32, answer: Option<Result<Vec<u8>, InvocationError>>) {
        let Some(queued) = self.pull(number) else {
            return;
        };
        match answer {
            Some(Ok(body)) => self.worked(queued, Ok(body)),
            Some(Err(InvocationError::Rpc(error))) => self.worked(queued, Err(error)),
            _ => self.refuse(&queued.work, ChatRefusal::Offline, 0),
        }
    }

    /// Наступний запит до бота.
    pub(super) fn next_aside(&mut self) -> Option<(u32, Vec<u8>)> {
        // Поки стану немає, немає й прав звертатись.
        if self.fresh || self.reach.flights.len() >= FLIGHTS_MAX {
            return None;
        }
        loop {
            let waits = |q: &&super::Queued| {
                let Work::Reach(work) = &q.work else {
                    return false;
                };
                let flies = self.reach.flights.iter().any(|f| f.number == q.number);
                work.is_aside() && !flies && !self.is_paused(work.kind())
            };
            let queued = self.works.iter().find(waits)?;
            let number = queued.number;
            let Work::Reach(work) = &queued.work else {
                return None;
            };
            if let Some(body) = self.reach_request(work) {
                return Some((number, body));
            }
            if let Some(queued) = self.pull(number) {
                self.refuse(&queued.work, ChatRefusal::Gone, 0);
            }
        }
    }

    pub(super) fn reach_deadline(&self) -> Option<Instant> {
        self.reach.flights.iter().map(|flight| flight.by).min()
    }

    fn tell_reach(&mut self, told: ReachTold) {
        self.told.push(Told::Reach(Box::new(told)));
    }

    pub(super) fn reach_request(&self, work: &ReachWork) -> Option<Vec<u8>> {
        use functions::{channels, contacts, messages};
        let peer = |at: &Button| self.input(at.chat);
        Some(match work {
            ReachWork::Press { at, data } => messages::GetBotCallbackAnswer {
                game: false,
                peer: peer(at)?,
                msg_id: at.id,
                data: Some(data.clone()),
                password: None,
            }
            .to_bytes(),
            ReachWork::Login { at, button } => messages::RequestUrlAuth {
                peer: Some(peer(at)?),
                msg_id: Some(at.id),
                button_id: Some(*button),
                url: None,
                in_app_origin: None,
            }
            .to_bytes(),
            ReachWork::Enter {
                at,
                button,
                write,
                phone,
            } => messages::AcceptUrlAuth {
                write_allowed: *write,
                share_phone_number: *phone,
                peer: Some(peer(at)?),
                msg_id: Some(at.id),
                button_id: Some(*button),
                url: None,
                match_code: None,
                tonconnect_session: None,
            }
            .to_bytes(),
            ReachWork::Peer {
                at,
                button,
                peer: whom,
            } => messages::SendBotRequestedPeer {
                peer: peer(at)?,
                msg_id: Some(at.id),
                webapp_req_id: None,
                button_id: *button,
                requested_peers: vec![self.input(*whom)?],
            }
            .to_bytes(),
            ReachWork::Say(say) => self.say(say)?,
            ReachWork::Thread { chat, id } => messages::GetDiscussionMessage {
                peer: self.input(*chat)?,
                msg_id: *id,
            }
            .to_bytes(),
            ReachWork::Befriend {
                user,
                first,
                last,
                phone,
                ..
            } => contacts::AddContact {
                add_phone_privacy_exception: false,
                id: self.user(*user)?,
                first_name: first.clone(),
                last_name: last.clone(),
                phone: phone.clone(),
                note: None,
            }
            .to_bytes(),
            ReachWork::Flat { chat, on } => channels::ToggleViewForumAsMessages {
                channel: self.input_channel(*chat)?,
                enabled: *on,
            }
            .to_bytes(),
            ReachWork::Order { chat, topics } => messages::ReorderPinnedForumTopics {
                force: true,
                peer: self.input(*chat)?,
                order: topics.clone(),
            }
            .to_bytes(),
            ReachWork::Saved => {
                let (offset_date, offset_id, chat) = self.reach.from.unwrap_or_default();
                messages::GetSavedDialogs {
                    exclude_pinned: false,
                    parent_peer: None,
                    offset_date,
                    offset_id,
                    offset_peer: self.input(chat).unwrap_or(enums::InputPeer::Empty),
                    limit: SAVED,
                    hash: 0,
                }
                .to_bytes()
            }
            ReachWork::Tags => messages::GetSavedReactionTags {
                peer: None,
                hash: 0,
            }
            .to_bytes(),
            ReachWork::Check(_, hash) => {
                messages::CheckChatInvite { hash: hash.clone() }.to_bytes()
            }
            ReachWork::Join(_, hash) => {
                messages::ImportChatInvite { hash: hash.clone() }.to_bytes()
            }
            ReachWork::Phone(_, phone) => contacts::ResolvePhone {
                phone: phone.clone(),
            }
            .to_bytes(),
            ReachWork::Bot(_, name) => contacts::ResolveUsername {
                username: name.clone(),
                referer: None,
            }
            .to_bytes(),
            ReachWork::Query(ask) => messages::GetInlineBotResults {
                bot: self.user(ask.bot)?,
                peer: self.input(ask.chat)?,
                // Де людина, бот не дізнається ніколи: місця застосунок не знає й сам.
                geo_point: None,
                query: ask.text.clone(),
                offset: ask.from.clone(),
            }
            .to_bytes(),
            ReachWork::Pick(choice) => messages::SendInlineBotResult {
                silent: choice.quiet,
                background: false,
                clear_draft: true,
                hide_via: false,
                peer: self.input(choice.room.chat)?,
                reply_to: reply_to(choice.room.topic, choice.reply, choice.quote.as_deref()),
                random_id: choice.random,
                query_id: choice.query,
                id: choice.id.clone(),
                schedule_date: None,
                send_as: None,
                quick_reply_shortcut: None,
                allow_paid_stars: None,
            }
            .to_bytes(),
            ReachWork::People { room, text, .. } => match self.input_channel(room.chat) {
                Some(channel) => channels::GetParticipants {
                    channel,
                    filter: types::ChannelParticipantsMentions {
                        q: (!text.is_empty()).then(|| text.clone()),
                        top_msg_id: (room.topic != 0).then_some(room.topic),
                    }
                    .into(),
                    offset: 0,
                    limit: PEOPLE,
                    hash: 0,
                }
                .to_bytes(),
                // У простій групі учасників небагато, і сервер дає їх лише всіх разом.
                None => match self.input(room.chat)? {
                    enums::InputPeer::Chat(c) => {
                        messages::GetFullChat { chat_id: c.chat_id }.to_bytes()
                    }
                    _ => return None,
                },
            },
            ReachWork::Bots => contacts::GetTopPeers {
                correspondents: false,
                bots_pm: false,
                bots_inline: true,
                phone_calls: false,
                forward_users: false,
                forward_chats: false,
                groups: false,
                channels: false,
                bots_app: false,
                bots_guestchat: false,
                offset: 0,
                limit: PEOPLE,
                hash: 0,
            }
            .to_bytes(),
        })
    }

    fn say(&self, say: &Saying) -> Option<Vec<u8>> {
        let media = match &say.what {
            Goods::Person { phone, first, last } => types::InputMediaContact {
                phone_number: phone.clone(),
                first_name: first.clone(),
                last_name: last.clone(),
                vcard: String::new(),
            }
            .into(),
            Goods::Place(lat, long) => types::InputMediaGeoPoint {
                geo_point: reach::point(*lat, *long),
            }
            .into(),
        };
        let request = functions::messages::SendMedia {
            silent: false,
            background: false,
            clear_draft: false,
            noforwards: false,
            update_stickersets_order: false,
            invert_media: false,
            allow_paid_floodskip: false,
            peer: self.input(say.room.chat)?,
            reply_to: reply_to(say.room.topic, say.reply, say.quote.as_deref()),
            media,
            message: String::new(),
            random_id: say.random,
            reply_markup: None,
            entities: None,
            schedule_date: None,
            schedule_repeat_period: None,
            send_as: None,
            quick_reply_shortcut: None,
            effect: None,
            allow_paid_stars: None,
            suggested_post: None,
        };
        Some(request.to_bytes())
    }

    /// Сервер узяв це ще з першого разу, лише відповідь на той раз загубилась.
    pub(super) fn reach_taken(&mut self, work: &ReachWork) {
        if let ReachWork::Say(say) = work {
            self.told.push(said(say.asker, None));
        }
    }

    /// Сервер чи бот відповів.
    pub(super) fn reach_done(&mut self, work: &ReachWork, body: &[u8]) {
        let told = match work {
            ReachWork::Press { at, .. } => ReachTold::Pressed(*at, callback(body)),
            ReachWork::Login { at, .. } | ReachWork::Enter { at, .. } => {
                ReachTold::Pressed(*at, entrance(body))
            }
            ReachWork::Peer { at, .. } => ReachTold::Pressed(*at, Outcome::Done),
            ReachWork::Say(say) => return self.told.push(said(say.asker, None)),
            ReachWork::Thread { chat, id } => match self.thread((*chat, *id), body) {
                Some(told) => told,
                None => return self.reach_failed(work, ChatRefusal::Failed),
            },
            ReachWork::Befriend { chat, id, .. } => ReachTold::Befriended {
                chat: *chat,
                id: *id,
                done: true,
            },
            ReachWork::Flat { chat, on } => {
                let (chat, on) = (*chat, *on);
                return self.changes.push(Change::Flat { chat, on });
            }
            ReachWork::Order { chat, topics } => {
                return self.changes.push(Change::TopicPins {
                    chat: *chat,
                    order: topics.clone(),
                });
            }
            ReachWork::Saved => return self.saved_came(body),
            ReachWork::Tags => match tags(body) {
                Some(tags) => ReachTold::Tags(Some(tags)),
                None => return self.reach_failed(work, ChatRefusal::Failed),
            },
            ReachWork::Check(number, _) => self.checked(*number, body),
            ReachWork::Join(number, hash) => match self.came_in(*number, body) {
                Some(told) => told,
                // Чи впустили, видно зі самого запрошення.
                None => return self.add(Work::Reach(ReachWork::Check(*number, hash.clone()))),
            },
            ReachWork::Phone(number, _) => {
                let found = super::duty::resolved(body);
                let chat = found.as_ref().and_then(|found| parse::number(&found.peer));
                let peers = found.map(|found| self.met(&found.users, &found.chats));
                return self.tell_duty(DutyTold::Resolved {
                    number: *number,
                    chat,
                    peers: peers.unwrap_or_default(),
                });
            }
            ReachWork::Bot(number, _) => {
                let found = super::duty::resolved(body);
                let users = found.map(|found| found.users).unwrap_or_default();
                ReachTold::Bot {
                    number: *number,
                    bot: users.iter().find_map(caller),
                    peers: self.met(&users, &[]),
                    sure: true,
                }
            }
            ReachWork::Query(question) => {
                ReachTold::Results(question.number, results(question, body).map(Box::new))
            }
            // Надіслане принесе оновлення.
            ReachWork::Pick(_) => return,
            ReachWork::People { number, text, .. } => self.people(*number, text, body),
            ReachWork::Bots => {
                let users = match enums::contacts::TopPeers::from_bytes(body) {
                    Ok(enums::contacts::TopPeers::Peers(found)) => found.users,
                    _ => Vec::new(),
                };
                ReachTold::Bots {
                    bots: users.iter().filter_map(caller).take(HINTS_MAX).collect(),
                    peers: self.met(&users, &[]),
                }
            }
        };
        self.tell_reach(told);
    }

    fn thread(&mut self, post: (i64, i32), body: &[u8]) -> Option<ReachTold> {
        let enums::messages::DiscussionMessage::Message(found) =
            enums::messages::DiscussionMessage::from_bytes(body).ok()?;
        let me = self.me;
        let messages = found.messages.iter().filter_map(|m| parse::message(m, me));
        let messages: Vec<Message> = messages.collect();
        // Альбом — кілька повідомлень: гілка росте з першого.
        let first = messages.iter().min_by_key(|m| m.id)?;
        let room = Room {
            chat: first.chat,
            topic: first.id,
        };
        Some(ReachTold::Thread {
            thread: Box::new(Thread {
                post,
                room,
                top: found.max_id.unwrap_or(first.id).max(first.id),
                seen: found.read_inbox_max_id.unwrap_or(0).max(0),
                unread: found.unread_count.max(0).unsigned_abs(),
                messages,
            }),
            peers: self.met(&found.users, &found.chats),
        })
    }

    /// Частина розмов «Збереженого». Записуємо, лише дійшовши до кінця: доти невідомо, котрих
    /// уже немає.
    fn saved_came(&mut self, body: &[u8]) {
        use enums::messages::SavedDialogs as S;
        let (dialogs, messages, users, chats, whole) = match S::from_bytes(body) {
            Ok(S::Dialogs(d)) => (d.dialogs, d.messages, d.users, d.chats, true),
            Ok(S::Slice(d)) => (d.dialogs, d.messages, d.users, d.chats, false),
            Ok(S::NotModified(_)) => return self.tell_reach(ReachTold::Saved(true)),
            Err(_) => return self.tell_reach(ReachTold::Saved(false)),
        };
        self.peers(&users, &chats);
        let (me, was) = (self.me, self.reach.saved.len());
        let messages: Vec<Message> = messages
            .iter()
            .filter_map(|m| parse::message(m, me))
            .collect();
        for dialog in &dialogs {
            let enums::SavedDialog::Dialog(dialog) = dialog else {
                continue;
            };
            let Some(peer) = parse::number(&dialog.peer) else {
                continue;
            };
            if self.reach.saved.iter().any(|(known, ..)| *known == peer) {
                continue;
            }
            self.reach
                .saved
                .push((peer, dialog.top_message, dialog.pinned));
            let top = messages.iter().find(|m| m.id == dialog.top_message);
            self.reach.from = Some((top.map_or(0, |m| m.date), dialog.top_message, peer));
        }
        for message in messages {
            self.changes.push(Change::Page {
                room: me.into(),
                lo: message.id,
                next: message.id.saturating_add(1),
                messages: vec![message],
            });
        }
        let whole = whole || self.reach.saved.len() == was;
        if !whole && self.reach.saved.len() < SAVED_MAX {
            return self.push(Work::Reach(ReachWork::Saved));
        }
        self.reach.from = None;
        self.changes.push(Change::Saved {
            chat: me,
            all: std::mem::take(&mut self.reach.saved),
            whole,
        });
        self.tell_reach(ReachTold::Saved(true));
    }

    fn checked(&mut self, number: u32, body: &[u8]) -> ReachTold {
        let (what, peers) = match enums::ChatInvite::from_bytes(body) {
            Ok(enums::ChatInvite::Already(found)) => {
                let chats = [found.chat];
                self.peers(&[], &chats);
                let peers = self.met(&[], &chats);
                let chat = peers.first().map(|peer| peer.id);
                (chat.map_or(Invited::Failed, Invited::Chat), peers)
            }
            // Зазирнути в чат без вступу можна, але ненадовго: спершу хай людина вирішить.
            Ok(enums::ChatInvite::Peek(found)) => (
                reach::peek(&found.chat)
                    .map_or(Invited::Failed, |invite| Invited::Ask(Box::new(invite))),
                Vec::new(),
            ),
            Ok(enums::ChatInvite::Invite(found)) => {
                (Invited::Ask(Box::new(reach::invite(&found))), Vec::new())
            }
            Err(_) => (Invited::Failed, Vec::new()),
        };
        ReachTold::Invite {
            number,
            what,
            peers,
        }
    }

    /// Впустили. `None` — відповіді не розібрати.
    fn came_in(&mut self, number: u32, body: &[u8]) -> Option<ReachTold> {
        use enums::messages::ChatInviteJoinResult as Joined;
        let updates = match Joined::from_bytes(body).ok()? {
            Joined::Ok(done) => done.updates,
            Joined::WebView(_) => {
                return Some(ReachTold::Invite {
                    number,
                    what: Invited::Later,
                    peers: Vec::new(),
                });
            }
        };
        let (users, chats, said): (&[_], &[_], &[_]) = match &updates {
            enums::Updates::Updates(u) => (&u.users, &u.chats, &u.updates),
            enums::Updates::Combined(u) => (&u.users, &u.chats, &u.updates),
            _ => (&[], &[], &[]),
        };
        let peers = self.met(users, chats);
        // Поруч сервер може назвати й інші чати: канал групи, звідки переслане. Куди саме
        // впустили, каже оновлення, а перший у переліку — лише коли воно мовчить.
        let entered = said.iter().find_map(|update| match update {
            enums::Update::Channel(u) => Some(u.channel_id),
            _ => None,
        });
        let all = || chats.iter().filter_map(parse::chat).map(|peer| peer.id);
        let named = entered.and_then(|id| all().find(|chat| parse::bare(*chat) == Some(id)));
        let chat = named.or_else(|| all().next())?;
        self.heard(vec![super::UpdatesLike::Updates(updates)]);
        self.hidden.remove(&chat);
        self.peeks.insert(chat);
        Some(ReachTold::Invite {
            number,
            what: Invited::Chat(chat),
            peers,
        })
    }

    fn people(&mut self, number: u32, text: &str, body: &[u8]) -> ReachTold {
        use enums::channels::ChannelParticipants as P;
        let users = match P::from_bytes(body) {
            Ok(P::Participants(found)) => found.users,
            _ => match enums::messages::ChatFull::from_bytes(body) {
                Ok(enums::messages::ChatFull::Full(found)) => found.users,
                Err(_) => Vec::new(),
            },
        };
        let text = text.to_lowercase();
        let who = users.iter().filter_map(|user| match user {
            enums::User::User(u) if !u.deleted && !u.is_self => {
                let name = facts::name(u.username.as_ref(), u.usernames.as_ref());
                Some((parse::user_number(u.id)?, title(u), name))
            }
            _ => None,
        });
        // Проста група дає всіх: решту відсіюємо самі.
        let fits = |(_, title, name): &(i64, String, String)| {
            let title = title.to_lowercase();
            name.to_lowercase().starts_with(&text)
                || title.split_whitespace().any(|word| word.starts_with(&text))
                || title.starts_with(&text)
        };
        let who: Vec<_> = who.filter(fits).take(HINTS_MAX).collect();
        let named: Vec<enums::User> = users
            .into_iter()
            .filter(|user| {
                who.iter()
                    .any(|(id, ..)| parse::user_number(user.id()) == Some(*id))
            })
            .collect();
        ReachTold::People {
            number,
            who,
            peers: self.met(&named, &[]),
        }
    }

    /// Не вийшло, а на відповідь чекають.
    pub(super) fn reach_failed(&mut self, work: &ReachWork, why: ChatRefusal) {
        self.told.extend(work.lost(why));
    }

    /// Запити, які полетіли з цією синхронізацією: удруге їх не питають, тож відповідь на них — ця.
    pub(in crate::net) fn grounded(&mut self) -> Vec<Told> {
        let flies: Vec<u32> = self.reach.flights.drain(..).map(|f| f.number).collect();
        let lost = self.works.iter().filter(|q| flies.contains(&q.number));
        let lost = lost.filter_map(|q| match &q.work {
            Work::Reach(work) => work.lost(ChatRefusal::Offline),
            _ => None,
        });
        let lost = lost.collect();
        self.works.retain(|q| !flies.contains(&q.number));
        lost
    }

    /// Відмови, які кажуть більше, ніж «не вийшло». `true` — уже сказано.
    pub(super) fn reach_refused(&mut self, work: &ReachWork, error: &RpcError) -> bool {
        if let ReachWork::Bot(number, _) = work
            && matches!(
                error.name.as_str(),
                "USERNAME_NOT_OCCUPIED" | "USERNAME_INVALID"
            )
        {
            self.tell_reach(ReachTold::Bot {
                number: *number,
                bot: None,
                peers: Vec::new(),
                sure: true,
            });
            return true;
        }
        let (ReachWork::Check(number, hash) | ReachWork::Join(number, hash)) = work else {
            return false;
        };
        let what = match error.name.as_str() {
            "INVITE_REQUEST_SENT" => Invited::Requested,
            "INVITE_HASH_EXPIRED" | "INVITE_HASH_INVALID" | "INVITE_HASH_EMPTY" => Invited::Expired,
            "USERS_TOO_MUCH" | "CHANNELS_TOO_MUCH" => Invited::Full,
            "USER_ALREADY_PARTICIPANT" if matches!(work, ReachWork::Join(..)) => {
                self.add(Work::Reach(ReachWork::Check(*number, hash.clone())));
                return true;
            }
            _ => return false,
        };
        self.tell_reach(ReachTold::Invite {
            number: *number,
            what,
            peers: Vec::new(),
        });
        true
    }

    /// Оновлення, яким у базі не місце. `true` — це воно.
    pub(super) fn overhear_reach(&mut self, update: &enums::Update) -> bool {
        let told = match update {
            enums::Update::BotCommands(u) => {
                let (Some(chat), Some(bot)) =
                    (parse::number(&u.peer), parse::user_number(u.bot_id))
                else {
                    return true;
                };
                ReachTold::Helper {
                    chat,
                    bot,
                    menu: None,
                    commands: Some(reach::commands(&u.commands)),
                }
            }
            enums::Update::BotMenuButton(u) => {
                let Some(bot) = parse::user_number(u.bot_id) else {
                    return true;
                };
                ReachTold::Helper {
                    chat: 0,
                    bot,
                    menu: Some(menu(Some(&u.button), true)),
                    commands: None,
                }
            }
            enums::Update::SavedReactionTags => ReachTold::TagsStale,
            enums::Update::SavedDialogPinned(_) | enums::Update::PinnedSavedDialogs(_) => {
                self.add(Work::Reach(ReachWork::Saved));
                return true;
            }
            _ => return false,
        };
        self.tell_reach(told);
        true
    }
}

fn tags(body: &[u8]) -> Option<Vec<(Mark, String, u32)>> {
    let enums::messages::SavedReactionTags::Tags(found) =
        enums::messages::SavedReactionTags::from_bytes(body).ok()?
    else {
        return None;
    };
    let tags = found.tags.iter().filter_map(|tag| {
        let enums::SavedReactionTag::Tag(tag) = tag;
        let title = tag.title.as_deref().map(line).unwrap_or_default();
        let count = tag.count.max(0).unsigned_abs();
        Some((extra::mark(&tag.reaction)?, title, count))
    });
    Some(tags.take(TAGS_MAX).collect())
}
