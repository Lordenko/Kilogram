//! Реакції, голоси, відкладене, реклама, повні відомості про чат, бізнес-боти й посилання. Частина
//! [`Sync`].
//!
//! Усе це людина просить прямо, тож іде звичайною чергою. У базу з відповідей лягають лише самі
//! повідомлення: реклама, відкладене й картка чату живуть у пам'яті, доки їх показано.

use std::time::{Duration, Instant};

use grammers_mtsender::RpcError;
use grammers_tl_types::{Deserializable, Serializable, enums, functions, types};
use kg_ipc::{
    AdStep, BOT_CHATS_MAX, CHOICE_MAX, ChatRefusal, Content, LINE_MAX, SHOWN_MESSAGE_MAX,
    SPONSOR_MAX, URL_MAX, bot_chats, bot_rights, poll_bits,
};
use kg_store::chats::{Change, Mark, Message, Peer, Quote};

use super::reach::{Helper, helper};
use super::talk::reply_to;
use super::{Kind, Sync, Told, Work, later};
use crate::net::parse::{self, line};
use crate::net::scene::{self, Dress};
use crate::net::{extra, marks};

/// Як часто перепитувати про реакції показаних повідомлень: сервер просить не частіше ніж раз на
/// 15–30 секунд (`api/reactions`).
const REFRESH: Duration = Duration::from_secs(20);
/// Реклам за раз: більше UI не покаже, а сервер стільки й не дає.
const ADS_MAX: usize = 20;
/// Варіантів скарги.
const OPTIONS_MAX: usize = 50;
/// Чим сервер називає рекламу й варіант скарги; довше — не його.
const TOKEN_MAX: usize = 256;
/// Відкладених в одному чаті: більше сервер не приймає (`api/scheduled-messages`).
const LATER_MAX: usize = 100;
/// Підключених ботів: сервер бере одного, а кожен везе до двохсот імен.
const BOTS_MAX: usize = 5;
/// Ботів у групі: сервер більше й не пускає.
const HELPERS_MAX: usize = 20;

/// Нове опитування.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Ballot {
    /// Під яким номером UI чекає на відповідь.
    pub(crate) number: u32,
    pub(crate) chat: i64,
    pub(crate) topic: i32,
    pub(crate) random: i64,
    /// [`poll_bits`].
    pub(crate) flags: u32,
    pub(crate) correct: u8,
    pub(crate) solution: String,
    pub(crate) question: String,
    pub(crate) answers: Vec<String>,
}

/// Повідомлення на потім.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Postponed {
    /// Під яким номером UI чекає на відповідь.
    pub(crate) number: u32,
    pub(crate) chat: i64,
    pub(crate) topic: i32,
    pub(crate) reply: i32,
    pub(crate) quote: Option<Quote>,
    pub(crate) random: i64,
    pub(crate) date: i32,
    pub(crate) text: String,
    pub(crate) marks: Vec<u8>,
}

/// Підключення бізнес-бота.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Connection {
    pub(crate) bot: i64,
    pub(crate) rights: u32,
    pub(crate) who: u32,
    pub(crate) chosen: Vec<i64>,
    pub(crate) except: Vec<i64>,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum DutyWork {
    /// Просити сервер про попередній перегляд посилань (F28).
    Previews(bool),
    /// Чат, реакції якого час від часу перепитувати.
    Watch(Option<i64>),
    /// Чим узагалі можна реагувати.
    Marks,
    React {
        chat: i64,
        id: i32,
        marks: Vec<Mark>,
    },
    /// Перепитати про реакції.
    Reacted {
        chat: i64,
        ids: Vec<i32>,
    },
    Vote {
        chat: i64,
        id: i32,
        options: Vec<Vec<u8>>,
    },
    /// Закрити своє опитування; `poll` — яким його прислав сервер.
    ClosePoll {
        chat: i64,
        id: i32,
        poll: Vec<u8>,
    },
    NewPoll(Box<Ballot>),
    Later(i64),
    SendLater(Box<Postponed>),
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
    /// Повні відомості про чат.
    Full(i64),
    Protect {
        chat: i64,
        on: bool,
        /// Прохання співрозмовника, на яке це відповідь.
        request: Option<i32>,
    },
    Pause {
        chat: i64,
        on: bool,
    },
    Unmanage(i64),
    Bots,
    FindBot(String),
    Connect(Box<Connection>),
    Disconnect(i64),
    Ads(i64),
    /// Реклама до пошуку: його номер і слова.
    AdPeers(u32, String),
    AdSeen(Vec<u8>),
    AdClick {
        random: Vec<u8>,
        media: bool,
        full: bool,
    },
    AdReport {
        ad: u32,
        random: Vec<u8>,
        option: Vec<u8>,
    },
    /// Чат за @ім'ям; число — щоб упізнати відповідь.
    Resolve(u32, String),
    StartBot {
        bot: i64,
        param: String,
        random: i64,
    },
}

/// Чим у чаті можна реагувати.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Allowed {
    None,
    /// Усім; `true` — і своїми емодзі.
    All(bool),
    Some(Vec<Mark>),
}

/// Бізнес-бот, що керує чатом.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Manager {
    pub(crate) bot: i64,
    pub(crate) can_reply: bool,
    pub(crate) paused: bool,
    /// Де ним керувати.
    pub(crate) url: String,
}

