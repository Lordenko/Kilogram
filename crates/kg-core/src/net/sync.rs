//! Чати на сервері: що спитати далі і що з відповіді записати. Сама нічого не надсилає й не
//! чекає — це робить `online`: бере [`Sync::next`], віддає відповідь у [`Sync::answered`], а все,
//! що треба записати, забирає в [`Sync::flush`]. Тож обірвати її можна будь-де.
//!
//! **Порядок:** стан → різниця скриньки → те, чого чекає людина → різниці каналів → чати, про які
//! треба перепитати → список чатів. Повідомлення з черги йдуть після різниці: вона могла вже
//! принести їм номери, якщо відповідь на них загубилась.
//!
//! Право звертатись (`access_hash`), стан і черга живуть лише поки профіль відкрито: блокування
//! кидає `Sync` цілком.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use grammers_mtsender::RpcError;
use grammers_session::types::{ChannelState as Channel, PeerId, PeerKind, UpdatesState};
use grammers_session::updates::{MessageBoxes, PrematureEndReason, UpdatesLike};
use grammers_tl_types::{Deserializable, Serializable, enums, functions, types};
use kg_ipc::{ChatRefusal, Content, TypingAct};
use kg_store::chats::{
    Change, ChannelState, Hush, Load, Outgoing, Room, Snapshot, SyncState, peer_flags, secret_id,
};

pub(crate) use self::act::{ActTold, ActWork, Invitation, Invite};
use self::duty::Duty;
#[cfg(test)]
pub(crate) use self::duty::Manager;
pub(crate) use self::duty::{
    Ad, Allowed, Ballot, Connected, Connection, DutyTold, DutyWork, Full, Postponed,
};
use self::reach::Reach;
pub(crate) use self::reach::{
    Asker, Button, Caller, Choice, Goods, Helper, Invited, Item, Outcome, Question, ReachTold,
    ReachWork, Results, Saying, Thread,
};
pub(crate) use self::scene::{SceneTold, SceneWork};
use self::search::Searching;
pub(crate) use self::search::{Found, Search, SearchWork};
pub(crate) use self::stock::{Origin, Query, StockTold, StockWork, Then};
pub(super) use self::talk::TalkAsk;
pub(crate) use self::talk::{Notice, TalkWork, TopicEdit};
use self::talk::{Talk, reply_to};
use super::files::Uploaded;
use super::marks;
use super::parse::{self, bare};
use super::scene as look;
use super::secret::{self, SecretWork};

mod act;
mod duty;
mod reach;
mod scene;
mod search;
pub(super) mod stock;
mod talk;

/// Чатів на сторінку списку.
const DIALOGS: i32 = 100;
/// Повідомлень на сторінку історії.
const HISTORY: i32 = 50;
/// Оновлень каналу за раз; більше звичайним акаунтам не можна.
const CHANNEL_UPDATES: i32 = 100;
/// Про скільки чатів питати разом.
const PEEKS: usize = 50;
/// Скільки робіт чекає разом, крім надсилання: йому межу ставить база.
const WORKS_MAX: usize = 256;
/// Пауза після збою сервера.
const TROUBLE: Duration = Duration::from_secs(5);
/// Список чатів не розібрати: питати знову немає сенсу довго.
const HOPELESS: Duration = Duration::from_secs(15 * 60);
/// Відмови, після яких каналу в нас більше немає.
const LOST: [&str; 4] = [
    "CHANNEL_INVALID",
    "CHANNEL_PRIVATE",
    "CHANNEL_PUBLIC_GROUP_NA",
    "USER_BANNED_IN_CHANNEL",
];
/// Стільки обривів на одному запиті — уже не збіг.
const BROKEN_MAX: u8 = 3;
/// «Набирає» живе на екрані співрозмовника 6 секунд: старе вже неправда.
const TYPING: Duration = Duration::from_secs(5);

/// Чого хоче людина.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Work {
    Send(Outgoing),
    /// Ненадіслане прибрано.
    Cancel(i64),
    /// Файл повідомлення `random` уже на сервері.
    Uploaded {
        random: i64,
        file: Uploaded,
    },
    /// Файла цього повідомлення не буде.
    NotUploaded(i64),
    /// Одноразове відкрито.
    Opened(i32),
    /// Чуже голосове прослухано.
    Heard {
        chat: i64,
        id: i32,
    },
    Edit {
        chat: i64,
        id: i32,
        text: String,
        marks: Vec<u8>,
    },
    Delete {
        chat: i64,
        ids: Vec<i32>,
        for_all: bool,
    },
    Read {
        room: Room,
        upto: i32,
    },
    /// Зняти позначку «непрочитано», яку ставлять руками.
    Unmark(i64),
    Typing(Room),
    Page(Page),
    /// Перепитати про чати.
    Peek(Vec<i64>),
    /// Чи людина тут.
    Presence(bool),
    Secret(SecretWork),
    /// Теми, папки, закріплене й чернетки.
    Talk(TalkWork),
    /// Реакції, голоси, відкладене, реклама, картка чату й боти.
    Duty(DutyWork),
    /// Звук, очищення, вихід, переходи, скарга й запрошення в папки.
    Act(ActWork),
    /// Набори, улюблені, збережені GIF, власні емодзі й пошук.
    Stock(StockWork),
    /// Вигляд чату й скільки людей у мережі.
    Scene(SceneWork),
    /// Кнопки ботів, inline-боти, запрошення, коментарі й «Збережене».
    Reach(ReachWork),
}

/// Яку частину історії забрати.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Page {
    pub(crate) room: Room,
    /// Повідомлення, від якого рахувати; 0 — кінець чату.
    pub(crate) from: i32,
    pub(crate) side: Side,
    pub(crate) within: Within,
}

/// Чим є розмова, яка не весь чат: сервер питають про кожну інакше.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Within {
    /// Тема групи — або чат цілий.
    #[default]
    Topic,
    /// Коментарі до допису.
    Comments,
    /// «Збережене» від когось: номер розмови — наш, сервер знає лише, чиє воно.
    Saved(i64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Older,
    Newer,
    Around,
}

impl Page {
    /// Чи `old` уже нікому не потрібна: відкрито інший чат чи інше місце, або далі в той самий бік
    /// питають про інше. Так само чекає на них [`Book`](crate::chats::Book).
    fn replaces(&self, old: &Self) -> bool {
        let newer = |page: &Self| matches!(page.side, Side::Newer);
        let opens = matches!(self.side, Side::Around) || self.from == 0;
        opens || self.room != old.room || newer(self) == newer(old)
    }
}

/// Зміни одного кроку. `epoch` — відколи: зміни до перезапуску синхронізації вже не дійсні.
pub(crate) struct Batch {
    pub(crate) epoch: u32,
    pub(crate) changes: Vec<Change>,
}

/// Що сказати людині.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Told {
    Refused {
        chat: i64,
        why: ChatRefusal,
        wait: u32,
        /// Повідомлення, якого не вдалось змінити; 0 — відмова про інше.
        edit: i64,
    },
    /// Сервер уже забув файл цього повідомлення: вивантажити ще раз.
    Again(i64),
    /// Групи для нового ключа не буде: ні почати, ні прийняти секретного чату.
    NoGroup {
        why: ChatRefusal,
        wait: u32,
    },
    /// Сторінки не буде.
    NoPage {
        page: Page,
        why: ChatRefusal,
        wait: u32,
    },
    /// Співрозмовник щось робить.
    Typing {
        room: Room,
        who: i64,
        act: TypingAct,
    },
    Notice(Notice),
    /// Знайдене.
    Found(Box<Found>),
    /// Прийшов список контактів.
    Contacts,
    /// Реакції, відкладене, реклама, картка чату, боти й посилання.
    Duty(Box<DutyTold>),
    /// Переходи, хто прочитав, скарга, посилання й запрошення.
    Act(Box<ActTold>),
    /// Панель стікерів і GIF.
    Stock(Box<StockTold>),
    /// Хто в мережі й вигляд чату.
    Scene(Box<SceneTold>),
    /// Кнопки ботів, inline-боти, запрошення, коментарі й «Збережене».
    Reach(Box<ReachTold>),
}

/// Що саме спитано. За цим розбирається відповідь.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Ask {
    State,
    Difference,
    Channel(i64),
    Peek(Vec<i64>),
    Pins {
        archived: bool,
    },
    Dialogs,
    /// Чи мовчать усі чати одного роду.
    Hush(Hush),
    Work(u32),
    Talk(TalkAsk),
    /// Файл із альбому: сервер мусить узяти кожен окремо, перш ніж вони підуть разом.
    Part(u32),
    /// Увесь альбом.
    Album(Vec<u32>),
}

/// Види запитів: `FLOOD_WAIT` стосується одного, а не всіх.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Kind {
    State,
    Difference,
    Channel,
    Dialogs,
    Send,
    History,
    Read,
    /// Пакети секретних чатів.
    Secret,
    /// Нові секретні чати: на них сервер скупий, а писати в наявні це не заважає.
    SecretNew,
    /// Решта про них: «прочитано», «отримано», «чату немає».
    SecretRest,
    /// Теми, закріплене й папки, які вантажимо самі.
    Topics,
    Search,
    /// Реакції показаного: про них нагадує таймер.
    Refresh,
    /// Реклама й облік її показів.
    Ads,
    /// Відомості про чат, які ядро питає саме.
    Card,
    /// Хто ховається за @ім'ям.
    Names,
    /// Набори, переліки й власні емодзі: їх питає сам перегляд.
    Stock,
    /// Пошук стікерів і GIF.
    Seek,
    /// Кнопки ботів.
    Press,
    /// Набране після імені бота й підказки до нього.
    Inline,
    Other,
}

const KINDS: [Kind; 21] = [
    Kind::State,
    Kind::Difference,
    Kind::Channel,
    Kind::Dialogs,
    Kind::Send,
    Kind::History,
    Kind::Read,
    Kind::Secret,
    Kind::SecretNew,
    Kind::SecretRest,
    Kind::Topics,
    Kind::Search,
    Kind::Refresh,
    Kind::Ads,
    Kind::Card,
    Kind::Names,
    Kind::Stock,
    Kind::Seek,
    Kind::Press,
    Kind::Inline,
    Kind::Other,
];

/// До якого часу не питати. Переживає й нову синхронізацію, і блокування: `FLOOD_WAIT` — про
/// акаунт, а не про наш перезапуск. Крім часу тут немає нічого.
pub(super) type Pauses = BTreeMap<Kind, Instant>;

