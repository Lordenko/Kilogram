//! Потік мережі: єдиний, хто говорить із Telegram і тримає ключі авторизації. Однопотоковий tokio;
//! до бази не торкається — просить головний потік, а той — потік сховища (`ARCHITECTURE.md` §1.10).
//!
//! Головний потік шле [`Order`] і отримує [`News`]. Наказ виконується одразу, хоч що потік
//! робить: блокування не чекає ні на сервер, ні на з'єднання. Робота в чатах ([`Work`]) стає в
//! чергу й попередньої не обриває.
//!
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

mod calls;
mod devices;
mod files;
mod keys;
mod letters;
mod link;
mod login;
mod online;
mod parse;
mod remote;
mod secret;
mod sync;

use std::future::Future;
use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::pin::Pin;
use std::time::Duration;

use grammers_crypto::AuthKey;
use kg_calls::machine::Do as CallDo;
use kg_crypto::wipe_call_stack;
use kg_ipc::{Device, DeviceRefusal, Link, LoginRefusal, LoginStep};
use kg_secmem::Arena;
use kg_store::Letter;
use kg_store::chats::Snapshot;
use tokio::sync::mpsc;
use tokio::time::timeout;

pub(crate) use self::calls::Line;
use self::calls::{Board, Wire};
pub(crate) use self::devices::DeviceAsk;
use self::files::Files;
pub(crate) use self::files::{Passed, Piece, Spot, Uploaded};
pub(crate) use self::keys::account_key;
pub(crate) use self::login::Input;
use self::online::{Online, Works};
pub(crate) use self::parse::{bare, channel_number, cut, line};
pub(crate) use self::remote::Remote;
pub(crate) use self::secret::{Parcel, SecretWork};
pub(crate) use self::sync::{Batch, Page, Side, Told, Work};
use crate::mailbox::{Closed, Inbox, Outbox, mailbox};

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

/// Заблокована пам'ять потоку: до десятка ключів по 256 байтів і пароль 2FA. Тут же потік сховища
/// тримає ключі одного секретного чату, поки над ним працює, а після блокування — щілину скриньки:
/// 4 КіБ номерів блоків і ключ зовнішнього шару.
pub(crate) const ARENA: usize = 48 * 1024;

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
    /// Скільки зачекати перед першим запитом.
    pub(crate) pause: Duration,
}

/// Що зробити.
pub(crate) enum Order {
    /// Профіль відкрито; `None` — акаунта в ньому немає, треба увійти. Акаунт — уже записаний.
    Open(Option<Account>),
    /// Людина щось ввела.
    Login(Input),
    /// Чи записано [`News::LoggedIn`] у профіль.
    Saved(bool),
    /// Стежити за чатами акаунта, який уже тут.
    Follow(Follow),
    /// Возити файли цього акаунта: шматки — цим каналом.
    Files(mpsc::UnboundedReceiver<Piece>, Vec<(i32, AuthKey)>),
    LogOut,
    /// Про пристрої акаунта. Відповідь — [`News::Devices`] чи [`News::DeviceRefused`].
    Devices(DeviceAsk),
    /// Блокування онлайн: забути постійний ключ, лишитись на зв'язку.
    Hold,
    /// Слухати листи секретних чатів, поки заблоковано: `qts` і час, до яких усе вже в базі.
    /// `None` — класти їх більше нікуди.
    Letters(Option<(i32, i32)>),
    /// [`News::Letters`] уже на диску.
    Kept,
    /// Серверні дії примусу тимчасовим ключем — збоку: ні наступний наказ, ні новий вхід на них не
    /// чекають, інакше затримка видала б примус. Триває не довше за [`FAREWELL`].
    Farewell {
        log_out: bool,
        end_others: bool,
    },
    /// Закрити все й забути ключі.
    Stop,
    /// Рушій убито: дзвінка більше немає. Далі новини дзвінків — із цією міткою.
    Hush(u32),
}