/// Повні відомості про чат.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Full {
    pub(crate) about: String,
    pub(crate) members: u32,
    /// Дата-центр фото; 0 — фото немає.
    pub(crate) dc: i32,
    pub(crate) risk: bool,
    /// Захистили ми чи співрозмовник.
    pub(crate) guards: (bool, bool),
    pub(crate) later: bool,
    pub(crate) manager: Option<Manager>,
    pub(crate) allowed: Allowed,
    /// Скільки різних реакцій буває під одним повідомленням; 0 — чат не каже.
    pub(crate) unique: u16,
    /// Скільки учасників у мережі; 0 — сервер не сказав.
    pub(crate) online: u32,
    pub(crate) dress: Dress,
    /// Боти чату і їхні команди.
    pub(crate) helpers: Vec<Helper>,
}

/// Одна реклама.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Ad {
    pub(crate) random: Vec<u8>,
    pub(crate) url: String,
    pub(crate) recommended: bool,
    pub(crate) can_report: bool,
    pub(crate) title: String,
    pub(crate) text: String,
    pub(crate) marks: Vec<u8>,
    pub(crate) button: String,
    pub(crate) sponsor: String,
    pub(crate) more: String,
    pub(crate) color: i32,
    /// Чат; 0 — це не результат пошуку.
    pub(crate) chat: i64,
}

/// Підключений бот.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Connected {
    pub(crate) how: Connection,
    /// Названо всіх, кого назвав сервер.
    pub(crate) whole: bool,
    pub(crate) date: i32,
    pub(crate) device: String,
    pub(crate) location: String,
}

/// Відповідь сервера, якої в базі не буде.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum DutyTold {
    /// `true` — лише з Premium.
    Marks(Vec<(Mark, bool)>),
    /// Час перепитати про реакції цього чату.
    Stale(i64),
    /// На це прохання сервер відповів, хоч би як.
    Reacted {
        chat: i64,
        id: i32,
        marks: Vec<Mark>,
    },
    /// Чи взяв сервер те, на що UI чекає під цим номером.
    Posted {
        number: u32,
        why: Option<ChatRefusal>,
    },
    Later {
        chat: i64,
        /// `None` — не вийшло.
        messages: Option<Vec<Message>>,
    },
    LaterNew(Box<Message>),
    LaterGone {
        chat: i64,
        ids: Vec<i32>,
    },
    Full {
        chat: i64,
        full: Option<Box<Full>>,
    },
    Managed {
        chat: i64,
        manager: Option<Manager>,
    },
    /// Захист чату міняли: що тепер, скаже сервер.
    Guarded(i64),
    /// Людей із відповіді, як і нижче, везе сама новина: у базу вони лягають згодом (`AUDIT.md` C137).
    Bots {
        /// `None` — не вийшло.
        bots: Option<Vec<Connected>>,
        peers: Vec<Peer>,
    },
    FoundBot {
        bot: i64,
        business: bool,
        peers: Vec<Peer>,
    },
    Ads {
        chat: i64,
        between: u32,
        ads: Vec<Ad>,
        peers: Vec<Peer>,
    },
    AdPeers {
        number: u32,
        ads: Vec<Ad>,
        peers: Vec<Peer>,
    },
    AdReport {
        ad: u32,
        step: AdStep,
        title: String,
        options: Vec<(String, Vec<u8>)>,
    },
    Resolved {
        number: u32,
        chat: Option<i64>,
        peers: Vec<Peer>,
    },
}

// Реклама каже, які канали людина читає, а відкладене — що вона пише (інваріант 8).
impl std::fmt::Debug for DutyTold {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DutyTold(..)")
    }
}

/// Що з цього [`Sync`] пам'ятає сам.
#[derive(Default)]
pub(super) struct Duty {
    pub(super) previews: bool,
    /// Чат, реакції якого показано, і коли про них перепитати.
    watched: Option<(i64, Instant)>,
}

impl Duty {
    /// Картка й реклама показаного чату: зв'язок повернеться, а чат ще відкрито.
    pub(super) fn awaits(&self, work: &Work) -> bool {
        let Work::Duty(DutyWork::Full(chat) | DutyWork::Ads(chat)) = work else {
            return false;
        };
        self.watched.is_some_and(|(watched, _)| watched == *chat)
    }
}

impl DutyWork {
    pub(super) const fn kind(&self) -> Kind {
        match self {
            // Нагадує про них таймер, а не людина: їхня пауза решті заважати не мусить.
            Self::Reacted { .. } => Kind::Refresh,
            // Це ядро питає саме, щойно чат відкрили.
            Self::Full(_) | Self::Marks => Kind::Card,
            // На імена сервер скупий: пауза буває й на години.
            Self::Resolve(..) | Self::FindBot(_) => Kind::Names,
            Self::Ads(_) | Self::AdPeers(..) | Self::AdSeen(_) => Kind::Ads,
            Self::AdClick { .. } | Self::AdReport { .. } => Kind::Ads,
            _ => Kind::Other,
        }
    }

    /// Облік реклами — умова API: побачене й натиснуте без зв'язку сервер дізнається пізніше.
    pub(super) const fn lasts(&self) -> bool {
        matches!(self, Self::AdSeen(_) | Self::AdClick { .. })
    }

    /// Чи `old` уже ні до чого.
    pub(super) fn replaces(&self, old: &Self) -> bool {
        match (self, old) {
            (Self::Reacted { .. }, Self::Reacted { .. })
            | (Self::AdPeers(..), Self::AdPeers(..))
            | (Self::Resolve(..), Self::Resolve(..))
            | (Self::FindBot(_), Self::FindBot(_))
            | (Self::Marks, Self::Marks)
            | (Self::Bots, Self::Bots) => true,
            (Self::React { chat, id, .. }, Self::React { chat: c, id: i, .. }) => {
                (chat, id) == (c, i)
            }
            // Без зв'язку натискання чекають: досить одного на рекламу.
            (Self::AdClick { random, .. }, Self::AdClick { random: old, .. }) => random == old,
            (Self::Full(new), Self::Full(old))
            | (Self::Ads(new), Self::Ads(old))
            | (Self::Later(new), Self::Later(old)) => new == old,
            _ => false,
        }
    }

