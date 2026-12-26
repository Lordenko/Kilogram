//! Потік сховища: єдиний, хто торкається [`Vault`] і відкритого профілю. Argon2id і створення
//! контейнера тривають секунди, а головний потік за цей час мусить бачити тригери.

use std::os::fd::{AsFd, BorrowedFd};
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError, TryRecvError};
use std::time::{Duration, Instant, SystemTime};

use grammers_crypto::AuthKey;
use kg_crypto::{
    Argon2Params, CryptoError, DESKTOP_TARGET, Entropy, OsEntropy, calibrate, wipe_call_stack,
};
use kg_ipc::{
    CacheKind, CacheLimit, CacheUse, ChatPrefs, FileTrouble, GuardDone, LOCK_LOOK_LEN, Motion,
    Refusal, TalkNews, ThemeChoice, ToUi,
};
use kg_platform::{HardwareKeyError, PepperKind};
use kg_platform_linux::{DataDir, Overwrite};
use kg_secmem::Arena;
use kg_store::chats::{Change, Places, SyncState};
use kg_store::{ContainerError, DeviceError, FileDevice, StoreError};
use kg_vault::{
    Accounts, Checked, Found, HostError, LinuxHost, LockSettings, NewPassword, Opened, Password,
    PasswordError, SecretKeys, ServerActions, Unlocked, Vault, VaultError,
};

use crate::account;
use crate::chats::{Answer, Ask, Book, Cargo, Parcel, Stamp, Talking};
use crate::files::{Envelope, Letter, Shelf, Shelved};
use crate::guard::{self, Deed, Failed, min_chars};
use crate::mailbox::{Inbox, Outbox, mailbox};
use crate::net::{Account, Batch, DutyWork, Follow, Told, Work};
use crate::process::Fatal;
use crate::seat::{Seat, Seats};
use crate::secret::is_secret;
use crate::shelf::{Fault, Job, Shelves};
use crate::system::{Setting, Settings};

/// Що зробити. Нове завдання потік бере, лише закінчивши попереднє.
pub(crate) enum Task {
    Create {
        password: NewPassword,
        gib: u32,
        /// Прив'язати до чипа.
        bind: bool,
    },
    /// Чи можна прив'язати нове сховище до чипа.
    LookAtChip,
    /// Звільнити в чипі місця сховищ Kilogram, якщо їх досі стільки. Лише поки тут сховища немає.
    FreeChip(u32),
    Check(Password),
    /// Відкрити те, що знайшла остання перевірка.
    Open,
    Close {
        /// Ядро лишається на зв'язку: лишити щілини, куди класти листи секретних чатів.
        online: bool,
        /// Записати, якого дня що відкривали; ні — забути (`AUDIT.md` S260).
        views: bool,
    },
    /// Листи, що прийшли до заблокованого ядра на ім'я цього акаунта: у його скриньку.
    Letters(Seat, Vec<kg_store::Letter>),
    /// Класти в скриньку цього акаунта більше нікому; `None` — ні в чию.
    ShutSlit(Option<Seat>),
    /// Кинути профіль, що не закривається.
    Abandon,
    EraseAll,
    /// Чи сховище досі мертве (`AUDIT.md` D43).
    IsDead,
    SetLock(LockSettings),
    /// Чи можна дзвонити контактам напряму.
    SetDirect(bool),
    /// Записати проксі чи вид сповіщень.
    System(Setting),
    /// Змінити слоти. У купі: паролі — в арені, а блок каналу живе довше за завдання.
    Guard(Box<Deed>),
    /// Після скількох невдалих спроб стирати все.
    SetEraseAfter(Option<u32>),
    /// Про хмарний пароль нагадати пізніше.
    RemindLater,
    /// Межа забраних файлів, якщо її міняють, і які з них забути.
    Cache {
        limit: Option<CacheLimit>,
        clear: Vec<CacheKind>,
    },
    /// Яку тему вибрала людина.
    SetTheme(ThemeChoice),
    /// Що вона просила не рухати.
    SetMotion(Motion),
    /// Кольори екрана блокування; порожнє — стандартні.
    SetLockLook(Vec<u8>),
    /// Дизайн, який людина лишила; порожній — стандартний.
    SetDesign(Arc<str>),
    /// З ним упало вікно. Профіль саме закривається, тож відповіді ніхто не чекає.
    PauseDesign,
    /// Власник побачив кількість невдалих спроб.
    FailuresSeen,
    /// Записати акаунт, у який увійшли. `reserve` — у резервний профіль.
    SaveAccount {
        seat: Seat,
        reserve: bool,
        account: Account,
    },
    /// Стерти акаунт.
    RemoveAccount(Seat),
    /// Як він зветься тепер і чи має Premium.
    Rename {
        seat: Seat,
        name: String,
        premium: bool,
    },
    /// Його й показувати першим наступного разу.
    Active(Seat),
    /// Де людина спинилась у чатах своїх акаунтів. Теж у купі, хоч скільки їх є: інакше в блоці
    /// каналу лишився б номер останнього чату.
    Places(Vec<(Seat, Places)>),
    /// Датацентр і постійний ключ акаунта до нього.
    SaveLine(Seat, i32, AuthKey),
    /// Робота з файлами і що для неї зробити.
    File(Job, Box<Shelf>),
    /// Чого хоче UI від чатів. У купі: блок каналу живе довше за прохання, і номер чату лишався б
    /// у ньому після блокування.
    Chat(Seat, Box<Ask>),
    /// Зміни від сервера.
    Apply(Seat, Batch),
    /// Чого мережа не зробила.
    Told(Seat, Vec<Told>),
    /// Мережа загубила роботи: почати чати знову.
    Restart(Seat),
    #[cfg(feature = "dev")]
    PutNote(String),
}

/// Відкритий профіль очима UI.
pub(crate) struct Welcome {
    pub(crate) settings: LockSettings,
    pub(crate) failed_before: u32,
    pub(crate) erase_after_lost: bool,
    /// Після скількох невдалих спроб стирається все.
    pub(crate) erase_after: Option<u32>,
    /// Від нього залежить найменша довжина нового пароля.
    pub(crate) pepper: PepperKind,
    /// Чи час нагадати про хмарний пароль, якщо його немає.
    pub(crate) reminds: bool,
    /// Акаунти, від доданого першим; резервний — останнім.
    pub(crate) accounts: Vec<Resident>,
    /// Який із них був на екрані востаннє.
    pub(crate) active: Option<Seat>,
    /// Старі копії змінених файлів лишаються на диску (`AUDIT.md` D62).
    pub(crate) keeps_old: bool,
    /// Чим тримаються секретні чати і чи не втрачено їх (інваріант 16).
    pub(crate) secret_keys: SecretKeys,
    pub(crate) secrets_lost: bool,
    /// Чи можна дзвонити контактам напряму.
    pub(crate) direct: bool,
    /// Проксі й сповіщення.
    pub(crate) system: Settings,
    pub(crate) theme: ThemeChoice,
    pub(crate) motion: Motion,
    /// Файл дизайну; порожній — стандартний.
    pub(crate) design: String,
    /// З ним упало вікно, і людина ще нічого не вирішила.
    pub(crate) design_paused: bool,
    /// Що примус просить зробити на серверах. Ні в журнал, ні в UI (`AUDIT.md` S20).
    pub(crate) server: ServerActions,
    #[cfg(feature = "dev")]
    pub(crate) note: String,
}

/// Акаунт відкритого профілю.
pub(crate) struct Resident {
    pub(crate) seat: Seat,
    /// Той, який відкриє пароль-примус.
    pub(crate) reserve: bool,
    pub(crate) account: Account,
    pub(crate) unread: u32,
    /// Де людина спинилась у його чатах минулого разу.
    pub(crate) places: Places,
    /// З чого починати його чати.
    pub(crate) follow: Option<Follow>,
}

