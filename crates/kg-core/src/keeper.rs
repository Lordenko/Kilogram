//! Потік сховища: єдиний, хто торкається [`Vault`] і відкритого профілю. Argon2id і створення
//! контейнера тривають секунди, а головний потік за цей час мусить бачити тригери.

use std::os::fd::{AsFd, BorrowedFd};
use std::sync::mpsc;
use std::time::Duration;

use kg_crypto::{Argon2Params, CryptoError, DESKTOP_TARGET, OsEntropy, calibrate, wipe_call_stack};
use kg_ipc::Refusal;
use kg_platform_linux::{DataDir, Overwrite};
use kg_secmem::Arena;
use kg_store::{ContainerError, DeviceError, FileDevice, StoreError};
use kg_vault::{
    Checked, Found, HostError, LinuxHost, LockSettings, NewPassword, Opened, Password,
    PasswordError, ServerActions, Unlocked, Vault, VaultError,
};

use crate::account;
use crate::mailbox::{Inbox, Outbox, mailbox};
use crate::net::Account;
use crate::process::Fatal;

/// Що зробити. Нове завдання потік бере, лише закінчивши попереднє.
pub(crate) enum Task {
    Create {
        password: NewPassword,
        gib: u32,
    },
    Check(Password),
    /// Відкрити те, що знайшла остання перевірка.
    Open,
    Close,
    /// Кинути профіль, що не закривається.
    Abandon,
    EraseAll,
    /// Чи сховище досі мертве (`AUDIT.md` D43).
    IsDead,
    SetLock(LockSettings),
    /// Власник побачив кількість невдалих спроб.
    FailuresSeen,
    SaveAccount(Account),
    /// Номер простору акаунта.
    RemoveAccount(u32),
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
    /// Старі копії змінених файлів лишаються на диску (`AUDIT.md` D62).
    pub(crate) keeps_old: bool,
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
    Closed,
    StillOpen,
    /// Стерто; `header_left` — старий заголовок міг лишитись на диску.
    Erased {
        header_left: bool,
    },
    NotErased,
    Dead(bool),
    /// Простір нового акаунта і його ім'я; `None` — не записано.
    AccountSaved(Option<(u32, String)>),
    #[cfg(feature = "dev")]
    Note(String),
}

/// Ручка головного потоку.
pub(crate) struct Keeper {
    tasks: mpsc::Sender<Task>,
    reports: Inbox<Report>,
}

impl Keeper {
    /// `keys` — арена потоку мережі: ключ акаунта з бази йде одразу туди.
    pub(crate) fn start(vault: Vault<LinuxHost>, keys: Arena) -> Result<Self, Fatal> {
        let (tasks, inbox) = mpsc::channel();
        let (outbox, reports) = mailbox()?;
        let worker = Worker {
            vault,
            checked: None,
            profile: None,
            keys,
            reports: outbox,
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

struct Worker {
    // Порядок полів — порядок закриття: профіль, сховище, і лише тоді канал, за яким головний
    // потік бачить, що все відпущено.
    profile: Option<Unlocked<FileDevice>>,
    checked: Option<Checked>,
    vault: Vault<LinuxHost>,
    keys: Arena,
    reports: Outbox<Report>,
}

impl Worker {
    fn run(mut self, inbox: &mpsc::Receiver<Task>) {
        while let Ok(task) = inbox.recv() {
            let report = self.perform(task);
            // Кадри бібліотек лишають на стеку те, що бачили (`AUDIT.md` S8).
            wipe_call_stack();
            if let Some(report) = report {
                self.reports.send(report);
            }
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
            Task::Close => self.close(),
            Task::Abandon => {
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
                Report::AccountSaved(space.map(|space| (space, new.name)))
            }
            Task::RemoveAccount(space) => {
                account::remove(self.profile.as_mut()?, space);
                return None;
            }
            // Відповідь — завжди: без неї головний потік не візьме від UI наступного завдання.
            Task::SetLock(settings) => {
                let saved = self.profile.as_mut().is_some_and(|profile| {
                    profile.set_lock_settings(settings, &mut OsEntropy).is_ok()
                });
                Report::Settings(saved.then_some(settings))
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
        Report::Opened(Welcome {
            settings: profile.lock_settings().unwrap_or(LockSettings::DOUBT),
            failed_before,
            erase_after_lost: self.vault.erase_after_lost(),
            account: account::load(profile, &self.keys),
            keeps_old: overwrite != Some(Overwrite::InPlace),
            server,
            #[cfg(feature = "dev")]
            note: note::get(profile),
        })
    }

    fn close(&mut self) -> Report {
        let Some(profile) = self.profile.take() else {
            return Report::Closed;
        };
        match profile.lock() {
            Ok(()) => Report::Closed,
            Err(e) => match e.still_open {
                Some(profile) => {
                    self.profile = Some(*profile);
                    Report::StillOpen
                }
                // Ключів уже немає, а незлитий журнал доробить наступне відкриття.
                None => Report::Closed,
            },
        }
    }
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