    /// Під яким номером UI чекає, чи взяв це сервер.
    pub(super) fn posting(&self) -> Option<u32> {
        match self {
            Self::NewPoll(new) => Some(new.number),
            Self::SendLater(new) => Some(new.number),
            _ => None,
        }
    }

    /// Чат, про який людині сказати «не вдалось»; `None` — вона цього не просила або дізнається
    /// інакше: [`Sync::duty_failed`].
    pub(super) const fn blames(&self) -> Option<i64> {
        match self {
            Self::React { chat, .. }
            | Self::Vote { chat, .. }
            | Self::ClosePoll { chat, .. }
            | Self::MoveLater { chat, .. }
            | Self::SendNow { chat, .. }
            | Self::DropLater { chat, .. }
            | Self::Protect { chat, .. }
            | Self::Pause { chat, .. }
            | Self::Unmanage(chat)
            | Self::StartBot { bot: chat, .. }
            | Self::Disconnect(chat) => Some(*chat),
            _ => None,
        }
    }

    /// Те саме для тих, чий чат у коробці.
    pub(super) fn blamed(&self) -> Option<i64> {
        match self {
            Self::NewPoll(ballot) => Some(ballot.chat),
            Self::SendLater(postponed) => Some(postponed.chat),
            Self::Connect(how) => Some(how.bot),
            other => other.blames(),
        }
    }
}

/// Боти чату; `of` — чия це картка, якщо самого бота.
fn helpers<'a>(
    all: impl Iterator<Item = &'a enums::BotInfo>,
    of: i64,
    users: &[enums::User],
) -> Vec<Helper> {
    let all = all.filter_map(|raw| helper(raw, of, users));
    all.take(HELPERS_MAX).collect()
}

/// Короткий запис сервера; довший — не його.
fn token(bytes: &[u8]) -> Option<Vec<u8>> {
    (!bytes.is_empty() && bytes.len() <= TOKEN_MAX).then(|| bytes.to_vec())
}

fn long(text: Option<&String>, max: usize) -> String {
    let text = text.map(|text| parse::cut(text.clone(), max));
    text.unwrap_or_default()
}

fn ad(raw: &enums::SponsoredMessage) -> Option<Ad> {
    let enums::SponsoredMessage::Message(raw) = raw;
    let text = parse::cut(raw.message.clone(), SHOWN_MESSAGE_MAX);
    let (marks, _) = marks::heard(&text, raw.entities.as_deref());
    let color = match &raw.color {
        Some(enums::PeerColor::Color(c)) => c.color,
        _ => None,
    };
    Some(Ad {
        random: token(&raw.random_id)?,
        url: Some(raw.url.clone()).filter(|url| url.len() <= URL_MAX)?,
        recommended: raw.recommended,
        can_report: raw.can_report,
        title: line(&raw.title),
        text,
        marks,
        button: line(&raw.button_text),
        sponsor: long(raw.sponsor_info.as_ref(), SPONSOR_MAX),
        more: long(raw.additional_info.as_ref(), SPONSOR_MAX),
        color: color.unwrap_or(-1),
        chat: 0,
    })
}

fn ad_peer(raw: &enums::SponsoredPeer) -> Option<Ad> {
    let enums::SponsoredPeer::Peer(raw) = raw;
    Some(Ad {
        random: token(&raw.random_id)?,
        url: String::new(),
        recommended: false,
        can_report: true,
        title: String::new(),
        text: String::new(),
        marks: Vec::new(),
        button: String::new(),
        sponsor: long(raw.sponsor_info.as_ref(), SPONSOR_MAX),
        more: long(raw.additional_info.as_ref(), SPONSOR_MAX),
        color: -1,
        chat: parse::number(&raw.peer)?,
    })
}

fn report(ad: u32, raw: enums::channels::SponsoredMessageReportResult) -> DutyTold {
    use enums::channels::SponsoredMessageReportResult as R;
    let (step, title, options) = match raw {
        R::ChooseOption(choose) => {
            let options = choose.options.iter().filter_map(|option| {
                let enums::SponsoredMessageReportOption::Option(option) = option;
                Some((line(&option.text), token(&option.option)?))
            });
            let options = options.take(OPTIONS_MAX).collect();
            (AdStep::Choose, line(&choose.title), options)
        }
        R::AdsHidden => (AdStep::Hidden, String::new(), Vec::new()),
        R::Reported => (AdStep::Done, String::new(), Vec::new()),
    };
    DutyTold::AdReport {
        ad,
        step,
        title,
        options,
    }
}

/// Хто керує чатом: обидва поля сервер присилає лише разом.
fn manager(raw: &enums::PeerSettings) -> Option<Manager> {
    let enums::PeerSettings::Settings(raw) = raw;
    let url = raw.business_bot_manage_url.clone();
    Some(Manager {
        bot: raw.business_bot_id?,
        can_reply: raw.business_bot_can_reply,
        paused: raw.business_bot_paused,
        url: url.filter(|url| url.len() <= URL_MAX)?,
    })
}

fn allowed(raw: Option<&enums::ChatReactions>) -> Allowed {
    match raw {
        None | Some(enums::ChatReactions::None) => Allowed::None,
        Some(enums::ChatReactions::All(all)) => Allowed::All(all.allow_custom),
        Some(enums::ChatReactions::Some(some)) => {
            let mut marks = extra::marks(&some.reactions);
            marks.truncate(CHOICE_MAX);
            Allowed::Some(marks)
        }
    }
}