/// Що вийшло.
pub(crate) enum Report {
    Progress {
        done: u32,
        total: u32,
    },
    CheckFailed {
        why: VaultError,
        wait: Duration,
    },
    CheckPassed(Found),
    Opened(Welcome),
    OpenFailed(VaultError),
    Gone {
        erase_failed: bool,
        server: ServerActions,
    },
    /// Створення не вдалось, а сховище на диску є: починати спочатку.
    Stale,
    /// `None` — не записано, діють попередні.
    Settings(Option<LockSettings>),
    /// Так само: `None` — діє попереднє.
    Direct(Option<bool>),
    /// Чи записано це налаштування.
    System(Setting, bool),
    /// Що зроблено і чи міг старий заголовок лишитись на диску.
    Guarded(Result<(GuardDone, bool), Failed>),
    /// Що діє тепер.
    ErasesAfter(Option<u32>),
    /// Скільки займають забрані файли і скільки їм можна.
    Cache {
        used: CacheUse,
        limit: CacheLimit,
        /// Нове не лишається: місця немає, хоч усе давнє вже забуто.
        full: bool,
    },
    /// Те саме, але ніхто не питав: зайве для нової межі прибрано.
    Trimmed {
        used: CacheUse,
        limit: CacheLimit,
        full: bool,
    },
    /// Так само.
    Theme(Option<ThemeChoice>),
    /// Так само.
    Motion(Option<Motion>),
    /// Кольори екрана блокування, що діють відтепер.
    LockLook(Vec<u8>),
    /// Чи дизайн записано.
    Design(bool),
    /// Чим секретні чати тримаються тепер: чип міг зникнути чи відмовляти посеред сесії.
    SecretKeys(SecretKeys),
    /// В кого є щілина для листів — `qts` і час, до яких усе вже в базі.
    Closed(Vec<(Seat, (i32, i32))>),
    /// Чи листи з [`Task::Letters`] переживуть збій живлення. `false` — щілини вже немає.
    Letters(Seat, bool),
    StillOpen,
    /// Стерто; `old_opens` — старе сховище, може, ще відкрилось би паролем: на диску міг лишитись
    /// заголовок або чип не забув ключа.
    Erased {
        old_opens: bool,
    },
    NotErased,
    /// Чи може прив'язати нове сховище чип: найменша довжина пароля (0 — ні) і скільки місць у
    /// ньому займають сховища Kilogram.
    Chip {
        min_chars: u32,
        places: u32,
    },
    Dead(bool),
    AccountSaved(Seat, Saved),
    /// Відповідь на [`Task::Chat`] і [`Task::Apply`], або щось змінилось саме.
    Chat {
        seat: Seat,
        to: Whom,
        epoch: u32,
        answer: Answer,
        /// Скільки в акаунті непрочитаного; `None` — список чатів не змінився.
        unread: Option<u32>,
    },
    /// Відповідь на [`Task::File`].
    File(Job, Shelved),
    /// Повідомлення з файлами в черзі — і роботу скінчено. Одним звітом: між двома вікно вже
    /// показувало б повідомлення, а вибрати наступний файл йому відмовляли б (`AUDIT.md` C262).
    Posted(Box<Report>, Job),
    /// Записати не вдалось або роботи загублено: почати чати знову з того, що є в базі.
    Follow(Seat, Follow),
    #[cfg(feature = "dev")]
    Note(String),
}

/// Чи записано акаунт.
pub(crate) enum Saved {
    Done(String, Box<Option<Follow>>),
    /// Цей акаунт у профілі вже є, а два входи однієї людини тут ні до чого. У резервному він ще й
    /// показав би під примусом те, що ховають.
    Same,
    Failed,
}

/// На що це відповідь.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Whom {
    /// На [`Task::Chat`].
    Asked,
    /// На [`Task::Apply`].
    Applied,
    /// Ні на що.
    Nobody,
}

/// Як часто дивитись на строки повідомлень: у сні таймери стоять.
const EXPIRY: Duration = Duration::from_secs(60);
/// Ключі стертих секретних повідомлень знищуються не частіше: чип зношується від записів
/// (`AUDIT.md` D12).
const BURN: Duration = Duration::from_secs(60);
/// Відмова чипа буває випадкова, а стільки поспіль — уже ні: стерте лишається відновним, і про це
/// кажуть.
const REFUSALS: u32 = 2;
/// Пауза після першого невдалого запису; далі — удвічі довша.
const RETRY: Duration = Duration::from_secs(5);

/// Ручка головного потоку.
pub(crate) struct Keeper {
    tasks: mpsc::Sender<Task>,
    reports: Inbox<Report>,
}

impl Keeper {
    /// `arena` — та сама, що в сховища; `keys` — арена потоку мережі: ключ акаунта з бази йде
    /// одразу туди.
    pub(crate) fn start(
        vault: Vault<LinuxHost>,
        arena: Arena,
        keys: Arena,
        seats: Seats,
    ) -> Result<Self, Fatal> {
        let (tasks, inbox) = mpsc::channel();
        let (outbox, reports) = mailbox()?;
        let worker = Worker {
            vault,
            shelves: Shelves::new(arena),
            checked: None,
            profile: None,
            keys,
            seats,
            reports: outbox,
            tenants: Vec::new(),
            slits: Vec::new(),
            epoch: 0,
            burns: None,
            burnt: None,
            refusals: 0,
            told_keys: SecretKeys::Hard,
            own: Chores::default(),
            reserve: Chores::default(),
            limit: CacheLimit::Gib1,
            trimming: false,
        };
        std::thread::Builder::new()
            .name("kg-keeper".into())
            .spawn(move || worker.run(&inbox))?;
        Ok(Self { tasks, reports })
    }

    pub(crate) fn send(&self, task: Task) -> Result<(), Fatal> {
        self.tasks.send(task).map_err(|_| Fatal::Keeper)
    }

    /// Наступна відповідь; `None` — поки немає.
    pub(crate) fn next(&self) -> Result<Option<Report>, Fatal> {
        self.reports.next().map_err(|_| Fatal::Keeper)
    }

    /// Стає читабельним, коли є відповідь.
    pub(crate) fn ready(&self) -> BorrowedFd<'_> {
        self.reports.as_fd()
    }

    /// Чекає, доки потік закінчить і відпустить сховище, але не довше за `limit`.
    pub(crate) fn stop(self, limit: Duration) {
        drop(self.tasks);
        self.reports.drain(limit);
    }
}

/// Чим насправді тримаються ключі, коли чип стільки разів поспіль відмовив їх змінити.
const fn held(keys: SecretKeys, refusals: u32) -> SecretKeys {
    match keys {
        SecretKeys::Hard if refusals >= REFUSALS => SecretKeys::Soft,
        keys => keys,
    }
}

/// Акаунт відкритого профілю очима сховища.
struct Tenant {
    seat: Seat,
    /// У якій він базі: своїй чи резервного профілю.
    reserve: bool,
    space: u32,
    /// Чий: сервер тестовий чи справжній і номер людини.
    who: (bool, i64),
    /// Показане з його чатів.
    book: Book,
    /// Номер його останньої синхронізації.
    epoch: u32,
    /// Скільки разів поспіль зміни не записались.
    failures: u32,
    /// Коли дивитись, чи не минув строк якогось повідомлення.
    expires: Option<Instant>,
}

/// Прибирання однієї бази.
#[derive(Clone, Copy, Default)]
struct Chores {
    /// Чи шукати файли, чиїх повідомлень уже немає.
    sweep: bool,
    /// Чи лишились видалені файли, на місці яких ще не шум.
    erase: bool,
    /// Чи дивитись, що забраних файлів не більше за межу.
    trim: bool,
}

impl Chores {
    const fn any(self) -> bool {
        self.sweep || self.erase || self.trim
    }
}

/// Акаунти тієї бази, де живе акаунт: своєї чи резервного профілю.
fn accounts(profile: &mut Unlocked<FileDevice>, reserve: bool) -> Option<Accounts<'_, FileDevice>> {
    if reserve {
        profile.reserve_accounts()
    } else {
        Some(profile.accounts())
    }
}

