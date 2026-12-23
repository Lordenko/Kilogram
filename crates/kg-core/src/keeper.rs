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
use kg_ipc::{CacheLimit, ChatPrefs, FileTrouble, Refusal, TalkNews, ThemeChoice, ToUi};
use kg_platform_linux::{DataDir, Overwrite};
use kg_secmem::Arena;
use kg_store::chats::{Change, SyncState};
use kg_store::{ContainerError, DeviceError, FileDevice, StoreError};
use kg_vault::{
    Checked, Found, HostError, LinuxHost, LockSettings, NewPassword, Opened, Password,
    PasswordError, SecretKeys, ServerActions, Unlocked, Vault, VaultError,
};

use crate::account;
use crate::chats::{Answer, Ask, Book, Cargo, Parcel, Stamp, Talking};
use crate::files::{Envelope, Letter, Shelf, Shelved};
use crate::mailbox::{Inbox, Outbox, mailbox};
use crate::net::{Account, Batch, DutyWork, Follow, Told, Work};
use crate::process::Fatal;
use crate::secret::is_secret;
use crate::shelf::{Fault, Shelves};

/// Що зробити. Нове завдання потік бере, лише закінчивши попереднє.
pub(crate) enum Task {
    Create {
        password: NewPassword,
        gib: u32,
    },
    Check(Password),
    /// Відкрити те, що знайшла остання перевірка.
    Open,
    /// `true` — ядро лишається на зв'язку: лишити щілину, куди класти листи секретних чатів.
    Close(bool),
    /// Листи, що прийшли до заблокованого ядра: у скриньку.
    Letters(Vec<kg_store::Letter>),
    /// Класти в скриньку більше нікому.
    ShutSlit,
    /// Кинути профіль, що не закривається.
    Abandon,
    EraseAll,
    /// Чи сховище досі мертве (`AUDIT.md` D43).
    IsDead,
    SetLock(LockSettings),
    /// Чи можна дзвонити контактам напряму.
    SetDirect(bool),
    /// Межа забраних файлів, якщо її міняють, і чи забути їх усі.
    Cache {
        limit: Option<CacheLimit>,
        clear: bool,
    },
    /// Яку тему вибрала людина.
    SetTheme(ThemeChoice),
    /// Дизайн, який людина лишила; порожній — стандартний.
    SetDesign(Arc<str>),
    /// З ним упало вікно. Профіль саме закривається, тож відповіді ніхто не чекає.
    PauseDesign,
    /// Власник побачив кількість невдалих спроб.
    FailuresSeen,
    SaveAccount(Account),
    /// Номер простору акаунта.
    RemoveAccount(u32),
    /// Простір акаунта, датацентр і постійний ключ до нього.
    SaveLine(u32, i32, AuthKey),
    /// Робота з файлами і що для неї зробити.
    File(u32, Box<Shelf>),
    /// Чого хоче UI від чатів. У купі: блок каналу живе довше за прохання, і номер чату лишався б
    /// у ньому після блокування.
    Chat(Box<Ask>),
    /// Зміни від сервера.
    Apply(Batch),
    /// Чого мережа не зробила.
    Told(Vec<Told>),
    /// Мережа загубила роботи: почати чати знову.
    Restart,
    #[cfg(feature = "dev")]
    PutNote(String),
}