impl Work {
    const fn kind(&self) -> Kind {
        match self {
            Self::Send(_) | Self::Cancel(_) | Self::Uploaded { .. } | Self::NotUploaded(_) => {
                Kind::Send
            }
            Self::Page(_) => Kind::History,
            Self::Read { .. } | Self::Unmark(_) => Kind::Read,
            Self::Secret(work) => match work {
                SecretWork::Send(_) => Kind::Secret,
                SecretWork::Group(_) | SecretWork::Request { .. } | SecretWork::Accept { .. } => {
                    Kind::SecretNew
                }
                _ => Kind::SecretRest,
            },
            Self::Talk(work) => work.kind(),
            Self::Duty(work) => work.kind(),
            Self::Act(work) => work.kind(),
            Self::Stock(work) => work.kind(),
            Self::Scene(work) => work.kind(),
            Self::Reach(work) => work.kind(),
            _ => Kind::Other,
        }
    }
}

impl Work {
    /// Під яким номером UI чекає, чи взяв це сервер: набране ще ніде не записано.
    pub(crate) fn posting(&self) -> Option<u32> {
        match self {
            Self::Duty(work) => work.posting(),
            Self::Reach(work) => work.posting(),
            _ => None,
        }
    }

    /// Чи йде вона й у наступну синхронізацію: у базі про неї нічого немає, а людина чекає.
    pub(super) fn outlives(&self) -> bool {
        self.posting().is_some() || matches!(self, Self::Reach(_))
    }

    /// Що сказати, коли цього вже не зроблять, а каже про це не чат.
    pub(crate) fn lost(&self) -> Option<Told> {
        match self {
            Self::Reach(work) => work.lost(ChatRefusal::Offline),
            _ => None,
        }
    }

    /// Чи чекає, скільки б не було зв'язку: про решту людина дізнається одразу.
    const fn lasts(&self) -> bool {
        match self {
            Self::Send(_)
            | Self::Read { .. }
            | Self::Unmark(_)
            | Self::Opened(_)
            | Self::Heard { .. } => true,
            // Решта вже в базі, і людина свого дочекалась.
            Self::Secret(work) => !matches!(work, SecretWork::Group(_)),
            Self::Talk(work) => work.lasts(),
            Self::Duty(work) => work.lasts(),
            Self::Stock(work) => work.lasts(),
            _ => false,
        }
    }

    /// Чат, у якому ця робота мусить іти за попередніми.
    const fn line(&self) -> Option<i64> {
        match self {
            Self::Send(out) => Some(out.chat),
            Self::Secret(SecretWork::Send(parcel)) => Some(parcel.chat),
            _ => None,
        }
    }
}

/// Файл повідомлення на сервері.
#[derive(Clone)]
enum Held {
    /// Вивантажено, але вмістом повідомлення він ще не став.
    Parts(Uploaded),
    /// Готовий вміст: так його чекає альбом.
    Media(Box<enums::InputMedia>),
}

struct Queued {
    number: u32,
    work: Work,
    /// Файл повідомлення, якщо він уже на сервері.
    file: Option<Held>,
    since: Instant,
    /// Раніше не пробувати.
    after: Option<Instant>,
    /// Скільки разів з'єднання обірвалось саме на ній.
    broken: u8,
    /// Скільки разів сервер забував вивантажене.
    forgotten: u8,
}

/// Де ми у списку чатів. Обірвалось — починається спочатку.
struct Listing {
    archived: bool,
    first: bool,
    /// Дата, повідомлення й чат, після якого йде наступна сторінка.
    from: (i32, i32, i64),
    seen: BTreeSet<i64>,
}

impl Listing {
    fn new() -> Self {
        Self {
            archived: false,
            first: true,
            from: (0, 0, 0),
            seen: BTreeSet::new(),
        }
    }
}

pub(super) struct Sync {
    epoch: u32,
    me: i64,
    boxes: MessageBoxes,
    /// Стану ще немає: перший запит — про нього.
    fresh: bool,
    hashes: HashMap<i64, i64>,
    /// Канали, які вже прибрано зі списку.
    hidden: HashSet<i64>,
    listing: Option<Listing>,
    works: VecDeque<Queued>,
    numbered: u32,
    peeks: BTreeSet<i64>,
    /// Одне невідоме ім'я псує всю відповідь: тоді питаємо по одному.
    peek_one: bool,
    pins: BTreeSet<bool>,
    talk: Talk,
    searching: Searching,
    duty: Duty,
    reach: Reach,
    /// У кого питати про GIF, коли вже знаємо.
    gif_bot: Option<i64>,
    /// Чиї спільні налаштування сповіщень ще треба спитати.
    unhushed: Vec<Hush>,
    paused: Pauses,
    /// Скільки разів поспіль сервер не дав різниці каналу, що чекає першим.
    stumbles: u8,
    /// Що вже віддано на запис.
    written: Option<SyncState>,
    channels: HashMap<i64, (i32, bool)>,
    changes: Vec<Change>,
    told: Vec<Told>,
    rings: Vec<enums::Update>,
    /// Чи був у різниці новий вхід в акаунт.
    new_login: bool,
    present: bool,
}

impl Sync {
    pub(super) fn new(me: i64, epoch: u32, snapshot: Snapshot) -> Self {
        let channels: HashMap<_, _> = snapshot
            .channels
            .iter()
            .filter_map(|c| Some((bare(c.chat)?, (c.pts, c.behind))))
            .collect();
        let known = snapshot.state.filter(|state| state.pts > 0);
        let boxes = known.map_or_else(MessageBoxes::new, |state| {
            let channels = channels.iter();
            MessageBoxes::load(UpdatesState {
                pts: state.pts,
                qts: state.qts,
                date: state.date,
                seq: state.seq,
                channels: channels
                    .map(|(&id, &(pts, behind))| Channel { id, pts, behind })
                    .collect(),
            })
        });
        let mut sync = Self {
            epoch,
            me,
            boxes,
            fresh: known.is_none(),
            hashes: snapshot.hashes.into_iter().collect(),
            hidden: HashSet::new(),
            listing: (!snapshot.listed).then(Listing::new),
            works: VecDeque::new(),
            numbered: 0,
            peeks: BTreeSet::new(),
            peek_one: false,
            pins: BTreeSet::new(),
            talk: Talk::new(),
            searching: Searching::default(),
            duty: Duty::default(),
            reach: Reach::default(),
            gif_bot: None,
            unhushed: snapshot.unhushed,
            paused: Pauses::new(),
            stumbles: 0,
            written: known,
            channels,
            changes: Vec::new(),
            told: Vec::new(),
            rings: Vec::new(),
            new_login: false,
            present: false,
        };
        for out in snapshot.outbox {
            sync.push(Work::Send(out));
        }
        sync.talk.refresh();
        let reads = snapshot.reads.into_iter();
        let reads = reads.map(|(chat, upto)| (chat.into(), upto));
        for (room, upto) in reads.chain(snapshot.topic_reads) {
            sync.push(Work::Read { room, upto });
        }
        for draft in snapshot.drafts {
            sync.push(Work::Talk(TalkWork::Draft(draft)));
        }
        for id in snapshot.opened {
            sync.push(Work::Opened(id));
        }
        for (chat, id) in snapshot.heard {
            sync.push(Work::Heard { chat, id });
        }
        sync
    }

    pub(super) const fn epoch(&self) -> u32 {
        self.epoch
    }

    /// Записати попереднє не вдалось: не питати того самого одразу знову. Жодного виду: відповідь
    /// на будь-який запит теж треба записати.
    pub(super) fn rest(&mut self, pause: Duration) {
        if !pause.is_zero() {
            for kind in KINDS {
                self.pause(kind, pause);
            }
        }
    }

    /// Паузи, які сервер назвав до цієї синхронізації.
    pub(super) fn inherit(&mut self, pauses: Pauses) {
        self.paused = pauses;
    }

    pub(super) fn into_pauses(self) -> Pauses {
        self.paused
    }

    /// Те, чого нова синхронізація зі знімка бази не дізнається, а UI чекає на відповідь: набране
    /// відкладене й опитування (`AUDIT.md` C138). Сервер упізнає повтор за їхнім числом.
    pub(super) fn posted(&self) -> Vec<Work> {
        let works = self.works.iter().map(|q| &q.work);
        let posted = works.filter(|work| work.outlives());
        posted.cloned().collect()
    }

    /// Про що ще не сказала попередня синхронізація.
    pub(super) fn recall(&mut self, lost: Vec<Told>) {
        self.told.extend(lost);
    }

    /// Право звертатись до людини; `None` — ми її не знаємо.
    pub(super) fn user(&self, user: i64) -> Option<enums::InputUser> {
        match self.input(user)? {
            enums::InputPeer::User(u) => Some(
                types::InputUser {
                    user_id: u.user_id,
                    access_hash: u.access_hash,
                }
                .into(),
            ),
            _ => None,
        }
    }

    /// Дзвінки, про які розповіла різниця, а не саме з'єднання.
    pub(super) fn take_rings(&mut self) -> Vec<enums::Update> {
        std::mem::take(&mut self.rings)
    }

    /// Чи ввійшов хтось в акаунт, поки нас не було: список пристроїв — не справа чатів.
    pub(super) fn take_new_login(&mut self) -> bool {
        std::mem::take(&mut self.new_login)
    }

    /// Чи вважає сервер, що людина в мережі.
    pub(super) const fn is_present(&self) -> bool {
        self.present
    }

    /// Чи є що записати чи сказати.
    pub(super) const fn has_news(&self) -> bool {
        !self.changes.is_empty() || !self.told.is_empty()
    }

    /// Робота, призначена синхронізації `epoch`. Чужа — від попередньої: усе, що мусить пережити
    /// перезапуск, нова вже має зі знімка бази.
    pub(super) fn take(&mut self, epoch: u32, work: Work) {
        // Набраного в базі немає: робота, що розминулась із перезапуском, іде й у нову.
        if epoch == self.epoch || work.outlives() {
            self.add(work);
        }
    }

    fn push(&mut self, work: Work) {
        self.numbered = self.numbered.wrapping_add(1);
        // Стікер із панелі сервер уже має: вивантажувати нема чого.
        let file = match &work {
            Work::Send(out) => stock::ready(out),
            _ => None,
        };
        self.works.push_back(Queued {
            number: self.numbered,
            work,
            file,
            since: Instant::now(),
            after: None,
            broken: 0,
            forgotten: 0,
        });
    }