/// Що сталося.
pub(crate) enum News {
    Link(Link),
    /// Що спитати в людини.
    Login(LoginStep),
    Refused {
        why: LoginRefusal,
        wait: u32,
    },
    /// Вхід вдався: записати. Відповідь — [`Order::Saved`].
    LoggedIn(Account),
    /// Зміни в чатах: записати всі разом.
    Batch(Batch),
    /// Чого з того, що просила людина, не буде.
    Told {
        epoch: u32,
        told: Vec<Told>,
    },
    /// Листи до заблокованого ядра: у скриньку. Відповідь — [`Order::Kept`] чи
    /// [`Order::Letters`]; доти наступних не буде.
    Letters(Vec<Letter>),
    /// Шматок файла, про який просив [`Piece`] з таким самим номером роботи.
    Passed(u32, Passed),
    /// Новий постійний ключ чужого датацентру: записати в профіль.
    Line(i32, AuthKey),
    /// Пристрої акаунта: на прохання й щоразу, як з'явиться новий вхід.
    Devices(Vec<Device>),
    DeviceRefused {
        why: DeviceRefusal,
        wait: u32,
    },
    /// Чи немає в акаунта хмарного пароля.
    TwoFactor {
        missing: bool,
    },
    /// Сесії на сервері більше немає: стерти акаунт із профілю, якщо він там є.
    LoggedOut,
    /// Постійного ключа в цьому потоці вже немає.
    Quiet {
        /// Чи лишився на зв'язку.
        online: bool,
        /// Чи ще прощається з сервером: до [`FAREWELL`].
        parting: bool,
    },
    /// Заблокованому ядру більше нічим з'єднатись.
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

/// Ручка головного потоку.
pub(crate) struct Net {
    orders: mpsc::UnboundedSender<Order>,
    /// Окремо від наказів: наказ обриває запит, а робота чекає на нього.
    /// У купі: блок каналу живе довше за роботу, і номер чату лишався б у ньому після блокування.
    works: mpsc::Sender<(u32, Box<Work>)>,
    /// Теж окремо: слово про дзвінок не обриває запитів.
    lines: mpsc::Sender<Line>,
    /// Канал файлів відкритого профілю: з кожним — новий, а старий зникає разом із тим, що в ньому.
    pieces: Option<mpsc::UnboundedSender<Piece>>,
    news: Inbox<News>,
}

impl Net {
    pub(crate) fn start(arena: Arena) -> io::Result<Self> {
        let (orders, inbox) = mpsc::unbounded_channel();
        let (works, waiting) = mpsc::channel(WORKS);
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
                let (board, wire) = calls::board(&context, said);
                let worker = Worker {
                    context,
                    board,
                    wire,
                    orders: inbox,
                    works: waiting,
                    files: None,
                    mode: Mode::Off,
                    parting: None,
                };
                runtime.block_on(Box::pin(worker.run()));
            })?;
        Ok(Self {
            orders,
            works,
            lines,
            pieces: None,
            news,
        })
    }

    /// Потік живе, доки живе ручка, тож загубитись наказ може лише під час виходу.
    pub(crate) fn order(&self, order: Order) {
        let _ = self.orders.send(order);
    }

    /// Робота для синхронізації `epoch`. `false` — потік не встигає: роботи загублено, і чати
    /// треба почати знову ([`Order::Follow`]).
    #[must_use]
    pub(crate) fn work(&self, epoch: u32, work: Work) -> bool {
        self.works.try_send((epoch, Box::new(work))).is_ok()
    }

    /// Слово про дзвінок. `false` — потік не встигає.
    #[must_use]
    pub(crate) fn line(&self, line: Line) -> bool {
        self.lines.try_send(line).is_ok()
    }

    /// Починає возити файли; попереднє кидає.
    pub(crate) fn carry(&mut self, keys: Vec<(i32, AuthKey)>) {
        let (pieces, inbox) = mpsc::unbounded_channel();
        self.pieces = Some(pieces);
        self.order(Order::Files(inbox, keys));
    }

    /// Файлів більше не возити.
    pub(crate) fn drop_files(&mut self) {
        self.pieces = None;
    }

    /// Шматків у черзі — не більше, ніж робіт: наступний просять, коли попередній доїхав.
    pub(crate) fn piece(&self, piece: Piece) {
        if let Some(pieces) = &self.pieces {
            let _ = pieces.send(piece);
        }
    }

    /// Наступна новина; `None` — поки немає.
    pub(crate) fn next(&self) -> Result<Option<News>, Closed> {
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
    news: Outbox<News>,
    api: Option<Api>,
    times: &'static keys::Times,
    /// Вхід — на тестові сервери.
    test: bool,
}

