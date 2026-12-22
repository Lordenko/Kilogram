//! Головний потік ядра: події → [`Machine`] → дії.
//!
//! Ніщо тут не чекає довго: Argon2id і база — у [`Keeper`], а вбитий UI збирається тоді, коли
//! справді завершився. Тому тригер блокування виконується одразу, хоч би що робило ядро.

use std::os::fd::AsFd;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use kg_ipc::{BUILD, Refusal, Status, ToCore, ToUi};
use kg_platform::{LockTrigger, PepperKind};
use kg_platform_linux::{Child, Notice, Signals};
use kg_secmem::Arena;
use kg_vault::{
    Action, Event, LinuxHost, LockMode, LockSettings, MIN_CHARS_WITHOUT_PEPPER, Machine,
    NewPassword, Password, Vault, VaultError, offered_gib, suggested_gib,
};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;

use crate::keeper::{Keeper, Report, Task, Welcome, refusal};
use crate::process::Fatal;
use crate::ui::{Body, Lost, Ui};

/// Скільки UI має на привітання: холодний старт Flutter — близько секунди.
const GREETING: Duration = Duration::from_secs(10);
/// Прожив стільки — попередні падіння не рахуються.
const STABLE: Duration = Duration::from_secs(30);
/// Після стількох падінь поспіль UI не запрацює й далі.
const CRASHES_MAX: u32 = 5;
/// Скільки чекати на вбиті процеси перед виходом чи новим образом.
const REAP: Duration = Duration::from_secs(2);
/// Скільки чекати на потік сховища. Профіль у цю мить уже закрито.
const STOP: Duration = Duration::from_secs(5);
/// Кадрів UI за один оберт: далі — сигнали й сховище.
const FRAMES: usize = 64;

/// Чим закінчилась робота.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum End {
    Exit,
    /// Свіжий образ процесу: суворий режим чи стирання.
    Restart,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Screen {
    Setup,
    Lock,
    Session,
}

/// Завдання сховища, поки якого нового пароля не беруть.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Busy {
    Creating,
    Checking,
}

pub(crate) struct Daemon {
    signals: Signals,
    arena: Arena,
    keeper: Keeper,
    program: PathBuf,
    status: Status,
    free: u64,
    machine: Machine,
    ui: Option<Ui>,
    /// Убиті, але ще не зібрані.
    killed: Vec<Child>,
    /// Що показує чи мав би показувати UI.
    screen: Screen,
    session: Option<Welcome>,
    busy: Option<Busy>,
    /// Чи виконує сховище завдання відкритого UI. Друге не береться: зламаний UI засипав би чергу,
    /// і закриття бази чекало б у ній за всіма.
    asked: bool,
    wait_until: Option<Instant>,
    crashes: u32,
    respawn_at: Option<Instant>,
    exiting: bool,
    end: Option<End>,
}

impl Daemon {
    pub(crate) fn new(
        signals: Signals,
        arena: Arena,
        mut vault: Vault<LinuxHost>,
        program: PathBuf,
        status: Status,
    ) -> Result<Self, Fatal> {
        let exists = vault.exists().map_err(Fatal::Vault)?;
        let wait = vault.wait();
        let free = vault.host().dir().free_space().map_err(Fatal::Data)?;
        let (machine, actions) = Machine::new(exists);
        let mut daemon = Self {
            signals,
            arena,
            keeper: Keeper::start(vault)?,
            program,
            status,
            free,
            machine,
            ui: None,
            killed: Vec::new(),
            screen: Screen::Lock,
            session: None,
            busy: None,
            asked: false,
            wait_until: Instant::now().checked_add(wait),
            crashes: 0,
            respawn_at: None,
            exiting: false,
            end: None,
        };
        daemon.perform(actions)?;
        Ok(daemon)
    }

    /// Другим — вбиті, але ще не зібрані процеси: `Drop` для них чекає, тож викликач тримає їх,
    /// доки новий образ не замінить цей.
    pub(crate) fn run(mut self) -> Result<(End, Vec<Child>), Fatal> {
        loop {
            // Створення, яке обірвали, — не сховище: заголовок пишеться останнім.
            let idle = self.machine.is_settled() || self.busy == Some(Busy::Creating);
            if self.exiting && idle {
                self.end = Some(End::Exit);
            }
            if let Some(end) = self.end {
                return Ok(self.finish(end));
            }
            self.wait()?;
            while let Some(notice) = self.signals.read()? {
                match notice {
                    Notice::Exit => self.exit()?,
                }
            }
            while let Some(report) = self.keeper.next()? {
                self.report(report)?;
            }
            self.serve_ui()?;
            self.killed.retain_mut(|c| matches!(c.try_wait(), Ok(None)));
            self.keep_ui()?;
        }
    }