    /// Бере роботу. Нове «прочитано», «набирає» чи сторінка того самого чату заступає старе.
    fn add(&mut self, work: Work) {
        let work = match work {
            Work::Stock(work) => Work::Stock(self.stock(work)),
            work => work,
        };
        match &work {
            Work::Peek(chats) => {
                self.peeks.extend(chats);
                return;
            }
            Work::Cancel(random) => {
                self.works
                    .retain(|q| !matches!(&q.work, Work::Send(out) if out.random == *random));
                return;
            }
            Work::Send(new) => {
                if self.sending(new.random).is_none() {
                    self.sent_draft(new);
                    self.push(work);
                }
                return;
            }
            Work::Uploaded { random, file } => {
                if let Some(queued) = self.sending(*random) {
                    queued.file = Some(Held::Parts(*file));
                }
                return;
            }
            Work::NotUploaded(random) => {
                if let Some(number) = self.sending(*random).map(|queued| queued.number)
                    && let Some(place) = self.works.iter().position(|q| q.number == number)
                    && let Some(queued) = self.works.remove(place)
                {
                    self.fail(&queued.work, ChatRefusal::Failed);
                }
                return;
            }
            Work::Read { room, .. } => self
                .works
                .retain(|q| !matches!(&q.work, Work::Read { room: old, .. } if old == room)),
            Work::Unmark(chat) => self
                .works
                .retain(|q| !matches!(&q.work, Work::Unmark(old) if old == chat)),
            Work::Typing(_) => self.works.retain(|q| !matches!(q.work, Work::Typing(_))),
            Work::Presence(here) => {
                self.present = *here;
                self.works.retain(|q| !matches!(q.work, Work::Presence(_)));
            }
            Work::Page(new) => self
                .works
                .retain(|q| !matches!(&q.work, Work::Page(old) if new.replaces(old))),
            Work::Secret(new) => {
                let old = |q: &Queued| matches!(&q.work, Work::Secret(old) if new.replaces(old));
                if matches!(new, SecretWork::Send(_)) {
                    // На те саме місце: номери мусять іти підряд.
                    if let Some(queued) = self.works.iter_mut().find(|q| old(q)) {
                        queued.work = work;
                        return;
                    }
                } else {
                    self.works.retain(|q| !old(q));
                }
                // Скільки їх, обмежує база.
                return self.push(work);
            }
            Work::Talk(new) => {
                if self.add_talk(new) {
                    return;
                }
            }
            Work::Duty(new) => {
                if self.add_duty(new) {
                    return;
                }
            }
            Work::Act(new) => {
                if self.add_act(new) {
                    return;
                }
            }
            Work::Scene(new) => self
                .works
                .retain(|q| !matches!(&q.work, Work::Scene(old) if new.replaces(old))),
            Work::Reach(new) => self.add_reach(new),
            Work::Edit { .. }
            | Work::Delete { .. }
            | Work::Opened(_)
            | Work::Heard { .. }
            | Work::Stock(_) => {}
        }
        // Скільки ненадісланого й секретного, обмежує база, а «прочитано» — одне на розмову.
        let bounded = |work: &Work| {
            matches!(
                work,
                Work::Send(_)
                    | Work::Secret(_)
                    | Work::Read { .. }
                    | Work::Unmark(_)
                    | Work::Act(ActWork::AllLooked { .. })
            )
        };
        let others = |q: &&Queued| !bounded(&q.work);
        if !bounded(&work) && self.works.iter().filter(others).count() >= WORKS_MAX {
            self.refuse(&work, ChatRefusal::TooMany, 0);
        } else {
            self.push(work);
        }
    }

    fn sending(&mut self, random: i64) -> Option<&mut Queued> {
        let mine = |q: &&mut Queued| matches!(&q.work, Work::Send(out) if out.random == random);
        self.works.iter_mut().find(mine)
    }

    /// Зв'язку немає: чого не можна відкласти, те не вдалось. Черга й «прочитано» чекають, а
    /// сторінку людина побачить, щойно зв'язок з'явиться.
    pub(super) fn offline(&mut self) {
        let (kept, dropped) = std::mem::take(&mut self.works).into_iter().partition(|q| {
            q.work.lasts() || matches!(q.work, Work::Page(_)) || self.duty.awaits(&q.work)
        });
        self.works = kept;
        for q in dropped {
            self.refuse(&q.work, ChatRefusal::Offline, 0);
        }
        self.search_offline();
    }

    /// З'єднання обірвалось, поки сервер думав над цим. Спитаємо знову, але не вічно: відповідь,
    /// якої не прочитати, рвала б його щоразу.
    pub(super) fn interrupted(&mut self, ask: &Ask) {
        let Ask::Work(number) = ask else {
            return;
        };
        let place = self.works.iter().position(|q| q.number == *number);
        let Some(queued) = place.and_then(|place| self.works.get_mut(place)) else {
            return;
        };
        queued.broken = queued.broken.saturating_add(1);
        if queued.broken >= BROKEN_MAX
            && !queued.work.lasts()
            && let Some(queued) = place.and_then(|place| self.works.remove(place))
        {
            self.refuse(&queued.work, ChatRefusal::Failed, 0);
        }
    }

    /// Нове з'єднання: усе, що сервер слав старому, могло загубитись.
    pub(super) fn reconnected(&mut self) {
        if !self.fresh {
            let _ = self.boxes.process_updates(UpdatesLike::ConnectionClosed);
        }
    }

    /// Коли щось робити, навіть якщо сервер мовчить. Питати — після [`Self::next`], що не знайшла
    /// роботи.
    pub(super) fn deadline(&mut self) -> Instant {
        let boxes = self.boxes.check_deadlines();
        let after = self.works.iter().filter_map(|q| q.after);
        let paused = self.paused.values().copied();
        // Скриньці вже час, але її запит на паузі: без цього ми крутились би вхолосту.
        let waits = boxes <= Instant::now() && !self.paused.is_empty();
        let boxes = (!waits && !self.fresh).then_some(boxes);
        let nearest = after.chain(paused).chain(boxes);
        let nearest = nearest.chain(self.duty_deadline());
        let nearest = nearest.chain(self.reach_deadline()).min();
        nearest.unwrap_or_else(|| later(TROUBLE))
    }

    fn is_paused(&self, kind: Kind) -> bool {
        self.paused.contains_key(&kind)
    }

    /// Коротша пауза довшої не скасовує.
    fn pause(&mut self, kind: Kind, pause: Duration) {
        let until = later(pause);
        let old = self.paused.entry(kind).or_insert(until);
        *old = until.max(*old);
    }

    /// Наступний запит; `None` — усе зроблено.
    pub(super) fn next(&mut self) -> Option<(Ask, Vec<u8>)> {
        let now = Instant::now();
        self.paused.retain(|_, until| *until > now);
        self.duty_due(now);
        for queued in &mut self.works {
            queued.after = queued.after.filter(|at| *at > now);
        }
        if self.fresh {
            let body = functions::updates::GetState {}.to_bytes();
            return (!self.is_paused(Kind::State)).then_some((Ask::State, body));
        }
        self.boxes.check_deadlines();
        if !self.is_paused(Kind::Difference)
            && let Some(request) = self.boxes.get_difference()
        {
            return Some((Ask::Difference, request.to_bytes()));
        }
        if let Some(found) = self.next_work() {
            return Some(found);
        }
        // Людина чекає на це просто зараз.
        if !self.is_paused(Kind::Search)
            && let Some((ask, body)) = self.next_search()
        {
            return Some((Ask::Talk(ask), body));
        }
        if !self.is_paused(Kind::Channel)
            && let Some(found) = self.next_channel()
        {
            return Some(found);
        }
        if !self.is_paused(Kind::Dialogs)
            && let Some(found) = self.next_peek()
        {
            return Some(found);
        }
        if !self.is_paused(Kind::Topics)
            && let Some(found) = self.next_talk()
        {
            return Some(found);
        }
        if self.is_paused(Kind::Dialogs) {
            return None;
        }
        self.next_dialogs().or_else(|| self.next_hush())
    }

    /// Увесь альбом, якщо `queued` — з нього і не лишився сам.
    fn album(&self, queued: &Queued) -> Vec<&Queued> {
        let album = |q: &Queued| match &q.work {
            Work::Send(Outgoing { chat, album, .. }) => album.map(|album| (*chat, album)),
            _ => None,
        };
        let Some(own) = album(queued) else {
            return Vec::new();
        };
        let all = self.works.iter().filter(|q| album(q) == Some(own));
        let all: Vec<_> = all.collect();
        if all.len() > 1 { all } else { Vec::new() }
    }

    fn next_work(&mut self) -> Option<(Ask, Vec<u8>)> {
        let now = Instant::now();
        let mut blocked = BTreeSet::new();
        let mut index = 0;
        while let Some(queued) = self.works.get(index) {
            let (number, work, file) = (queued.number, queued.work.clone(), queued.file.clone());
            // На ці відповідає бот: вони йдуть поруч.
            if matches!(&work, Work::Reach(work) if work.is_aside()) {
                index = index.saturating_add(1);
                continue;
            }
            // Файл ще в дорозі. Тексти за ним не чекають: велике відео тримало б їх годину.
            if matches!(&work, Work::Send(out) if out.load.is_some()) && file.is_none() {
                index = index.saturating_add(1);
                continue;
            }
            let album = self.album(queued);
            let whole = |q: &&Queued| matches!(q.file, Some(Held::Media(_)));
            if !album.is_empty() {
                let waits = queued.after.is_some() || self.is_paused(Kind::Send);
                if let Some(Held::Parts(_)) = file
                    && !waits
                {
                    if let Some(body) = self.part(queued) {
                        return Some((Ask::Part(number), body));
                    }
                    // Права писати туди ми не маємо, і чекати нема на що: як і в поодинокого нижче.
                    self.works.remove(index);
                    self.fail(&work, ChatRefusal::Gone);
                    continue;
                }
                // Разом вони йдуть на місці першого й лише всі.
                let first = album.first().is_some_and(|q| q.number == number);
                if !first || !album.iter().all(whole) {
                    index = index.saturating_add(1);
                    continue;
                }
            }
            let stale = matches!(work, Work::Typing(_))
                && now.saturating_duration_since(queued.since) > TYPING;
            // Порядок повідомлень у чаті мусить лишитись той, у якому їх писали.
            let turn = work.line().is_none_or(|chat| !blocked.contains(&chat));
            if !turn || queued.after.is_some() || self.is_paused(work.kind()) {
                blocked.extend(work.line());
                index = index.saturating_add(1);
                continue;
            }
            if stale {
                self.works.remove(index);
                continue;
            }
            if !album.is_empty()
                && let Some(body) = self.multi(&album)
            {
                let numbers = album.iter().map(|q| q.number).collect();
                return Some((Ask::Album(numbers), body));
            }
            if matches!(&work, Work::Send(out) if out.forward.is_some()) {
                if let Some(found) = self.forward(index) {
                    return Some(found);
                }
            } else if let Some(body) = self.request(&work, file) {
                return Some((Ask::Work(number), body));
            }
            self.works.remove(index);
            self.fail(&work, ChatRefusal::Gone);
        }
        None
    }

