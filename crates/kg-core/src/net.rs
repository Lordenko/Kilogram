//! Потік мережі: єдиний, хто говорить із Telegram і тримає ключі авторизації. Однопотоковий tokio;
//! до бази не торкається — просить головний потік, а той — потік сховища (`ARCHITECTURE.md` §1.10).
//!
//! Акаунтів буває кілька, і кожен — окрема задача (`guest`), яку головний потік називає її
//! [`Seat`]. Він шле [`Order`] і отримує [`News`]. Наказ виконується одразу, хоч що потік робить:
//! блокування не чекає ні на сервер, ні на з'єднання. Робота в чатах ([`Work`]) стає в чергу й
//! попередньої не обриває.
//!
//! - `guest` — один акаунт: вхід, з'єднання, файли, прощання;
//! - `keys` — ключі в заблокованій пам'яті, строки;
//! - `link` — одне з'єднання з датацентром;
//! - `files` — шматки файлів, окремими з'єднаннями;
//! - `login` — вхід: телефон, QR-код, хмарний пароль;
//! - `online` — з'єднання акаунта, зокрема заблокованого, 48 годин;
//! - `letters` — листи секретних чатів для скриньки, поки профіль заблоковано;
//! - `calls` — дзвінок: автомат і його запити;
//! - `devices` — пристрої акаунта, новий вхід, хмарний пароль;
//! - `sync` — чати: що спитати далі й що записати; `parse` — об'єкти Telegram для бази;
//! - `remote` — файл на сервері.

mod basics;
mod calls;
mod devices;
mod extra;
mod facts;
mod files;
mod guest;
mod keys;
mod letters;
mod link;
mod login;
pub(crate) mod marks;
mod online;
mod parse;
mod privacy;
pub(crate) mod reach;
mod remote;
mod route;
mod scene;
mod secret;
mod sync;

use std::cell::Cell;
use std::collections::BTreeMap;
use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::rc::Rc;
use std::time::{Duration, Instant};

use grammers_crypto::AuthKey;
use kg_calls::machine::Do as CallDo;
use kg_crypto::wipe_call_stack;
use kg_ipc::{Device, DeviceRefusal, Link, LoginRefusal, LoginStep, PrivacyRefusal};
use kg_secmem::Arena;
use kg_store::Letter;
use kg_store::chats::Snapshot;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::{JoinError, JoinSet, LocalSet};

use self::calls::Board;
pub(crate) use self::calls::Line;
pub(crate) use self::devices::DeviceAsk;
pub(crate) use self::facts::{acquaint, facts, phone_card, poll_of, takes_comments};
pub(crate) use self::files::{Passed, Piece, Spot, Uploaded};
use self::guest::{Cue, Guest, Left};
pub(crate) use self::keys::account_key;
pub(crate) use self::login::Input;
use self::online::Works;
pub(crate) use self::parse::{bare, channel_number, cut, line, one_line};
pub(crate) use self::privacy::PrivacyAsk;
pub(crate) use self::remote::{Keys, Kit, Remote, played_max};
use self::route::Road;
pub(crate) use self::route::Route;
pub(crate) use self::scene::{Dress, Hung, WallFile, Worn};
pub(crate) use self::secret::{Parcel, SecretWork};
#[cfg(test)]
pub(crate) use self::sync::Manager;
pub(crate) use self::sync::{
    ActTold, ActWork, Ad, Allowed, Asker, Ballot, Batch, Button, Caller, Choice, Connected,
    Connection, DutyTold, DutyWork, Found, Full, Goods, Helper, Invitation, Invite, Invited, Item,
    Notice, Origin, Outcome, Page, Postponed, Query, Question, ReachTold, ReachWork, Results,
    Saying, SceneTold, SceneWork, Search, SearchWork, Side, StockTold, StockWork, TalkWork, Then,
    Thread, Told, TopicEdit, Within, Work, mime,
};
use crate::files::Unloaded;
use crate::mailbox::{Closed, Inbox, Outbox, mailbox};
use crate::seat::Seat;