struct Worker {
    // Порядок полів — порядок закриття: файли, профіль, сховище, і лише тоді канал, за яким головний
    // потік бачить, що все відпущено.
    shelves: Shelves,
    profile: Option<Unlocked<FileDevice>>,
    checked: Option<Checked>,
    vault: Vault<LinuxHost>,
    keys: Arena,
    seats: Seats,
    tenants: Vec<Tenant>,
    /// Чиї щілини лишились після блокування і простір кожного.
    slits: Vec<(Seat, u32)>,
    /// Номер останньої синхронізації — спільний для всіх акаунтів. Не повторюється, поки живе ядро:
    /// зміни одного не мусять потрапити в іншого, а попереднього профілю — в наступний.
    epoch: u32,
    /// Коли стирати ключі видалених секретних повідомлень.
    burns: Option<Instant>,
    /// Коли це робили востаннє.
    burnt: Option<Instant>,
    /// Скільки разів поспіль не вийшло.
    refusals: u32,
    /// Що про ключі секретних чатів уже знає головний потік.
    told_keys: SecretKeys,
    /// Що прибрати у своїй базі й у базі резервного профілю.
    own: Chores,
    reserve: Chores,
    /// Скільки місця можуть займати забрані файли в кожній із них.
    limit: CacheLimit,
    /// Людина вибрала межу, і до неї ще прибираємо.
    trimming: bool,
    reports: Outbox<Report>,
}