    fn next_channel(&mut self) -> Option<(Ask, Vec<u8>)> {
        while let Some(mut request) = self.boxes.get_channel_difference() {
            let enums::InputChannel::Channel(channel) = &mut request.channel else {
                return None;
            };
            let chat = parse::channel_number(channel.channel_id);
            let known = |chat| Some((chat, *self.hashes.get(&chat)?));
            let known = chat
                .filter(|chat| !self.hidden.contains(chat))
                .and_then(known);
            if let Some((chat, hash)) = known {
                channel.access_hash = hash;
                request.limit = CHANNEL_UPDATES;
                return Some((Ask::Channel(chat), request.to_bytes()));
            }
            // Звертатись до нього ми не вміємо: він нам не показаний.
            self.boxes
                .end_channel_difference(PrematureEndReason::Banned);
        }
        None
    }

    fn next_peek(&mut self) -> Option<(Ask, Vec<u8>)> {
        if let Some(&archived) = self.pins.first() {
            let folder_id = i32::from(archived);
            let body = functions::messages::GetPinnedDialogs { folder_id }.to_bytes();
            return Some((Ask::Pins { archived }, body));
        }
        let limit = if self.peek_one { 1 } else { PEEKS };
        let hashes = &self.hashes;
        self.peeks.retain(|chat| hashes.contains_key(chat));
        let chats: Vec<i64> = self.peeks.iter().copied().take(limit).collect();
        let peers = chats.iter().filter_map(|chat| self.input(*chat));
        let peers: Vec<_> = peers
            .map(|peer| types::InputDialogPeer { peer }.into())
            .collect();
        if peers.is_empty() {
            self.peek_one = false;
            return None;
        }
        let body = functions::messages::GetPeerDialogs { peers }.to_bytes();
        Some((Ask::Peek(chats), body))
    }

    fn next_dialogs(&self) -> Option<(Ask, Vec<u8>)> {
        let listing = self.listing.as_ref()?;
        let (date, id, chat) = listing.from;
        let request = functions::messages::GetDialogs {
            exclude_pinned: !listing.first,
            folder_id: Some(i32::from(listing.archived)),
            offset_date: date,
            offset_id: id,
            offset_peer: self.input(chat).unwrap_or(enums::InputPeer::Empty),
            limit: DIALOGS,
            hash: 0,
        };
        Some((Ask::Dialogs, request.to_bytes()))
    }

    fn next_hush(&self) -> Option<(Ask, Vec<u8>)> {
        let whom = *self.unhushed.first()?;
        let peer = match whom {
            Hush::People => enums::InputNotifyPeer::InputNotifyUsers,
            Hush::Groups => enums::InputNotifyPeer::InputNotifyChats,
            Hush::Channels => enums::InputNotifyPeer::InputNotifyBroadcasts,
            // Про окремий чат каже сам список чатів.
            Hush::Chat(_) => return None,
        };
        let body = functions::account::GetNotifySettings { peer }.to_bytes();
        Some((Ask::Hush(whom), body))
    }

    fn hushed(&mut self, whom: Hush, answer: Answer<enums::PeerNotifySettings>) {
        match answer {
            Ok(settings) => self.changes.push(parse::common_hush(whom, &settings)),
            Err(Some(e)) if e.code != 400 => return self.trouble(Kind::Dialogs, Some(&e)),
            // Спитаємо, коли профіль відкриють знову; доти чати цього роду не мовчать.
            Err(_) => {}
        }
        self.unhushed.retain(|one| *one != whom);
    }

    fn input(&self, chat: i64) -> Option<enums::InputPeer> {
        let access_hash = *self.hashes.get(&chat)?;
        let id = PeerId::from_bot_api_dialog_id(chat)?;
        let bare = id.bare_id()?;
        Some(match id.kind() {
            PeerKind::Chat => types::InputPeerChat { chat_id: bare }.into(),
            PeerKind::Channel => types::InputPeerChannel {
                channel_id: bare,
                access_hash,
            }
            .into(),
            _ => types::InputPeerUser {
                user_id: bare,
                access_hash,
            }
            .into(),
        })
    }

    fn input_channel(&self, chat: i64) -> Option<enums::InputChannel> {
        match self.input(chat)? {
            enums::InputPeer::Channel(c) => Some(
                types::InputChannel {
                    channel_id: c.channel_id,
                    access_hash: c.access_hash,
                }
                .into(),
            ),
            _ => None,
        }
    }

    /// Робить вивантажене вмістом повідомлення, нікуди його не надсилаючи.
    fn part(&self, queued: &Queued) -> Option<Vec<u8>> {
        let Work::Send(out) = &queued.work else {
            return None;
        };
        let request = functions::messages::UploadMedia {
            business_connection_id: None,
            peer: self.input(out.chat)?,
            media: media(out.load.as_ref()?, queued.file.clone()?),
        };
        Some(request.to_bytes())
    }

    /// Увесь альбом одним запитом: сервер бере всі його частини або жодної.
    fn multi(&self, album: &[&Queued]) -> Option<Vec<u8>> {
        let (mut peer, mut reply, mut silent, mut date) = (None, None, false, None);
        let mut multi_media = Vec::with_capacity(album.len());
        for queued in album {
            let Work::Send(out) = &queued.work else {
                return None;
            };
            if peer.is_none() {
                (peer, reply) = (self.input(out.chat), answering(out));
                (silent, date) = (out.quiet, postponed(out));
            }
            let single = types::InputSingleMedia {
                media: media(out.load.as_ref()?, queued.file.clone()?),
                random_id: out.random,
                message: out.text.clone(),
                entities: marks::said(&out.text, &out.marks, |user| self.user(user)),
            };
            multi_media.push(single.into());
        }
        let request = functions::messages::SendMultiMedia {
            silent,
            background: false,
            // Файли йшли довго, і тепер там може стояти вже нова: стару стерто окремо.
            clear_draft: false,
            noforwards: false,
            update_stickersets_order: false,
            invert_media: false,
            allow_paid_floodskip: false,
            peer: peer?,
            reply_to: reply,
            multi_media,
            schedule_date: date,
            send_as: None,
            quick_reply_shortcut: None,
            effect: None,
            allow_paid_stars: None,
        };
        Some(request.to_bytes())
    }

    /// `None` — звертатись до цього чату ми не вміємо.
    fn request(&self, work: &Work, file: Option<Held>) -> Option<Vec<u8>> {
        Some(match work {
            Work::Send(Outgoing {
                chat,
                text,
                marks,
                load: Some(load),
                edit: edit @ 1..,
                ..
            }) => functions::messages::EditMessage {
                no_webpage: false,
                invert_media: false,
                peer: self.input(*chat)?,
                id: *edit,
                message: Some(text.clone()),
                media: Some(media(load, file?)),
                reply_markup: None,
                entities: marks::said(text, marks, |user| self.user(user)),
                schedule_date: None,
                schedule_repeat_period: None,
                quick_reply_shortcut_id: None,
                rich_message: None,
            }
            .to_bytes(),
            Work::Send(
                out @ Outgoing {
                    random,
                    chat,
                    text,
                    marks,
                    load: Some(load),
                    quiet,
                    ..
                },
            ) => functions::messages::SendMedia {
                silent: *quiet,
                background: false,
                // Файл ішов довго, і тепер там може стояти вже нова: стару стерто окремо.
                clear_draft: false,
                noforwards: false,
                update_stickersets_order: false,
                invert_media: false,
                allow_paid_floodskip: false,
                peer: self.input(*chat)?,
                reply_to: answering(out),
                media: media(load, file?),
                message: text.clone(),
                random_id: *random,
                reply_markup: None,
                entities: marks::said(text, marks, |user| self.user(user)),
                schedule_date: postponed(out),
                schedule_repeat_period: None,
                send_as: None,
                quick_reply_shortcut: None,
                effect: None,
                allow_paid_stars: None,
                suggested_post: None,
            }
            .to_bytes(),
            Work::Send(out) => functions::messages::SendMessage {
                no_webpage: !self.duty.previews,
                silent: out.quiet,
                background: false,
                clear_draft: true,
                noforwards: false,
                update_stickersets_order: false,
                invert_media: false,
                allow_paid_floodskip: false,
                peer: self.input(out.chat)?,
                reply_to: answering(out),
                message: out.text.clone(),
                random_id: out.random,
                reply_markup: None,
                entities: marks::said(&out.text, &out.marks, |user| self.user(user)),
                schedule_date: None,
                schedule_repeat_period: None,
                send_as: None,
                quick_reply_shortcut: None,
                effect: None,
                allow_paid_stars: None,
                suggested_post: None,
                rich_message: None,
            }
            .to_bytes(),
            Work::Edit {
                chat,
                id,
                text,
                marks,
            } => functions::messages::EditMessage {
                no_webpage: !self.duty.previews,
                invert_media: false,
                peer: self.input(*chat)?,
                id: *id,
                message: Some(text.clone()),
                media: None,
                reply_markup: None,
                entities: marks::said(text, marks, |user| self.user(user)),
                schedule_date: None,
                schedule_repeat_period: None,
                quick_reply_shortcut_id: None,
                rich_message: None,
            }
            .to_bytes(),
            Work::Delete { chat, ids, for_all } => match self.input_channel(*chat) {
                Some(channel) => {
                    let id = ids.clone();
                    functions::channels::DeleteMessages { channel, id }.to_bytes()
                }
                None => functions::messages::DeleteMessages {
                    revoke: *for_all,
                    id: ids.clone(),
                }
                .to_bytes(),
            },
            Work::Read { room, upto } if room.topic != 0 => functions::messages::ReadDiscussion {
                peer: self.input(room.chat)?,
                msg_id: room.topic,
                read_max_id: *upto,
            }
            .to_bytes(),
            Work::Read { room, upto } => match self.input_channel(room.chat) {
                Some(channel) => functions::channels::ReadHistory {
                    channel,
                    max_id: *upto,
                }
                .to_bytes(),
                None => functions::messages::ReadHistory {
                    peer: self.input(room.chat)?,
                    max_id: *upto,
                }
                .to_bytes(),
            },
            Work::Unmark(chat) => functions::messages::MarkDialogUnread {
                unread: false,
                parent_peer: None,
                peer: types::InputDialogPeer {
                    peer: self.input(*chat)?,
                }
                .into(),
            }
            .to_bytes(),
            Work::Typing(room) if secret_id(room.chat).is_some() => {
                functions::messages::SetEncryptedTyping {
                    peer: secret::input(room.chat, *self.hashes.get(&room.chat)?)?,
                    typing: true,
                }
                .to_bytes()
            }
            Work::Secret(work) => return work.request(|chat| self.hashes.get(&chat).copied()),
            Work::Talk(work) => return self.talk_request(work),
            Work::Duty(work) => return self.duty_request(work),
            Work::Act(work) => return self.act_request(work),
            Work::Stock(work) => return self.stock_request(work),
            Work::Scene(work) => return self.scene_request(work),
            Work::Reach(work) => return self.reach_request(work),
            Work::Typing(room) => functions::messages::SetTyping {
                peer: self.input(room.chat)?,
                top_msg_id: (room.topic != 0).then_some(room.topic),
                action: enums::SendMessageAction::SendMessageTypingAction,
            }
            .to_bytes(),
            Work::Page(page) => {
                let peer = self.input(page.room.chat)?;
                let (offset_id, offset_date) = (page.from, 0);
                let add_offset = match page.side {
                    Side::Older => 0,
                    Side::Newer => HISTORY.saturating_neg(),
                    Side::Around => (HISTORY >> 1).saturating_neg(),
                };
                let (limit, max_id, min_id, hash) = (HISTORY, 0, 0, 0);
                if let Within::Saved(from) = page.within {
                    functions::messages::GetSavedHistory {
                        parent_peer: None,
                        peer: self.input(from)?,
                        offset_id,
                        offset_date,
                        add_offset,
                        limit,
                        max_id,
                        min_id,
                        hash,
                    }
                    .to_bytes()
                } else if page.room.topic == 0 {
                    functions::messages::GetHistory {
                        peer,
                        offset_id,
                        offset_date,
                        add_offset,
                        limit,
                        max_id,
                        min_id,
                        hash,
                    }
                    .to_bytes()
                } else {
                    functions::messages::GetReplies {
                        peer,
                        msg_id: page.room.topic,
                        offset_id,
                        offset_date,
                        add_offset,
                        limit,
                        max_id,
                        min_id,
                        hash,
                    }
                    .to_bytes()
                }
            }
            Work::Presence(here) => functions::account::UpdateStatus { offline: !here }.to_bytes(),
            Work::Opened(id) => {
                functions::messages::ReadMessageContents { id: vec![*id] }.to_bytes()
            }
            Work::Heard { chat, id } => {
                let id = vec![*id];
                match self.input_channel(*chat) {
                    Some(channel) => {
                        functions::channels::ReadMessageContents { channel, id }.to_bytes()
                    }
                    // Каналу не знаємо. Без цього номер пішов би туди, де нумерація спільна для всіх
                    // особистих чатів, і «прослуханим» стало б чуже повідомлення.
                    None if bare(*chat).is_some() => return None,
                    None => functions::messages::ReadMessageContents { id }.to_bytes(),
                }
            }
            // Ці в черзі не бувають: `add` виконує їх одразу.
            Work::Peek(_) | Work::Cancel(_) | Work::Uploaded { .. } | Work::NotUploaded(_) => {
                return None;
            }
        })
    }