// Бібліотеки протоколу пишуть у журнал номери повідомлень і часом вміст. У релізі його вирізає
// фіча `release_max_level_off`; загубиться вона з Cargo.toml — реліз не збереться (інваріант 8).
#[cfg(not(debug_assertions))]
const _: () = assert!(
    tracing::level_filters::STATIC_MAX_LEVEL
        .into_level()
        .is_none()
);

/// Шар TL, у якому приходять і лежать у базі сирі об'єкти.
pub(crate) const LAYER: i32 = grammers_tl_types::LAYER;

/// Заблокована пам'ять потоку: на кожен акаунт — до десятка ключів по 256 байтів, а після
/// блокування — щілина скриньки, 4 КіБ номерів блоків і ключ зовнішнього шару. Акаунтів — до шести
/// своїх, резервний і той, у який саме входять. Тут же — пароль 2FA і ключі одного секретного чату,
/// поки над ним працює потік сховища.
pub(crate) const ARENA: usize = 128 * 1024;

/// Стек потоку. Розбір TL рекурсивний, до `MAX_DEPTH` рівнів, а в незоптимізованій збірці кадр
/// одного рівня — десятки КіБ.
const STACK: usize = 8 * 1024 * 1024;

/// Робіт, які потік ще не взяв. Бере він їх щомиті, крім кількох секунд з'єднання.
const WORKS: usize = 256;
/// Так само — слів про дзвінок.
const LINES: usize = 256;

/// Скільки чекати на сервер під час виходу.
pub(crate) const FAREWELL: Duration = Duration::from_secs(5);

/// Датацентр.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Dc {
    pub(crate) id: i32,
    /// Тестовий: інші адреси, інші акаунти.
    pub(crate) test: bool,
}

/// Вхід, як його тримає профіль.
#[derive(Clone)]
pub(crate) struct Account {
    pub(crate) dc: Dc,
    pub(crate) user_id: i64,
    pub(crate) name: String,
    /// Чи є Premium: від нього залежить, скільки акаунтів тримає профіль.
    pub(crate) premium: bool,
    /// Постійний ключ авторизації. Байти — в арені потоку мережі.
    pub(crate) key: AuthKey,
    /// Такі самі ключі чужих датацентрів: там лежать чужі файли.
    pub(crate) lines: Vec<(i32, AuthKey)>,
}

/// З чого починати чати.
pub(crate) struct Follow {
    /// Номер цієї синхронізації: зміни й роботи попередніх уже не дійсні.
    pub(crate) epoch: u32,
    pub(crate) snapshot: Snapshot,
    /// Що ще треба зробити: чого чекали від попередньої синхронізації й чого не знає знімок.
    pub(crate) works: Vec<Work>,
    /// Чиї файли сервер мусить дістати раніше за саме повідомлення.
    pub(crate) loads: Vec<Unloaded>,
    /// Скільки зачекати перед першим запитом.
    pub(crate) pause: Duration,
}

/// Акаунт відкритого профілю й канал його робіт.
pub(crate) struct Opening {
    seat: Seat,
    reserve: bool,
    account: Account,
    works: Works,
}

/// Що зробити.
pub(crate) enum Order {
    /// Профіль відкрито: ось усі його акаунти. Того, хто лишався на зв'язку, але до цього профілю
    /// не належить, потік забуває.
    Open(Vec<Opening>, Route),
    /// Людина вибрала іншу дорогу: з'єднання, що є, рвуться одразу.
    Route(Route),
    /// Профіль відкривають: у тих, хто лишився на зв'язку, місця тепер такі. Окремо від
    /// [`Self::Open`]: профіль, який заблокували ще під час відкриття, акаунтів не отримає, а листи
    /// до них лягатимуть уже в щілини нових місць (`AUDIT.md` S168).
    Reseat(Vec<(Seat, (Dc, i64))>),
    /// Увійти в акаунт на цьому місці.
    LogIn {
        seat: Seat,
        reserve: bool,
        works: Works,
        /// Чому входити доводиться знову.
        why: Option<LoginRefusal>,
    },
    /// Для акаунта на цьому місці. Його вже немає — нічого.
    At(Seat, Act),
    /// Акаунта на цьому місці більше не треба.
    Leave(Seat),
    /// Блокування онлайн: забути постійні ключі, лишитись на зв'язку. Резервний акаунт — забути
    /// зовсім. Відповідь — [`News::Quiet`].
    Hold,
    /// Серверні дії примусу тимчасовими ключами, з усіма акаунтами разом — збоку: ні наступний
    /// наказ, ні новий вхід на них не чекають, інакше затримка видала б примус. Триває не довше за
    /// [`FAREWELL`].
    Farewell { log_out: bool, end_others: bool },
    /// Закрити все й забути ключі. Відповідь — [`News::Quiet`].
    Stop,
    /// Рушій убито: дзвінка більше немає. Далі новини дзвінків — із цією міткою.
    Hush(u32),
}