fn photo_dc(photo: Option<&enums::Photo>) -> i32 {
    match photo {
        Some(enums::Photo::Photo(photo)) => photo.dc_id,
        _ => 0,
    }
}

type Right = (fn(&mut types::BusinessBotRights) -> &mut bool, u32);

const RIGHTS: [Right; 14] = [
    (|r| &mut r.reply, bot_rights::REPLY),
    (|r| &mut r.read_messages, bot_rights::READ),
    (|r| &mut r.delete_sent_messages, bot_rights::DELETE_SENT),
    (
        |r| &mut r.delete_received_messages,
        bot_rights::DELETE_RECEIVED,
    ),
    (|r| &mut r.edit_name, bot_rights::NAME),
    (|r| &mut r.edit_bio, bot_rights::BIO),
    (|r| &mut r.edit_profile_photo, bot_rights::PHOTO),
    (|r| &mut r.edit_username, bot_rights::USERNAME),
    (|r| &mut r.view_gifts, bot_rights::GIFTS),
    (|r| &mut r.sell_gifts, bot_rights::SELL_GIFTS),
    (|r| &mut r.change_gift_settings, bot_rights::GIFT_SETTINGS),
    (
        |r| &mut r.transfer_and_upgrade_gifts,
        bot_rights::MOVE_GIFTS,
    ),
    (|r| &mut r.transfer_stars, bot_rights::STARS),
    (|r| &mut r.manage_stories, bot_rights::STORIES),
];

pub(super) fn no_rights() -> types::BusinessBotRights {
    types::BusinessBotRights {
        reply: false,
        read_messages: false,
        delete_sent_messages: false,
        delete_received_messages: false,
        edit_name: false,
        edit_bio: false,
        edit_profile_photo: false,
        edit_username: false,
        view_gifts: false,
        sell_gifts: false,
        change_gift_settings: false,
        transfer_and_upgrade_gifts: false,
        transfer_stars: false,
        manage_stories: false,
    }
}

fn connected(raw: &enums::ConnectedBot) -> Connected {
    let enums::ConnectedBot::Bot(raw) = raw;
    let enums::BusinessBotRights::Rights(rights) = &raw.rights;
    let enums::BusinessBotRecipients::Recipients(who) = &raw.recipients;
    let mut rights = rights.clone();
    let rights = RIGHTS
        .iter()
        .filter(|(right, _)| *right(&mut rights))
        .fold(0, |all, (_, bit)| all | bit);
    let kinds = [
        (who.existing_chats, bot_chats::EXISTING),
        (who.new_chats, bot_chats::NEW),
        (who.contacts, bot_chats::CONTACTS),
        (who.non_contacts, bot_chats::STRANGERS),
        (who.exclude_selected, bot_chats::EXCEPT),
    ];
    let kinds = kinds.iter().filter(|(on, _)| *on);
    let people = |all: Option<&Vec<i64>>| -> Vec<i64> {
        let all = all.into_iter().flatten().copied();
        all.take(BOT_CHATS_MAX).collect()
    };
    let text = |text: Option<&String>| text.map(|text| line(text)).unwrap_or_default();
    let fits = |all: Option<&Vec<i64>>| all.is_none_or(|all| all.len() <= BOT_CHATS_MAX);
    Connected {
        whole: fits(who.users.as_ref()) && fits(who.exclude_users.as_ref()),
        how: Connection {
            bot: raw.bot_id,
            rights,
            who: kinds.fold(0, |all, (_, bit)| all | bit),
            chosen: people(who.users.as_ref()),
            except: people(who.exclude_users.as_ref()),
        },
        date: raw.date.unwrap_or(0).max(0),
        device: text(raw.device.as_ref()),
        location: text(raw.location.as_ref()),
    }
}

fn plain(text: &str) -> enums::TextWithEntities {
    types::TextWithEntities {
        text: text.to_owned(),
        entities: Vec::new(),
    }
    .into()
}

fn poll_media(poll: types::Poll, correct: Option<Vec<i32>>, solution: &str) -> enums::InputMedia {
    let explained = !solution.is_empty();
    types::InputMediaPoll {
        poll: poll.into(),
        correct_answers: correct,
        attached_media: None,
        solution: explained.then(|| solution.to_owned()),
        solution_entities: explained.then(Vec::new),
        solution_media: None,
    }
    .into()
}

fn ballot(new: &Ballot) -> enums::InputMedia {
    let has = |bit| new.flags & bit != 0;
    let answers = new.answers.iter().map(|text| {
        types::InputPollAnswer {
            text: plain(text),
            media: None,
        }
        .into()
    });
    let poll = types::Poll {
        id: 0,
        closed: false,
        public_voters: has(poll_bits::PUBLIC),
        multiple_choice: has(poll_bits::MULTIPLE),
        quiz: has(poll_bits::QUIZ),
        open_answers: false,
        revoting_disabled: false,
        shuffle_answers: false,
        hide_results_until_close: false,
        creator: false,
        subscribers_only: false,
        question: plain(&new.question),
        answers: answers.collect(),
        close_period: None,
        close_date: None,
        countries_iso2: None,
        hash: 0,
    };
    let correct = has(poll_bits::QUIZ).then(|| vec![i32::from(new.correct)]);
    poll_media(poll, correct, &new.solution)
}

impl Sync {
    /// Те, що до черги не йде: `true` — уже зроблено.
    pub(super) fn add_duty(&mut self, work: &DutyWork) -> bool {
        match work {
            DutyWork::Previews(on) => self.duty.previews = *on,
            DutyWork::Watch(chat) => {
                self.duty.watched = chat.map(|chat| (chat, later(REFRESH)));
            }
            work => {
                self.works
                    .retain(|q| !matches!(&q.work, Work::Duty(old) if work.replaces(old)));
                return false;
            }
        }
        true
    }