impl Context {
    fn new(arena: Arena, news: Outbox<News>) -> Self {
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
            api,
            times: if hasty { &keys::HASTY } else { &keys::TIMES },
            test,
        }
    }

    fn tell(&self, news: News) {
        self.news.send(news);
    }
}

enum Mode {
    Off,
    Login {
        inputs: mpsc::UnboundedSender<Input>,
        flow: Pin<Box<dyn Future<Output = Online>>>,
    },
    Online(Box<Online>),
}

struct Worker {
    context: Context,
    orders: mpsc::UnboundedReceiver<Order>,
    works: Works,
    board: Board,
    wire: Wire,
    /// Файли: лише поки профіль відкрито.
    files: Option<Files>,
    mode: Mode,
    /// Акаунт, якого тут уже немає, прощається з сервером.
    parting: Option<Parting>,
}

type Parting = Pin<Box<dyn Future<Output = ()>>>;

impl Worker {
    async fn run(mut self) {
        loop {
            // Наказ — перший: робота, яку він перервав, або вже непотрібна, або почнеться
            // спочатку. Сам він не чекає ні на що: блокування стоїть у тій самій черзі.
            let mut turned = false;
            let order = {
                let turn = self
                    .mode
                    .turn(&self.context, &mut self.works, &mut self.wire);
                let files = Files::turn(&mut self.files);
                tokio::pin!(turn, files);
                loop {
                    tokio::select! {
                        biased;
                        order = self.orders.recv() => break Some(order),
                        () = part(&mut self.parting) => break None,
                        // Дзвінок запитів не обриває: кілька його слів за секунду інакше не дали б
                        // дочекатись жодної відповіді.
                        () = self.board.turn() => wipe_call_stack(),
                        () = &mut turn => {
                            turned = true;
                            break None;
                        }
                        () = &mut files => break None,
                    }
                }
            };
            if turned {
                if !matches!(self.mode, Mode::Online(_)) {
                    self.files = None;
                    self.cut_off();
                }
                self.tell_files();
            }
            let Some(order) = order else {
                continue;
            };
            let Some(order) = order else {
                self.mode = Mode::Off;
                if let Some(parting) = self.parting.take() {
                    parting.await;
                }
                return;
            };
            self.obey(order);
            self.tell_files();
            // Ключі й пароль проходять через кадри чужих бібліотек (`AUDIT.md` S8).
            wipe_call_stack();
        }
    }

    /// Файли йдуть тим самим ключем, що й повідомлення, і лише поки ті на зв'язку.
    fn tell_files(&self) {
        if let (Some(files), Mode::Online(online)) = (&self.files, &self.mode) {
            files.home(online.home());
        }
    }

    /// Входу, з якого дзвонили, більше немає.
    fn cut_off(&mut self) {
        self.board.cut_off();
        self.wire.forget();
    }