/// Що зробити з одним акаунтом.
pub(crate) enum Act {
    /// Людина щось ввела.
    Login(Input),
    /// Чи записано [`News::LoggedIn`] у профіль.
    Saved(bool),
    /// Стежити за чатами акаунта, який уже тут.
    Follow(Box<Follow>),
    /// Возити файли цього акаунта: шматки — цим каналом.
    Files(mpsc::UnboundedReceiver<Piece>, Vec<(i32, AuthKey)>),
    LogOut,
    /// Про пристрої акаунта. Відповідь — [`News::Devices`] чи [`News::DeviceRefused`].
    Devices(DeviceAsk),
    /// Про приватність акаунта. Відповідь — завжди [`News::Privacy`].
    Privacy(PrivacyAsk),
    /// Слухати листи секретних чатів, поки заблоковано: `qts` і час, до яких усе вже в базі.
    /// `None` — класти їх більше нікуди.
    Letters(Option<(i32, i32)>),
    /// [`News::Letters`] уже на диску.
    Kept,
}

/// Що сталося. Поруч іде [`Seat`] — у кого; [`Seat::NOBODY`] — не в акаунта.
pub(crate) enum News {
    Link(Link),
    /// Що спитати в людини.
    Login(LoginStep),
    Refused {
        why: LoginRefusal,
        wait: u32,
    },
    /// Вхід вдався: записати. Відповідь — [`Act::Saved`].
    LoggedIn(Account),
    /// Зміни в чатах: записати всі разом.
    Batch(Batch),
    /// Чого з того, що просила людина, не буде.
    Told {
        epoch: u32,
        told: Vec<Told>,
    },
    /// Листи до заблокованого ядра: у скриньку. Відповідь — [`Act::Kept`] чи [`Act::Letters`];
    /// доти наступних не буде.
    Letters(Vec<Letter>),
    /// Заблокованому ядру: хтось написав. Хто й що — невідомо.
    Stirred {
        loud: bool,
    },
    /// Шматок файла, про який просив [`Piece`] з таким самим номером роботи.
    Passed(u32, Passed),
    /// Новий постійний ключ чужого датацентру: записати в профіль.
    Line(i32, AuthKey),
    /// Пристрої акаунта: на прохання й щоразу, як з'явиться новий вхід.
    Devices(Vec<Device>),
    /// Приватність акаунта: що відомо і чому не вийшло.
    Privacy {
        now: Option<kg_ipc::Privacy>,
        refused: Option<PrivacyRefusal>,
    },
    DeviceRefused {
        why: DeviceRefusal,
        wait: u32,
    },
    /// Чи немає в акаунта хмарного пароля.
    TwoFactor {
        missing: bool,
    },
    /// Як акаунт зветься зараз і чи є в нього Premium.
    Me {
        name: String,
        premium: bool,
    },
    /// Сесії на сервері більше немає: стерти акаунт із профілю, якщо він там є. На цьому місці
    /// тепер нікого; чому — якщо людина не просила про це сама.
    LoggedOut(Option<LoginRefusal>),
    /// Постійних ключів у цьому потоці вже немає.
    Quiet {
        /// Хто лишився на зв'язку.
        held: Vec<Seat>,
        /// Чи ще хтось прощається з сервером: до [`FAREWELL`].
        parting: bool,
    },
    /// Заблокованому ядру більше нічим з'єднати цей акаунт.
    Expired,
    /// Що зробити з дзвінком. Першою — мітка останнього [`Order::Hush`].
    Call(u32, Box<CallDo>),
    /// Хто співрозмовник.
    Caller {
        tag: u32,
        user: i64,
        name: String,
    },
}