    /// Коли перепитати про реакції. Доки людини немає, ні про що не питаємо.
    pub(super) fn duty_deadline(&self) -> Option<Instant> {
        let (_, at) = self.duty.watched.filter(|_| self.is_present())?;
        Some(at)
    }

    pub(super) fn duty_due(&mut self, now: Instant) {
        if !self.is_present() {
            return;
        }
        if let Some((chat, at)) = &mut self.duty.watched
            && *at <= now
        {
            *at = later(REFRESH);
            let stale = DutyTold::Stale(*chat);
            self.tell_duty(stale);
        }
    }

    pub(super) fn tell_duty(&mut self, told: DutyTold) {
        self.told.push(Told::Duty(Box::new(told)));
    }

    pub(super) fn duty_request(&self, work: &DutyWork) -> Option<Vec<u8>> {
        use functions::{account, channels, contacts, messages, users};
        Some(match work {
            // Ці в черзі не бувають.
            DutyWork::Previews(_) | DutyWork::Watch(_) => return None,
            DutyWork::Marks => messages::GetAvailableReactions { hash: 0 }.to_bytes(),
            DutyWork::React { chat, id, marks } => messages::SendReaction {
                big: false,
                add_to_recent: true,
                peer: self.input(*chat)?,
                msg_id: *id,
                reaction: Some(marks.iter().map(extra::reaction).collect()),
            }
            .to_bytes(),
            DutyWork::Reacted { chat, ids } => messages::GetMessagesReactions {
                peer: self.input(*chat)?,
                id: ids.clone(),
            }
            .to_bytes(),
            DutyWork::Vote { chat, id, options } => messages::SendVote {
                peer: self.input(*chat)?,
                msg_id: *id,
                options: options.clone(),
            }
            .to_bytes(),
            DutyWork::ClosePoll { chat, id, poll } => {
                let enums::Poll::Poll(poll) = enums::Poll::from_bytes(poll).ok()?;
                let closed = types::Poll {
                    closed: true,
                    ..poll
                };
                messages::EditMessage {
                    no_webpage: true,
                    invert_media: false,
                    peer: self.input(*chat)?,
                    id: *id,
                    message: None,
                    media: Some(poll_media(closed, None, "")),
                    reply_markup: None,
                    entities: None,
                    schedule_date: None,
                    schedule_repeat_period: None,
                    quick_reply_shortcut_id: None,
                    rich_message: None,
                }
                .to_bytes()
            }
            DutyWork::NewPoll(new) => messages::SendMedia {
                silent: false,
                background: false,
                clear_draft: false,
                noforwards: false,
                update_stickersets_order: false,
                invert_media: false,
                allow_paid_floodskip: false,
                peer: self.input(new.chat)?,
                reply_to: reply_to(new.topic, 0, None),
                media: ballot(new),
                message: String::new(),
                random_id: new.random,
                reply_markup: None,
                entities: None,
                schedule_date: None,
                schedule_repeat_period: None,
                send_as: None,
                quick_reply_shortcut: None,
                effect: None,
                allow_paid_stars: None,
                suggested_post: None,
            }
            .to_bytes(),
            DutyWork::Later(chat) => messages::GetScheduledHistory {
                peer: self.input(*chat)?,
                hash: 0,
            }
            .to_bytes(),
            DutyWork::SendLater(new) => messages::SendMessage {
                no_webpage: !self.duty.previews,
                silent: false,
                background: false,
                clear_draft: true,
                noforwards: false,
                update_stickersets_order: false,
                invert_media: false,
                allow_paid_floodskip: false,
                peer: self.input(new.chat)?,
                reply_to: reply_to(new.topic, new.reply, new.quote.as_ref()),
                message: new.text.clone(),
                random_id: new.random,
                reply_markup: None,
                entities: marks::said(&new.text, &new.marks, |user| self.user(user)),
                schedule_date: Some(new.date),
                schedule_repeat_period: None,
                send_as: None,
                quick_reply_shortcut: None,
                effect: None,
                allow_paid_stars: None,
                suggested_post: None,
                rich_message: None,
            }
            .to_bytes(),
            DutyWork::MoveLater { chat, id, date } => messages::EditMessage {
                no_webpage: !self.duty.previews,
                invert_media: false,
                peer: self.input(*chat)?,
                id: *id,
                message: None,
                media: None,
                reply_markup: None,
                entities: None,
                schedule_date: Some(*date),
                schedule_repeat_period: None,
                quick_reply_shortcut_id: None,
                rich_message: None,
            }
            .to_bytes(),
            DutyWork::SendNow { chat, id } => messages::SendScheduledMessages {
                peer: self.input(*chat)?,
                id: vec![*id],
            }
            .to_bytes(),
            DutyWork::DropLater { chat, id } => messages::DeleteScheduledMessages {
                peer: self.input(*chat)?,
                id: vec![*id],
            }
            .to_bytes(),
            DutyWork::Full(chat) => match self.input(*chat)? {
                enums::InputPeer::Chat(c) => {
                    messages::GetFullChat { chat_id: c.chat_id }.to_bytes()
                }
                enums::InputPeer::Channel(_) => channels::GetFullChannel {
                    channel: self.input_channel(*chat)?,
                }
                .to_bytes(),
                _ => users::GetFullUser {
                    id: self.user(*chat)?,
                }
                .to_bytes(),
            },
            DutyWork::Protect { chat, on, request } => messages::ToggleNoForwards {
                peer: self.input(*chat)?,
                enabled: *on,
                request_msg_id: *request,
            }
            .to_bytes(),
            DutyWork::Pause { chat, on } => account::ToggleConnectedBotPaused {
                peer: self.input(*chat)?,
                paused: *on,
            }
            .to_bytes(),
            DutyWork::Unmanage(chat) => account::DisablePeerConnectedBot {
                peer: self.input(*chat)?,
            }
            .to_bytes(),
            DutyWork::Bots => account::GetConnectedBots {}.to_bytes(),
            DutyWork::FindBot(name) | DutyWork::Resolve(_, name) => contacts::ResolveUsername {
                username: name.clone(),
                referer: None,
            }
            .to_bytes(),
            DutyWork::Connect(how) => self.connect(how)?,
            DutyWork::Disconnect(bot) => account::UpdateConnectedBot {
                deleted: true,
                rights: None,
                bot: self.user(*bot)?,
                recipients: types::InputBusinessBotRecipients {
                    existing_chats: false,
                    new_chats: false,
                    contacts: false,
                    non_contacts: false,
                    exclude_selected: false,
                    users: None,
                    exclude_users: None,
                }
                .into(),
            }
            .to_bytes(),
            DutyWork::Ads(chat) => messages::GetSponsoredMessages {
                peer: self.input(*chat)?,
                msg_id: None,
            }
            .to_bytes(),
            DutyWork::AdPeers(_, query) => {
                contacts::GetSponsoredPeers { q: query.clone() }.to_bytes()
            }
            DutyWork::AdSeen(random) => messages::ViewSponsoredMessage {
                random_id: random.clone(),
            }
            .to_bytes(),
            DutyWork::AdClick {
                random,
                media,
                full,
            } => messages::ClickSponsoredMessage {
                media: *media,
                fullscreen: *full,
                random_id: random.clone(),
            }
            .to_bytes(),
            DutyWork::AdReport { random, option, .. } => messages::ReportSponsoredMessage {
                random_id: random.clone(),
                option: option.clone(),
            }
            .to_bytes(),
            DutyWork::StartBot { bot, param, random } => messages::StartBot {
                bot: self.user(*bot)?,
                peer: self.input(*bot)?,
                random_id: *random,
                start_param: param.clone(),
            }
            .to_bytes(),
        })
    }