    fn finish(mut self, end: End) -> (End, Vec<Child>) {
        self.kill_ui();
        let creating = self.busy == Some(Busy::Creating);
        self.keeper
            .stop(if creating { Duration::ZERO } else { STOP });
        let deadline = Instant::now().checked_add(REAP);
        for child in &mut self.killed {
            let left = deadline.map_or(Duration::ZERO, |d| d.duration_since(Instant::now()));
            let pidfd = child.pidfd();
            let _ = poll(
                &mut [PollFd::from_borrowed_fd(pidfd, PollFlags::IN)],
                Some(&timespec(left)),
            );
            let _ = child.try_wait();
        }
        (end, self.killed)
    }

    /// Чекає, доки щось станеться чи настане найближчий строк.
    fn wait(&self) -> Result<(), Fatal> {
        let mut fds = vec![
            PollFd::from_borrowed_fd(self.signals.as_fd(), PollFlags::IN),
            PollFd::from_borrowed_fd(self.keeper.ready(), PollFlags::IN),
        ];
        let mut deadline = self.respawn_at.filter(|_| self.busy.is_none());
        if let Some(ui) = &self.ui {
            let mut flags = PollFlags::IN;
            if ui.has_queued() {
                flags |= PollFlags::OUT;
            }
            fds.push(PollFd::from_borrowed_fd(ui.socket(), flags));
            fds.push(PollFd::from_borrowed_fd(ui.exit(), PollFlags::IN));
            if !ui.greeted {
                deadline = ui.since.checked_add(GREETING);
            }
        }
        for child in &self.killed {
            fds.push(PollFd::from_borrowed_fd(child.pidfd(), PollFlags::IN));
        }
        let timeout = deadline.map(|d| timespec(d.duration_since(Instant::now())));
        match poll(&mut fds, timeout.as_ref()) {
            Ok(_) | Err(Errno::INTR) => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    fn step(&mut self, event: Event) -> Result<(), Fatal> {
        let actions = self.machine.on(event);
        self.perform(actions)
    }

    fn perform(&mut self, actions: Vec<Action>) -> Result<(), Fatal> {
        for action in actions {
            match action {
                Action::StartSetup => self.show(Screen::Setup)?,
                Action::StartLockScreen => self.show(Screen::Lock)?,
                Action::StartUi => self.show(Screen::Session)?,
                Action::KillUi => self.kill_ui(),
                Action::Open => self.keeper.send(Task::Open)?,
                Action::CloseStore => self.keeper.send(Task::Close)?,
                Action::DropStore => self.keeper.send(Task::Abandon)?,
                Action::EraseAll => self.keeper.send(Task::EraseAll)?,
                Action::Restart => self.end = Some(End::Restart),
                // Плагінів, дзвінків і мережі ще немає, тож і в онлайн-режимі ядро не тримає
                // нічого (фаза 2).
                Action::StopPlugins
                | Action::StopCalls
                | Action::StopNetwork
                | Action::RunServer
                | Action::WipeOnline => {}
            }
        }
        Ok(())
    }

    fn report(&mut self, report: Report) -> Result<(), Fatal> {
        match report {
            Report::Progress { done, total } => self.tell(&ToUi::Progress { done, total }),
            Report::CheckFailed { why, wait } => {
                self.busy = None;
                self.wait_until = Instant::now().checked_add(wait);
                let erase = matches!(why, VaultError::WrongPassword { erase: true });
                self.step(Event::CheckFailed { erase })?;
                self.refuse(refusal(why))
            }
            Report::CheckPassed(found) => self.step(Event::CheckPassed(found)),
            Report::Opened(welcome) => {
                self.busy = None;
                self.wait_until = None;
                let settings = welcome.settings;
                self.session = Some(welcome);
                self.step(Event::Opened(settings))
            }
            Report::OpenFailed(why) => {
                self.busy = None;
                self.step(Event::OpenFailed)?;
                self.refuse(refusal(why))
            }
            Report::Gone { erase_failed } => {
                self.busy = None;
                self.step(Event::Gone { erase_failed })
            }
            Report::Settings(None) => {
                self.asked = false;
                Ok(())
            }
            Report::Settings(Some(settings)) => {
                self.asked = false;
                if let Some(session) = &mut self.session {
                    session.settings = settings;
                }
                self.step(Event::Settings(settings))
            }
            Report::Closed => {
                self.session = None;
                self.step(Event::Closed)
            }
            Report::StillOpen => self.step(Event::StillOpen),
            Report::Erased(true) => self.step(Event::Erased),
            Report::Erased(false) => self.step(Event::EraseFailed),
            #[cfg(feature = "dev")]
            Report::Note(text) => {
                self.asked = false;
                self.tell(&ToUi::Note(text))
            }
        }
    }

    /// Вийти, щойно профіль буде закрито.
    fn exit(&mut self) -> Result<(), Fatal> {
        self.exiting = true;
        self.step(Event::Lock(LockTrigger::User))
    }

    fn show(&mut self, screen: Screen) -> Result<(), Fatal> {
        self.screen = screen;
        self.respawn_at = None;
        self.kill_ui();
        if self.exiting {
            return Ok(());
        }
        match Ui::start(&self.program, &self.arena) {
            Ok(ui) => {
                self.ui = Some(ui);
                Ok(())
            }
            Err(Lost) => self.ui_lost(),
        }
    }

    fn kill_ui(&mut self) {
        if let Some(ui) = self.ui.take() {
            self.killed.push(ui.kill());
        }
    }

    /// UI зник не за нашою волею: відкритий профіль — заблокувати, а екран — показати знову.
    fn ui_lost(&mut self) -> Result<(), Fatal> {
        if self
            .ui
            .as_ref()
            .is_some_and(|ui| ui.since.elapsed() > STABLE)
        {
            self.crashes = 0;
        }
        self.kill_ui();
        self.step(Event::Lock(LockTrigger::UiLost))?;
        // Після відкритого профілю екран блокування запустить машина, коли база закриється.
        if self.screen != Screen::Session && self.ui.is_none() {
            self.crashes = self.crashes.saturating_add(1);
            if self.crashes > CRASHES_MAX {
                return Err(Fatal::Ui);
            }
            let pause = Duration::from_secs(u64::from(self.crashes.saturating_sub(1)));
            self.respawn_at = Instant::now().checked_add(pause);
        }
        Ok(())
    }

    fn keep_ui(&mut self) -> Result<(), Fatal> {
        let silent = |ui: &Ui| !ui.greeted && ui.since.elapsed() >= GREETING;
        if self.ui.as_ref().is_some_and(silent) {
            self.ui_lost()?;
        }
        // Поки йде перевірка, новий екран не потрібен: відповідь однаково запустить свій.
        let due = self.respawn_at.is_some_and(|at| at <= Instant::now());
        if due && self.busy.is_none() && self.end.is_none() {
            self.show(self.screen)?;
        }
        Ok(())
    }

    fn serve_ui(&mut self) -> Result<(), Fatal> {
        for _ in 0..FRAMES {
            let Some(ui) = &mut self.ui else {
                return Ok(());
            };
            match ui.next() {
                Ok(Some((kind, body))) => self.message(kind, &body)?,
                Ok(None) => break,
                Err(Lost) => return self.ui_lost(),
            }
        }
        let gone = |ui: &mut Ui| ui.flush().is_err() || ui.exited();
        if self.ui.as_mut().is_some_and(gone) {
            self.ui_lost()?;
        }
        Ok(())
    }

    fn message(&mut self, kind: u16, body: &Body) -> Result<(), Fatal> {
        let greeted = self.ui.as_ref().is_some_and(|ui| ui.greeted);
        let message = ToCore::decode(kind, body.as_ref());
        // Запізніле — друге натискання, вікно, яке вже не те — не помилка, а просто пізно.
        let free = self.busy.is_none();
        match message {
            Ok(ToCore::Hello { build }) if !greeted => {
                if build != BUILD {
                    return Err(Fatal::UiBuild);
                }
                self.greet()
            }
            Err(_) | Ok(ToCore::Hello { .. }) => self.ui_lost(),
            Ok(_) if !greeted => self.ui_lost(),
            Ok(ToCore::Create { gib, password }) if self.screen == Screen::Setup && free => {
                if !self.sizes().contains(&gib) {
                    return self.ui_lost();
                }
                match NewPassword::new(&self.arena, password, PepperKind::None) {
                    Ok(password) => {
                        self.busy = Some(Busy::Creating);
                        self.step(Event::Password)?;
                        self.keeper.send(Task::Create { password, gib })
                    }
                    Err(e) => self.refuse(refusal(e.into())),
                }
            }
            Ok(ToCore::Unlock { password }) if self.screen == Screen::Lock && free => {
                match Password::new(&self.arena, password) {
                    Ok(password) => {
                        self.busy = Some(Busy::Checking);
                        self.step(Event::Password)?;
                        self.keeper.send(Task::Check(password))
                    }
                    Err(e) => self.refuse(refusal(e.into())),
                }
            }
            Ok(ToCore::Lock) => self.step(Event::Lock(LockTrigger::User)),
            Ok(ToCore::Bye) => self.exit(),
            Ok(ToCore::SetLock {
                strict,
                panic_erases,
            }) if self.screen == Screen::Session && !self.asked => {
                self.asked = true;
                let mode = if strict {
                    LockMode::Strict
                } else {
                    LockMode::Online
                };
                self.keeper
                    .send(Task::SetLock(LockSettings { mode, panic_erases }))
            }
            #[cfg(feature = "dev")]
            Ok(ToCore::PutNote(text)) if self.screen == Screen::Session && !self.asked => {
                self.asked = true;
                self.keeper.send(Task::PutNote(text.to_owned()))
            }
            Ok(_) => Ok(()),
        }
    }

    /// Каже новому процесу, який він екран.
    fn greet(&mut self) -> Result<(), Fatal> {
        if let Some(ui) = &mut self.ui {
            ui.greeted = true;
        }
        let first = match (self.screen, &self.session) {
            (Screen::Setup, _) => ToUi::Setup {
                min_chars: u32::try_from(MIN_CHARS_WITHOUT_PEPPER).unwrap_or(u32::MAX),
                suggested: suggested_gib(self.free, min_gib()).unwrap_or(0),
                sizes: self.sizes(),
            },
            (Screen::Session, Some(session)) => ToUi::Session {
                failed_before: session.failed_before,
                erase_after_lost: session.erase_after_lost,
                strict: session.settings.mode == LockMode::Strict,
                panic_erases: session.settings.panic_erases,
                status: self.status,
            },
            _ => ToUi::Locked {
                wait_ms: self.wait_ms(),
            },
        };
        self.tell(&first)?;
        if self.screen == Screen::Session {
            self.keeper.send(Task::FailuresSeen)?;
            #[cfg(feature = "dev")]
            if let Some(note) = self.session.as_mut().map(|s| std::mem::take(&mut s.note)) {
                self.tell(&ToUi::Note(note))?;
            }
        }
        Ok(())
    }

    fn refuse(&mut self, why: Refusal) -> Result<(), Fatal> {
        let wait_ms = self.wait_ms();
        self.tell(&ToUi::Refused { why, wait_ms })
    }

    /// Каже UI, якщо він є: відповідь, що запізнилась до нового екрана, нікому не потрібна.
    fn tell(&mut self, message: &ToUi) -> Result<(), Fatal> {
        let failed = |ui: &mut Ui| ui.greeted && ui.send(message).is_err();
        if self.ui.as_mut().is_some_and(failed) {
            self.ui_lost()?;
        }
        Ok(())
    }

    fn sizes(&self) -> Vec<u32> {
        offered_gib(self.free, min_gib()).collect()
    }

    fn wait_ms(&self) -> u32 {
        let left = self
            .wait_until
            .map_or(Duration::ZERO, |at| at.duration_since(Instant::now()));
        u32::try_from(left.as_millis()).unwrap_or(u32::MAX)
    }
}

/// Найменший контейнер на ПК (рішення власника 15/12/2026).
fn min_gib() -> u32 {
    #[cfg(feature = "dev")]
    if std::env::var_os(crate::process::dev::FAST).is_some() {
        return 1;
    }
    2
}

fn timespec(d: Duration) -> Timespec {
    Timespec {
        tv_sec: i64::try_from(d.as_secs()).unwrap_or(i64::MAX),
        tv_nsec: d.subsec_nanos().into(),
    }
}