/// Канали одного акаунта. З кожним відкриттям — нові, а старі зникають разом із тим, що в них.
struct Channels {
    /// Окремо від наказів: наказ обриває запит, а робота чекає на нього.
    /// У купі: блок каналу живе довше за роботу, і номер чату лишався б у ньому після блокування.
    works: mpsc::Sender<(u32, Box<Work>)>,
    pieces: Option<mpsc::UnboundedSender<Piece>>,
}

/// Ручка головного потоку.
pub(crate) struct Net {
    orders: mpsc::UnboundedSender<Order>,
    /// Теж окремо: слово про дзвінок не обриває запитів.
    lines: mpsc::Sender<(Seat, Line)>,
    accounts: BTreeMap<Seat, Channels>,
    news: Inbox<(Seat, News)>,
}

impl Net {
    pub(crate) fn start(arena: Arena) -> io::Result<Self> {
        let (orders, inbox) = mpsc::unbounded_channel();
        let (lines, said) = mpsc::channel(LINES);
        let (outbox, news) = mailbox()?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .enable_time()
            .build()?;
        std::thread::Builder::new()
            .name("kg-net".into())
            .stack_size(STACK)
            .spawn(move || {
                let context = Context::new(arena, outbox);
                let worker = Worker {
                    board: Board::new(&context, said),
                    context,
                    orders: inbox,
                    route: Route::Unknown,
                    guests: BTreeMap::new(),
                    leaving: Vec::new(),
                    tasks: JoinSet::new(),
                };
                LocalSet::new().block_on(&runtime, Box::pin(worker.run()));
            })?;
        Ok(Self {
            orders,
            lines,
            accounts: BTreeMap::new(),
            news,
        })
    }

    /// Потік живе, доки живе ручка, тож загубитись наказ може лише під час виходу.
    pub(crate) fn order(&self, order: Order) {
        let _ = self.orders.send(order);
    }

    /// Наказ одному акаунту.
    pub(crate) fn at(&self, seat: Seat, act: Act) {
        self.order(Order::At(seat, act));
    }

    /// Профіль відкрито: його акаунти, для кожного — чи він резервний.
    pub(crate) fn open(&mut self, accounts: Vec<(Seat, bool, Account)>, route: Route) {
        self.accounts.clear();
        let accounts = accounts.into_iter();
        let accounts = accounts.map(|(seat, reserve, account)| Opening {
            seat,
            reserve,
            account,
            works: self.channel(seat),
        });
        let accounts = accounts.collect();
        self.order(Order::Open(accounts, route));
    }

    /// Нові місця тих, хто лишився на зв'язку: чий акаунт — датацентр і номер користувача.
    pub(crate) fn reseat(&self, seats: Vec<(Seat, (Dc, i64))>) {
        self.order(Order::Reseat(seats));
    }

    /// Увійти в акаунт на цьому місці; `why` — чому доводиться знову.
    pub(crate) fn log_in(&mut self, seat: Seat, reserve: bool, why: Option<LoginRefusal>) {
        let works = self.channel(seat);
        self.order(Order::LogIn {
            seat,
            reserve,
            works,
            why,
        });
    }

    fn channel(&mut self, seat: Seat) -> Works {
        let (works, waiting) = mpsc::channel(WORKS);
        let pieces = None;
        self.accounts.insert(seat, Channels { works, pieces });
        waiting
    }

    /// На цьому місці більше нікого.
    pub(crate) fn leave(&mut self, seat: Seat) {
        self.accounts.remove(&seat);
        self.order(Order::Leave(seat));
    }