    fn connect(&self, how: &Connection) -> Option<Vec<u8>> {
        let mut rights = no_rights();
        for (right, bit) in RIGHTS {
            *right(&mut rights) = how.rights & bit != 0;
        }
        let has = |bit| how.who & bit != 0;
        // Кого ми не знаємо, того сервер не взяв би, а мовчки викинути вилученого — це пустити бота
        // до чату, який людина закрила.
        let people = |all: &[i64]| -> Option<Vec<enums::InputUser>> {
            all.iter().map(|user| self.user(*user)).collect()
        };
        let named = |all: Vec<enums::InputUser>| (!all.is_empty()).then_some(all);
        let request = functions::account::UpdateConnectedBot {
            deleted: false,
            rights: Some(rights.into()),
            bot: self.user(how.bot)?,
            recipients: types::InputBusinessBotRecipients {
                existing_chats: has(bot_chats::EXISTING),
                new_chats: has(bot_chats::NEW),
                contacts: has(bot_chats::CONTACTS),
                non_contacts: has(bot_chats::STRANGERS),
                exclude_selected: has(bot_chats::EXCEPT),
                users: named(people(&how.chosen)?),
                exclude_users: named(people(&how.except)?),
            }
            .into(),
        };
        Some(request.to_bytes())
    }