    /// Відповідь на [`Self::next`]. Обрив з'єднання сюди не йде: запит буде поставлено знову.
    pub(super) fn answered(&mut self, ask: Ask, answer: Result<Vec<u8>, RpcError>) {
        match ask {
            Ask::State => match read::<enums::updates::State>(answer) {
                Ok(enums::updates::State::State(state)) => self.begin(state),
                Err(e) => self.trouble(Kind::State, e.as_ref()),
            },
            Ask::Difference => self.difference(read(answer)),
            Ask::Channel(chat) => self.channel_difference(chat, read(answer)),
            Ask::Peek(chats) => self.peeked(&chats, read(answer)),
            Ask::Pins { archived } => match read::<enums::messages::PeerDialogs>(answer) {
                Ok(enums::messages::PeerDialogs::Dialogs(d)) => {
                    self.pins.remove(&archived);
                    let parts = (d.dialogs, d.messages);
                    let order = self.dialogs(parts, &d.users, &d.chats).0;
                    self.changes.push(Change::Pins { archived, order });
                }
                // Порядку не дізнатись. Решта збоїв минає: спитаємо знову, а не лишимо
                // закріплені у зворотному порядку.
                Err(Some(e)) if e.code == 400 => {
                    self.pins.remove(&archived);
                }
                Err(e) => self.trouble(Kind::Dialogs, e.as_ref()),
            },
            Ask::Dialogs => self.listed(read(answer)),
            Ask::Talk(ask) => self.talked(ask, answer),
            Ask::Hush(whom) => self.hushed(whom, read(answer)),
            // Прибрана, поки летіла: про надіслане скаже саме повідомлення.
            Ask::Work(number) => {
                if let Some(queued) = self.pull(number) {
                    self.worked(queued, answer);
                }
            }
            Ask::Part(number) => {
                if let Some(queued) = self.pull(number) {
                    self.parted(queued, answer);
                }
            }
            Ask::Album(numbers) => {
                let all = numbers.into_iter().filter_map(|number| self.pull(number));
                let all = all.collect();
                match answer {
                    Ok(body) => self.sent(&body),
                    Err(error) => self.refused(all, &error),
                }
            }
        }
    }

    /// Збій сервера чи `FLOOD_WAIT`: спитаємо пізніше.
    fn trouble(&mut self, kind: Kind, error: Option<&RpcError>) {
        let pause = match error {
            Some(e) => wait(e).unwrap_or(TROUBLE),
            None => HOPELESS,
        };
        self.pause(kind, pause);
    }

    fn begin(&mut self, state: types::updates::State) {
        self.boxes = MessageBoxes::new();
        self.boxes.set_state(state);
        // Канали лишаються при своїх: їхній потік окремий.
        for (id, (pts, _)) in &self.channels {
            self.boxes.try_set_channel_state(*id, *pts);
        }
        self.fresh = false;
        self.relist();
    }

    /// Список чатів — від початку.
    fn relist(&mut self) {
        self.listing = Some(Listing::new());
        self.changes.push(Change::Listed(None));
    }

    fn difference(&mut self, answer: Answer<enums::updates::Difference>) {
        use enums::updates::Difference;
        match answer {
            Ok(difference) => {
                let lost = matches!(difference, Difference::TooLong(_));
                let (updates, users, chats) = self.boxes.apply_difference(difference);
                let rings = updates.iter().map(|(update, _)| update);
                let rings = rings.filter(|update| matches!(update, enums::Update::PhoneCall(_)));
                self.rings.extend(rings.cloned());
                let login =
                    |update: &enums::Update| matches!(update, enums::Update::NewAuthorization(_));
                self.new_login |= updates.iter().any(|(update, _)| login(update));
                if lost {
                    // Що сталося між двома станами, вже не дізнатись; далі — різниця від названого.
                    self.changes.push(Change::Forget(None));
                    self.relist();
                    self.unhushed = Hush::COMMON.to_vec();
                    self.reconnected();
                }
                self.learn(updates, &users, &chats);
            }
            Err(Some(e)) if e.code != 400 => self.trouble(Kind::Difference, Some(&e)),
            // Нашого стану сервер не приймає, або відповіді не розібрати: з нового місця.
            Err(_) => {
                self.changes.push(Change::Forget(None));
                self.fresh = true;
                self.pause(Kind::State, TROUBLE);
            }
        }
    }

    fn channel_difference(&mut self, chat: i64, answer: Answer<enums::updates::ChannelDifference>) {
        use enums::updates::ChannelDifference;
        match answer {
            Ok(ChannelDifference::TooLong(d)) => {
                self.changes.push(Change::Forget(Some(chat)));
                let parts = (vec![d.dialog.clone()], d.messages.clone());
                self.dialogs(parts, &d.users, &d.chats);
                let _ = self
                    .boxes
                    .apply_channel_difference(ChannelDifference::TooLong(d));
            }
            Ok(difference) => {
                let (updates, users, chats) = self.boxes.apply_channel_difference(difference);
                self.learn(updates, &users, &chats);
            }
            // Канал уже не наш: вийшли, закрили чи видалили.
            Err(Some(e)) if LOST.contains(&e.name.as_str()) => {
                self.boxes
                    .end_channel_difference(PrematureEndReason::Banned);
                self.leave(chat);
            }
            // Нашого місця сервер не приймає, але чат лишається: почати його з того, що сервер
            // назве сам.
            Err(Some(e)) if matches!(e.code, 400 | 403 | 406) => {
                self.boxes
                    .end_channel_difference(PrematureEndReason::Banned);
                self.forget_channel(chat);
                self.changes.push(Change::ChannelGone(chat));
                self.changes.push(Change::Forget(Some(chat)));
                self.peeks.insert(chat);
                self.pause(Kind::Channel, TROUBLE);
            }
            Err(Some(e)) => {
                self.trouble(Kind::Channel, Some(&e));
                self.stumbles = self.stumbles.saturating_add(1);
                // Канал лишається першим у черзі, доки сервер не відповість. Але якщо не
                // відповідає він лише про цей, решта не мусять чекати.
                if wait(&e).is_some() || self.stumbles < BROKEN_MAX {
                    return;
                }
                self.boxes
                    .end_channel_difference(PrematureEndReason::TemporaryServerIssues);
            }
            Err(None) => self
                .boxes
                .end_channel_difference(PrematureEndReason::TemporaryServerIssues),
        }
        self.stumbles = 0;
    }

    fn peeked(&mut self, chats: &[i64], answer: Answer<enums::messages::PeerDialogs>) {
        match answer {
            Ok(enums::messages::PeerDialogs::Dialogs(d)) => {
                chats.iter().for_each(|chat| {
                    self.peeks.remove(chat);
                });
                self.dialogs((d.dialogs, d.messages), &d.users, &d.chats);
            }
            Err(Some(e)) if e.code != 400 => self.trouble(Kind::Dialogs, Some(&e)),
            Err(_) if chats.len() > 1 => self.peek_one = true,
            Err(_) => {
                for chat in chats {
                    self.peeks.remove(chat);
                }
            }
        }
    }