    /// Профіль закривають: чатів і файлів більше не буде ні в кого. `online` — лишитись на
    /// зв'язку.
    pub(crate) fn hush(&mut self, online: bool) {
        self.accounts.clear();
        self.order(if online { Order::Hold } else { Order::Stop });
    }

    /// Робота для синхронізації `epoch`. `false` — потік не встигає: роботи загублено, і чати
    /// треба почати знову ([`Act::Follow`]).
    #[must_use]
    pub(crate) fn work(&self, seat: Seat, epoch: u32, work: Work) -> bool {
        let account = self.accounts.get(&seat);
        account.is_some_and(|own| own.works.try_send((epoch, Box::new(work))).is_ok())
    }

    /// Слово про дзвінок; `seat` — чий, якщо дзвонимо ми. `false` — потік не встигає.
    #[must_use]
    pub(crate) fn line(&self, seat: Seat, line: Line) -> bool {
        self.lines.try_send((seat, line)).is_ok()
    }

    /// Починає возити файли; попереднє кидає.
    pub(crate) fn carry(&mut self, seat: Seat, keys: Vec<(i32, AuthKey)>) {
        let (pieces, inbox) = mpsc::unbounded_channel();
        if let Some(account) = self.accounts.get_mut(&seat) {
            account.pieces = Some(pieces);
            self.at(seat, Act::Files(inbox, keys));
        }
    }

    /// Шматків у черзі — не більше, ніж робіт: наступний просять, коли попередній доїхав.
    pub(crate) fn piece(&self, seat: Seat, piece: Piece) {
        let account = self.accounts.get(&seat);
        if let Some(pieces) = account.and_then(|own| own.pieces.as_ref()) {
            let _ = pieces.send(piece);
        }
    }

    /// Наступна новина; `None` — поки немає.
    pub(crate) fn next(&self) -> Result<Option<(Seat, News)>, Closed> {
        self.news.next()
    }

    /// Стає читабельним, коли є новина.
    pub(crate) fn ready(&self) -> BorrowedFd<'_> {
        self.news.as_fd()
    }

    /// Чекає, доки потік виконає накази, попрощається й закінчиться, але не довше за `limit`.
    pub(crate) fn stop(self, limit: Duration) {
        drop(self.orders);
        self.news.drain(limit);
    }
}

/// Власні `api_id` і `api_hash` (`CLAUDE.md`, «Секрети»): потрапляють у бінарник під час збірки.
#[derive(Clone, Copy)]
struct Api {
    id: i32,
    hash: &'static str,
}

impl Api {
    fn built_in() -> Option<Self> {
        let id = option_env!("KILOGRAM_API_ID")?.trim().parse().ok()?;
        let hash = option_env!("KILOGRAM_API_HASH")?.trim();
        (!hash.is_empty()).then_some(Self { id, hash })
    }
}

/// Спільне для всього, що робить потік.
#[derive(Clone)]
struct Context {
    arena: Arena,
    news: Outbox<(Seat, News)>,
    /// Чиї новини. Спільне для всього, що робить один акаунт: після розблокування місце в нього
    /// нове, а з'єднання — те саме.
    seat: Rc<Cell<Seat>>,
    /// Прямо чи через проксі: теж своє в кожного акаунта, і спільне для всіх його з'єднань.
    road: Road,
    /// На скільки годинник сервера попереду: проксі, схожий на сайт, не приймає привітань із
    /// майбутнього.
    clock: Rc<Cell<i32>>,
    api: Option<Api>,
    times: &'static keys::Times,
    /// Вхід — на тестові сервери.
    test: bool,
}