    /// Сервер зробив.
    pub(super) fn duty_done(&mut self, work: &DutyWork, body: &[u8]) {
        let told = match work {
            DutyWork::Marks => {
                use enums::messages::AvailableReactions as A;
                let Ok(A::Reactions(all)) = A::from_bytes(body) else {
                    return self.duty_failed(work, ChatRefusal::Failed);
                };
                let active = all.reactions.iter().filter_map(|one| {
                    let enums::AvailableReaction::Reaction(one) = one;
                    let emoji = parse::one_line(&one.reaction, LINE_MAX);
                    let usable = !one.inactive && !emoji.is_empty();
                    usable.then_some((Mark::Emoji(emoji), one.premium))
                });
                DutyTold::Marks(active.take(CHOICE_MAX).collect())
            }
            DutyWork::Later(chat) => {
                let Ok(found) = enums::messages::Messages::from_bytes(body) else {
                    return self.duty_failed(work, ChatRefusal::Failed);
                };
                let me = self.me;
                let messages = self.unpacked(found).map(|(messages, _)| messages);
                let messages = messages.iter().flatten().take(LATER_MAX);
                DutyTold::Later {
                    chat: *chat,
                    messages: Some(messages.filter_map(|m| parse::message(m, me)).collect()),
                }
            }
            DutyWork::Full(chat) => match self.full(body) {
                Some(full) => {
                    // У групи й каналу про це каже сам їхній об'єкт.
                    if *chat > 0 {
                        self.changes.push(Change::Guarded {
                            chat: *chat,
                            on: full.guards.0 || full.guards.1,
                        });
                    }
                    DutyTold::Full {
                        chat: *chat,
                        full: Some(Box::new(full)),
                    }
                }
                None => return self.duty_failed(work, ChatRefusal::Failed),
            },
            // Нових полів сервер у відповіді не каже.
            DutyWork::Protect { chat, .. } => DutyTold::Guarded(*chat),
            DutyWork::Pause { chat, .. } | DutyWork::Unmanage(chat) => {
                return self.add(Work::Duty(DutyWork::Full(*chat)));
            }
            DutyWork::Bots => {
                let Ok(enums::account::ConnectedBots::Bots(all)) =
                    enums::account::ConnectedBots::from_bytes(body)
                else {
                    return self.duty_failed(work, ChatRefusal::Failed);
                };
                self.peers(&all.users, &[]);
                let bots = all.connected_bots.iter().take(BOTS_MAX);
                DutyTold::Bots {
                    bots: Some(bots.map(connected).collect()),
                    peers: self.met(&all.users, &[]),
                }
            }
            DutyWork::Connect(_) | DutyWork::Disconnect(_) => {
                return self.add(Work::Duty(DutyWork::Bots));
            }
            DutyWork::FindBot(_) => {
                let Some(found) = resolved(body) else {
                    return self.duty_failed(work, ChatRefusal::Failed);
                };
                let business = found.users.iter().find_map(|user| match user {
                    enums::User::User(u) if u.bot => Some((u.id, u.bot_business)),
                    _ => None,
                });
                // Підключити можна лише того, до кого вміємо звернутись.
                self.peers(&found.users, &[]);
                let (bot, business) = business.unwrap_or((0, false));
                DutyTold::FoundBot {
                    bot,
                    business,
                    peers: self.met(&found.users, &[]),
                }
            }
            DutyWork::Resolve(number, _) => {
                let Some(found) = resolved(body) else {
                    return self.duty_failed(work, ChatRefusal::Failed);
                };
                DutyTold::Resolved {
                    number: *number,
                    chat: parse::number(&found.peer),
                    peers: self.met(&found.users, &found.chats),
                }
            }
            DutyWork::Ads(chat) => {
                use enums::messages::SponsoredMessages as S;
                match S::from_bytes(body) {
                    Ok(S::Messages(found)) => DutyTold::Ads {
                        chat: *chat,
                        between: found
                            .posts_between
                            .and_then(|n| u32::try_from(n).ok())
                            .unwrap_or(0),
                        ads: found.messages.iter().filter_map(ad).take(ADS_MAX).collect(),
                        peers: self.met(&found.users, &found.chats),
                    },
                    Ok(S::Empty) => DutyTold::Ads {
                        chat: *chat,
                        between: 0,
                        ads: Vec::new(),
                        peers: Vec::new(),
                    },
                    Err(_) => return,
                }
            }
            DutyWork::AdPeers(number, _) => {
                use enums::contacts::SponsoredPeers as S;
                match S::from_bytes(body) {
                    Ok(S::Peers(found)) => DutyTold::AdPeers {
                        number: *number,
                        ads: found
                            .peers
                            .iter()
                            .filter_map(ad_peer)
                            .take(ADS_MAX)
                            .collect(),
                        peers: self.met(&found.users, &found.chats),
                    },
                    _ => return,
                }
            }
            DutyWork::AdReport { ad, .. } => {
                match enums::channels::SponsoredMessageReportResult::from_bytes(body) {
                    Ok(raw) => report(*ad, raw),
                    Err(_) => return self.duty_failed(work, ChatRefusal::Failed),
                }
            }
            DutyWork::React { chat, id, marks } => DutyTold::Reacted {
                chat: *chat,
                id: *id,
                marks: marks.clone(),
            },
            DutyWork::NewPoll(_) | DutyWork::SendLater(_) => match work.posting() {
                Some(number) => DutyTold::Posted { number, why: None },
                None => return,
            },
            // Решту скажуть оновлення з відповіді.
            DutyWork::Previews(_)
            | DutyWork::Watch(_)
            | DutyWork::Reacted { .. }
            | DutyWork::Vote { .. }
            | DutyWork::ClosePoll { .. }
            | DutyWork::MoveLater { .. }
            | DutyWork::SendNow { .. }
            | DutyWork::DropLater { .. }
            | DutyWork::AdSeen(_)
            | DutyWork::AdClick { .. }
            | DutyWork::StartBot { .. } => return,
        };
        self.tell_duty(told);
    }

    fn full(&mut self, body: &[u8]) -> Option<Full> {
        if let Ok(enums::users::UserFull::Full(found)) = enums::users::UserFull::from_bytes(body) {
            self.peers(&found.users, &found.chats);
            let enums::UserFull::Full(user) = &found.full_user;
            let photos = [
                &user.personal_photo,
                &user.profile_photo,
                &user.fallback_photo,
            ];
            let photo = photos.into_iter().flatten().next();
            return Some(Full {
                about: long(user.about.as_ref(), SHOWN_MESSAGE_MAX),
                members: 0,
                dc: photo_dc(photo),
                risk: user.unofficial_security_risk,
                guards: (user.noforwards_my_enabled, user.noforwards_peer_enabled),
                later: user.has_scheduled,
                manager: manager(&user.settings),
                // Удвох можна все, що взагалі буває.
                allowed: Allowed::All(true),
                unique: 0,
                online: 0,
                dress: scene::personal(user),
                helpers: helpers(user.bot_info.iter(), user.id, &found.users),
            });
        }
        let enums::messages::ChatFull::Full(found) =
            enums::messages::ChatFull::from_bytes(body).ok()?;
        self.peers(&found.users, &found.chats);
        let few = |count: Option<i32>| count.and_then(|n| u16::try_from(n).ok()).unwrap_or(0);
        Some(match &found.full_chat {
            enums::ChatFull::Full(chat) => {
                let members = match &chat.participants {
                    enums::ChatParticipants::Participants(all) => all.participants.len(),
                    enums::ChatParticipants::Forbidden(_) => 0,
                };
                Full {
                    about: long(Some(&chat.about), SHOWN_MESSAGE_MAX),
                    members: u32::try_from(members).unwrap_or(0),
                    dc: photo_dc(chat.chat_photo.as_ref()),
                    risk: false,
                    guards: (false, false),
                    later: chat.has_scheduled,
                    manager: None,
                    allowed: allowed(chat.available_reactions.as_ref()),
                    unique: few(chat.reactions_limit),
                    online: 0,
                    dress: scene::common(chat.theme_emoticon.as_deref(), None),
                    helpers: helpers(chat.bot_info.iter().flatten(), 0, &found.users),
                }
            }
            enums::ChatFull::ChannelFull(chat) => Full {
                about: long(Some(&chat.about), SHOWN_MESSAGE_MAX),
                members: chat
                    .participants_count
                    .and_then(|n| u32::try_from(n).ok())
                    .unwrap_or(0),
                dc: photo_dc(Some(&chat.chat_photo)),
                risk: false,
                guards: (false, false),
                later: chat.has_scheduled,
                manager: None,
                allowed: allowed(chat.available_reactions.as_ref()),
                unique: few(chat.reactions_limit),
                online: chat.online_count.unwrap_or(0).max(0).unsigned_abs(),
                dress: scene::common(chat.theme_emoticon.as_deref(), chat.wallpaper.as_ref()),
                helpers: helpers(chat.bot_info.iter(), 0, &found.users),
            },
            _ => return None,
        })
    }