    fn listed(&mut self, answer: Answer<enums::messages::Dialogs>) {
        use enums::messages::Dialogs;
        let (dialogs, messages, users, chats, whole) = match answer {
            Ok(Dialogs::Dialogs(d)) => (d.dialogs, d.messages, d.users, d.chats, true),
            Ok(Dialogs::Slice(d)) => (d.dialogs, d.messages, d.users, d.chats, false),
            Ok(Dialogs::NotModified(_)) => return self.trouble(Kind::Dialogs, None),
            Err(e) => return self.trouble(Kind::Dialogs, e.as_ref()),
        };
        let (_, last) = self.dialogs((dialogs, messages), &users, &chats);
        let Some(listing) = &mut self.listing else {
            return;
        };
        let archived = listing.archived;
        let first = std::mem::replace(&mut listing.first, false);
        let next = last.filter(|last| !whole && *last != listing.from);
        if let Some(next) = next {
            listing.from = next;
        } else if archived {
            let seen = std::mem::take(&mut listing.seen);
            self.listing = None;
            let seen = seen.into_iter().collect();
            self.changes.push(Change::Listed(Some(seen)));
        } else {
            listing.archived = true;
            listing.first = true;
            listing.from = (0, 0, 0);
        }
        if first {
            // Закріплені — лише на першій сторінці, і саме в тому порядку, у якому їх видно.
            self.pins.insert(archived);
        }
    }

    /// Чати з повідомленнями. Повертає їхні номери за порядком і місце, з якого йде наступна
    /// сторінка.
    fn dialogs(
        &mut self,
        (dialogs, messages): (Vec<enums::Dialog>, Vec<enums::Message>),
        users: &[enums::User],
        chats: &[enums::Chat],
    ) -> (Vec<i64>, Option<(i32, i32, i64)>) {
        self.peers(users, chats);
        let mut tops: HashMap<(i64, i32), _> = messages
            .iter()
            .filter_map(|m| parse::message(m, self.me))
            .map(|m| ((m.chat, m.id), m))
            .collect();
        let (mut order, mut last) = (Vec::new(), None);
        self.changes
            .extend(dialogs.iter().filter_map(parse::dialog_hush));
        for (dialog, pts, draft) in dialogs.iter().filter_map(parse::dialog) {
            if let (Some(pts), Some(id)) = (pts, bare(dialog.chat)) {
                self.channel_is_at(id, pts);
            }
            if let Some(listing) = &mut self.listing {
                listing.seen.insert(dialog.chat);
            }
            if let Some(top) = tops.remove(&(dialog.chat, dialog.top)) {
                if !dialog.pinned {
                    last = Some((top.date, top.id, top.chat));
                }
                self.changes.push(Change::Top(top));
            }
            order.push(dialog.chat);
            self.changes.push(Change::Dialog(dialog));
            self.changes.push(Change::Draft(draft));
        }
        // Після самих чатів: доки рядка немає, запам'ятати це ніде.
        self.changes
            .extend(dialogs.iter().filter_map(parse::dialog_flat));
        (order, last)
    }

    /// Сервер назвав стан каналу. Нашого він не міняє: якщо ми відстали, скриньці треба сказати
    /// це так само, як сказав би сервер.
    fn channel_is_at(&mut self, channel_id: i64, pts: i32) {
        if self
            .channels
            .get(&channel_id)
            .is_some_and(|(at, _)| *at < pts)
        {
            let update = types::UpdateChannelTooLong {
                channel_id,
                pts: Some(pts),
                last_msg_id: None,
                last_msg_date: None,
            }
            .into();
            let short = types::UpdateShort { update, date: 0 };
            let _ = self
                .boxes
                .process_updates(UpdatesLike::Updates(short.into()));
        }
        self.boxes.try_set_channel_state(channel_id, pts);
    }

    /// Те, що прийшло саме.
    pub(super) fn heard(&mut self, updates: Vec<UpdatesLike>) {
        // Стан, який ось-ось спитаємо, уже все це враховує.
        if self.fresh {
            return;
        }
        for update in updates {
            if let UpdatesLike::ShortSentMessage { request, update } = &update {
                self.delivered(request.random_id, update.id);
            }
            let update = if self.knows(&update) {
                update
            } else {
                UpdatesLike::MalformedUpdates
            };
            if let Ok((updates, users, chats)) = self.boxes.process_updates(update) {
                self.learn(updates, &users, &chats);
            }
        }
    }

    /// Коротке повідомлення не каже, хто його автор: незнайомого назве лише різниця.
    fn knows(&self, update: &UpdatesLike) -> bool {
        let UpdatesLike::Updates(update) = update else {
            return true;
        };
        match update {
            enums::Updates::UpdateShortMessage(m) => self.hashes.contains_key(&m.user_id),
            enums::Updates::UpdateShortChatMessage(m) => {
                let chat = types::PeerChat { chat_id: m.chat_id };
                let chat = parse::number(&chat.into());
                chat.is_some_and(|chat| self.hashes.contains_key(&chat))
                    && self.hashes.contains_key(&m.from_id)
            }
            _ => true,
        }
    }

    fn learn(
        &mut self,
        updates: Vec<(enums::Update, grammers_session::updates::State)>,
        users: &[enums::User],
        chats: &[enums::Chat],
    ) {
        self.peers(users, chats);
        let mut updates: Vec<_> = updates.into_iter().map(|(update, _)| update).collect();
        updates.sort_by_key(secret::turn);
        for update in updates {
            if let Some(news) = secret::news(&update) {
                if let enums::Update::Encryption(u) = &update {
                    self.hashes.extend(secret::hash(&u.chat));
                }
                self.changes.push(Change::Secret(news));
                continue;
            }
            match &update {
                enums::Update::MessageId(u) => self.delivered(u.random_id, u.id),
                enums::Update::PinnedDialogs(u) if u.order.is_none() => {
                    self.pins.insert(u.folder_id == Some(1));
                }
                enums::Update::FolderPeers(u) => {
                    for enums::FolderPeer::Peer(p) in &u.folder_peers {
                        if let Some(chat) = parse::number(&p.peer) {
                            let on = p.folder_id == 1;
                            self.changes.push(Change::Archived { chat, on });
                        }
                    }
                }
                // Приєднались, вийшли чи змінились права.
                enums::Update::Channel(u) => {
                    let chat = parse::channel_number(u.channel_id);
                    self.peeks
                        .extend(chat.filter(|chat| !self.hidden.contains(chat)));
                }
                other
                    if self.overhear(other)
                        || self.overhear_scene(other)
                        || self.overhear_duty(other)
                        || self.overhear_stock(other)
                        || self.overhear_reach(other) => {}
                other => {
                    self.changes
                        .extend(parse::edited_topic(other).map(Change::TopicStale));
                    let change = parse::update(other, self.me);
                    // Запізніле з каналу, з якого ми вийшли, повернуло б його в список.
                    let change = change
                        .filter(|c| !matches!(c, Change::New(m) if self.hidden.contains(&m.chat)));
                    if let (Some(Change::New(m)), Some(listing)) = (&change, &mut self.listing) {
                        // Чат, що з'явився посеред завантаження списку, у ньому може й не бути.
                        listing.seen.insert(m.chat);
                    }
                    let ring = change.as_ref().and_then(|_| parse::ring(other));
                    self.changes.extend(change);
                    self.changes.extend(ring);
                }
            }
        }
    }

    /// Людина, про яку сказали поза чатами: ми самі.
    pub(super) fn know(&mut self, user: &enums::User) {
        self.peers(std::slice::from_ref(user), &[]);
    }

    fn peers(&mut self, users: &[enums::User], chats: &[enums::Chat]) {
        self.saw(users.iter().filter_map(look::seen));
        let users = users.iter().filter_map(parse::user);
        for peer in users.chain(chats.iter().filter_map(parse::chat)) {
            let (chat, hash, hidden) = (peer.id, peer.hash, peer.flags & peer_flags::HIDDEN != 0);
            self.changes.push(Change::Peer(peer));
            let Some(hash) = hash else {
                continue;
            };
            self.hashes.insert(chat, hash);
            if !hidden {
                self.hidden.remove(&chat);
            } else if self.hidden.insert(chat) && self.was_in(chat) {
                self.leave(chat);
            }
        }
    }

    /// Чи був чат у списку. Канал, який лише подивились із пошуку, — ні: виходити з нього нема чого.
    fn was_in(&self, chat: i64) -> bool {
        bare(chat).is_none_or(|id| self.channels.contains_key(&id))
    }

    /// Чату в списку більше немає.
    fn leave(&mut self, chat: i64) {
        self.forget_channel(chat);
        // Ненадіслане в покинутий чат уже не дійде.
        self.works
            .retain(|q| !matches!(&q.work, Work::Send(out) if out.chat == chat));
        self.leave_talk(chat);
        self.changes.push(Change::Left(chat));
    }

    fn forget_channel(&mut self, chat: i64) {
        if let Some(id) = bare(chat) {
            self.channels.remove(&id);
        }
    }

    fn delivered(&mut self, random: i64, id: i32) {
        self.add(Work::Cancel(random));
        self.changes.push(Change::Sent { random, id });
    }

    /// Сервер узяв файл з альбому — чи не взяв.
    fn parted(&mut self, mut queued: Queued, answer: Result<Vec<u8>, RpcError>) {
        match answer {
            Ok(body) => match enums::MessageMedia::from_bytes(&body)
                .ok()
                .and_then(|media| held(media, is_hidden(&queued.work)))
            {
                Some(media) => {
                    queued.file = Some(Held::Media(Box::new(media)));
                    self.requeue(queued);
                }
                None => self.fail(&queued.work, ChatRefusal::Failed),
            },
            Err(error) => self.refused(vec![queued], &error),
        }
    }

    fn worked(&mut self, queued: Queued, answer: Result<Vec<u8>, RpcError>) {
        let error = match (&queued.work, answer) {
            (Work::Page(page), answer) => match read(answer) {
                Ok(history) => return self.page(*page, history),
                Err(e) => e,
            },
            (Work::Send(out), Ok(body)) if out.edit != 0 => {
                let random = out.random;
                return self.replaced(random, &body);
            }
            (Work::Send(_), Ok(body)) => return self.sent(&body),
            (Work::Secret(work), Ok(body)) => {
                let Some(done) = work.done(&body) else {
                    return self.fail(&queued.work, ChatRefusal::Failed);
                };
                if let Ok(chat) = enums::EncryptedChat::from_bytes(&body) {
                    self.hashes.extend(secret::hash(&chat));
                }
                self.changes.extend(done);
                return;
            }
            (Work::Talk(work), Ok(body)) => {
                if self.talk_done(work, &body) {
                    self.requeue(queued);
                }
                return;
            }
            (Work::Duty(work), Ok(body)) => return self.duty_done(work, &body),
            (Work::Act(work), Ok(body)) => {
                if self.act_done(work, &body) {
                    self.requeue(queued);
                }
                return;
            }
            (Work::Stock(work), Ok(body)) => return self.stock_done(work, &body),
            (Work::Scene(work), Ok(body)) => return self.scene_done(work, &body),
            (Work::Reach(work), Ok(body)) => return self.reach_done(work, &body),
            (_, Ok(_)) => return self.done(&queued.work),
            (_, Err(e)) => Some(e),
        };
        match error {
            Some(error) => self.refused(vec![queued], &error),
            None => self.fail(&queued.work, ChatRefusal::Failed),
        }
    }