/// Відкритий профіль очима UI.
pub(crate) struct Welcome {
    pub(crate) settings: LockSettings,
    pub(crate) failed_before: u32,
    pub(crate) erase_after_lost: bool,
    /// Акаунт і його простір.
    pub(crate) account: Option<(u32, Account)>,
    /// З чого починати його чати.
    pub(crate) follow: Option<Follow>,
    /// Старі копії змінених файлів лишаються на диску (`AUDIT.md` D62).
    pub(crate) keeps_old: bool,
    /// Чим тримаються секретні чати і чи не втрачено їх (інваріант 16).
    pub(crate) secret_keys: SecretKeys,
    pub(crate) secrets_lost: bool,
    /// Чи можна дзвонити контактам напряму.
    pub(crate) direct: bool,
    pub(crate) theme: ThemeChoice,
    /// Файл дизайну; порожній — стандартний.
    pub(crate) design: String,
    /// З ним упало вікно, і людина ще нічого не вирішила.
    pub(crate) design_paused: bool,
    /// Що примус просить зробити на серверах. Ні в журнал, ні в UI (`AUDIT.md` S20).
    pub(crate) server: ServerActions,
    #[cfg(feature = "dev")]
    pub(crate) note: String,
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
    /// Скільки займають забрані файли і скільки їм можна.
    Cache {
        used: u64,
        limit: CacheLimit,
    },
    /// Так само.
    Theme(Option<ThemeChoice>),
    /// Чи дизайн записано.
    Design(bool),
    /// Чим секретні чати тримаються тепер: чип міг зникнути чи відмовляти посеред сесії.
    SecretKeys(SecretKeys),
    /// Є щілина для листів — то `qts` і час, до яких усе вже в базі.
    Closed(Option<(i32, i32)>),
    /// Чи листи з [`Task::Letters`] переживуть збій живлення. `false` — щілини вже немає.
    Letters(bool),
    StillOpen,
    /// Стерто; `header_left` — старий заголовок міг лишитись на диску.
    Erased {
        header_left: bool,
    },
    NotErased,
    Dead(bool),
    /// `None` — не записано.
    AccountSaved(Option<Saved>),
    /// Відповідь на [`Task::Chat`] і [`Task::Apply`], або щось змінилось саме.
    Chat {
        to: Whom,
        epoch: u32,
        answer: Answer,
    },
    /// Відповідь на [`Task::File`].
    File(u32, Shelved),
    /// Записати не вдалось або роботи загублено: почати чати знову з того, що є в базі.
    Follow(Follow),
    #[cfg(feature = "dev")]
    Note(String),
}