    /// Не вийшло, а UI чекає на відповідь саме про це.
    pub(super) fn duty_failed(&mut self, work: &DutyWork, why: ChatRefusal) {
        let told = match work {
            DutyWork::React { chat, id, marks } => DutyTold::Reacted {
                chat: *chat,
                id: *id,
                marks: marks.clone(),
            },
            DutyWork::NewPoll(_) | DutyWork::SendLater(_) => match work.posting() {
                Some(number) => DutyTold::Posted {
                    number,
                    why: Some(why),
                },
                None => return,
            },
            DutyWork::Later(chat) => DutyTold::Later {
                chat: *chat,
                messages: None,
            },
            DutyWork::Full(chat) => DutyTold::Full {
                chat: *chat,
                full: None,
            },
            DutyWork::Bots => DutyTold::Bots {
                bots: None,
                peers: Vec::new(),
            },
            DutyWork::FindBot(_) => DutyTold::FoundBot {
                bot: 0,
                business: false,
                peers: Vec::new(),
            },
            DutyWork::Resolve(number, _) => DutyTold::Resolved {
                number: *number,
                chat: None,
                peers: Vec::new(),
            },
            DutyWork::Marks => DutyTold::Marks(Vec::new()),
            DutyWork::AdReport { ad, .. } => DutyTold::AdReport {
                ad: *ad,
                step: AdStep::Failed,
                title: String::new(),
                options: Vec::new(),
            },
            _ => return,
        };
        self.tell_duty(told);
    }

    /// Відмови, які кажуть більше, ніж «не вийшло». `true` — уже сказано.
    pub(super) fn duty_refused(&mut self, work: &DutyWork, error: &RpcError) -> bool {
        let DutyWork::AdReport { ad, .. } = work else {
            return false;
        };
        let step = match error.name.as_str() {
            "AD_EXPIRED" => AdStep::Expired,
            "PREMIUM_ACCOUNT_REQUIRED" => AdStep::Premium,
            _ => return false,
        };
        self.tell_duty(DutyTold::AdReport {
            ad: *ad,
            step,
            title: String::new(),
            options: Vec::new(),
        });
        true
    }

    /// Захист чату змінився: знати про це треба ще до того, як сервер назве, хто його ввімкнув.
    fn guarded(&mut self, message: &enums::Message) {
        let enums::Message::Service(m) = message else {
            return;
        };
        let enums::MessageAction::NoForwardsToggle(toggle) = &m.action else {
            return;
        };
        let Some(chat) = parse::number(&m.peer_id) else {
            return;
        };
        let on = toggle.new_value;
        self.changes.push(Change::Guarded { chat, on });
        // Прохання, на яке відповіли, більше не чекає, а сервер про це окремо не каже.
        if let Some(enums::MessageReplyHeader::Header(h)) = &m.reply_to
            && let Some(id) = h.reply_to_msg_id
        {
            self.changes.push(Change::Detail {
                chat,
                id,
                content: Content::GuardAsked.code(),
                detail: "1".into(),
            });
        }
        self.tell_duty(DutyTold::Guarded(chat));
    }

    /// Оновлення, яким у базі не місце. `true` — це воно.
    pub(super) fn overhear_duty(&mut self, update: &enums::Update) -> bool {
        if let enums::Update::NewMessage(u) = update {
            self.guarded(&u.message);
            return false;
        }
        let told = match update {
            enums::Update::PeerSettings(u) => {
                let Some(chat) = parse::number(&u.peer) else {
                    return true;
                };
                DutyTold::Managed {
                    chat,
                    manager: manager(&u.settings),
                }
            }
            enums::Update::NewScheduledMessage(u) => {
                let Some(message) = parse::message(&u.message, self.me) else {
                    return true;
                };
                DutyTold::LaterNew(Box::new(message))
            }
            enums::Update::DeleteScheduledMessages(u) => {
                let Some(chat) = parse::number(&u.peer) else {
                    return true;
                };
                DutyTold::LaterGone {
                    chat,
                    ids: u.messages.clone(),
                }
            }
            _ => return false,
        };
        self.tell_duty(told);
        true
    }
}

pub(super) fn resolved(body: &[u8]) -> Option<types::contacts::ResolvedPeer> {
    let enums::contacts::ResolvedPeer::Peer(found) =
        enums::contacts::ResolvedPeer::from_bytes(body).ok()?;
    Some(found)
}
