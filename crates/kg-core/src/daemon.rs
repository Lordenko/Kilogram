//! Головний потік ядра: події → [`Machine`] → дії.
//!
//! Ніщо тут не чекає довго: Argon2id і база — у [`Keeper`], а вбитий UI збирається тоді, коли
//! справді завершився. Тому тригер блокування одразу вбиває UI й стає в чергу до сховища; ключі
//! стирає закриття бази. Не закрилась за [`CLOSE`] — ядро береться за свіжий образ.

use std::os::fd::AsFd;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use kg_ipc::{BUILD, LockPrefs, Refusal, Status, ToCore, ToUi};
use kg_platform::{LockTrigger, PepperKind};
use kg_platform_linux::{Child, DataDir, Notice, Signals};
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
use crate::watch::Watch;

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
/// Скільки чекати на закриття бази. Довше — диск завис, а ключі живі.
const CLOSE: Duration = Duration::from_secs(10);
/// Скільки чекати на створення сховища, коли вікно вже закрили.
const ABANDON: Duration = Duration::from_secs(5);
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
    watch: Watch,
    arena: Arena,
    keeper: Keeper,
    program: PathBuf,
    /// Попередження, які показує UI. Частина їх міняється: [`Self::status`].
    told: Status,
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
    /// Останні налаштування блокування, яких сховище ще не взяло.
    wanted: Option<LockSettings>,
    /// Чи ще не показано власникові невдалі спроби.
    unseen: bool,
    /// Налаштування, що діють, поки профіль відкрито: не слабші за записані й за ті, що саме
    /// пишуться. Тригер може прийти раніше за диск.
    in_force: Option<LockSettings>,
    /// Коли заблокувати відкритий профіль, якщо UI мовчатиме.
    idle_at: Option<Instant>,
    wait_until: Option<Instant>,
    crashes: u32,
    respawn_at: Option<Instant>,
    /// Строк закриття бази.
    close_by: Option<Instant>,
    /// Потік сховища завис: на нього не чекати.
    stuck: bool,
    /// Вийти, щойно нічого не лишиться відкритим; не пізніше за цей строк, якщо сховище лише
    /// створюється.
    exit_by: Option<Instant>,
    /// Чому виходимо, якщо не з волі користувача.
    fatal: Option<Fatal>,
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
        // Заголовок, що не читається, — це сховище, але пошкоджене: скаже про це екран
        // блокування, а не рядок у stderr, якого ніхто не побачить.
        let exists = vault.exists().unwrap_or(true);
        let wait = vault.wait();
        let mut free = vault.host().dir().free_space().map_err(Fatal::Data)?;
        if !exists {
            free = free.saturating_add(unfinished(vault.host().dir()));
        }
        let (machine, actions) = Machine::new(exists);
        let mut daemon = Self {
            signals,
            watch: Watch::start()?,
            arena,
            keeper: Keeper::start(vault)?,
            program,
            told: status,
            free,
            machine,
            ui: None,
            killed: Vec::new(),
            screen: Screen::Lock,
            session: None,
            busy: None,
            asked: false,
            wanted: None,
            unseen: false,
            in_force: None,
            idle_at: None,
            wait_until: after(wait),
            crashes: 0,
            respawn_at: None,
            close_by: None,
            stuck: false,
            exit_by: None,
            fatal: None,
            end: None,
        };
        daemon.perform(actions)?;
        Ok(daemon)
    }

    /// Другим — вбиті, але ще не зібрані процеси: `Drop` для них чекає, тож викликач тримає їх,
    /// доки новий образ не замінить цей.
    pub(crate) fn run(mut self) -> Result<(End, Vec<Child>), Fatal> {
        let (end, broken) = loop {
            if let Some(end) = self.finished() {
                break (end, None);
            }
            // Помилка тут — у самому циклі: закрити профіль як слід уже нікому, тож потік сховища
            // відпускає його сам, а `finish` на це чекає.
            if let Err(e) = self.turn() {
                break (End::Exit, Some(e));
            }
        };
        let fatal = self.fatal.take().or(broken);
        let ended = self.finish(end);
        fatal.map_or(Ok(ended), Err)
    }

    fn finished(&self) -> Option<End> {
        if self.exit_by.is_none() {
            return self.end;
        }
        // Створення, яке обірвали, — не сховище: заголовок пишеться останнім.
        let abandoned = self.busy == Some(Busy::Creating) && past(self.exit_by);
        (self.end.is_some() || self.machine.is_settled() || abandoned).then_some(End::Exit)
    }

    fn turn(&mut self) -> Result<(), Fatal> {
        self.wait()?;
        while let Some(notice) = self.signals.read()? {
            match notice {
                Notice::Exit => self.exit()?,
                Notice::Panic => self.step(Event::Lock(LockTrigger::Panic))?,
            }
        }
        // Не «доки є»: композитор, що сипле подіями, не мусить тримати решту циклу.
        for _ in 0..FRAMES {
            let Some(trigger) = self.watch.next()? else {
                break;
            };
            self.step(Event::Lock(trigger))?;
        }
        if past(self.idle_at) {
            self.step(Event::Lock(LockTrigger::Idle))?;
        }
        while let Some(report) = self.keeper.next()? {
            self.report(report)?;
        }
        if past(self.close_by) {
            self.close_by = None;
            self.step(Event::Stuck)?;
            self.stuck = self.machine.is_settled();
        }
        self.serve_ui()?;
        // Не `is_settled`: перед перезапуском ключі ще можуть бути живі, і гальмо сну закриє
        // вже `execve`.
        if self.machine.awaits_password() {
            self.watch.settled();
        }
        self.tell_status()?;
        self.killed.retain_mut(|c| matches!(c.try_wait(), Ok(None)));
        self.keep_ui()
    }

    fn finish(mut self, end: End) -> (End, Vec<Child>) {
        self.kill_ui();
        let hopeless = self.stuck || self.busy == Some(Busy::Creating);
        self.keeper
            .stop(if hopeless { Duration::ZERO } else { STOP });
        let deadline = after(REAP);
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
        let watched = self.watch.fds();
        fds.extend(watched.map(|fd| PollFd::from_borrowed_fd(fd, PollFlags::IN)));
        let respawn = self.respawn_at.filter(|_| self.may_show());
        let abandon = self.exit_by.filter(|_| self.busy == Some(Busy::Creating));
        let mut greeting = None;
        if let Some(ui) = &self.ui {
            let mut flags = PollFlags::IN;
            if ui.has_queued() {
                flags |= PollFlags::OUT;
            }
            fds.push(PollFd::from_borrowed_fd(ui.socket(), flags));
            fds.push(PollFd::from_borrowed_fd(ui.exit(), PollFlags::IN));
            if !ui.greeted {
                greeting = ui.since.checked_add(GREETING);
            }
        }
        for child in &self.killed {
            fds.push(PollFd::from_borrowed_fd(child.pidfd(), PollFlags::IN));
        }
        let deadlines = [
            respawn,
            abandon,
            greeting,
            self.close_by,
            self.idle_at,
            self.watch.deadline(),
        ];
        let nearest = deadlines.into_iter().flatten().min();
        let timeout = nearest.map(|d| timespec(d.duration_since(Instant::now())));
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
                Action::CloseStore => {
                    self.enforce(None);
                    // Перемкнули й одразу заблокували: вибір мусить пережити блокування.
                    if let Some(wanted) = self.wanted.take() {
                        self.keeper.send(Task::SetLock(wanted))?;
                    }
                    self.close_by = after(CLOSE);
                    self.keeper.send(Task::Close)?;
                }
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
                self.wait_until = after(wait);
                let erase = matches!(why, VaultError::WrongPassword { erase: true });
                self.step(Event::CheckFailed { erase })?;
                self.refuse(refusal(why))
            }
            Report::CheckPassed(found) => self.step(Event::CheckPassed(found)),
            Report::Opened(welcome) => {
                self.busy = None;
                self.wait_until = None;
                self.crashes = 0;
                self.unseen = true;
                let settings = welcome.settings;
                self.session = Some(welcome);
                self.enforce(Some(settings));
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
            Report::Stale => {
                self.busy = None;
                self.end = Some(End::Restart);
                Ok(())
            }
            Report::Settings(saved) => {
                self.asked = false;
                let Some(session) = &mut self.session else {
                    return Ok(());
                };
                session.settings = saved.unwrap_or(session.settings);
                let settings = session.settings;
                self.save_wanted()?;
                if self.asked {
                    return Ok(());
                }
                // Профіль міг уже й закриватись.
                self.enforce(self.in_force.map(|_| settings));
                self.step(Event::Settings(settings))?;
                self.tell(&ToUi::LockSettings(prefs(settings)))
            }
            Report::Closed => {
                self.session = None;
                self.close_by = None;
                // Секретів у закритого ядра немає. Є — хтось забув їх відпустити, і стерти їх
                // може лише новий образ.
                let forgotten = self.arena.in_use() != 0;
                self.step(Event::Closed)?;
                if forgotten && self.machine.awaits_password() {
                    self.end = Some(End::Restart);
                }
                Ok(())
            }
            Report::StillOpen => {
                self.close_by = None;
                self.step(Event::StillOpen)
            }
            Report::Erased(true) => self.step(Event::Erased),
            Report::Erased(false) => self.step(Event::EraseFailed),
            #[cfg(feature = "dev")]
            Report::Note(text) => {
                self.asked = false;
                self.save_wanted()?;
                self.tell(&ToUi::Note(text))
            }
        }
    }

    /// Вийти, щойно профіль буде закрито.
    fn exit(&mut self) -> Result<(), Fatal> {
        self.exit_by = self.exit_by.or_else(|| after(ABANDON));
        self.step(Event::Lock(LockTrigger::User))
    }

    /// Далі працювати не можна. Але профіль спершу закривається, а почате стирання — доробляється:
    /// вихід посеред примусу лишив би основний профіль на диску.
    fn fail(&mut self, why: Fatal) -> Result<(), Fatal> {
        self.fatal = self.fatal.or(Some(why));
        self.kill_ui();
        self.exit()
    }

    /// Чи можна показати новий екран. Поки профіль закривається, свіжий процес не потрібен, а
    /// пароль, який він прийняв би, лишився б без відповіді.
    const fn may_show(&self) -> bool {
        self.busy.is_none() && self.machine.awaits_password()
    }

    /// Що діє відтепер; відлік бездіяльності — спочатку.
    fn enforce(&mut self, settings: Option<LockSettings>) {
        self.in_force = settings;
        self.idle_at = settings.and_then(idle);
    }

    /// Віддає сховищу налаштування, якщо воно вільне від завдань UI.
    fn save_wanted(&mut self) -> Result<(), Fatal> {
        if self.asked {
            return Ok(());
        }
        let Some(wanted) = self.wanted.take() else {
            return Ok(());
        };
        self.asked = true;
        self.keeper.send(Task::SetLock(wanted))
    }

    fn show(&mut self, screen: Screen) -> Result<(), Fatal> {
        self.screen = screen;
        self.respawn_at = None;
        self.kill_ui();
        if self.exit_by.is_some() || self.end.is_some() {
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
            if ui.since.elapsed() > STABLE {
                self.crashes = 0;
            }
            self.killed.push(ui.kill());
        }
    }

    /// UI зник не за нашою волею: відкритий профіль — заблокувати, а екран — показати знову.
    fn ui_lost(&mut self) -> Result<(), Fatal> {
        self.kill_ui();
        self.step(Event::Lock(LockTrigger::UiLost))?;
        // Після відкритого профілю екран блокування запустить машина, коли база закриється.
        if self.screen != Screen::Session && self.ui.is_none() {
            self.crashes = self.crashes.saturating_add(1);
            if self.crashes > CRASHES_MAX {
                return self.fail(Fatal::Ui);
            }
            let pause = Duration::from_secs(u64::from(self.crashes.saturating_sub(1)));
            self.respawn_at = after(pause);
        }
        Ok(())
    }

    fn keep_ui(&mut self) -> Result<(), Fatal> {
        let silent = |ui: &Ui| !ui.greeted && ui.since.elapsed() >= GREETING;
        if self.ui.as_ref().is_some_and(silent) {
            self.ui_lost()?;
        }
        if past(self.respawn_at) && self.may_show() {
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
        let free = self.may_show();
        match message {
            Ok(ToCore::Hello { build }) if !greeted => {
                if build != BUILD {
                    return self.fail(Fatal::UiBuild);
                }
                self.greet()
            }
            Err(_) | Ok(ToCore::Hello { .. }) => self.ui_lost(),
            Ok(_) if !greeted => self.ui_lost(),
            // Відповідь однакова для будь-якого пароля, бо перевірки не було.
            Ok(ToCore::Create { .. } | ToCore::Unlock { .. })
                if free && self.watch.falling_asleep() =>
            {
                self.refuse(Refusal::Failed)
            }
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
            Ok(ToCore::SetLock(prefs)) if self.screen == Screen::Session => {
                let Some(wanted) = settings(prefs) else {
                    return self.ui_lost();
                };
                if let Some(now) = self.in_force.map(|now| now.stricter(wanted)) {
                    self.enforce(Some(now));
                    self.step(Event::Settings(now))?;
                }
                self.wanted = Some(wanted);
                self.save_wanted()
            }
            // Раз на вхід: зламаний UI не мусить засипати цим чергу сховища.
            Ok(ToCore::Seen) if self.screen == Screen::Session && self.unseen => {
                self.unseen = false;
                self.keeper.send(Task::FailuresSeen)
            }
            // Профіль може вже закриватись: тоді ні відкладати, ні блокувати нічого.
            Ok(ToCore::Active) => {
                self.enforce(self.in_force);
                Ok(())
            }
            Ok(ToCore::Blurred) if self.in_force.is_some_and(|now| now.on_blur) => {
                self.step(Event::Lock(LockTrigger::Backgrounded))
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
        self.told = self.status();
        let first = match (self.screen, &self.session) {
            (Screen::Setup, _) => ToUi::Setup {
                min_chars: u32::try_from(MIN_CHARS_WITHOUT_PEPPER).unwrap_or(u32::MAX),
                suggested: suggested_gib(self.free, min_gib()).unwrap_or(0),
                sizes: self.sizes(),
            },
            (Screen::Session, Some(session)) => ToUi::Session {
                failed_before: session.failed_before,
                erase_after_lost: session.erase_after_lost,
                lock: prefs(session.settings),
                status: self.told,
            },
            _ => ToUi::Locked {
                wait_ms: self.wait_ms(),
            },
        };
        self.tell(&first)?;
        #[cfg(feature = "dev")]
        if self.screen == Screen::Session
            && let Some(note) = self.session.as_mut().map(|s| std::mem::take(&mut s.note))
        {
            self.tell(&ToUi::Note(note))?;
        }
        Ok(())
    }

    /// Що з попереджень правда зараз.
    fn status(&self) -> Status {
        Status {
            lock_unseen: !self.watch.sees_lock(),
            sleep_unheld: !self.watch.holds_sleep(),
            ..self.told
        }
    }

    /// Стеження за ОС з'являється й зникає, поки профіль відкрито: попередження мусить іти слідом.
    fn tell_status(&mut self) -> Result<(), Fatal> {
        let status = self.status();
        if status == self.told || self.screen != Screen::Session {
            return Ok(());
        }
        self.told = status;
        self.tell(&ToUi::Status(status))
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

/// Скільки місця віддасть недороблений контейнер: створення його прибере. Сам він тут не
/// видаляється: без заголовка він мертвий, але заголовок ще могли б повернути з копії.
fn unfinished(dir: &DataDir) -> u64 {
    use std::os::unix::fs::MetadataExt;
    let file = dir.open_container().ok().flatten();
    let blocks = file
        .and_then(|f| f.metadata().ok())
        .map_or(0, |m| m.blocks());
    blocks.saturating_mul(512)
}

fn prefs(settings: LockSettings) -> LockPrefs {
    LockPrefs {
        strict: settings.mode == LockMode::Strict,
        panic_erases: settings.panic_erases,
        on_blur: settings.on_blur,
        idle_minutes: settings.idle_minutes,
    }
}

/// `None` — такого часу застосунок не пропонує.
fn settings(prefs: LockPrefs) -> Option<LockSettings> {
    let mode = if prefs.strict {
        LockMode::Strict
    } else {
        LockMode::Online
    };
    let fits = LockSettings::IDLE.contains(&prefs.idle_minutes);
    fits.then_some(LockSettings {
        mode,
        panic_erases: prefs.panic_erases,
        on_blur: prefs.on_blur,
        idle_minutes: prefs.idle_minutes,
    })
}

/// Коли профіль заблокується, якщо відтепер нічого не робити. Сну цей годинник не рахує: про сон
/// каже [`Watch`].
fn idle(settings: LockSettings) -> Option<Instant> {
    let minutes = u64::from(settings.idle_minutes);
    #[cfg(feature = "dev")]
    if std::env::var_os(crate::process::dev::HASTE).is_some() {
        return after(Duration::from_secs(minutes));
    }
    after(Duration::from_secs(minutes * 60))
}

fn after(pause: Duration) -> Option<Instant> {
    Instant::now().checked_add(pause)
}

fn past(at: Option<Instant>) -> bool {
    at.is_some_and(|at| at <= Instant::now())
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