/// Записаний акаунт.
pub(crate) struct Saved {
    pub(crate) space: u32,
    pub(crate) name: String,
    pub(crate) follow: Option<Follow>,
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
    pub(crate) fn start(vault: Vault<LinuxHost>, arena: Arena, keys: Arena) -> Result<Self, Fatal> {
        let (tasks, inbox) = mpsc::channel();
        let (outbox, reports) = mailbox()?;
        let worker = Worker {
            vault,
            shelves: Shelves::new(arena),
            checked: None,
            profile: None,
            keys,
            reports: outbox,
            chats: None,
            epoch: 0,
            failures: 0,
            expires: None,
            burns: None,
            burnt: None,
            refusals: 0,
            told_keys: SecretKeys::Hard,
            sweep: false,
            erase: false,
            trim: false,
            limit: CacheLimit::Gib1,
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

struct Worker {
    // Порядок полів — порядок закриття: файли, профіль, сховище, і лише тоді канал, за яким головний
    // потік бачить, що все відпущено.
    shelves: Shelves,
    profile: Option<Unlocked<FileDevice>>,
    checked: Option<Checked>,
    vault: Vault<LinuxHost>,
    keys: Arena,
    /// Простір акаунта і показане з нього.
    chats: Option<(u32, Book)>,
    /// Номер останньої синхронізації. Не повторюється, поки живе ядро: зміни попереднього
    /// профілю не мусять потрапити в наступний.
    epoch: u32,
    /// Скільки разів поспіль зміни не записались.
    failures: u32,
    /// Коли дивитись, чи не минув строк якогось повідомлення.
    expires: Option<Instant>,
    /// Коли стирати ключі видалених секретних повідомлень.
    burns: Option<Instant>,
    /// Коли це робили востаннє.
    burnt: Option<Instant>,
    /// Скільки разів поспіль не вийшло.
    refusals: u32,
    /// Що про ключі секретних чатів уже знає головний потік.
    told_keys: SecretKeys,
    /// Чи шукати файли, чиїх повідомлень уже немає.
    sweep: bool,
    /// Чи лишились видалені файли, на місці яких ще не шум.
    erase: bool,
    /// Чи дивитись, що забраних файлів не більше за межу, і сама вона.
    trim: bool,
    limit: CacheLimit,
    reports: Outbox<Report>,
}

impl Worker {
    fn run(mut self, inbox: &mpsc::Receiver<Task>) {
        loop {
            if self.sweep || self.trim || self.erase || self.shelves.awaits_room() {
                match inbox.try_recv() {
                    Ok(task) => self.obey(task),
                    // Потроху й лише без діла: шум на місці великого файла — це секунди, а
                    // блокування не чекає (`AUDIT.md` S70).
                    Err(TryRecvError::Empty) => self.tidy(),
                    Err(TryRecvError::Disconnected) => return,
                }
                continue;
            }
            let next = [self.expires, self.burns].into_iter().flatten().min();
            let task = match next {
                None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
                Some(at) => inbox.recv_timeout(at.saturating_duration_since(Instant::now())),
            };
            let past = |at: Option<Instant>| at.is_some_and(|at| at <= Instant::now());
            match task {
                Ok(task) => self.obey(task),
                Err(RecvTimeoutError::Timeout) => {
                    if past(self.expires) {
                        let report = self.expire();
                        self.report(report);
                        self.plan_burn();
                    }
                    if past(self.burns) {
                        self.burn();
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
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

    /// Один крок прибирання. Не вдалось — спробує наступне.
    fn tidy(&mut self) {
        let sweep = std::mem::take(&mut self.sweep);
        let erase = std::mem::take(&mut self.erase);
        let Some(profile) = self.profile.as_mut() else {
            return self.shelves.forget();
        };
        if self.shelves.awaits_room() {
            // Решта — після того, хто чекає.
            (self.sweep, self.erase) = (sweep, erase);
            let done = self.shelves.make_room(profile);
            return self.report(done.map(|(job, done)| Report::File(job, done)));
        }
        let Ok((db, _)) = profile.parts() else {
            return;
        };
        if sweep {
            let _ = db.delete_lost_files();
            self.erase = true;
        } else if self.trim {
            self.trim = db.trim_files(self.limit.bytes()).unwrap_or(false);
            self.erase = true;
        } else {
            self.erase = db.erase_step().is_ok_and(|pages| pages > 0);
        }
    }

    #[inline(never)]
    fn perform(&mut self, task: Task) -> Option<Report> {
        Some(match task {
            Task::Create { password, gib } => match self.create(&password, gib) {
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
            Task::Close(online) => self.close(online),
            Task::Letters(letters) => Report::Letters(self.vault.put_letters(&letters).is_ok()),
            Task::ShutSlit => {
                self.vault.close_slit();
                return None;
            }
            Task::Abandon => {
                self.forget_chats();
                self.profile = None;
                return None;
            }
            Task::EraseAll => match self.vault.erase_all() {
                Ok(erased) => Report::Erased {
                    header_left: !erased.header_wiped,
                },
                Err(_) => Report::NotErased,
            },
            Task::IsDead => Report::Dead(self.vault.is_dead()),
            Task::SaveAccount(new) => {
                let profile = self.profile.as_mut();
                let space = profile.and_then(|profile| account::save(profile, &new));
                Report::AccountSaved(space.map(|space| Saved {
                    space,
                    name: new.name,
                    follow: self.begin(space),
                }))
            }
            Task::RemoveAccount(space) => {
                self.forget_chats();
                let profile = self.profile.as_mut()?;
                account::remove(profile, space);
                // І те, що саме забирали чи копіювали (`AUDIT.md` S72).
                if let Ok((db, _)) = profile.parts() {
                    let _ = db.delete_unfinished();
                }
                self.sweep = true;
                return None;
            }
            Task::SaveLine(space, dc, key) => {
                account::save_line(self.profile.as_mut()?, space, dc, &key);
                return None;
            }
            Task::File(job, shelf) => Report::File(job, self.file(job, *shelf)?),
            // Відповідь — завжди, як і на `SetLock`.
            Task::Chat(ask) => Report::Chat {
                to: Whom::Asked,
                epoch: self.epoch,
                answer: self.ask(*ask),
            },
            Task::Apply(batch) => self.apply(&batch),
            Task::Told(told) => {
                let (space, book) = self.chats.as_mut()?;
                let chats = self.profile.as_mut()?.chats(*space);
                Report::Chat {
                    to: Whom::Nobody,
                    epoch: self.epoch,
                    answer: book.told(&chats, told, now()).unwrap_or_default(),
                }
            }
            Task::Restart => self.restart()?,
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
            Task::Cache { limit, clear } => self.cache(limit, clear),
            Task::SetTheme(theme) => {
                let saved = self.profile.as_mut().and_then(|p| theme::put(p, theme));
                Report::Theme(saved.map(|()| theme))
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

    fn cache(&mut self, limit: Option<CacheLimit>, clear: bool) -> Report {
        let mut used = 0;
        if let Some(profile) = self.profile.as_mut() {
            if let Some(limit) = limit
                && cache::put(profile, limit).is_some()
            {
                self.limit = limit;
                self.trim = true;
            }
            if let Ok((db, _)) = profile.parts() {
                if clear && db.forget_files().is_ok() {
                    self.erase = true;
                }
                used = db.files_size().unwrap_or(0);
            }
        }
        // Зайве за новою межею піде потроху, а людина бачить, скільки лишиться.
        Report::Cache {
            used: used.min(self.limit.bytes()),
            limit: self.limit,
        }
    }

    fn create(
        &mut self,
        password: &NewPassword,
        gib: u32,
    ) -> Result<Unlocked<FileDevice>, VaultError> {
        let reports = &self.reports;
        let progress = |done| reports.send(Report::Progress { done, total: gib });
        // Калібрування — теж секунди: показати, що створення почалось.
        progress(0);
        let params = argon2_params()?;
        self.vault
            .create(password, params, gib, &mut |done| progress(done))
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
        let account = account::load(profile, &self.keys);
        let mut welcome = Welcome {
            settings: profile.lock_settings().unwrap_or(LockSettings::DOUBT),
            failed_before,
            erase_after_lost: self.vault.erase_after_lost(),
            account,
            follow: None,
            keeps_old: overwrite != Some(Overwrite::InPlace),
            secret_keys: profile.secret_keys(),
            secrets_lost: profile.secrets_lost(),
            direct: direct::get(profile),
            theme: theme::get(profile),
            design: design::get(profile).unwrap_or_default(),
            design_paused: design::is_paused(profile),
            server,
            #[cfg(feature = "dev")]
            note: note::get(profile),
        };
        self.limit = cache::get(profile);
        self.trim = true;
        self.told_keys = welcome.secret_keys;
        self.refusals = 0;
        // І без акаунта: вихід із нього міг обірватись до стирання (`AUDIT.md` S72).
        self.sweep = true;
        // Недороблене до попереднього блокування.
        self.burns = Some(Instant::now());
        let space = welcome.account.as_ref().map(|(space, _)| *space);
        welcome.follow = space.and_then(|space| self.begin(space));
        Report::Opened(welcome)
    }

    /// Чати акаунта з простором `space` — від збереженого.
    fn begin(&mut self, space: u32) -> Option<Follow> {
        // Одноразове жило лише в пам'яті попереднього розблокування.
        let _ = self.profile.as_mut()?.chats(space).fail_lost();
        self.chats = Some((space, Book::new(self.keys.clone())));
        self.read_inbox();
        self.expires = Some(Instant::now());
        self.follow(Duration::ZERO)
    }

    /// Листи, що прийшли, поки профіль було заблоковано: у базу, а тоді — геть зі скриньки. Не
    /// вдалось — лишаються: на сервері їх уже немає, а запрошення чи згоди вдруге ніхто не пришле.
    /// Нові ляжуть за ними, а прочитане двічі протокол відкине сам.
    fn read_inbox(&mut self) {
        let Some((profile, (space, book))) = self.profile.as_mut().zip(self.chats.as_mut()) else {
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

    fn follow(&mut self, pause: Duration) -> Option<Follow> {
        let (space, book) = self.chats.as_mut()?;
        let mut chats = self.profile.as_mut()?.chats(*space);
        let mut snapshot = chats.snapshot().ok()?;
        // Секретному чату «прочитано» кажуть часом, а не номером.
        let secret = |(chat, _): &mut (i64, i32)| is_secret(*chat);
        let reads: Vec<_> = snapshot.reads.extract_if(.., secret).collect();
        let mut works = book.unanswered(&mut chats, &reads, now());
        // Нова синхронізація про вибір людини не знає, а до її слова переглядів посилань немає.
        let previews = prefs::get(self.profile.as_mut()?).previews;
        works.insert(0, Work::Duty(DutyWork::Previews(previews)));
        self.epoch = self.epoch.wrapping_add(1);
        Some(Follow {
            epoch: self.epoch,
            snapshot,
            works,
            pause,
        })
    }

    fn restart(&mut self) -> Option<Report> {
        // Не вдалось на початку — може вдатись тепер.
        self.read_inbox();
        let doubled = RETRY.saturating_mul(1 << self.failures.min(7));
        let pause = (self.failures > 0).then_some(doubled);
        self.follow(pause.unwrap_or_default()).map(Report::Follow)
    }

    fn forget_chats(&mut self) {
        self.shelves.forget();
        self.sweep = false;
        self.trim = false;
        self.erase = false;
        self.chats = None;
        self.expires = None;
        self.failures = 0;
    }

    fn ask(&mut self, ask: Ask) -> Answer {
        if let Ask::Talk(Talking::Prefs(new)) = ask {
            return self.prefs(new);
        }
        let (chat, edit) = (ask.chat(), ask.edit());
        let reads = matches!(ask, Ask::Read { .. });
        let done = self.profile.as_mut().zip(self.chats.as_mut());
        let done = done.map(|(profile, (space, book))| {
            let mut random = [0; 8];
            OsEntropy.fill(&mut random).map_err(StoreError::from)?;
            let stamp = Stamp {
                now: now(),
                random: i64::from_le_bytes(random),
            };
            book.ask(&mut profile.chats(*space), ask, stamp)
        });
        match (done, chat) {
            (Some(Ok(answer)), _) => {
                if reads {
                    // Прочитане з таймером почало відлік: зв'язку, який би про це нагадав, може не
                    // бути.
                    self.expires = Some(Instant::now());
                }
                self.sweep |= answer.litter;
                answer
            }
            (Some(Err(_)), Some(chat)) => Answer::failed(chat, edit),
            _ => Answer::default(),
        }
    }

    /// Про що перепитувати. UI бачить лише записане.
    fn prefs(&mut self, new: Option<ChatPrefs>) -> Answer {
        let mut answer = Answer::default();
        if let Some(profile) = &mut self.profile {
            let saved = new.is_none_or(|new| prefs::put(profile, new).is_some());
            if !saved {
                answer = Answer::failed(0, 0);
            }
            let now = prefs::get(profile);
            answer.tell.push(ToUi::Talk(TalkNews::Prefs(now)));
            answer
                .works
                .push(Work::Duty(DutyWork::Previews(now.previews)));
        }
        answer
    }

    fn file(&mut self, job: u32, shelf: Shelf) -> Option<Shelved> {
        let Some((profile, (space, _))) = self.profile.as_mut().zip(self.chats.as_ref()) else {
            return Some(Shelved::Failed(FileTrouble::Gone));
        };
        match shelf {
            Shelf::Send(envelope, letters) => {
                // Усі до одного, хай навіть котрийсь не вдався: недописане інакше лишилось би.
                let done = letters.into_iter().map(|(number, letter)| {
                    let media = self.shelves.finish(profile, number)?;
                    Ok((letter, Cargo::Stored(media)))
                });
                let done: Vec<Result<_, Fault>> = done.collect();
                match done.into_iter().collect() {
                    Ok(files) => Some(self.post(*envelope, files)),
                    Err(Fault(why)) => {
                        self.sweep = true;
                        Some(Shelved::Failed(why))
                    }
                }
            }
            Shelf::SendOnce(envelope, letter, bytes) => {
                Some(self.post(*envelope, vec![(letter, Cargo::Once(bytes))]))
            }
            Shelf::Opened { chat, id } => Some(self.opened(chat, id)),
            shelf => {
                let done = self.shelves.perform(profile, *space, job, shelf, now());
                // Кинуте чи обірване вже видалене, лишилось стерти.
                self.erase |= matches!(done, None | Some(Shelved::Failed(_)));
                self.trim |= matches!(done, Some(Shelved::Kept(_)));
                done
            }
        }
    }

    /// Ставить у чергу повідомлення з файлами.
    fn post(&mut self, envelope: Envelope, files: Vec<(Letter, Cargo)>) -> Shelved {
        let mut parcels = Vec::with_capacity(files.len());
        for (letter, cargo) in files {
            let mut random = [0; 8];
            if OsEntropy.fill(&mut random).is_err() {
                self.sweep = true;
                return Shelved::Failed(FileTrouble::Failed);
            }
            parcels.push(Parcel {
                letter,
                cargo,
                random: i64::from_le_bytes(random),
            });
        }
        let answer = self.ask(Ask::Post { envelope, parcels });
        if let Some(why) = answer.trouble() {
            // На файл ніхто не посилається.
            self.sweep = true;
            return Shelved::Failed(why);
        }
        self.tell(answer);
        Shelved::Sent
    }

    /// Записує, що одноразове бачили. Не записалось — і показувати не можна: після розблокування
    /// воно відкрилось би вдруге (`AUDIT.md` S74).
    fn opened(&mut self, chat: i64, id: i64) -> Shelved {
        let answer = self.ask(Ask::Opened { chat, id });
        if answer.works.is_empty() {
            return Shelved::Failed(FileTrouble::Failed);
        }
        self.tell(answer);
        Shelved::Ready
    }

    fn tell(&self, answer: Answer) {
        self.reports.send(Report::Chat {
            to: Whom::Nobody,
            epoch: self.epoch,
            answer,
        });
    }

    /// Не записалось — ні стану, ні змін: наступна синхронізація спитає про них знову.
    fn apply(&mut self, batch: &Batch) -> Report {
        let nothing = |epoch| Report::Chat {
            to: Whom::Applied,
            epoch,
            answer: Answer::default(),
        };
        let current = batch.epoch == self.epoch;
        let place = self.profile.as_mut().zip(self.chats.as_mut());
        let Some((profile, (space, book))) = place.filter(|_| current) else {
            return nothing(self.epoch);
        };
        let done = book.apply(&mut profile.chats(*space), &batch.changes, now());
        let Ok(answer) = done else {
            self.failures = self.failures.saturating_add(1);
            return self.restart().unwrap_or_else(|| nothing(self.epoch));
        };
        self.failures = 0;
        self.sweep |= answer.litter;
        // Нове повідомлення могло мати строк, ближчий за решту.
        self.expires = Some(Instant::now());
        Report::Chat {
            to: Whom::Applied,
            epoch: self.epoch,
            answer,
        }
    }

    fn expire(&mut self) -> Option<Report> {
        self.expires = None;
        let profile = self.profile.as_mut()?;
        let (space, book) = self.chats.as_mut()?;
        let now = now();
        let done = book.expire(&mut profile.chats(*space), now);
        // Не вдалось — спробуємо за хвилину: повідомлення, чий строк минув, мусить зникнути.
        let next = match &done {
            Ok((_, next)) => next.map(|at| at.saturating_sub(now)),
            Err(_) => Some(i32::MAX),
        };
        let wait = next.map(|s| Duration::from_secs(u64::try_from(s).unwrap_or(0)).min(EXPIRY));
        self.expires = wait.and_then(|wait| Instant::now().checked_add(wait));
        let (answer, _) = done.ok()?;
        self.sweep |= answer.litter;
        Some(Report::Chat {
            to: Whom::Nobody,
            epoch: self.epoch,
            answer,
        })
    }

    fn close(&mut self, online: bool) -> Report {
        let space = self.chats.as_ref().map(|(space, _)| *space);
        self.forget_chats();
        let Some(mut profile) = self.profile.take() else {
            return Report::Closed(None);
        };
        let space = space.filter(|_| online);
        // До першої синхронізації листів ще не було, і рахувати їх нема від чого.
        let place = space.and_then(|space| profile.chats(space).sync_state().ok().flatten());
        let slit = space.filter(|_| place.is_some());
        match self
            .vault
            .lock(profile, slit.map(|space| (space, &self.keys)))
        {
            Ok(()) => {
                let place = place.filter(|_| self.vault.has_slit());
                Report::Closed(place.map(|state| (state.qts, state.date)))
            }
            Err(e) => match e.still_open {
                Some(profile) => {
                    self.profile = Some(*profile);
                    Report::StillOpen
                }
                // Ключів уже немає, а незлитий журнал доробить наступне відкриття.
                None => Report::Closed(None),
            },
        }
    }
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
        _ => Refusal::Failed,
    }
}

/// Скільки місця можуть займати забрані файли.
mod cache {
    use kg_ipc::CacheLimit;
    use kg_store::FileDevice;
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