    /// Повідомлення прийнято. Номер зазвичай уже прийшов з оновленням, розібраним форком.
    /// Відповідь, яку не розібрати, — теж успіх: повторити те саме число сервер не дасть двічі.
    fn sent(&mut self, body: &[u8]) {
        if enums::Updates::from_bytes(body).is_err() {
            self.reconnected();
        }
    }

    /// Файл повідомлення замінено. Нове повідомлення беремо звідси ж: інакше вивантажене дісталось
    /// б старому файлу, а його можуть мати й інші повідомлення.
    fn replaced(&mut self, random: i64, body: &[u8]) {
        let updates = match enums::Updates::from_bytes(body) {
            Ok(enums::Updates::Updates(all)) => all.updates,
            Ok(enums::Updates::Combined(all)) => all.updates,
            Ok(enums::Updates::UpdateShort(one)) => vec![one.update],
            _ => Vec::new(),
        };
        let edited = updates
            .iter()
            .find_map(|one| match parse::update(one, self.me) {
                Some(edited @ Change::Edited(_)) => Some(edited),
                _ => None,
            });
        let kept = edited.is_some();
        if !kept {
            self.reconnected();
        }
        self.changes.extend(edited);
        self.changes.push(Change::Replaced { random, kept });
    }

    /// Сервер відмовив у запиті, який ніс усі ці роботи: одну чи альбом.
    fn refused(&mut self, mut all: Vec<Queued>, error: &RpcError) {
        let Some(work) = all.first().map(|queued| queued.work.clone()) else {
            return;
        };
        let waits = work.lasts();
        if let Some(pause) = wait(error) {
            let seconds = u32::try_from(pause.as_secs()).unwrap_or(u32::MAX);
            // Повільний режим — про один чат, решта меж — про всіх.
            if error.name.contains("SLOWMODE") {
                for queued in &mut all {
                    queued.after = Some(later(pause));
                }
            } else {
                self.pause(work.kind(), pause);
            }
            if !matches!(work, Work::Read { .. }) {
                self.refuse(&work, ChatRefusal::TooMany, seconds);
            }
            if waits {
                all.into_iter().for_each(|queued| self.requeue(queued));
            }
            return;
        }
        let again = all.iter().all(|queued| queued.forgotten < BROKEN_MAX);
        let lost = match &work {
            Work::Secret(work) => work.lost(),
            _ => None,
        };
        match error.name.as_str() {
            // Повтор випередив першу спробу: номер принесе різниця. Пакет секретного чату номера
            // від сервера не чекає: його просто вже взято.
            "RANDOM_ID_DUPLICATE" if !matches!(work, Work::Secret(SecretWork::Send(_))) => {
                if let Work::Reach(work) = &work {
                    self.reach_taken(work);
                }
                self.reconnected();
            }
            "MESSAGE_NOT_MODIFIED" => {
                if matches!(work, Work::Send(_)) {
                    self.unsent(&work);
                }
            }
            // У пакеті секретного чату — ключ від саме цього вивантаження: файл піде новим.
            "FILE_PART_MISSING" if lost.is_some() => self.changes.extend(lost),
            // Вивантажене сервер тримає недовго: поки не було зв'язку, могло й зникнути, а з
            // альбому — ще й застаріти посилання. Обриви тут не рахуються: саме після них воно й
            // зникає.
            "FILE_PART_MISSING" | "FILE_REFERENCE_EXPIRED" | "FILE_REFERENCE_INVALID"
                if again && matches!(work, Work::Send(_)) =>
            {
                for mut queued in all {
                    if let Work::Send(out) = &queued.work
                        && !self.renew(out)
                    {
                        self.told.push(Told::Again(out.random));
                    }
                    queued.file = None;
                    queued.forgotten = queued.forgotten.saturating_add(1);
                    self.requeue(queued);
                }
            }
            // Свої внутрішні тайм-аути сервер каже від'ємним кодом: -503.
            _ if waits && !(0..500).contains(&error.code) => {
                self.pause(work.kind(), TROUBLE);
                all.into_iter().for_each(|queued| self.requeue(queued));
            }
            _ => {
                match &work {
                    Work::Secret(work) => self.changes.extend(work.refused(error)),
                    Work::Duty(work) if self.duty_refused(work, error) => return,
                    Work::Act(work) if self.act_refused(work, error) => return,
                    Work::Stock(work) if self.stock_refused(work, error) => return,
                    Work::Reach(work) if self.reach_refused(work, error) => return,
                    _ => all.iter().for_each(|queued| self.unsent(&queued.work)),
                }
                self.refuse(&work, refusal(error), 0);
            }
        }
    }

    fn pull(&mut self, number: u32) -> Option<Queued> {
        let place = self.works.iter().position(|q| q.number == number)?;
        self.works.remove(place)
    }

    /// На те саме місце: порядок повідомлень не міняється.
    fn requeue(&mut self, queued: Queued) {
        let place = self.works.iter().position(|q| q.number > queued.number);
        self.works.insert(place.unwrap_or(self.works.len()), queued);
    }

    fn done(&mut self, work: &Work) {
        match *work {
            Work::Read { room, upto } => self.changes.push(match room.topic {
                0 => Change::ReadTold {
                    chat: room.chat,
                    upto,
                },
                _ => Change::TopicReadTold { room, upto },
            }),
            Work::Opened(id) => self.changes.push(Change::OpenedTold(id)),
            Work::Heard { chat, id } => self.changes.push(Change::HeardTold { chat, id }),
            Work::Unmark(chat) => self.changes.push(Change::Marked { chat, on: false }),
            Work::Delete { chat, ref ids, .. } => self.changes.push(Change::Deleted {
                channel: bare(chat).map(|_| chat),
                ids: ids.clone(),
            }),
            _ => {}
        }
    }

    fn fail(&mut self, work: &Work, why: ChatRefusal) {
        self.unsent(work);
        self.refuse(work, why, 0);
    }

    fn unsent(&mut self, work: &Work) {
        match *work {
            Work::Send(Outgoing { random, edit, .. }) if edit != 0 => {
                let kept = false;
                self.changes.push(Change::Replaced { random, kept });
            }
            Work::Send(Outgoing { random, .. }) => {
                self.changes.push(Change::SendFailed { random });
            }
            // Повідомлення вже немає чи чат закрито: повторювати після кожного входу нема чого.
            Work::Heard { chat, id } => self.changes.push(Change::HeardTold { chat, id }),
            Work::Talk(ref work) => self.talk_failed(work),
            _ => {}
        }
    }

    fn refuse(&mut self, work: &Work, why: ChatRefusal, wait: u32) {
        let (chat, edit) = match work {
            Work::Page(page) => {
                let page = *page;
                self.told.push(Told::NoPage { page, why, wait });
                return;
            }
            Work::Secret(SecretWork::Group(_)) => {
                self.told.push(Told::NoGroup { why, wait });
                return;
            }
            Work::Secret(SecretWork::Request { chat, .. }) => (*chat, 0),
            Work::Send(out) => {
                // «Зберегти» роблять, не виходячи з чату: про невдачу мусить почути й він.
                if let Some(forward) = out.forward.as_ref().filter(|_| out.chat == self.me) {
                    let heard = Told::Refused {
                        chat: forward.chat,
                        why,
                        wait,
                        edit: 0,
                    };
                    if !self.told.contains(&heard) {
                        self.told.push(heard);
                    }
                }
                (out.chat, 0)
            }
            Work::Edit { chat, id, .. } => (*chat, (*id).into()),
            Work::Delete { chat, .. } => (*chat, 0),
            Work::Talk(work) => {
                self.talk_refused(work);
                match work.blames() {
                    Some(chat) => (chat, 0),
                    None => return,
                }
            }
            Work::Stock(work) => return self.stock_failed(work, why, wait),
            Work::Duty(work) => {
                self.duty_failed(work, why);
                match work.blamed() {
                    Some(chat) => (chat, 0),
                    None => return,
                }
            }
            Work::Reach(work) => {
                self.reach_failed(work, why);
                match work.blamed() {
                    Some(chat) => (chat, 0),
                    None => return,
                }
            }
            Work::Act(work) => {
                self.act_failed(work, why);
                match work.blames() {
                    Some(chat) => (chat, 0),
                    None => return,
                }
            }
            Work::Scene(work) => {
                self.scene_failed(work);
                match work.blamed() {
                    Some(chat) => (chat, 0),
                    None => return,
                }
            }
            // Цього людина не просила прямо, тож і не чекає.
            _ => return,
        };
        let refused = Told::Refused {
            chat,
            why,
            wait,
            edit,
        };
        // Пересилають і сто за раз, а відмова людині — одна.
        let forwarded = matches!(work, Work::Send(out) if out.forward.is_some());
        if !forwarded || !self.told.contains(&refused) {
            self.told.push(refused);
        }
    }

    /// Повідомлення відповіді й чи більше немає; людей і чати з неї вже записано. `None` — сервер
    /// каже, що нічого не змінилось, хоч ми такого й не питали.
    fn unpacked(
        &mut self,
        found: enums::messages::Messages,
    ) -> Option<(Vec<enums::Message>, bool)> {
        use enums::messages::Messages;
        let (messages, users, chats, whole) = match found {
            Messages::Messages(m) => (m.messages, m.users, m.chats, true),
            Messages::Slice(m) => {
                let whole = holds_all(m.count, &m.messages);
                (m.messages, m.users, m.chats, whole)
            }
            Messages::ChannelMessages(m) => {
                let whole = holds_all(m.count, &m.messages);
                (m.messages, m.users, m.chats, whole)
            }
            Messages::NotModified(_) => return None,
        };
        self.peers(&users, &chats);
        Some((messages, whole))
    }

    fn page(&mut self, page: Page, history: enums::messages::Messages) {
        let Some((messages, whole)) = self.unpacked(history) else {
            return self.refuse(&Work::Page(page), ChatRefusal::Failed, 0);
        };
        let Page {
            room,
            from,
            side,
            within,
        } = page;
        // Порожні теж рахуються: вони кажуть, доки сервер переглянув.
        let ids = messages.iter().map(enums::Message::id).filter(|id| *id > 0);
        let (lowest, highest) = ids.fold((None, None), |(low, high), id| {
            (
                Some(low.map_or(id, |low: i32| low.min(id))),
                high.max(Some(id)),
            )
        });
        let lo = match lowest {
            // Про старіші сторінка новіших не каже нічого, хоч як її названо.
            _ if whole && side != Side::Newer => 0,
            Some(lowest) if side == Side::Older => lowest,
            Some(lowest) => lowest.min(from),
            // Старіших немає. Новіших — теж, але це не каже нічого про старіші.
            None if side == Side::Newer => from,
            None => 0,
        };
        let past = highest.map_or(from.max(1), |id| id.max(from).saturating_add(1));
        let next = match side {
            Side::Older if from != 0 => from,
            _ => past,
        };
        if side == Side::Newer && highest.is_none_or(|id| id <= from) {
            // Новіших немає, а ми їх чекали: останнє повідомлення тут уже не те.
            if room.topic == 0 {
                self.peeks.insert(room.chat);
            } else if within == Within::Topic {
                self.talk.peek(room);
            }
        }
        let messages = messages.iter().filter_map(|m| parse::message(m, self.me));
        self.changes.push(Change::Page {
            room,
            lo,
            next,
            messages: messages.collect(),
        });
    }