    fn obey(&mut self, order: Order) {
        match order {
            Order::Open(None) => self.mode = Mode::log_in(&self.context, None),
            Order::Open(Some(account)) => {
                match &mut self.mode {
                    Mode::Online(online) if online.is(&account) => online.unlock(account),
                    mode => {
                        *mode = Mode::Online(Box::new(Online::new(&self.context, account, None)));
                    }
                }
                self.board.open();
            }
            Order::Hush(tag) => {
                self.board.hush(tag);
                self.wire.forget();
            }
            Order::Login(input) => {
                if let Mode::Login { inputs, .. } = &self.mode {
                    let _ = inputs.send(input);
                }
            }
            // Без запису сесія однаково зникла б із наступним блокуванням, а на сервері лишилась.
            Order::Saved(done) => {
                if let Mode::Online(online) = &mut self.mode {
                    online.saved(done);
                    self.board.open();
                }
            }
            Order::Follow(from) => {
                if let Mode::Online(online) = &mut self.mode {
                    online.follow(from);
                }
            }
            Order::Files(pieces, keys) => {
                self.files = Some(Files::new(&self.context, pieces, keys));
            }
            Order::LogOut => {
                self.files = None;
                if let Mode::Online(online) = &mut self.mode {
                    online.log_out();
                }
            }
            Order::Devices(ask) => {
                if let Mode::Online(online) = &mut self.mode {
                    online.ask_devices(ask);
                }
            }
            Order::Hold => {
                self.files = None;
                self.drop_works();
                let parting = self.finish_leaving();
                let online = match &mut self.mode {
                    Mode::Online(online) => online.hold(),
                    _ => false,
                };
                self.board.hold();
                if !online {
                    self.mode = Mode::Off;
                    self.cut_off();
                }
                self.context.tell(News::Quiet { online, parting });
            }
            Order::Letters(place) => {
                if let Mode::Online(online) = &mut self.mode {
                    online.mind_letters(place);
                }
            }
            Order::Kept => {
                if let Mode::Online(online) = &mut self.mode {
                    online.kept();
                }
            }
            Order::Farewell {
                log_out,
                end_others,
            } => self.part(log_out, end_others),
            Order::Stop => {
                self.files = None;
                self.drop_works();
                let parting = self.finish_leaving();
                self.mode = Mode::Off;
                self.board.hold();
                self.cut_off();
                let online = false;
                self.context.tell(News::Quiet { online, parting });
            }
        }
    }

    /// У роботах — текст повідомлень: заблоковане ядро тримати його не мусить.
    fn drop_works(&mut self) {
        while self.works.try_recv().is_ok() {}
    }

    /// Вихід, якого людина вже попросила, доробить тимчасовий ключ: інакше сесія лишилась би на
    /// сервері. Так само — вхід, якого не записано.
    fn finish_leaving(&mut self) -> bool {
        let leaving = matches!(&self.mode,
            Mode::Online(online) if online.is_leaving() || !online.is_saved());
        if leaving {
            self.part(true, false);
        }
        leaving
    }

    /// Серверні дії наостанок, скільки встигнемо, і кінець. Постійний ключ стирається вже тут.
    fn part(&mut self, log_out: bool, end_others: bool) {
        self.files = None;
        if let Mode::Online(mut online) = std::mem::replace(&mut self.mode, Mode::Off) {
            online.forget();
            self.cut_off();
            self.parting = Some(Box::pin(async move {
                let _ = timeout(FAREWELL, online.leave(log_out, end_others)).await;
            }));
        }
    }
}

async fn part(parting: &mut Option<Parting>) {
    match parting {
        Some(running) => running.as_mut().await,
        None => std::future::pending().await,
    }
    *parting = None;
    wipe_call_stack();
}

impl Mode {
    /// `why` — чому людину просять увійти знову.
    fn log_in(context: &Context, why: Option<LoginRefusal>) -> Self {
        let (inputs, inbox) = mpsc::unbounded_channel();
        Self::Login {
            inputs,
            flow: Box::pin(login::run(context.clone(), inbox, why)),
        }
    }

    /// Робить своє, доки не зміниться режим чи не станеться подія. Обірвати можна будь-де.
    async fn turn(&mut self, context: &Context, works: &mut Works, wire: &mut Wire) {
        match self {
            Self::Off => std::future::pending().await,
            Self::Login { flow, .. } => {
                let online = flow.as_mut().await;
                if let Some(account) = online.account() {
                    context.tell(News::LoggedIn(account));
                }
                *self = Self::Online(Box::new(online));
            }
            Self::Online(online) => match online.turn(works, wire).await {
                online::Turn::On => {}
                online::Turn::Expired => {
                    *self = Self::Off;
                    context.tell(News::Expired);
                }
                online::Turn::LoggedOut(why) => {
                    context.tell(News::Link(Link::Off));
                    context.tell(News::LoggedOut);
                    *self = Self::log_in(context, why);
                }
                online::Turn::Stayed => context.tell(News::Refused {
                    why: LoginRefusal::Offline,
                    wait: 0,
                }),
            },
        }
        // Ключі й пароль щойно могли пройти через кадри чужих бібліотек.
        wipe_call_stack();
    }
}