impl Worker {
    fn run(mut self, inbox: &mpsc::Receiver<Task>) {
        loop {
            match inbox.try_recv() {
                Ok(task) => {
                    self.obey(task);
                    continue;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => return,
            }
            // Раніше за прибирання: воно буває довгим, а стерте таймером мусить зникнути вчасно
            // (`AUDIT.md` C280).
            if self.meet_deadlines() {
                continue;
            }
            // Потроху й лише без діла: шум на місці великого файла — це секунди, а блокування не
            // чекає (`AUDIT.md` S70).
            if self.is_untidy() {
                self.tidy();
                continue;
            }
            let expires = self.tenants.iter().map(|tenant| tenant.expires);
            let next = expires.chain([self.burns]).flatten().min();
            let task = match next {
                None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
                Some(at) => inbox.recv_timeout(at.saturating_duration_since(Instant::now())),
            };
            match task {
                Ok(task) => self.obey(task),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// Робить те, чий час настав: стирає минуле за таймером і ключі видаленого. `false` — нічого.
    fn meet_deadlines(&mut self) -> bool {
        let past = |at: Option<Instant>| at.is_some_and(|at| at <= Instant::now());
        let due = self.tenants.iter().filter(|tenant| past(tenant.expires));
        let due: Vec<_> = due.map(|tenant| tenant.seat).collect();
        for seat in &due {
            let report = self.expire(*seat);
            self.report(report);
            self.plan_burn();
        }
        let burns = past(self.burns);
        if burns {
            self.burn();
        }
        burns || !due.is_empty()
    }

    fn obey(&mut self, task: Task) {
        let report = self.perform(task);
        self.report(report);
        self.plan_burn();
    }

    /// Чи з'явились ключі, які пора знищити. Відповідь уже пішла: на чип не чекає ніхто, крім
    /// наступного завдання.
    fn plan_burn(&mut self) {
        let Some(profile) = self.profile.as_mut() else {
            self.burns = None;
            return;
        };
        if self.burns.is_some() {
            return;
        }
        let dead = profile.parts().map(|(db, _)| db.has_dead_cells());
        if matches!(dead, Ok(Ok(true))) {
            let next = self.burnt.and_then(|at| at.checked_add(BURN));
            self.burns = Some(next.unwrap_or_else(Instant::now).max(Instant::now()));
        }
    }

    /// Стирає ключі видаленого. Заблокують раніше — доробить наступне відкриття.
    fn burn(&mut self) {
        self.burns = None;
        self.burnt = Some(Instant::now());
        let Some(profile) = self.profile.as_mut() else {
            return;
        };
        if self.vault.burn_secrets(profile).is_ok() {
            self.refusals = 0;
        } else {
            // Чип зайнятий чи мовчить: без цього стерте лишалось би відновним, тож ще раз.
            self.burns = Instant::now().checked_add(BURN);
            self.refusals = self.refusals.saturating_add(1);
        }
        let keys = held(profile.secret_keys(), self.refusals);
        if keys != self.told_keys {
            self.told_keys = keys;
            self.reports.send(Report::SecretKeys(keys));
        }
        self.plan_burn();
        wipe_call_stack();
    }

    fn report(&self, report: Option<Report>) {
        // Кадри бібліотек лишають на стеку те, що бачили (`AUDIT.md` S8).
        wipe_call_stack();
        if let Some(report) = report {
            self.reports.send(report);
        }
    }

    fn is_untidy(&self) -> bool {
        self.own.any() || self.reserve.any() || self.shelves.awaits_room().is_some()
    }

    const fn chores(&mut self, reserve: bool) -> &mut Chores {
        if reserve {
            &mut self.reserve
        } else {
            &mut self.own
        }
    }

    /// Один крок прибирання. Не вдалось — спробує наступне.
    fn tidy(&mut self) {
        if self.profile.is_none() {
            (self.own, self.reserve) = (Chores::default(), Chores::default());
            self.trimming = false;
            return self.shelves.forget();
        }
        // Решта — після того, хто чекає.
        if let Some(job) = self.shelves.awaits_room() {
            let reserve = self.tenant(job.0).is_some_and(|tenant| tenant.reserve);
            let rooms = self.profile.as_mut().and_then(|p| accounts(p, reserve));
            let done = rooms.and_then(|mut rooms| self.shelves.make_room(&mut rooms, job));
            return self.report(done.map(|done| Report::File(job, done)));
        }
        let reserve = !self.own.any();
        let Chores { sweep, trim, .. } = std::mem::take(self.chores(reserve));
        let limit = self.limit.bytes();
        let rooms = self.profile.as_mut().and_then(|p| accounts(p, reserve));
        let left = rooms.map(|mut rooms| {
            let Ok((db, _)) = rooms.parts() else {
                return Chores::default();
            };
            let mut left = Chores {
                sweep: false,
                erase: true,
                trim,
            };
            if sweep {
                let _ = db.delete_lost_files();
            } else if trim {
                left.trim = db.trim_files(limit).unwrap_or(false);
            } else {
                left.erase = db.erase_step().is_ok_and(|pages| pages > 0);
            }
            left
        });
        *self.chores(reserve) = left.unwrap_or_default();
        self.trimmed();
    }

    fn tenant(&self, seat: Seat) -> Option<&Tenant> {
        self.tenants.iter().find(|tenant| tenant.seat == seat)
    }

    /// Акаунт на місці `seat` разом із базою, де він живе.
    fn at(&mut self, seat: Seat) -> Option<(Accounts<'_, FileDevice>, &mut Tenant)> {
        let tenant = self.tenants.iter_mut().find(|tenant| tenant.seat == seat)?;
        let rooms = accounts(self.profile.as_mut()?, tenant.reserve)?;
        Some((rooms, tenant))
    }

    #[inline(never)]
    fn perform(&mut self, task: Task) -> Option<Report> {
        Some(match task {
            Task::Create {
                password,
                gib,
                bind,
            } => match self.create(&password, gib, bind) {
                Ok(profile) => self.welcome(profile, 0, ServerActions::NONE),
                // Заголовок міг лягти на диск і з помилкою `fsync`: на екрані створення кожна
                // наступна спроба лише повторювала б «уже є».
                Err(_) if !matches!(self.vault.exists(), Ok(false)) => Report::Stale,
                Err(e) => Report::OpenFailed(e),
            },
            Task::Check(password) => match self.vault.check(&password) {
                Ok(checked) => Report::CheckPassed(self.checked.insert(checked).found()),
                Err(why) => Report::CheckFailed {
                    why,
                    wait: self.vault.wait(),
                },
            },
            Task::Open => self.open(),
            Task::Close { online, views } => self.close(online, views),
            Task::Letters(seat, letters) => {
                let slit = self.slits.iter().find(|(own, _)| *own == seat);
                let kept =
                    slit.is_some_and(|(_, space)| self.vault.put_letters(*space, &letters).is_ok());
                Report::Letters(seat, kept)
            }
            Task::ShutSlit(whose) => {
                let gone = |(seat, _): &mut (Seat, u32)| whose.is_none_or(|own| own == *seat);
                for (_, space) in self.slits.extract_if(.., gone) {
                    self.vault.close_slit(space);
                }
                return None;
            }
            Task::Abandon => {
                self.forget_chats();
                self.profile = None;
                return None;
            }
            Task::EraseAll => match self.vault.erase_all() {
                Ok(erased) => Report::Erased {
                    old_opens: !erased.header_wiped || !erased.vault_key,
                },
                Err(_) => Report::NotErased,
            },
            Task::IsDead => Report::Dead(self.vault.is_dead() || self.vault.is_key_gone()),
            Task::LookAtChip => self.look_at_chip(),
            Task::FreeChip(agreed) => {
                // Не вийшло — скаже число місць: воно лишилось тим самим або стало іншим.
                let _ = self
                    .vault
                    .free_chip(usize::try_from(agreed).unwrap_or(usize::MAX));
                self.look_at_chip()
            }
            Task::SaveAccount {
                seat,
                reserve,
                account,
            } => Report::AccountSaved(seat, self.save(seat, reserve, &account)),
            Task::RemoveAccount(seat) => {
                let place = self.tenants.iter().position(|tenant| tenant.seat == seat)?;
                let Tenant { reserve, space, .. } = self.tenants.remove(place);
                let mut rooms = accounts(self.profile.as_mut()?, reserve)?;
                self.shelves.abandon(&mut rooms, seat);
                account::remove(rooms, space);
                self.chores(reserve).sweep = true;
                return None;
            }
            Task::Rename {
                seat,
                name,
                premium,
            } => {
                let (rooms, tenant) = self.at(seat)?;
                account::rename(rooms, tenant.space, &name, premium);
                return None;
            }
            Task::Active(seat) => {
                let space = self.tenant(seat).filter(|own| !own.reserve)?.space;
                account::active::put(self.profile.as_mut()?, space);
                return None;
            }
            Task::Places(all) => {
                let own = |seat| {
                    let mut own = self.tenants.iter().filter(|own| !own.reserve);
                    own.find(|own| own.seat == seat).map(|own| own.space)
                };
                let all = all.into_iter();
                let all: Vec<_> = all
                    .filter_map(|(seat, at)| Some((own(seat)?, at)))
                    .collect();
                // Не вдалось — чат відкриється, як завжди: блокування через це не спиняють.
                let _ = accounts(self.profile.as_mut()?, false)?.set_places(&all);
                return None;
            }
            Task::SaveLine(seat, dc, key) => {
                let (rooms, tenant) = self.at(seat)?;
                account::save_line(rooms, tenant.space, dc, &key);
                return None;
            }
            Task::File(job, shelf) => Report::File(job, self.file(job, *shelf)?),
            // Відповідь — завжди, як і на `SetLock`.
            Task::Chat(seat, ask) => {
                let answer = self.ask(seat, *ask);
                self.answered(seat, Whom::Asked, answer)
            }
            Task::Apply(seat, batch) => self.apply(seat, &batch),
            Task::Told(seat, told) => {
                let (mut rooms, tenant) = self.at(seat)?;
                let mut chats = rooms.chats(tenant.space);
                let answer = tenant.book.told(&mut chats, told, now());
                let answer = answer.unwrap_or_default();
                self.answered(seat, Whom::Nobody, answer)
            }
            Task::Restart(seat) => self.restart(seat)?,
            // Відповідь — завжди: без неї головний потік не візьме від UI наступного завдання.
            Task::SetLock(settings) => {
                let saved = self.profile.as_mut().is_some_and(|profile| {
                    profile.set_lock_settings(settings, &mut OsEntropy).is_ok()
                });
                Report::Settings(saved.then_some(settings))
            }
            Task::SetDirect(on) => {
                let saved = self.profile.as_mut().and_then(|p| direct::put(p, on));
                Report::Direct(saved.map(|()| on))
            }
            Task::System(setting) => {
                let saved = self.profile.as_mut().and_then(|p| setting.save(p));
                Report::System(setting, saved.is_some())
            }
            // Відповідь — завжди, як і на `SetLock`.
            Task::Guard(deed) => Report::Guarded(match self.profile.as_mut() {
                Some(profile) => deed.perform(&mut self.vault, profile),
                None => Err(Failed::closed()),
            }),
            Task::SetEraseAfter(after) => {
                if let Some(profile) = &self.profile {
                    let _ = self.vault.set_erase_after(profile, after, None);
                }
                Report::ErasesAfter(self.vault.erase_after())
            }
            Task::RemindLater => {
                guard::remind_later(self.profile.as_mut()?);
                return None;
            }
            Task::Cache { limit, clear } => self.cache(limit, &clear),
            Task::SetTheme(theme) => {
                let saved = self.profile.as_mut().and_then(|p| theme::put(p, theme));
                Report::Theme(saved.map(|()| theme))
            }
            Task::SetMotion(motion) => {
                let saved = self.profile.as_mut().and_then(|p| motion::put(p, motion));
                Report::Motion(saved.map(|()| motion))
            }
            Task::SetLockLook(record) => {
                // Не вийшло — скаже те, що лишилось на диску.
                let _ = self.vault.set_lock_look(&record);
                Report::LockLook(self.vault.lock_look(LOCK_LOOK_LEN))
            }
            Task::SetDesign(text) => {
                let saved = self.profile.as_mut().and_then(|p| design::put(p, &text));
                Report::Design(saved.is_some())
            }
            Task::PauseDesign => {
                let _ = self.profile.as_mut().and_then(design::pause);
                return None;
            }
            Task::FailuresSeen => {
                self.vault.failures_seen();
                return None;
            }
            #[cfg(feature = "dev")]
            Task::PutNote(text) => {
                let saved = self.profile.as_mut().map(|profile| {
                    let _ = note::put(profile, &text);
                    note::get(profile)
                });
                Report::Note(saved.unwrap_or_default())
            }
        })
    }

    /// Акаунтів у базі може бути кілька, і межа в них спільна; у бази резервного — така сама своя.
    fn cache(&mut self, limit: Option<CacheLimit>, clear: &[CacheKind]) -> Report {
        if let (Some(profile), Some(limit)) = (self.profile.as_mut(), limit)
            && cache::put(profile, limit).is_some()
        {
            self.limit = limit;
            (self.own.trim, self.reserve.trim) = (true, true);
            self.trimming = true;
        }
        let used = self.cached(clear);
        if !clear.is_empty() {
            for job in self.shelves.emptied(clear) {
                let cancelled = Shelved::Failed(FileTrouble::Cancelled);
                self.reports.send(Report::File(job, cancelled));
            }
        }
        Report::Cache {
            used,
            limit: self.limit,
            full: self.shelves.is_full(),
        }
    }

    /// Забуває файли видів `clear` і лічить решту.
    fn cached(&mut self, clear: &[CacheKind]) -> CacheUse {
        let mut used = CacheUse::default();
        for reserve in [false, true] {
            let rooms = self.profile.as_mut().and_then(|p| accounts(p, reserve));
            let Some(mut rooms) = rooms else {
                continue;
            };
            let Ok((db, _)) = rooms.parts() else {
                continue;
            };
            let cleared = !clear.is_empty() && cache::forget(db, clear).is_ok();
            // Не порахувалось — людина побачить нуль, а не помилку: спитає ще раз.
            let _ = cache::measure(db, &mut used);
            self.chores(reserve).erase |= cleared;
        }
        used
    }

    /// Нова межа менша за те, що лежить: доки зайве не прибрано, сказане людині число — старе.
    fn trimmed(&mut self) {
        if !self.trimming || self.own.trim || self.reserve.trim {
            return;
        }
        self.trimming = false;
        let used = self.cached(&[]);
        let (limit, full) = (self.limit, self.shelves.is_full());
        self.reports.send(Report::Trimmed { used, limit, full });
    }

    fn create(
        &mut self,
        password: &NewPassword,
        gib: u32,
        bind: bool,
    ) -> Result<Unlocked<FileDevice>, VaultError> {
        let reports = &self.reports;
        let progress = |done| reports.send(Report::Progress { done, total: gib });
        // Калібрування — теж секунди: показати, що створення почалось.
        progress(0);
        let params = argon2_params()?;
        self.vault
            .create(password, params, gib, bind, &mut |done| progress(done))
    }

    fn look_at_chip(&self) -> Report {
        let places = self.vault.chip_places();
        Report::Chip {
            min_chars: if self.vault.can_bind() {
                min_chars(PepperKind::Tpm2)
            } else {
                0
            },
            places: u32::try_from(places).unwrap_or(u32::MAX),
        }
    }

    fn open(&mut self) -> Report {
        let Some(checked) = self.checked.take() else {
            return Report::OpenFailed(VaultError::Damaged);
        };
        match self.vault.open(checked) {
            Ok(Opened {
                profile: Some(profile),
                failed_before,
                server,
                ..
            }) => self.welcome(profile, failed_before, server),
            Ok(Opened {
                erase_failed,
                server,
                ..
            }) => Report::Gone {
                erase_failed,
                server,
            },
            Err(e) => Report::OpenFailed(e),
        }
    }

    fn welcome(
        &mut self,
        profile: Unlocked<FileDevice>,
        failed_before: u32,
        server: ServerActions,
    ) -> Report {
        let file = self.vault.host().dir().open_container().ok().flatten();
        let overwrite = file.and_then(|file| DataDir::container_overwrite(&file).ok());
        let profile = self.profile.insert(profile);
        let mut found: Vec<_> = account::load(profile.accounts(), &self.keys)
            .into_iter()
            .map(|(space, account)| (false, space, account))
            .collect();
        let active = account::active::get(profile);
        if let Some(reserve) = profile.reserve_accounts() {
            let there = account::load(reserve, &self.keys).into_iter();
            found.extend(there.map(|(space, account)| (true, space, account)));
        }
        let mut welcome = Welcome {
            settings: profile.lock_settings().unwrap_or(LockSettings::DOUBT),
            failed_before,
            erase_after_lost: self.vault.erase_after_lost(),
            erase_after: self.vault.erase_after(),
            pepper: self.vault.pepper().unwrap_or(PepperKind::None),
            reminds: guard::reminds(profile),
            accounts: Vec::new(),
            active: None,
            keeps_old: overwrite != Some(Overwrite::InPlace),
            secret_keys: profile.secret_keys(),
            secrets_lost: profile.secrets_lost(),
            direct: direct::get(profile),
            system: Settings::load(profile),
            theme: theme::get(profile),
            motion: motion::get(profile),
            design: design::get(profile).unwrap_or_default(),
            design_paused: design::is_paused(profile),
            server,
            #[cfg(feature = "dev")]
            note: note::get(profile),
        };
        self.limit = cache::get(profile);
        (self.own.trim, self.reserve.trim) = (true, true);
        self.told_keys = welcome.secret_keys;
        self.refusals = 0;
        // І без акаунта: вихід із нього міг обірватись до стирання (`AUDIT.md` S72).
        (self.own.sweep, self.reserve.sweep) = (true, true);
        // Недороблене до попереднього блокування.
        self.burns = Some(Instant::now());
        for (reserve, space, account) in found {
            let seat = self.seats.next();
            if !reserve && active == Some(space) {
                welcome.active = Some(seat);
            }
            let follow = self.begin(seat, reserve, space, &account);
            let places = self
                .at(seat)
                .and_then(|(mut rooms, _)| rooms.chats(space).places().ok());
            welcome.accounts.push(Resident {
                seat,
                reserve,
                account,
                unread: self.count_unread(seat).unwrap_or(0),
                places: places.unwrap_or_default(),
                follow,
            });
        }
        Report::Opened(welcome)
    }

    /// Записує акаунт, у який щойно ввійшли.
    fn save(&mut self, seat: Seat, reserve: bool, account: &Account) -> Saved {
        let who = (account.dc.test, account.user_id);
        if self.tenants.iter().any(|tenant| tenant.who == who) {
            return Saved::Same;
        }
        let rooms = self.profile.as_mut().and_then(|p| accounts(p, reserve));
        let Some(space) = rooms.and_then(|rooms| account::save(rooms, account)) else {
            return Saved::Failed;
        };
        let follow = self.begin(seat, reserve, space, account);
        Saved::Done(account.name.clone(), Box::new(follow))
    }

    /// Чати акаунта — від збереженого.
    fn begin(
        &mut self,
        seat: Seat,
        reserve: bool,
        space: u32,
        account: &Account,
    ) -> Option<Follow> {
        self.tenants.push(Tenant {
            seat,
            reserve,
            space,
            who: (account.dc.test, account.user_id),
            book: Book::new(self.keys.clone()).of(account.user_id),
            epoch: 0,
            failures: 0,
            expires: Some(Instant::now()),
        });
        let (mut rooms, _) = self.at(seat)?;
        // Одноразове жило лише в пам'яті попереднього розблокування.
        let _ = rooms.chats(space).fail_lost();
        self.read_inbox(seat);
        self.follow(seat, Duration::ZERO)
    }

    fn count_unread(&mut self, seat: Seat) -> Option<u32> {
        let (mut rooms, tenant) = self.at(seat)?;
        rooms.chats(tenant.space).count_unread().ok()
    }

    fn answered(&mut self, seat: Seat, to: Whom, mut answer: Answer) -> Report {
        if let Some(tenant) = self.tenants.iter_mut().find(|own| own.seat == seat) {
            tenant.book.accompany(&mut answer);
        }
        let unread = answer.list.then(|| self.count_unread(seat)).flatten();
        Report::Chat {
            seat,
            to,
            epoch: self.tenant(seat).map_or(0, |tenant| tenant.epoch),
            answer,
            unread,
        }
    }

    /// Листи, що прийшли, поки профіль було заблоковано: у базу, а тоді — геть зі скриньки. Не
    /// вдалось — лишаються: на сервері їх уже немає, а запрошення чи згоди вдруге ніхто не пришле.
    /// Нові ляжуть за ними, а прочитане двічі протокол відкине сам.
    fn read_inbox(&mut self, seat: Seat) {
        // Резервного після блокування на зв'язку немає, тож і скриньки в нього немає.
        let tenant = self.tenants.iter_mut().find(|own| own.seat == seat);
        let tenant = tenant.filter(|own| !own.reserve);
        let Some((profile, Tenant { space, book, .. })) = self.profile.as_mut().zip(tenant) else {
            return;
        };
        // Немає місця чи кільця — немає й скриньки: нові листи чекатимуть на сервері, а ті, що вже в
        // ній, — чипа.
        if !matches!(profile.make_inbox(*space, &mut OsEntropy), Ok(true)) {
            return;
        }
        let Ok((letters, used)) = profile.letters(*space) else {
            return;
        };
        if used == 0 {
            return;
        }
        let mut chats = profile.chats(*space);
        let Ok(Some(state)) = chats.sync_state() else {
            return;
        };
        let qts = letters.iter().map(|l| l.qts).fold(state.qts, i32::max);
        // Час лишається старим: про все, що не має номера, сервер скаже сам.
        let mut changes = vec![Change::State(SyncState { qts, ..state })];
        changes.extend(letters.into_iter().map(|l| Change::Secret(l.news)));
        if book.apply(&mut chats, &changes, now()).is_err() {
            return;
        }
        let _ = profile.empty_inbox(*space, used, &mut OsEntropy);
    }

    fn follow(&mut self, seat: Seat, pause: Duration) -> Option<Follow> {
        let epoch = self.epoch.wrapping_add(1);
        let (mut rooms, tenant) = self.at(seat)?;
        let mut chats = rooms.chats(tenant.space);
        let mut snapshot = chats.snapshot().ok()?;
        // Секретному чату «прочитано» кажуть часом, а не номером.
        let secret = |(chat, _): &mut (i64, i32)| is_secret(*chat);
        let reads: Vec<_> = snapshot.reads.extract_if(.., secret).collect();
        let (mut works, loads) = tenant.book.unanswered(&mut chats, &reads, now());
        tenant.epoch = epoch;
        self.epoch = epoch;
        // Нова синхронізація про вибір людини не знає, а до її слова переглядів посилань немає.
        let previews = prefs::get(self.profile.as_mut()?).previews;
        works.insert(0, Work::Duty(DutyWork::Previews(previews)));
        Some(Follow {
            epoch,
            snapshot,
            works,
            loads,
            pause,
        })
    }

    fn restart(&mut self, seat: Seat) -> Option<Report> {
        // Не вдалось на початку — може вдатись тепер.
        self.read_inbox(seat);
        let failures = self.tenant(seat)?.failures;
        let doubled = RETRY.saturating_mul(1 << failures.min(7));
        let pause = (failures > 0).then_some(doubled);
        let follow = self.follow(seat, pause.unwrap_or_default());
        follow.map(|follow| Report::Follow(seat, follow))
    }

    fn forget_chats(&mut self) {
        self.shelves.forget();
        (self.own, self.reserve) = (Chores::default(), Chores::default());
        self.tenants.clear();
    }

    fn ask(&mut self, seat: Seat, ask: Ask) -> Answer {
        if let Ask::Talk(Talking::Prefs(new)) = ask {
            return self.prefs(seat, new);
        }
        let (chat, edit, posting) = (ask.chat(), ask.edit(), ask.posting());
        let missed = ask.missed();
        let reads = matches!(ask, Ask::Read { .. } | Ask::Opened { .. });
        let done = self.at(seat).map(|(mut rooms, tenant)| {
            let mut random = [0; 8];
            OsEntropy.fill(&mut random).map_err(StoreError::from)?;
            let stamp = Stamp {
                now: now(),
                random: i64::from_le_bytes(random),
            };
            let answer = tenant
                .book
                .ask(&mut rooms.chats(tenant.space), ask, stamp)?;
            if reads {
                // Прочитане з таймером почало відлік: зв'язку, який би про це нагадав, може не
                // бути.
                tenant.expires = Some(Instant::now());
            }
            Ok::<_, StoreError>((tenant.reserve, answer))
        });
        match (done, chat) {
            (Some(Ok((reserve, answer))), _) => {
                self.chores(reserve).sweep |= answer.litter;
                answer
            }
            (Some(Err(_)), Some(chat)) => Answer::failed(chat, edit).about_post(posting),
            _ => Answer {
                tell: missed.into_iter().collect(),
                ..Answer::default()
            },
        }
    }

    /// Про що перепитувати. UI бачить лише записане.
    fn prefs(&mut self, seat: Seat, new: Option<ChatPrefs>) -> Answer {
        let mut answer = Answer::default();
        if let Some(profile) = &mut self.profile {
            let saved = new.is_none_or(|new| prefs::put(profile, new).is_some());
            if !saved {
                answer = Answer::failed(0, 0);
            }
            let now = prefs::get(profile);
            answer.tell.push(ToUi::Talk(TalkNews::Prefs(now)));
            let work = || vec![Work::Duty(DutyWork::Previews(now.previews))];
            answer.works = work();
            // Вибір — один на профіль, а тексти шле мережа кожного акаунта: без цього Telegram і
            // далі ходив би за посиланнями з іншого (`AUDIT.md` S129).
            for other in self.tenants.iter().filter(|other| other.seat != seat) {
                self.reports.send(Report::Chat {
                    seat: other.seat,
                    to: Whom::Nobody,
                    epoch: other.epoch,
                    answer: Answer {
                        works: work(),
                        ..Answer::default()
                    },
                    unread: None,
                });
            }
        }
        answer
    }

    fn file(&mut self, job: Job, shelf: Shelf) -> Option<Shelved> {
        let (seat, _) = job;
        let place = self.tenant(seat).map(|own| (own.reserve, own.space));
        let rooms = place.and_then(|(reserve, space)| {
            Some((reserve, space, accounts(self.profile.as_mut()?, reserve)?))
        });
        let Some((reserve, space, mut rooms)) = rooms else {
            return Some(Shelved::Failed(FileTrouble::Gone));
        };
        match shelf {
            Shelf::Send(envelope, letters) => {
                // Усі до одного, хай навіть котрийсь не вдався: недописане інакше лишилось би.
                let done = letters.into_iter().map(|(number, letter)| {
                    let stash = self.shelves.finish(&mut rooms, (seat, number))?;
                    Ok((letter, Cargo::Stored(stash)))
                });
                let done: Vec<Result<_, Fault>> = done.collect();
                match done.into_iter().collect() {
                    Ok(files) => self.post(job, *envelope, files),
                    Err(Fault(why)) => {
                        self.chores(reserve).sweep = true;
                        Some(Shelved::Failed(why))
                    }
                }
            }
            Shelf::SendOnce(envelope, letter, bytes) => {
                self.post(job, *envelope, vec![(letter, Cargo::Once(bytes))])
            }
            Shelf::Opened { chat, id } => Some(self.opened(seat, chat, id)),
            Shelf::Wall(wall) => {
                let file = self.tenant(seat).and_then(|own| own.book.wall_file(wall));
                Some(Shelved::Wall(file.map(Box::new)))
            }
            Shelf::Loaded { chat, id, upload } => {
                let mut answer = self.ask(seat, Ask::Loaded { chat, id, upload });
                let trouble = answer.take_trouble();
                self.tell(seat, answer);
                Some(trouble.map_or(Shelved::Sent, Shelved::Failed))
            }
            shelf => {
                let done = self.shelves.perform(&mut rooms, space, job, shelf, now());
                // Кинуте чи обірване вже видалене, лишилось стерти.
                let chores = self.chores(reserve);
                chores.erase |= matches!(done, None | Some(Shelved::Failed(_)));
                chores.trim |= matches!(done, Some(Shelved::Kept(_) | Shelved::Saved));
                done
            }
        }
    }

    /// Ставить у чергу повідомлення з файлами. `None` — уже відповіло саме.
    fn post(
        &mut self,
        job: Job,
        envelope: Envelope,
        files: Vec<(Letter, Cargo)>,
    ) -> Option<Shelved> {
        let (seat, _) = job;
        let reserve = self.tenant(seat).is_some_and(|tenant| tenant.reserve);
        let mut parcels = Vec::with_capacity(files.len());
        for (letter, cargo) in files {
            let mut random = [0; 8];
            if OsEntropy.fill(&mut random).is_err() {
                self.chores(reserve).sweep = true;
                return Some(Shelved::Failed(FileTrouble::Failed));
            }
            parcels.push(Parcel {
                letter,
                cargo,
                random: i64::from_le_bytes(random),
            });
        }
        let mut answer = self.ask(seat, Ask::Post { envelope, parcels });
        let Some(why) = answer.take_trouble() else {
            let posted = self.answered(seat, Whom::Nobody, answer);
            self.report(Some(Report::Posted(Box::new(posted), job)));
            return None;
        };
        self.tell(seat, answer);
        // На файл ніхто не посилається.
        self.chores(reserve).sweep = true;
        Some(Shelved::Failed(why))
    }

    /// Записує, що одноразове бачили. Не записалось — і показувати не можна: після розблокування
    /// воно відкрилось би вдруге (`AUDIT.md` S74).
    fn opened(&mut self, seat: Seat, chat: i64, id: i64) -> Shelved {
        let mut answer = self.ask(seat, Ask::Opened { chat, id });
        let trouble = answer.take_trouble();
        let trouble = trouble.or((!answer.opened).then_some(FileTrouble::Failed));
        self.tell(seat, answer);
        trouble.map_or(Shelved::Ready, Shelved::Failed)
    }

    fn tell(&mut self, seat: Seat, answer: Answer) {
        let report = self.answered(seat, Whom::Nobody, answer);
        self.reports.send(report);
    }

    /// Не записалось — ні стану, ні змін: наступна синхронізація спитає про них знову.
    fn apply(&mut self, seat: Seat, batch: &Batch) -> Report {
        // Відповідь — завжди: без неї головний потік не дав би цьому акаунту наступних змін.
        let place = self.at(seat).filter(|(_, own)| own.epoch == batch.epoch);
        let Some((mut rooms, tenant)) = place else {
            return self.answered(seat, Whom::Applied, Answer::default());
        };
        let mut chats = rooms.chats(tenant.space);
        let Ok(answer) = tenant.book.apply(&mut chats, &batch.changes, now()) else {
            tenant.failures = tenant.failures.saturating_add(1);
            let again = self.restart(seat);
            return again.unwrap_or_else(|| self.answered(seat, Whom::Applied, Answer::default()));
        };
        tenant.failures = 0;
        // Нове повідомлення могло мати строк, ближчий за решту.
        tenant.expires = Some(Instant::now());
        let reserve = tenant.reserve;
        self.chores(reserve).sweep |= answer.litter;
        self.answered(seat, Whom::Applied, answer)
    }

    fn expire(&mut self, seat: Seat) -> Option<Report> {
        let (mut rooms, tenant) = self.at(seat)?;
        let now = now();
        let done = tenant.book.expire(&mut rooms.chats(tenant.space), now);
        // Не вдалось — спробуємо за хвилину: повідомлення, чий строк минув, мусить зникнути.
        let next = match &done {
            Ok((_, next)) => next.map(until),
            Err(_) => Some(EXPIRY),
        };
        let wait = next.map(|wait| wait.min(EXPIRY));
        tenant.expires = wait.and_then(|wait| Instant::now().checked_add(wait));
        let reserve = tenant.reserve;
        let (answer, _) = done.ok()?;
        self.chores(reserve).sweep |= answer.litter;
        Some(self.answered(seat, Whom::Nobody, answer))
    }

    fn close(&mut self, online: bool, views: bool) -> Report {
        // Дію, яку він спиняв, уже кинуто, а наступний профіль працює без нього.
        self.vault.halt().set(false);
        // Резервного після блокування на зв'язку немає.
        let own = self
            .tenants
            .iter()
            .filter(|tenant| online && !tenant.reserve);
        let own: Vec<_> = own.map(|tenant| (tenant.seat, tenant.space)).collect();
        self.forget_chats();
        let Some(mut profile) = self.profile.take() else {
            return Report::Closed(Vec::new());
        };
        // Перегляд на диск не писав: коли що відкривали, іде сюди разом (інваріант 18). Не вийшло —
        // забудеться лише не той файл. Після паніки й перед стиранням не пишемо нічого, і закритись із
        // другої спроби теж нема з чим.
        for reserve in [false, true] {
            if let Some(mut rooms) = accounts(&mut profile, reserve)
                && let Ok((db, _)) = rooms.parts()
            {
                if views {
                    let _ = db.save_views();
                } else {
                    db.forget_views();
                }
            }
        }
        // До першої синхронізації листів ще не було, і рахувати їх нема від чого.
        let places = own.into_iter().filter_map(|(seat, space)| {
            let state = profile.chats(space).sync_state().ok().flatten()?;
            Some((seat, space, (state.qts, state.date)))
        });
        let mut places: Vec<_> = places.collect();
        let spaces: Vec<_> = places.iter().map(|(_, space, _)| *space).collect();
        match self.vault.lock(profile, &spaces, &self.keys) {
            Ok(()) => {
                places.retain(|(_, space, _)| self.vault.has_slit(*space));
                self.slits = places
                    .iter()
                    .map(|(seat, space, _)| (*seat, *space))
                    .collect();
                Report::Closed(places.into_iter().map(|(seat, _, at)| (seat, at)).collect())
            }
            Err(e) => match e.still_open {
                Some(profile) => {
                    self.profile = Some(*profile);
                    Report::StillOpen
                }
                // Ключів уже немає, а незлитий журнал доробить наступне відкриття.
                None => Report::Closed(Vec::new()),
            },
        }
    }
}

/// Скільки лишилось до цієї секунди. Не різниця цілих: та запізнювалась би майже на секунду.
fn until(at: i32) -> Duration {
    let at = Duration::from_secs(u64::try_from(at).unwrap_or(0));
    let left = SystemTime::UNIX_EPOCH.checked_add(at);
    let left = left.and_then(|at| at.duration_since(SystemTime::now()).ok());
    left.unwrap_or_default()
}

/// Unix-час; годинник поза межами `i32` — крайнє значення.
fn now() -> i32 {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    i32::try_from(since.unwrap_or_default().as_secs()).unwrap_or(i32::MAX)
}

fn argon2_params() -> Result<Argon2Params, CryptoError> {
    #[cfg(feature = "dev")]
    if std::env::var_os(crate::process::dev::FAST).is_some() {
        return Argon2Params::new(kg_crypto::MIN_M_KIB, 2, 1);
    }
    calibrate(&DESKTOP_TARGET)
}

/// Що сказати UI про помилку сховища: рівно стільки, щоб людина знала, що робити.
pub(crate) const fn refusal(e: VaultError) -> Refusal {
    const ENOSPC: i32 = 28;
    const EDQUOT: i32 = 122;
    match e {
        VaultError::WrongPassword { .. } | VaultError::Password(PasswordError::Empty) => {
            Refusal::WrongPassword
        }
        VaultError::Wait(_) => Refusal::TooEarly,
        VaultError::Password(PasswordError::TooShort { .. }) => Refusal::TooShort,
        VaultError::Password(PasswordError::TooLong) => Refusal::TooLong,
        VaultError::Password(PasswordError::Forbidden) => Refusal::Forbidden,
        VaultError::Damaged
        | VaultError::Store(
            StoreError::Unauthentic
            | StoreError::Container(ContainerError::NoVolume | ContainerError::Damaged),
        ) => Refusal::Damaged,
        VaultError::Newer
        | VaultError::Store(
            StoreError::NewerSchema | StoreError::Container(ContainerError::Newer),
        ) => Refusal::Newer,
        VaultError::RolledBack => Refusal::RolledBack,
        VaultError::Host(HostError::Os(ENOSPC | EDQUOT))
        | VaultError::Store(StoreError::Device(DeviceError {
            code: ENOSPC | EDQUOT,
            ..
        })) => Refusal::NoSpace,
        VaultError::HardwareKey(HardwareKeyError::Gone) => Refusal::ChipGone,
        VaultError::HardwareKey(HardwareKeyError::Full) => Refusal::ChipFull,
        VaultError::HardwareKey(_) => Refusal::Chip,
        _ => Refusal::Failed,
    }
}

/// Скільки місця можуть займати забрані файли.
mod cache {
    use kg_ipc::{CACHE_KINDS, CacheKind, CacheLimit, CacheUse, Content};
    use kg_store::{Database, FileDevice, StoreError};
    use kg_vault::Unlocked;

    use super::pref;

    const NAME: &[u8] = b"files/limit";

    pub(super) fn put(profile: &mut Unlocked<FileDevice>, limit: CacheLimit) -> Option<()> {
        pref::put(profile, NAME, &[limit.code()])
    }

    /// Гігабайт — кілька тисяч фото: стільки людина гортає назад, не помічаючи завантаження.
    pub(super) fn get(profile: &mut Unlocked<FileDevice>) -> CacheLimit {
        match pref::get(profile, NAME).flatten().as_deref() {
            Some(&[code]) => CacheLimit::from_code(code).unwrap_or(CacheLimit::Gib1),
            _ => CacheLimit::Gib1,
        }
    }

    /// Котрого виду файл повідомлення з таким вмістом. 0 — і текст, і вміст секретного чату: у
    /// відкритих колонках його не назвати (інваріант 16).
    fn kind(content: u8) -> CacheKind {
        match Content::from_code(content) {
            Some(Content::Photo) => CacheKind::Photos,
            Some(Content::Video | Content::VideoNote | Content::Animation) => CacheKind::Films,
            Some(Content::Sticker) => CacheKind::Stickers,
            _ => CacheKind::Other,
        }
    }

    /// Додає до `used` те, що займають файли бази `db`.
    pub(super) fn measure(db: &Database, used: &mut CacheUse) -> Result<(), StoreError> {
        for (content, bytes) in db.files_by_content()? {
            used.add(kind(content), bytes);
        }
        used.add(CacheKind::Faces, db.faces_size()?);
        Ok(())
    }

    /// Забуває файли таких видів.
    pub(super) fn forget(db: &Database, kinds: &[CacheKind]) -> Result<(), StoreError> {
        if CACHE_KINDS.iter().all(|kind| kinds.contains(kind)) {
            return db.forget_files();
        }
        if kinds.contains(&CacheKind::Faces) {
            db.forget_faces()?;
        }
        let contents = db
            .files_by_content()?
            .into_iter()
            .map(|(content, _)| content);
        let contents: Vec<u8> = contents.filter(|one| kinds.contains(&kind(*one))).collect();
        db.forget_files_of(&contents)
    }
}

/// Чи можна дзвонити контактам напряму: співрозмовник тоді бачить нашу IP-адресу.
mod direct {
    use kg_store::FileDevice;
    use kg_vault::Unlocked;

    use super::pref;

    const NAME: &[u8] = b"calls/direct";

    pub(super) fn put(profile: &mut Unlocked<FileDevice>, on: bool) -> Option<()> {
        pref::put(profile, NAME, &[u8::from(on)])
    }

    /// Не записано — можна; не прочиталось — ні.
    pub(super) fn get(profile: &mut Unlocked<FileDevice>) -> bool {
        pref::get(profile, NAME).is_some_and(|saved| saved.is_none_or(|saved| saved == [1]))
    }
}

/// Тема, яку вибрала людина.
mod theme {
    use kg_ipc::ThemeChoice;
    use kg_store::FileDevice;
    use kg_vault::Unlocked;

    use super::pref;

    const NAME: &[u8] = b"look/theme";

    pub(super) fn put(profile: &mut Unlocked<FileDevice>, theme: ThemeChoice) -> Option<()> {
        pref::put(profile, NAME, &[theme.number()])
    }

    /// Не записано, не прочиталось чи записала новіша версія — як у системі.
    pub(super) fn get(profile: &mut Unlocked<FileDevice>) -> ThemeChoice {
        match pref::get(profile, NAME).flatten().as_deref() {
            Some(&[number]) => ThemeChoice::from_number(number).unwrap_or_default(),
            _ => ThemeChoice::default(),
        }
    }
}

/// Що людина просила не рухати (F445).
mod motion {
    use kg_ipc::Motion;
    use kg_store::FileDevice;
    use kg_vault::Unlocked;

    use super::pref;

    const NAME: &[u8] = b"look/motion";

    pub(super) fn put(profile: &mut Unlocked<FileDevice>, motion: Motion) -> Option<()> {
        pref::put(profile, NAME, &[motion.off()])
    }

    /// Не записано, не прочиталось чи записала новіша версія — рухається все.
    pub(super) fn get(profile: &mut Unlocked<FileDevice>) -> Motion {
        match pref::get(profile, NAME).flatten().as_deref() {
            Some(&[off]) => Motion::new(off).unwrap_or_default(),
            _ => Motion::default(),
        }
    }
}

/// Дизайн, який людина лишила. Файл цілком: старий дизайн новіша версія перевірить наново.
mod design {
    use kg_crypto::{KeyKind, Namespace, OsEntropy};
    use kg_store::{FileDevice, NsStore};
    use kg_vault::Unlocked;

    const NAME: &[u8] = b"kept";
    /// Рядок є — з дизайном упало вікно.
    const FELL: &[u8] = b"fell";

    fn with<T>(
        profile: &mut Unlocked<FileDevice>,
        work: impl FnOnce(&NsStore<'_>) -> Option<T>,
    ) -> Option<T> {
        let (db, keys) = profile.parts().ok()?;
        let store = db.namespace(Namespace::new(KeyKind::DESIGNS, 0)?, &keys);
        work(&store.ok()?)
    }

    /// Пауза знімається після запису: збій між ними лишить на паузі й новий, і це не страшно, а
    /// навпаки — увімкнув би той, з яким упало вікно.
    pub(super) fn put(profile: &mut Unlocked<FileDevice>, text: &str) -> Option<()> {
        with(profile, |store| {
            let text = text.as_bytes();
            store.put_long(NAME, text, &mut OsEntropy).ok()?;
            store.delete(FELL).ok().map(|_| ())
        })
    }

    /// Не прочиталось — діє стандартний.
    pub(super) fn get(profile: &mut Unlocked<FileDevice>) -> Option<String> {
        let text = with(profile, |store| store.get_long(NAME).ok());
        String::from_utf8(text?).ok()
    }

    pub(super) fn pause(profile: &mut Unlocked<FileDevice>) -> Option<()> {
        with(profile, |store| store.put(FELL, &[], &mut OsEntropy).ok())
    }

    /// Не прочиталось — теж пауза: з нею вікно принаймні відкриється.
    pub(super) fn is_paused(profile: &mut Unlocked<FileDevice>) -> bool {
        with(profile, |store| Some(store.get(FELL).ok()?.is_some())).unwrap_or(true)
    }
}

/// Маленьке налаштування профілю: не секрет, але на диску — як і все.
mod pref {
    use kg_crypto::{KeyKind, Namespace, OsEntropy};
    use kg_store::FileDevice;
    use kg_vault::Unlocked;

    pub(super) fn put(profile: &mut Unlocked<FileDevice>, name: &[u8], value: &[u8]) -> Option<()> {
        let (db, keys) = profile.parts().ok()?;
        let store = db.namespace(Namespace::new(KeyKind::PREFS, 0)?, &keys);
        store.ok()?.put(name, value, &mut OsEntropy).ok()
    }

    /// `None` — не прочиталось; `Some(None)` — не записано.
    #[allow(clippy::option_option)]
    pub(super) fn get(profile: &mut Unlocked<FileDevice>, name: &[u8]) -> Option<Option<Vec<u8>>> {
        let (db, keys) = profile.parts().ok()?;
        let store = db.namespace(Namespace::new(KeyKind::PREFS, 0)?, &keys);
        let saved = store.ok()?.get(name).ok()?;
        Some(saved.map(|saved| saved.value().to_vec()))
    }
}

/// Про що перепитувати в чатах. Одне на профіль: звичка в людини одна, хоч скільки в неї акаунтів.
mod prefs {
    use kg_crypto::{KeyKind, Namespace, OsEntropy};
    use kg_ipc::ChatPrefs;
    use kg_store::FileDevice;
    use kg_vault::Unlocked;

    const NAME: &[u8] = b"chats/confirm";
    /// Видаляємо одразу в усіх: лишене в іншого — це слід, про який людина не подумала (F67).
    /// Переглядів посилань не просимо: за ними сервер ходить на сайт сам (F28).
    const DEFAULT: ChatPrefs = ChatPrefs {
        confirm: false,
        for_all: true,
        previews: false,
    };

    pub(super) fn put(profile: &mut Unlocked<FileDevice>, prefs: ChatPrefs) -> Option<()> {
        let (db, keys) = profile.parts().ok()?;
        let store = db.namespace(Namespace::new(KeyKind::PREFS, 0)?, &keys);
        let value = [prefs.bits()];
        store.ok()?.put(NAME, &value, &mut OsEntropy).ok()
    }

    pub(super) fn get(profile: &mut Unlocked<FileDevice>) -> ChatPrefs {
        let mut read = || {
            let (db, keys) = profile.parts().ok()?;
            let store = db
                .namespace(Namespace::new(KeyKind::PREFS, 0)?, &keys)
                .ok()?;
            let saved = store.get(NAME).ok()??;
            let [bits] = saved.value() else {
                return None;
            };
            ChatPrefs::from_bits(*bits)
        };
        read().unwrap_or(DEFAULT)
    }
}

/// Нотатка перевірки «після блокування тексту немає» (`PIPELINE.md`): єдиний текст у фазі 1.
#[cfg(feature = "dev")]
mod note {
    use kg_crypto::{KeyKind, Namespace, OsEntropy};
    use kg_store::FileDevice;
    use kg_vault::Unlocked;

    const NAME: &[u8] = b"dev/note";

    pub(super) fn put(profile: &mut Unlocked<FileDevice>, text: &str) -> Option<()> {
        let (db, keys) = profile.parts().ok()?;
        let store = db.namespace(Namespace::new(KeyKind::PREFS, 0)?, &keys);
        store.ok()?.put(NAME, text.as_bytes(), &mut OsEntropy).ok()
    }

    pub(super) fn get(profile: &mut Unlocked<FileDevice>) -> String {
        let mut read = || {
            let (db, keys) = profile.parts().ok()?;
            let store = db
                .namespace(Namespace::new(KeyKind::PREFS, 0)?, &keys)
                .ok()?;
            let saved = store.get(NAME).ok()??;
            Some(str::from_utf8(saved.value()).ok()?.to_owned())
        };
        read().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_refusal_of_the_chip_is_not_a_warning_but_two_are() {
        for (keys, refusals, told) in [
            (SecretKeys::Hard, 1, SecretKeys::Hard),
            (SecretKeys::Hard, 2, SecretKeys::Soft),
            (SecretKeys::Soft, 0, SecretKeys::Soft),
            (SecretKeys::Silent, 5, SecretKeys::Silent),
        ] {
            assert_eq!(held(keys, refusals), told);
        }
    }
}