    /// Усе, що треба записати разом, і зсунутий стан.
    pub(super) fn flush(&mut self) -> Option<Batch> {
        if !self.fresh {
            let state = self.boxes.session_state();
            let common = SyncState {
                pts: state.pts,
                qts: state.qts,
                date: state.date,
                seq: state.seq,
            };
            if self.written != Some(common) {
                self.written = Some(common);
                // Першим: решта змін спирається на рядок стану.
                self.changes.insert(0, Change::State(common));
            }
            for channel in state.channels {
                let place = (channel.pts, channel.behind);
                let chat = parse::channel_number(channel.id);
                if let Some(chat) = chat.filter(|chat| !self.hidden.contains(chat))
                    && self.channels.insert(channel.id, place) != Some(place)
                {
                    self.changes.push(Change::Channel(ChannelState {
                        chat,
                        pts: channel.pts,
                        behind: channel.behind,
                    }));
                }
            }
        }
        (!self.changes.is_empty()).then(|| Batch {
            epoch: self.epoch,
            changes: std::mem::take(&mut self.changes),
        })
    }

    pub(super) fn told(&mut self) -> Vec<Told> {
        std::mem::take(&mut self.told)
    }
}

/// `Err(None)` — відповіді не розібрати.
type Answer<T> = Result<T, Option<RpcError>>;

fn read<T: Deserializable>(answer: Result<Vec<u8>, RpcError>) -> Answer<T> {
    T::from_bytes(&answer?).map_err(|_| None)
}

/// На що відповідає повідомлення з черги.
fn answering(out: &Outgoing) -> Option<enums::InputReplyTo> {
    reply_to(out.topic, out.reply, out.quote.as_deref())
}

fn holds_all(count: i32, messages: &[enums::Message]) -> bool {
    usize::try_from(count).is_ok_and(|count| count <= messages.len())
}

/// Файл, який сервер узяв, як вміст альбому.
/// Чи сховане під спойлером: сервер каже це про повідомлення, а не про файл, тож називаємо ще раз.
fn is_hidden(work: &Work) -> bool {
    let load = match work {
        Work::Send(out) => out.load.as_ref(),
        _ => None,
    };
    load.is_some_and(|load| load.spoiler)
}

fn held(media: enums::MessageMedia, spoiler: bool) -> Option<enums::InputMedia> {
    match media {
        enums::MessageMedia::Photo(media) => {
            let Some(enums::Photo::Photo(photo)) = media.photo else {
                return None;
            };
            let id = types::InputPhoto {
                id: photo.id,
                access_hash: photo.access_hash,
                file_reference: photo.file_reference,
            };
            let media = types::InputMediaPhoto {
                spoiler,
                live_photo: false,
                id: id.into(),
                ttl_seconds: None,
                video: None,
            };
            Some(media.into())
        }
        enums::MessageMedia::Document(media) => {
            let Some(enums::Document::Document(document)) = media.document else {
                return None;
            };
            let id = types::InputDocument {
                id: document.id,
                access_hash: document.access_hash,
                file_reference: document.file_reference,
            };
            let media = types::InputMediaDocument {
                spoiler,
                id: id.into(),
                video_cover: None,
                video_timestamp: None,
                ttl_seconds: None,
                query: None,
            };
            Some(media.into())
        }
        _ => None,
    }
}

/// Чим для сервера є файл із черги.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Going {
    File,
    Photo,
    Voice,
    Video,
    Round,
}

impl Going {
    /// Одноразове називає себе лише одноразовим, а що воно таке, видно з решти: у голосового немає
    /// сторін, у фото — тривалості, а хвилю поруч зі сторонами має лише записаний тут кружечок.
    fn of(load: &Load) -> Self {
        match Content::from_code(load.content) {
            Some(Content::Photo) => Self::Photo,
            Some(Content::Voice) => Self::Voice,
            Some(Content::Video) => Self::Video,
            Some(Content::VideoNote) => Self::Round,
            Some(Content::OneTime) if load.length == 0 => Self::Photo,
            Some(Content::OneTime) if load.sides == (0, 0) => Self::Voice,
            Some(Content::OneTime) if !load.wave.is_empty() => Self::Round,
            Some(Content::OneTime) => Self::Video,
            _ => Self::File,
        }
    }
}

fn small(id: i64, parts: i32, name: &str) -> enums::InputFile {
    types::InputFile {
        id,
        parts,
        name: name.into(),
        md5_checksum: String::new(),
    }
    .into()
}

/// На коли відкласти. Поки файл ішов на сервер, час міг і минути: тоді — просто зараз, бо минулого
/// сервер не бере.
fn postponed(out: &Outgoing) -> Option<i32> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.map_or(0, |now| now.as_secs());
    let now = i32::try_from(now).unwrap_or(i32::MAX);
    (out.later > now).then_some(out.later)
}

/// Файл на сервері як вміст повідомлення.
fn media(load: &Load, file: Held) -> enums::InputMedia {
    let uploaded = match file {
        Held::Parts(uploaded) => uploaded,
        Held::Media(media) => return *media,
    };
    let going = Going::of(load);
    // Справжнє ім'я вибраної картинки чи відео чужим не потрібне, а в голосового його й немає.
    let name = match going {
        Going::Photo => "photo.jpg",
        Going::Voice => "voice.ogg",
        Going::Video | Going::Round => "video.mp4",
        Going::File => &load.name,
    };
    let Uploaded {
        file: id, parts, ..
    } = uploaded;
    let file = if uploaded.big {
        let name = name.into();
        types::InputFileBig { id, parts, name }.into()
    } else {
        small(id, parts, name)
    };
    // Без строку одноразове стало б звичайним; найбільший означає «доки не закриють».
    let once = load.content == Content::OneTime.code();
    let seconds = i32::try_from(load.seconds).ok().filter(|left| *left > 0);
    let ttl_seconds = once.then(|| seconds.unwrap_or(i32::MAX));
    let duration = i32::try_from(load.length).unwrap_or(i32::MAX);
    let attribute = match going {
        Going::Photo => {
            return types::InputMediaUploadedPhoto {
                spoiler: load.spoiler,
                live_photo: false,
                file,
                stickers: None,
                ttl_seconds,
                video: None,
            }
            .into();
        }
        Going::Voice => types::DocumentAttributeAudio {
            voice: true,
            duration,
            title: None,
            performer: None,
            waveform: Some(load.wave.clone()),
        }
        .into(),
        Going::Video | Going::Round => types::DocumentAttributeVideo {
            round_message: going == Going::Round,
            // Індекс стоїть першим: дивитись можна, не чекаючи на весь файл.
            supports_streaming: true,
            nosound: false,
            duration: duration.into(),
            w: i32::try_from(load.sides.0).unwrap_or(0),
            h: i32::try_from(load.sides.1).unwrap_or(0),
            preload_prefix_size: None,
            video_start_ts: None,
            video_codec: None,
        }
        .into(),
        Going::File => {
            let file_name = name.into();
            types::DocumentAttributeFilename { file_name }.into()
        }
    };
    types::InputMediaUploadedDocument {
        // Відео без звуку сервер інакше зробив би анімацією.
        nosound_video: going == Going::Video,
        // Без цього сервер зробив би з відео чи картинки щось інше, ніж вибрала людина. А голосове й
        // відео мусять лишитись собою.
        force_file: going == Going::File,
        spoiler: load.spoiler,
        file,
        thumb: uploaded.thumb.map(|thumb| small(thumb, 1, "cover.jpg")),
        mime_type: match going {
            Going::Voice => "audio/ogg",
            _ => mime(name),
        }
        .into(),
        attributes: vec![attribute],
        stickers: None,
        video_cover: None,
        video_timestamp: None,
        ttl_seconds,
    }
    .into()
}

/// Вид файла — за іменем, як у решти клієнтів: чужому застосунку це підказка, чим відкрити.
pub(crate) fn mime(name: &str) -> &'static str {
    let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension);
    match extension.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "mp4" => "video/mp4",
        "pdf" => "application/pdf",
        "txt" => "text/plain",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

/// Скільки сервер просить зачекати.
fn wait(error: &RpcError) -> Option<Duration> {
    let asks = error.name.contains("FLOOD") || error.name.contains("SLOWMODE_WAIT");
    let seconds = error.value.filter(|_| asks)?;
    Some(Duration::from_secs(seconds.into()))
}

pub(super) fn refusal(error: &RpcError) -> ChatRefusal {
    const GONE: [&str; 7] = [
        "PEER_ID_INVALID",
        "CHAT_ID_INVALID",
        "CHANNEL_INVALID",
        "CHANNEL_PRIVATE",
        "MESSAGE_ID_INVALID",
        "MSG_ID_INVALID",
        "INPUT_USER_DEACTIVATED",
    ];
    let name = error.name.as_str();
    if name == "MESSAGE_TOO_LONG" {
        ChatRefusal::TooLong
    } else if name == "INVITE_REQUEST_SENT" {
        ChatRefusal::Requested
    } else if name == "PEER_FLOOD" || name.ends_with("TOO_MUCH") {
        ChatRefusal::TooMany
    } else if GONE.contains(&name) {
        ChatRefusal::Gone
    } else if error.code == 403
        || [
            "FORBIDDEN",
            "ADMIN_REQUIRED",
            "BLOCKED",
            "BANNED",
            "PRIVACY",
            "RESTRICTED",
        ]
        .iter()
        .any(|part| name.contains(part))
        || matches!(
            name,
            "MESSAGE_AUTHOR_REQUIRED" | "MESSAGE_EDIT_TIME_EXPIRED"
        )
    {
        ChatRefusal::Forbidden
    } else {
        ChatRefusal::Failed
    }
}

fn later(pause: Duration) -> Instant {
    let now = Instant::now();
    now.checked_add(pause).unwrap_or(now)
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, clippy::arithmetic_side_effects)]
mod tests;