impl Context {
    fn new(arena: Arena, news: Outbox<(Seat, News)>) -> Self {
        #[cfg(feature = "dev")]
        let on = |name| std::env::var_os(name).is_some();
        #[cfg(feature = "dev")]
        let (hasty, test) = (
            on(crate::process::dev::HASTE),
            on(crate::process::dev::TEST_DC),
        );
        #[cfg(not(feature = "dev"))]
        let (hasty, test) = (false, false);
        let api = Api::built_in();
        // Підставному серверу байдуже, хто ми, а перевіряти треба й збірку без ключів.
        #[cfg(feature = "dev")]
        let api = api.or_else(|| {
            let hash = "fake";
            link::fake::address().map(|_| Api { id: 1, hash })
        });
        Self {
            arena,
            news,
            seat: Rc::new(Cell::new(Seat::NOBODY)),
            road: Road::new(Route::Unknown).0,
            clock: Rc::default(),
            api,
            times: if hasty { &keys::HASTY } else { &keys::TIMES },
            test,
        }
    }

    /// Те саме, але для акаунта на місці `seat`; другим — чим міняти його дорогу.
    fn at(&self, seat: Seat, route: Route) -> (Self, watch::Sender<Route>) {
        let (road, sender) = Road::new(route);
        let context = Self {
            seat: Rc::new(Cell::new(seat)),
            road,
            clock: Rc::default(),
            ..self.clone()
        };
        (context, sender)
    }

    fn tell(&self, news: News) {
        self.news.send((self.seat.get(), news));
    }
}

/// Акаунт очима потоку: його задача живе сама.
struct Place {
    cues: mpsc::UnboundedSender<Cue>,
    route: watch::Sender<Route>,
    reserve: bool,
    /// Чий він, якщо лишився на зв'язку після блокування.
    who: Option<(Dc, i64)>,
}

impl Place {
    /// Та сама дорога з'єднань не рве: профіль відкрили знову.
    fn turn_to(&self, route: &Route) {
        self.route.send_if_modified(|old| {
            let same = old == route;
            *old = route.clone();
            !same
        });
    }
}

/// Роздає накази акаунтам і веде єдиний дзвінок.
struct Worker {
    context: Context,
    orders: mpsc::UnboundedReceiver<Order>,
    board: Board,
    /// Дорога відкритого профілю; профіль закрито — невідома.
    route: Route,
    guests: BTreeMap<Seat, Place>,
    /// Кого тут уже немає, але хто ще міг не забути ключів, і коли його відпустили: блокування
    /// мусить дочекатись і їх (`AUDIT.md` S167).
    leaving: Vec<(oneshot::Receiver<Left>, Instant)>,
    /// Задачі акаунтів, зокрема тих, що прощаються з сервером, хоч тут їх уже й немає.
    tasks: JoinSet<()>,
}

impl Worker {
    async fn run(mut self) {
        loop {
            // Наказ — перший і не чекає ні на що: блокування стоїть у тій самій черзі.
            tokio::select! {
                biased;
                order = self.orders.recv() => match order {
                    Some(order) => self.obey(order).await,
                    None => break,
                },
                () = self.board.turn() => {}
                Some(ended) = self.tasks.join_next() => check(ended),
            }
            // Ключі й пароль проходять через кадри чужих бібліотек (`AUDIT.md` S8).
            wipe_call_stack();
        }
        self.guests.clear();
        while let Some(ended) = self.tasks.join_next().await {
            check(ended);
        }
    }

    async fn obey(&mut self, order: Order) {
        match order {
            Order::Open(accounts, route) => self.open(accounts, route),
            Order::Route(route) => {
                for place in self.guests.values() {
                    place.turn_to(&route);
                }
                self.route = route;
            }
            Order::LogIn {
                seat,
                reserve,
                works,
                why,
            } => {
                let guest = |context, wire, cues| Guest::log_in(context, wire, cues, works, why);
                self.seat(seat, reserve, guest);
            }
            Order::At(seat, act) => {
                if let Some(place) = self.guests.get(&seat) {
                    let _ = place.cues.send(Cue::Act(act));
                }
            }
            Order::Leave(seat) => {
                if let Some(place) = self.guests.remove(&seat) {
                    let (ack, left) = oneshot::channel();
                    let stays = false;
                    let _ = place.cues.send(Cue::Close { stays, ack });
                    // Довше за прощання не живе жоден.
                    self.leaving.retain(|(_, since)| since.elapsed() < FAREWELL);
                    self.leaving.push((left, Instant::now()));
                }
            }
            Order::Reseat(seats) => {
                for (seat, who) in seats {
                    let old = self.guests.iter().find(|(_, own)| own.who == Some(who));
                    let old = old.map(|(old, _)| *old);
                    if let Some(place) = old.and_then(|old| self.guests.remove(&old)) {
                        let _ = place.cues.send(Cue::Reseat(seat));
                        self.guests.insert(seat, place);
                    }
                }
            }
            Order::Hold => self.quiet(true).await,
            Order::Stop => self.quiet(false).await,
            Order::Farewell {
                log_out,
                end_others,
            } => {
                for place in std::mem::take(&mut self.guests).into_values() {
                    let _ = place.cues.send(Cue::Farewell {
                        log_out,
                        end_others,
                    });
                }
            }
            Order::Hush(tag) => self.board.hush(tag),
        }
    }

