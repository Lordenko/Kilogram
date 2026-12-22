//! Потік мережі: єдиний, хто говорить із Telegram і тримає ключі авторизації. Однопотоковий tokio;
//! до бази не торкається — просить головний потік, а той — потік сховища (`ARCHITECTURE.md` §1.10).
//!
//! Головний потік шле [`Order`] і отримує [`News`]. Наказ виконується одразу, хоч що потік
//! робить: блокування не чекає ні на сервер, ні на з'єднання.
//!
//! - `keys` — ключі в заблокованій пам'яті, строки;
//! - `link` — одне з'єднання з датацентром;
//! - `login` — вхід: телефон, QR-код, хмарний пароль;
//! - `online` — з'єднання акаунта, зокрема заблокованого, 48 годин.

mod keys;
mod link;
mod login;
mod online;

use std::future::Future;
use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::pin::Pin;
use std::time::Duration;

use grammers_crypto::AuthKey;
use kg_crypto::wipe_call_stack;
use kg_ipc::{Link, LoginRefusal, LoginStep};
use kg_secmem::Arena;
use tokio::sync::mpsc;
use tokio::time::timeout;

pub(crate) use self::keys::account_key;
pub(crate) use self::login::Input;
use self::online::Online;
use crate::mailbox::{Closed, Inbox, Outbox, mailbox};

// Бібліотеки протоколу пишуть у журнал номери повідомлень і часом вміст. У релізі його вирізає
// фіча `release_max_level_off`; загубиться вона з Cargo.toml — реліз не збереться (інваріант 8).
#[cfg(not(debug_assertions))]
const _: () = assert!(
    tracing::level_filters::STATIC_MAX_LEVEL
        .into_level()
        .is_none()
);

/// Заблокована пам'ять потоку: до десятка ключів по 256 байтів і пароль 2FA.
pub(crate) const ARENA: usize = 32 * 1024;

/// Стек потоку. Розбір TL рекурсивний, до `MAX_DEPTH` рівнів, а в незоптимізованій збірці кадр
/// одного рівня — десятки КіБ.
const STACK: usize = 8 * 1024 * 1024;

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
}

/// Що зробити.
pub(crate) enum Order {
    /// Профіль відкрито; `None` — акаунта в ньому немає, треба увійти. Акаунт — уже записаний.
    Open(Option<Account>),
    /// Людина щось ввела.
    Login(Input),
    /// Чи записано [`News::LoggedIn`] у профіль.
    Saved(bool),
    LogOut,
    /// Блокування онлайн: забути постійний ключ, лишитись на зв'язку.
    Hold,
    /// Серверні дії примусу тимчасовим ключем — збоку: ні наступний наказ, ні новий вхід на них не
    /// чекають, інакше затримка видала б примус. Триває не довше за [`FAREWELL`].
    Farewell {
        log_out: bool,
        end_others: bool,
    },
    /// Закрити все й забути ключі.
    Stop,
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
}

/// Ручка головного потоку.
pub(crate) struct Net {
    orders: mpsc::UnboundedSender<Order>,
    news: Inbox<News>,
}

impl Net {
    pub(crate) fn start(arena: Arena) -> io::Result<Self> {
        let (orders, inbox) = mpsc::unbounded_channel();
        let (outbox, news) = mailbox()?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .enable_time()
            .build()?;
        std::thread::Builder::new()
            .name("kg-net".into())
            .stack_size(STACK)
            .spawn(move || {
                let worker = Worker {
                    context: Context::new(arena, outbox),
                    orders: inbox,
                    mode: Mode::Off,
                    parting: None,
                };
                runtime.block_on(Box::pin(worker.run()));
            })?;
        Ok(Self { orders, news })
    }

    /// Потік живе, доки живе ручка, тож загубитись наказ може лише під час виходу.
    pub(crate) fn order(&self, order: Order) {
        let _ = self.orders.send(order);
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
        Self {
            arena,
            news,
            api: Api::built_in(),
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
            let order = tokio::select! {
                biased;
                order = self.orders.recv() => order,
                () = part(&mut self.parting) => continue,
                () = self.mode.turn(&self.context) => continue,
            };
            let Some(order) = order else {
                self.mode = Mode::Off;
                if let Some(parting) = self.parting.take() {
                    parting.await;
                }
                return;
            };
            self.obey(order);
            // Ключі й пароль проходять через кадри чужих бібліотек (`AUDIT.md` S8).
            wipe_call_stack();
        }
    }

    fn obey(&mut self, order: Order) {
        match order {
            Order::Open(None) => self.mode = Mode::log_in(&self.context, None),
            Order::Open(Some(account)) => match &mut self.mode {
                Mode::Online(online) if online.is(&account) => online.unlock(account),
                mode => *mode = Mode::Online(Box::new(Online::new(&self.context, account, None))),
            },
            Order::Login(input) => {
                if let Mode::Login { inputs, .. } = &self.mode {
                    let _ = inputs.send(input);
                }
            }
            // Без запису сесія однаково зникла б із наступним блокуванням, а на сервері лишилась.
            Order::Saved(done) => {
                if let Mode::Online(online) = &mut self.mode {
                    online.saved(done);
                }
            }
            Order::LogOut => {
                if let Mode::Online(online) = &mut self.mode {
                    online.log_out();
                }
            }
            Order::Hold => {
                let parting = self.finish_leaving();
                let online = match &mut self.mode {
                    Mode::Online(online) => online.hold(),
                    _ => false,
                };
                if !online {
                    self.mode = Mode::Off;
                }
                self.context.tell(News::Quiet { online, parting });
            }
            Order::Farewell {
                log_out,
                end_others,
            } => self.part(log_out, end_others),
            Order::Stop => {
                let parting = self.finish_leaving();
                self.mode = Mode::Off;
                let online = false;
                self.context.tell(News::Quiet { online, parting });
            }
        }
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
        if let Mode::Online(mut online) = std::mem::replace(&mut self.mode, Mode::Off) {
            online.forget();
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
    async fn turn(&mut self, context: &Context) {
        match self {
            Self::Off => std::future::pending().await,
            Self::Login { flow, .. } => {
                let online = flow.as_mut().await;
                if let Some(account) = online.account() {
                    context.tell(News::LoggedIn(account));
                }
                *self = Self::Online(Box::new(online));
            }
            Self::Online(online) => match online.turn().await {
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