    fn open(&mut self, accounts: Vec<Opening>, route: Route) {
        self.route = route;
        let mut held = std::mem::take(&mut self.guests);
        // Задача вже скінчилась: ключі прострочено.
        held.retain(|_, place| !place.cues.is_closed());
        for Opening {
            seat,
            reserve,
            account,
            works,
        } in accounts
        {
            let who = Some((account.dc, account.user_id));
            let old = held.iter().find(|(_, place)| place.who == who);
            let old = old.map(|(old, _)| *old).and_then(|old| held.remove(&old));
            if let Some(mut place) = old {
                place.turn_to(&self.route);
                let _ = place.cues.send(Cue::Unlock(seat, Box::new(account), works));
                (place.who, place.reserve) = (None, reserve);
                self.guests.insert(seat, place);
                continue;
            }
            let guest = |context, wire, cues| Guest::open(context, wire, cues, works, account);
            self.seat(seat, reserve, guest);
        }
        self.board.open();
    }

    fn seat(
        &mut self,
        seat: Seat,
        reserve: bool,
        guest: impl FnOnce(Context, calls::Wire, mpsc::UnboundedReceiver<Cue>) -> Guest,
    ) {
        let (cues, inbox) = mpsc::unbounded_channel();
        let (context, route) = self.context.at(seat, self.route.clone());
        let wire = self.board.wire(&context);
        self.tasks.spawn_local(guest(context, wire, inbox).run());
        let place = Place {
            cues,
            route,
            reserve,
            who: None,
        };
        self.guests.insert(seat, place);
    }

    /// Профіль закривають. Каже [`News::Quiet`], коли кожен акаунт забув усе, що мусив: кроки їхніх
    /// задач наказ обриває, тож чекати тут — це мить.
    async fn quiet(&mut self, stays: bool) {
        // Хто лишається чи прощається, має свою копію.
        self.route = Route::Unknown;
        let guests = std::mem::take(&mut self.guests).into_iter();
        let asked = guests.map(|(seat, place)| {
            let (ack, left) = oneshot::channel();
            let stays = stays && !place.reserve;
            let _ = place.cues.send(Cue::Close { stays, ack });
            (seat, place, left)
        });
        let asked = asked.collect::<Vec<_>>();
        let mut parting = false;
        for (left, since) in std::mem::take(&mut self.leaving) {
            let left = left.await.unwrap_or_default();
            parting |= left.parts && since.elapsed() < FAREWELL;
        }
        for (seat, mut place, left) in asked {
            // Задачі вже немає — нема чого й забувати.
            let Left { who, parts } = left.await.unwrap_or_default();
            parting |= parts;
            if who.is_some() {
                place.who = who;
                self.guests.insert(seat, place);
            }
        }
        self.board.hold();
        let held = self.guests.keys().copied().collect();
        self.context.tell(News::Quiet { held, parting });
    }
}

/// Задача впала — далі працювати не можна: разом із нею зник би акаунт, і ніхто б не помітив.
fn check(ended: Result<(), JoinError>) {
    if let Err(error) = ended
        && let Ok(panic) = error.try_into_panic()
    {
        std::panic::resume_unwind(panic);
    }
}
