//! Головний потік ядра: події → [`Machine`] → дії.
//!
//! Ніщо тут не чекає довго: Argon2id і база — у [`Keeper`], а вбитий UI збирається тоді, коли
//! справді завершився. Тому тригер блокування одразу вбиває UI й стає в чергу до сховища; ключі
//! стирає закриття бази. Не закрилась за [`CLOSE`] — ядро береться за свіжий образ. Так само з
//! потоком мережі: не забув постійного ключа за [`QUIET`] — свіжий образ.

use std::collections::VecDeque;
use std::os::fd::AsFd;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use kg_ipc::{
    BUILD, CacheLimit, CallAsk, CallNews, ChatRefusal, ChatView, DESIGN_MAX, DutyNews, FileAsk,
    FileNews, FileTrouble, Link, LinkInfo, LinkStep, LockPrefs, LoginRefusal, LoginStep, LookAsk,
    LookNews, PlayAsk, Refusal, Status, ThemeChoice, ToCore, ToUi,
};
use kg_platform::{LockTrigger, PepperKind};
use kg_platform_linux::{Child, DataDir, Notice, Signals};
use kg_secmem::Arena;
use kg_store::chats::{Change, Room};
use kg_vault::{
    Action, Event, Leftover, LinuxHost, LockMode, LockSettings, MIN_CHARS_WITHOUT_PEPPER, Machine,
    NewPassword, Password, SecretKeys, ServerActions, Vault, VaultError, offered_gib,
    suggested_gib,
};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;

use crate::call::Talk;
use crate::chats::{Answer, Ask};
use crate::designs::Designs;
use crate::dialog::{Choice, Dialog, Want};
use crate::files::{DIALOG_REST, Do, Files, Wish, trouble};
use crate::keeper::{Keeper, Report, Saved, Task, Welcome, Whom, refusal};
use crate::net::{Account, Batch, FAREWELL, Follow, Input, Line, Net, News, Order, Told, Work};
use crate::outside::{Errand, Outcome, Outside};
use crate::player::{Act, Player};
use crate::process::Fatal;
use crate::scheme::Scheme;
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
/// Скільки чекати, доки потік мережі забуде ключі. Сервера він при цьому не чекає.
const QUIET: Duration = Duration::from_secs(5);
/// Скільки чекати на потік мережі перед виходом.
const PART: Duration = Duration::from_secs(1);
/// Відповідей на введене під час входу, яких UI може чекати разом: поки сервер думає, лишається
/// «назад».
const TYPED_MAX: u8 = 2;
/// Дій у чатах, що чекають на сховище. Людина стільки не встигне.
const ASKS_MAX: usize = 16;
/// Змін від сервера в одному записі.
const CHANGES_MAX: usize = 500;
/// Як часто казати серверу «набирає» і «в мережі»: перше гасне за 6 секунд, друге — за 5 хвилин.
const TYPING: Duration = Duration::from_secs(5);
const PRESENT: Duration = Duration::from_secs(200);
/// Скільки діалог файлів може тримати вікно не перед очима, хоч блокування за втратою фокуса й
/// увімкнено: його показали ми самі.
const CHOOSING: Duration = Duration::from_secs(120);
/// І скільки вікно має, щоб повернути фокус, коли діалог закрито.
const RETURN: Duration = Duration::from_secs(5);
/// Кадрів UI за один оберт: далі — сигнали й сховище.
const FRAMES: usize = 64;

/// Доручення потоку файлів від дизайну: номери з верхньої половини, у [`Files`] — з нижньої.
const DESIGN_JOBS: u32 = 1 << 31;

/// На чому вибір файла дизайну.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pick {
    Dialog,
    /// Номер доручення.
    Reading(u32),
}

/// Чим закінчилась робота.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum End {
    Exit,
    /// Свіжий образ процесу: суворий режим чи стирання, яке щось лишило.
    Restart(Option<Leftover>),
}

impl End {
    /// Те саме, коли вікна немає. Новий образ тоді нікому не потрібен: він лише показав би екран
    /// блокування. Але про невдале стирання мовчати не можна: людина вважала б, що даних уже
    /// немає.
    const fn unattended(self) -> Self {
        match self {
            Self::Restart(Some(_)) => self,
            Self::Restart(None) | Self::Exit => Self::Exit,
        }
    }
}

/// З чим ядро починає.
pub(crate) struct Start {
    pub(crate) signals: Signals,
    pub(crate) arena: Arena,
    /// Арена потоку мережі: своя, щоб після блокування було видно, що сховище не лишило нічого.
    pub(crate) keys: Arena,
    pub(crate) vault: Vault<LinuxHost>,
    pub(crate) program: PathBuf,
    /// Рушій дзвінків.
    pub(crate) engine: PathBuf,
    pub(crate) status: Status,
    /// Що лишило стирання перед цим образом.
    pub(crate) left: Option<Leftover>,
}

/// Акаунт очима UI. Після блокування не лишається.
#[derive(Default)]
enum Stage {
    #[default]
    Unknown,
    Login(LoginStep),
    /// Ім'я власника.
    Account(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Screen {
    Setup,
    Lock,
    Session,
}

/// Прохання про забрані файли, яке ще не віддано сховищу.
#[derive(Default)]
struct Caching {
    limit: Option<CacheLimit>,
    clear: bool,
}

/// Чати очима головного потоку: лише те, що ще не віддано сховищу. Після блокування — порожньо.
#[derive(Default)]
struct Desk {
    /// Синхронізація, якій призначені роботи.
    epoch: Option<u32>,
    /// Чого хоче UI, у порядку прохань.
    asks: VecDeque<Ask>,
    /// Яке вікно якого списку показано і чи воно застаріло.
    window: Option<(ChatView, u32, u16)>,
    stale: bool,
    /// Зміни, які сховище ще не взяло. У його черзі — не більше однієї: блокування не мусить
    /// чекати за всіма, а незаписане сервер назве знову.
    batches: VecDeque<Batch>,
    applying: bool,
    /// Яку розмову показано: набирають і вибирають файл — саме для неї.
    room: Option<Room>,
    typing: Option<Instant>,
    present: Option<Instant>,
    /// Вікно не перед очима: сервер не мусить думати інакше.
    blurred: bool,
}

impl Desk {
    /// Розмова цього чату, яку показано; інша — увесь чат.
    fn shown(&self, chat: i64) -> Room {
        let room = self.room.filter(|room| room.chat == chat);
        room.unwrap_or_else(|| chat.into())
    }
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
    keys: Arena,
    keeper: Keeper,
    net: Net,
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
    /// Так само — чи можна дзвонити напряму; поряд — що записано.
    wanted_direct: Option<bool>,
    wanted_cache: Option<Caching>,
    direct: bool,
    /// І яка тема.
    wanted_theme: Option<ThemeChoice>,
    theme: ThemeChoice,
    designs: Designs,
    /// Раніше за цей час дизайну не вибирають: щойно на екрані був інший діалог.
    dialog_rest: Option<Instant>,
    /// Файл дизайну, який людина вибирає, і номер доручення прочитати його.
    design_pick: Option<Pick>,
    design_job: u32,
    /// Процес, що стежить за темою системи, і чого вона просить.
    scheme: Option<Scheme>,
    system_dark: bool,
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
    link: Link,
    stage: Stage,
    /// Скільки введених кроків входу ще без відповіді.
    typed: u8,
    /// Простір акаунта в базі.
    space: Option<u32>,
    desk: Desk,
    /// Файли в дорозі.
    files: Files,
    /// Файли людини: окремий потік, бо диск може й не відповісти.
    outside: Outside,
    /// Діалог вибору файла на екрані.
    dialog: Option<Dialog>,
    /// Сайт, який саме відкриває портал. На відміну від вибору файла, блокування при втраті
    /// фокуса він не відкладає: людина пішла в браузер.
    opener: Option<(Dialog, LinkInfo)>,
    /// Дзвінок. Блокування онлайн його не обриває.
    talk: Talk,
    /// Голосові, запис і відеостікери.
    player: Player,
    /// Коли заблокувати, якщо вікно, від якого фокус забрав діалог, його не поверне.
    blur_by: Option<Instant>,
    /// Серверні дії останнього відкриття.
    server: ServerActions,
    /// Скількох [`News::Quiet`] чекаємо: доти новини — ще від попереднього стану.
    silences: u32,
    /// До якого часу триває прощання з сервером.
    parting_by: Option<Instant>,
    /// Строк, за який потік мережі мусить забути ключі.
    quiet_by: Option<Instant>,
    /// Потік мережі завис із ключами.
    hung: bool,
    /// Чи тримає заблоковане ядро зв'язок.
    held: bool,
    /// Чи блокуємось онлайн, тобто чи буде кому слухати листи секретних чатів.
    listens: bool,
    /// Вікно закрито, ядро лишилось у фоні (`ARCHITECTURE.md` §1.8).
    away: bool,
    /// Заголовок не прочитати ніколи (`AUDIT.md` D43).
    dead: bool,
    left: Option<Leftover>,
    /// Вийти, щойно нічого не лишиться відкритим; не пізніше за цей строк, якщо сховище лише
    /// створюється.
    exit_by: Option<Instant>,
    /// Чому виходимо, якщо не з волі користувача.
    fatal: Option<Fatal>,
    end: Option<End>,
}

impl Daemon {
    pub(crate) fn new(start: Start) -> Result<Self, Fatal> {
        let Start {
            signals,
            arena,
            keys,
            mut vault,
            program,
            engine,
            status,
            left,
        } = start;
        // Заголовок, що не читається, — це сховище, але пошкоджене: скаже про це екран
        // блокування, а не рядок у stderr, якого ніхто не побачить.
        let exists = vault.exists().unwrap_or(true);
        let dead = vault.is_dead();
        let wait = vault.wait();
        let mut free = vault.host().dir().free_space().map_err(Fatal::Data)?;
        if !exists {
            free = free.saturating_add(unfinished(vault.host().dir()));
        }
        let (machine, actions) = Machine::new(exists);
        let mut daemon = Self {
            signals,
            watch: Watch::start()?,
            keeper: Keeper::start(vault, arena.clone(), keys.clone())?,
            net: Net::start(keys.clone())?,
            outside: Outside::start()?,
            arena,
            keys,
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
            wanted_direct: None,
            wanted_cache: None,
            direct: false,
            wanted_theme: None,
            theme: ThemeChoice::default(),
            designs: Designs::default(),
            dialog_rest: None,
            design_pick: None,
            design_job: DESIGN_JOBS,
            // Не запустився — діє світла.
            scheme: Scheme::start().ok(),
            system_dark: false,
            unseen: false,
            in_force: None,
            idle_at: None,
            wait_until: after(wait),
            crashes: 0,
            respawn_at: None,
            close_by: None,
            stuck: false,
            link: Link::Off,
            stage: Stage::Unknown,
            typed: 0,
            space: None,
            desk: Desk::default(),
            files: Files::default(),
            dialog: None,
            opener: None,
            talk: Talk::new(engine),
            player: Player::new(),
            blur_by: None,
            server: ServerActions::NONE,
            silences: 0,
            parting_by: None,
            quiet_by: None,
            hung: false,
            held: false,
            listens: false,
            away: false,
            dead,
            left,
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
        // Потік мережі ось-ось скаже, що забув ключі й чи прощається з сервером. Не довше за
        // `quiet_by`.
        if self.silences > 0 && !self.hung {
            return None;
        }
        if self.exit_by.is_none() {
            let away = self.away;
            return self
                .end
                .map(|end| if away { end.unattended() } else { end });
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
                Notice::Show => self.come_back()?,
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
        if past(self.blur_by) {
            self.blur_by = None;
            self.step(Event::Lock(LockTrigger::Backgrounded))?;
        }
        while let Some(report) = self.keeper.next()? {
            self.report(report)?;
        }
        if past(self.close_by) {
            self.close_by = None;
            self.step(Event::Stuck)?;
            self.stuck = self.machine.is_settled();
        }
        while let Some(news) = self.net.next().map_err(|_| Fatal::Net)? {
            self.news(news)?;
        }
        if past(self.quiet_by) {
            self.quiet_by = None;
            self.hung = true;
        }
        if self.hung && self.machine.awaits_password() {
            self.end = Some(End::Restart(None));
        }
        self.serve_scheme()?;
        if self.designs.expire(Instant::now()) {
            self.tell_design()?;
        }
        self.serve_ui()?;
        self.serve_call()?;
        // Перед файлами: програвачу потрібні саме вони.
        self.serve_player()?;
        self.serve_files()?;
        self.serve_link()?;
        // Після файлів: їхнє прохання до чатів інакше чекало б на наступну подію (P13).
        self.serve_chats()?;
        // Не `is_settled`: перед перезапуском ключі ще можуть бути живі, і гальмо сну закриє
        // вже `execve`. Так само поки постійний ключ може тримати потік мережі.
        if self.machine.awaits_password() && self.silences == 0 {
            self.watch.settled();
        }
        self.tell_status()?;
        self.killed.retain_mut(|c| matches!(c.try_wait(), Ok(None)));
        self.keep_ui()
    }

    fn finish(mut self, end: End) -> (End, Vec<Child>) {
        self.kill_ui();
        self.killed.extend(self.scheme.take().map(Scheme::kill));
        self.talk.hush();
        self.killed.extend(self.talk.take_killed());
        let hopeless = self.stuck || self.busy == Some(Busy::Creating);
        self.drop_files();
        self.keeper
            .stop(if hopeless { Duration::ZERO } else { STOP });
        // Прибрати недописане; диск, що завис, вихід не тримає.
        self.outside.stop(PART);
        // Прощанню з сервером — його строк: далі ключів уже не буде.
        let left = self.parting_by.map(|by| by.duration_since(Instant::now()));
        self.net.stop(left.unwrap_or_default().max(PART));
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
            PollFd::from_borrowed_fd(self.net.ready(), PollFlags::IN),
            PollFd::from_borrowed_fd(self.outside.ready(), PollFlags::IN),
        ];
        if let Some(dialog) = &self.dialog {
            fds.push(PollFd::from_borrowed_fd(dialog.socket(), PollFlags::IN));
        }
        if let Some((opener, _)) = &self.opener {
            fds.push(PollFd::from_borrowed_fd(opener.socket(), PollFlags::IN));
        }
        if let Some(scheme) = &self.scheme {
            fds.push(PollFd::from_borrowed_fd(scheme.socket(), PollFlags::IN));
        }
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
        for (socket, writes) in self.talk.sockets() {
            let mut flags = PollFlags::IN;
            flags.set(PollFlags::OUT, writes);
            fds.push(PollFd::from_borrowed_fd(socket, flags));
        }
        let played = self.player.fds();
        fds.extend(played.map(|fd| PollFd::from_borrowed_fd(fd, PollFlags::IN)));
        for child in &self.killed {
            fds.push(PollFd::from_borrowed_fd(child.pidfd(), PollFlags::IN));
        }
        let deadlines = [
            respawn,
            abandon,
            greeting,
            self.close_by,
            self.quiet_by,
            self.idle_at,
            self.blur_by,
            self.files.deadline().filter(|_| self.desk.epoch.is_some()),
            self.designs.until(),
            self.player.deadline(),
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
                    self.desk = Desk::default();
                    self.drop_files();
                    self.talk.cover();
                    // Перемкнули й одразу заблокували: вибір мусить пережити блокування.
                    if let Some(wanted) = self.wanted.take() {
                        self.keeper.send(Task::SetLock(wanted))?;
                    }
                    if let Some(wanted) = self.wanted_direct.take() {
                        self.keeper.send(Task::SetDirect(wanted))?;
                    }
                    if let Some(wanted) = self.wanted_theme.take() {
                        self.keeper.send(Task::SetTheme(wanted))?;
                    }
                    // «Очистити» й одразу заблокувати — теж очистити.
                    if let Some(Caching { limit, clear }) = self.wanted_cache.take() {
                        self.keeper.send(Task::Cache { limit, clear })?;
                    }
                    let mut designs = std::mem::take(&mut self.designs);
                    if let Some(wanted) = designs.take_wanted() {
                        self.keeper.send(Task::SetDesign(wanted))?;
                    }
                    if designs.has_fallen() {
                        self.keeper.send(Task::PauseDesign)?;
                    }
                    self.close_by = after(CLOSE);
                    self.keeper.send(Task::Close(self.listens))?;
                }
                Action::DropStore => self.keeper.send(Task::Abandon)?,
                Action::EraseAll => {
                    self.left = None;
                    self.keeper.send(Task::EraseAll)?;
                }
                Action::Tell(left) => self.left = Some(left),
                Action::Restart => self.end = Some(End::Restart(self.left)),
                Action::HoldNetwork => {
                    self.listens = true;
                    self.silence(Order::Hold);
                }
                Action::StopNetwork | Action::WipeOnline => {
                    self.shut_slit()?;
                    self.silence(Order::Stop);
                }
                Action::RunServer => {
                    // Не лишати в пам'яті: дії бувають лише в примусу.
                    let server = std::mem::replace(&mut self.server, ServerActions::NONE);
                    if !server.is_empty() {
                        self.parting_by = after(FAREWELL);
                        self.net.order(Order::Farewell {
                            log_out: server.contains(ServerActions::LOG_OUT),
                            end_others: server.contains(ServerActions::END_OTHER_SESSIONS),
                        });
                    }
                }
                // Рушій тримає ключ дзвінка: спершу вбити, а прощання — справа сервера.
                Action::StopCalls => self.net.order(Order::Hush(self.talk.hush())),
                // Плагінів ще немає.
                Action::StopPlugins => {}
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
            Report::CheckPassed(found) => {
                // Напис від минулого стирання після примусу видав би й це.
                self.left = None;
                self.step(Event::CheckPassed(found))
            }
            Report::Opened(mut welcome) => {
                self.busy = None;
                self.wait_until = None;
                self.crashes = 0;
                self.unseen = true;
                self.dead = false;
                let settings = welcome.settings;
                self.server = std::mem::replace(&mut welcome.server, ServerActions::NONE);
                let account = welcome.account.take();
                let follow = welcome.follow.take();
                self.direct = welcome.direct;
                self.theme = welcome.theme;
                let design = std::mem::take(&mut welcome.design);
                self.designs = Designs::opened(&design, welcome.design_paused);
                self.session = Some(welcome);
                self.enforce(Some(settings));
                // Після прощання з попереднім профілем: його дії машина ставить у чергу першими.
                self.step(Event::Opened(settings))?;
                self.open_account(account, follow);
                Ok(())
            }
            Report::OpenFailed(why) => {
                self.busy = None;
                self.step(Event::OpenFailed)?;
                self.refuse(refusal(why))
            }
            Report::Gone {
                erase_failed,
                server,
            } => {
                self.busy = None;
                self.server = server;
                self.step(Event::Gone { erase_failed })
            }
            Report::Stale => {
                self.busy = None;
                self.end = Some(End::Restart(None));
                Ok(())
            }
            Report::Settings(saved) => {
                self.asked = false;
                let Some(session) = &mut self.session else {
                    return Ok(());
                };
                session.settings = saved.unwrap_or(session.settings);
                let settings = session.settings;
                // Уже хочуть іншого — скаже його відповідь. Чекати на запис чогось інакшого не можна:
                // ця відповідь остання (`AUDIT.md` U26).
                let stale = self.wanted.is_some();
                self.save_wanted()?;
                if stale {
                    return Ok(());
                }
                // Профіль міг уже й закриватись.
                self.enforce(self.in_force.map(|_| settings));
                self.step(Event::Settings(settings))?;
                self.tell(&ToUi::LockSettings(prefs(settings)))
            }
            Report::SecretKeys(keys) => {
                if let Some(session) = &mut self.session {
                    session.secret_keys = keys;
                }
                self.tell_status()
            }
            Report::Cache { used, limit } => {
                self.asked = false;
                let stale = self.wanted_cache.is_some();
                self.save_wanted()?;
                if stale || self.in_force.is_none() {
                    return Ok(());
                }
                self.tell(&ToUi::File(FileNews::Cache { used, limit }))
            }
            Report::Direct(saved) => {
                self.asked = false;
                self.direct = saved.unwrap_or(self.direct);
                let stale = self.wanted_direct.is_some();
                self.save_wanted()?;
                if stale || self.in_force.is_none() {
                    return Ok(());
                }
                self.line(Line::Direct(self.direct));
                self.tell(&ToUi::Call(CallNews::Settings {
                    direct: self.direct,
                }))
            }
            Report::Theme(saved) => {
                self.asked = false;
                self.theme = saved.unwrap_or(self.theme);
                let stale = self.wanted_theme.is_some();
                self.save_wanted()?;
                if stale || self.in_force.is_none() {
                    return Ok(());
                }
                self.tell(&ToUi::Look(LookNews::Theme(self.theme)))
            }
            Report::Design(saved) => {
                self.asked = false;
                let undone = self.designs.saved(saved);
                self.save_wanted()?;
                if undone && self.in_force.is_some() {
                    return self.tell_design();
                }
                Ok(())
            }
            Report::Closed(place) => {
                if self.listens && place.is_some() {
                    self.net.order(Order::Letters(place));
                } else {
                    self.shut_slit()?;
                }
                self.session = None;
                self.close_by = None;
                // Вибір — теж із профілю: екран пароля його не показує.
                self.theme = ThemeChoice::default();
                // Секретів у закритого ядра немає. Є — хтось забув їх відпустити, і стерти їх
                // може лише новий образ.
                let forgotten = self.arena.in_use() != 0;
                self.step(Event::Closed)?;
                if forgotten && self.machine.awaits_password() {
                    self.end = Some(End::Restart(None));
                }
                Ok(())
            }
            Report::Letters(kept) => {
                self.net.order(if kept {
                    Order::Kept
                } else {
                    Order::Letters(None)
                });
                Ok(())
            }
            Report::StillOpen => {
                self.close_by = None;
                self.step(Event::StillOpen)
            }
            Report::Dead(dead) => {
                self.busy = None;
                if dead {
                    return self.step(Event::StartOver);
                }
                // Заголовок повернули, поки екран був відкритий: стирати вже є що.
                self.end = Some(End::Restart(None));
                Ok(())
            }
            Report::Erased { header_left } => self.step(Event::Erased { header_left }),
            Report::NotErased => self.step(Event::EraseFailed),
            Report::AccountSaved(saved) => {
                // Профіль уже закривають: потік мережі вийшов із незаписаного акаунта сам.
                if self.in_force.is_none() {
                    return Ok(());
                }
                self.net.order(Order::Saved(saved.is_some()));
                let Some(Saved {
                    space,
                    name,
                    follow,
                }) = saved
                else {
                    return Ok(());
                };
                self.space = Some(space);
                self.stage = Stage::Account(name.clone());
                self.net.carry(Vec::new());
                self.follow(follow);
                self.tell(&ToUi::Account(name))
            }
            Report::Chat { to, epoch, answer } => {
                match to {
                    Whom::Asked => self.asked = false,
                    Whom::Applied => self.desk.applying = false,
                    Whom::Nobody => {}
                }
                self.save_wanted()?;
                self.answer(epoch, answer)
            }
            Report::File(job, shelved) => {
                self.files.shelved(job, shelved);
                Ok(())
            }
            Report::Follow(follow) => {
                self.desk.applying = false;
                if self.desk.epoch.is_some() {
                    self.follow(Some(follow));
                }
                Ok(())
            }
            #[cfg(feature = "dev")]
            Report::Note(text) => {
                self.asked = false;
                self.save_wanted()?;
                self.tell(&ToUi::Note(text))
            }
        }
    }

    /// Наказ, після якого в потоці мережі не лишається постійного ключа. Не лишилось за
    /// [`QUIET`] — ядро береться за свіжий образ.
    fn silence(&mut self, order: Order) {
        self.net.order(order);
        self.silences = self.silences.saturating_add(1);
        self.quiet_by = after(QUIET);
        self.link = Link::Off;
        self.stage = Stage::Unknown;
        self.typed = 0;
        self.space = None;
        self.desk = Desk::default();
        self.drop_files();
    }

    /// Усе, що було в дорозі, кинуто: і шматки, і діалог на екрані, і те, що звучить чи пишеться.
    fn drop_files(&mut self) {
        self.player.hush();
        self.killed.extend(self.player.take_killed());
        self.files.forget();
        self.net.drop_files();
        self.outside.send(0, Errand::Close);
        self.outside.send(0, Errand::Abandon);
        self.close_dialog();
        self.close_opener();
        // Акаунт вийшов, а профіль відкрито: екран дизайну чекав би на файл вічно. Вікно, якому
        // не сказати, зникло, і це побачить `serve_ui`.
        if self.design_pick.take().is_some()
            && self.in_force.is_some()
            && let Some(ui) = self.ui.as_mut().filter(|ui| ui.greeted)
        {
            let cancelled = LookNews::NotPicked(FileTrouble::Cancelled);
            let _ = ui.send(&ToUi::Look(cancelled));
        }
        self.blur_by = None;
    }

    fn close_opener(&mut self) {
        if let Some((opener, _)) = self.opener.take() {
            self.killed.push(opener.kill());
        }
    }

    /// Просить портал відкрити сайт. Попереднє, на яке він ще не відповів, кидає: одного вікна
    /// вибору браузера досить.
    fn open_link(&mut self, link: LinkInfo) -> Result<(), Fatal> {
        self.close_opener();
        match Dialog::open(&Want::Link { url: &link.url }) {
            Ok(dialog) => {
                self.opener = Some((dialog, link));
                Ok(())
            }
            Err(Lost) => self.tell_link(link, LinkStep::Failed),
        }
    }

    fn tell_link(&mut self, link: LinkInfo, step: LinkStep) -> Result<(), Fatal> {
        self.tell(&ToUi::Duty(DutyNews::Link(LinkInfo { step, ..link })))
    }

    fn serve_link(&mut self) -> Result<(), Fatal> {
        let answered = self.opener.as_mut().and_then(|(opener, _)| opener.next());
        let Some(choice) = answered else {
            return Ok(());
        };
        let Some((opener, link)) = self.opener.take() else {
            return Ok(());
        };
        self.killed.push(opener.kill());
        match choice {
            Choice::Opened => self.tell_link(link, LinkStep::Opened),
            // Людина передумала: казати їй про це нічого.
            Choice::Cancelled => Ok(()),
            Choice::Chosen(_) | Choice::TooMany | Choice::Failed => {
                self.tell_link(link, LinkStep::Failed)
            }
        }
    }

    fn end_dialog(&mut self) {
        self.close_dialog();
        // Фокус до вікна ще мусить повернутись.
        self.blur_by = self.blur_by.and_then(|by| Some(by.min(after(RETURN)?)));
    }

    fn close_dialog(&mut self) {
        if let Some(dialog) = self.dialog.take() {
            self.dialog_rest = after(DIALOG_REST);
            self.killed.push(dialog.kill());
        }
    }

    /// Починає чати акаунта, який мережа вже має. Не прочитались — чатів не буде, доки профіль
    /// не відкриють знову.
    fn follow(&mut self, follow: Option<Follow>) {
        let Some(mut follow) = follow else {
            return;
        };
        self.desk.epoch = Some(follow.epoch);
        self.desk.batches.clear();
        self.desk.present = None;
        self.files.follow(&mut follow.snapshot.outbox);
        self.net.order(Order::Follow(follow));
        self.present();
    }

    fn active(&mut self) {
        self.enforce(self.in_force);
        self.desk.blurred = false;
        self.present();
    }

    /// Людина тут: сервер мусить знати, але не щосекунди.
    fn present(&mut self) {
        let fresh = |at: Instant| at.elapsed() < PRESENT;
        if let Some(epoch) = self.desk.epoch
            && !self.desk.blurred
            && !self.desk.present.is_some_and(fresh)
        {
            self.desk.present = Some(Instant::now());
            let _ = self.net.work(epoch, Work::Presence(true));
        }
    }

    /// Віддає UI й мережі те, що відповіло сховище. Профіль уже закривають — нікому: новий процес
    /// UI — це екран блокування.
    fn answer(&mut self, epoch: u32, answer: Answer) -> Result<(), Fatal> {
        if self.in_force.is_none() || self.desk.epoch.is_none() {
            return Ok(());
        }
        self.desk.stale |= answer.list;
        let mut once = answer.once;
        let mut lost = false;
        for work in answer.works {
            match &work {
                Work::Send(out) => {
                    let once = once.take_if(|(random, _)| *random == out.random);
                    self.files.send(out, once.map(|(_, bytes)| bytes));
                }
                Work::Cancel(random) => self.files.settled(*random),
                _ => {}
            }
            let asked = match &work {
                Work::Edit { chat, id, .. } => Some((*chat, (*id).into())),
                Work::Delete { chat, .. } => Some((*chat, 0)),
                _ => None,
            };
            if !self.net.work(epoch, work) {
                lost = true;
                if let Some((chat, edit)) = asked {
                    self.refuse_chat(chat, edit)?;
                }
            }
        }
        if lost {
            self.keeper.send(Task::Restart)?;
        }
        if let Some(link) = answer.open {
            self.open_link(link)?;
        }
        answer.tell.iter().try_for_each(|told| self.tell(told))
    }

    /// Дій забагато: ця не дійшла ні до сховища, ні до мережі.
    fn refuse_chat(&mut self, chat: i64, edit: i64) -> Result<(), Fatal> {
        self.tell(&ToUi::ChatRefused {
            chat,
            why: ChatRefusal::TooMany,
            wait: 0,
            edit,
        })
    }

    /// Дає сховищу наступне: одне прохання UI й один пакет змін за раз.
    fn serve_chats(&mut self) -> Result<(), Fatal> {
        if self.in_force.is_none() {
            return Ok(());
        }
        if !self.desk.applying
            && let Some(batch) = self.desk.batches.pop_front()
        {
            self.desk.applying = true;
            self.keeper.send(Task::Apply(batch))?;
        }
        if self.asked {
            return Ok(());
        }
        // Новий список — коли UI прочитав попередній: у жвавому акаунті він змінюється частіше,
        // ніж його встигають показати.
        let reads = self.ui.as_ref().is_some_and(|ui| !ui.has_queued());
        let ask = self.desk.asks.pop_front().or_else(|| {
            let window = self.desk.window.filter(|_| self.desk.stale && reads);
            let (view, first, count) = window?;
            self.desk.stale = false;
            Some(Ask::List { view, first, count })
        });
        if let Some(ask) = ask {
            self.asked = true;
            self.keeper.send(Task::Chat(Box::new(ask)))?;
        }
        Ok(())
    }

    fn serve_player(&mut self) -> Result<(), Fatal> {
        self.player
            .turn(self.ui.as_ref().is_some_and(|ui| !ui.has_queued()));
        self.killed.extend(self.player.take_killed());
        self.act()
    }

    /// Робить усе, що просить програвач.
    fn act(&mut self) -> Result<(), Fatal> {
        while let Some(act) = self.player.next() {
            match act {
                Act::Fetch { chat, id } => self.files.play(chat, id),
                Act::Leave { chat, id } => self.files.unplay(chat, id),
                Act::Tell(news) => self.tell(&ToUi::Play(news))?,
                Act::Show(news, frames) => {
                    let news = ToUi::Play(news);
                    let failed = |ui: &mut Ui| ui.give(&news, vec![frames]).is_err();
                    if self.ui.as_mut().is_some_and(failed) {
                        self.ui_lost()?;
                    }
                }
                Act::Heard { chat, id } => self.ask(Ask::Heard { chat, id })?,
            }
        }
        self.killed.extend(self.player.take_killed());
        Ok(())
    }

    /// Записане голосове — у чергу. Дорогу туди може тримати попередній файл: тоді — згодом.
    fn post_voice(&mut self) -> Result<(), Fatal> {
        let Some((envelope, voice)) = self.player.ready() else {
            return Ok(());
        };
        if let Err(voice) = self.files.send_voice(envelope.clone(), voice) {
            self.player.keep(envelope, voice);
        }
        Ok(())
    }

    /// Робить усе, що просять файли в дорозі: по шматку на роботу, далі — чекати на відповіді.
    fn serve_files(&mut self) -> Result<(), Fatal> {
        while let Some((job, outcome)) = self.outside.next()? {
            if job >= DESIGN_JOBS {
                self.design_read(job, outcome)?;
            } else {
                self.files.outcome(job, outcome);
            }
        }
        if let Some(choice) = self.dialog.as_mut().and_then(Dialog::next) {
            self.end_dialog();
            if self.design_pick == Some(Pick::Dialog) {
                self.design_chosen(choice)?;
            } else {
                self.files.chosen(choice);
            }
        }
        if self.in_force.is_none() || self.desk.epoch.is_none() {
            return Ok(());
        }
        loop {
            self.post_voice()?;
            // Шматок картинки — лише коли UI прочитав попередній: інакше черга росла б, скільки
            // важить картинка.
            let free = self.ui.as_ref().is_some_and(|ui| !ui.has_queued());
            self.files.turn(free);
            let mut idle = true;
            while let Some(what) = self.files.next() {
                idle = false;
                self.carry_out(what)?;
            }
            if idle || self.ui.is_none() {
                return Ok(());
            }
        }
    }

    fn carry_out(&mut self, what: Do) -> Result<(), Fatal> {
        match what {
            Do::Shelf(job, shelf) => self.keeper.send(Task::File(job, Box::new(shelf))),
            Do::Net(piece) => {
                self.net.piece(piece);
                Ok(())
            }
            Do::Outside(job, errand) => {
                self.outside.send(job, errand);
                Ok(())
            }
            Do::Tell(news) => self.tell(&ToUi::File(news)),
            Do::Play(reel) => {
                self.player.take(*reel);
                self.act()
            }
            Do::NotPlayed { chat, id, why } => {
                self.player.no_file(chat, id, why);
                self.act()
            }
            Do::VoiceSent(trouble) => {
                self.player.sent(trouble);
                self.act()
            }
            Do::Work(work) => {
                let sent = self.desk.epoch.is_some_and(|e| self.net.work(e, work));
                // Без цього повідомлення чекало б на свій файл вічно.
                if sent {
                    Ok(())
                } else {
                    self.keeper.send(Task::Restart)
                }
            }
            Do::CloseDialog => {
                if self.design_pick != Some(Pick::Dialog) {
                    self.end_dialog();
                }
                Ok(())
            }
            Do::Dialog(wish) => {
                self.close_dialog();
                if self
                    .design_pick
                    .take_if(|pick| *pick == Pick::Dialog)
                    .is_some()
                {
                    self.no_design(FileTrouble::Cancelled)?;
                }
                let want = match &wish {
                    Wish::Save(name) => Want::Save { name },
                    Wish::Open { many } => Want::Open { many: *many },
                };
                match Dialog::open(&want) {
                    Ok(dialog) => self.dialog = Some(dialog),
                    Err(Lost) => self.files.chosen(Choice::Failed),
                }
                Ok(())
            }
        }
    }

    /// Ставить прохання в чергу. Нове того самого виду заступає старе, а дій понад
    /// [`ASKS_MAX`] не беремо: зламаний UI засипав би пам'ять.
    fn ask(&mut self, ask: Ask) -> Result<(), Fatal> {
        let asks = &mut self.desk.asks;
        outdate(asks, &ask);
        if asks.len() < ASKS_MAX {
            asks.push_back(ask);
            return Ok(());
        }
        let edit = ask.edit();
        ask.chat()
            .map_or(Ok(()), |chat| self.refuse_chat(chat, edit))
    }

    /// Що UI хоче від чатів. Акаунта вже немає — нічого: повідомлення запізнилось.
    fn chat(&mut self, message: &ToCore<'_>) -> Result<(), Fatal> {
        let (true, Some(epoch)) = (self.screen == Screen::Session, self.desk.epoch) else {
            return Ok(());
        };
        let ask = match *message {
            ToCore::Chats { view, first, count } => {
                self.desk.window = Some((view, first, count));
                self.desk.stale = true;
                return Ok(());
            }
            ToCore::Typing { chat } => {
                let fresh = |at: Instant| at.elapsed() < TYPING;
                if !self.desk.typing.is_some_and(fresh) {
                    self.desk.typing = Some(Instant::now());
                    let room = self.desk.shown(chat);
                    let _ = self.net.work(epoch, Work::Typing(room));
                }
                return Ok(());
            }
            ToCore::OpenChat { chat, at } => Ask::Open {
                room: chat.into(),
                at,
            },
            ToCore::CloseChat => Ask::Close,
            ToCore::Page { chat, from, newer } => Ask::Page { chat, from, newer },
            ToCore::Send {
                chat,
                topic,
                reply,
                marks,
                text,
            } => Ask::Send {
                room: Room { chat, topic },
                reply,
                text: text.to_owned(),
                marks: marks.to_vec(),
            },
            ToCore::Edit {
                chat,
                id,
                marks,
                text,
            } => Ask::Edit {
                chat,
                id,
                text: text.to_owned(),
                marks: marks.to_vec(),
            },
            ToCore::Talk(ask) => ask.into(),
            ToCore::Duty(ask) => Ask::Duty(Box::new(ask.into())),
            ToCore::Delete { chat, id, for_all } => Ask::Delete { chat, id, for_all },
            ToCore::Retry { chat, id } => Ask::Retry { chat, id },
            ToCore::Read { chat, id } => Ask::Read { chat, id },
            ToCore::StartSecret { chat } => Ask::StartSecret(chat),
            ToCore::AcceptSecret { chat } => Ask::AcceptSecret(chat),
            ToCore::CloseSecret {
                chat,
                forget,
                for_all,
            } => Ask::CloseSecret {
                chat,
                forget,
                for_all,
            },
            ToCore::SecretTimer { chat, seconds } => Ask::SecretTimer { chat, seconds },
            ToCore::File(FileAsk::SetCache(limit)) => return self.cache(Some(limit), false),
            ToCore::File(FileAsk::ClearCache) => return self.cache(None, true),
            ToCore::File(FileAsk::AskCache) => return self.cache(None, false),
            ToCore::File(ask) => {
                let chat = match ask {
                    FileAsk::SendPicked { chat, .. } => chat,
                    _ => 0,
                };
                self.files.ask(ask, self.desk.shown(chat).topic);
                return Ok(());
            }
            ToCore::Play(ask) => {
                let chat = match ask {
                    PlayAsk::SendRecord { chat, .. } => chat,
                    _ => 0,
                };
                self.player.ask(ask, self.desk.shown(chat).topic);
                return self.act();
            }
            _ => return Ok(()),
        };
        match &ask {
            Ask::Open { room, .. } => self.desk.room = Some(*room),
            Ask::Close => self.desk.room = None,
            _ => {}
        }
        self.ask(ask)
    }

    /// Профіль відкрито: мережа отримує його акаунт. Якщо його вже й блокують, акаунт не потрібен:
    /// ключ зникає разом із ним.
    fn open_account(&mut self, account: Option<(u32, Account)>, follow: Option<Follow>) {
        if self.in_force.is_none() {
            return;
        }
        self.held = false;
        self.talk.uncover();
        self.line(Line::Direct(self.direct));
        let (space, mut account) = account.unzip();
        self.space = space;
        let mut lines = None;
        if let Some(account) = &mut account {
            self.stage = Stage::Account(account.name.clone());
            lines = Some(std::mem::take(&mut account.lines));
        }
        self.net.order(Order::Open(account));
        if let Some(lines) = lines {
            self.net.carry(lines);
        }
        self.follow(follow);
    }

    fn news(&mut self, news: News) -> Result<(), Fatal> {
        if let News::Quiet { online, parting } = news {
            self.silences = self.silences.saturating_sub(1);
            self.held = online;
            if parting {
                self.parting_by = after(FAREWELL);
            }
            if self.silences == 0 {
                self.quiet_by = None;
                self.hung = false;
                if !online {
                    self.shut_slit()?;
                }
            }
            return self.stay_or_exit();
        }
        // Розмова триває й тоді, коли профіль закривають, а новини вбитої мають стару мітку.
        let news = match news {
            News::Call(tag, what) => {
                let rings = self.talk.news(tag, *what);
                // Вікно закрито, а дзвонять: показати хоча б екран блокування.
                return if rings { self.come_back() } else { Ok(()) };
            }
            News::Caller { tag, user, name } => {
                self.talk.caller(tag, user, name);
                return Ok(());
            }
            news => news,
        };
        // Доки потік не затих, це новини профілю, якого вже закрито.
        if self.silences > 0 {
            return Ok(());
        }
        match news {
            News::Link(link) => {
                self.link = link;
                self.tell(&ToUi::Link(link))
            }
            News::Login(step) => {
                self.typed = 0;
                self.stage = Stage::Login(step.clone());
                self.tell(&ToUi::Login(step))
            }
            News::Refused { why, wait } => {
                self.typed = 0;
                self.tell(&ToUi::LoginRefused { why, wait })
            }
            News::LoggedIn(account) => {
                self.typed = 0;
                self.stage = Stage::Unknown;
                self.keeper.send(Task::SaveAccount(account))
            }
            News::Batch(batch) => {
                if self.desk.epoch != Some(batch.epoch) {
                    return Ok(());
                }
                for change in &batch.changes {
                    if let Change::Sent { random, .. } | Change::SendFailed { random } = change {
                        self.files.settled(*random);
                    }
                }
                let last = self.desk.batches.back_mut();
                let last = last.filter(|last| last.epoch == batch.epoch);
                match last.filter(|last| last.changes.len() < CHANGES_MAX) {
                    // Одним записом: на диск — раз, а порядок той самий.
                    Some(last) => last.changes.extend(batch.changes),
                    None => self.desk.batches.push_back(batch),
                }
                Ok(())
            }
            News::Told { epoch, told } if self.desk.epoch == Some(epoch) => {
                for told in &told {
                    if let Told::Again(random) = told {
                        self.files.again(*random);
                    }
                }
                self.keeper.send(Task::Told(told))
            }
            News::Told { .. } => Ok(()),
            News::LoggedOut => {
                self.typed = 0;
                self.stage = Stage::Unknown;
                self.desk = Desk::default();
                self.drop_files();
                self.space
                    .take()
                    .map_or(Ok(()), |space| self.keeper.send(Task::RemoveAccount(space)))
            }
            News::Passed(job, passed) => {
                self.files.passed(job, passed);
                Ok(())
            }
            News::Line(dc, key) => self.space.map_or(Ok(()), |space| {
                self.keeper.send(Task::SaveLine(space, dc, key))
            }),
            News::Letters(letters) => self.keeper.send(Task::Letters(letters)),
            News::Expired => {
                self.held = false;
                self.shut_slit()?;
                self.stay_or_exit()
            }
            News::Quiet { .. } | News::Call(..) | News::Caller { .. } => Ok(()),
        }
    }

    /// Листів більше не буде: заблоковане ядро не мусить пам'ятати, де на диску скринька.
    fn shut_slit(&mut self) -> Result<(), Fatal> {
        self.listens = false;
        self.keeper.send(Task::ShutSlit)
    }

    /// Ядру без вікна й без зв'язку робити нічого.
    fn stay_or_exit(&mut self) -> Result<(), Fatal> {
        if self.away && !self.held {
            return self.exit();
        }
        Ok(())
    }

    /// Вікно закрито. Акаунт є й профіль блокується онлайн — ядро лишається у фоні, інакше не
    /// приходили б дзвінки.
    fn window_closed(&mut self) -> Result<(), Fatal> {
        let online = |now: LockSettings| now.mode == LockMode::Online;
        let stays = match self.screen {
            Screen::Session => {
                self.in_force.is_some_and(online) && matches!(self.stage, Stage::Account(_))
            }
            // Ще невідомо, чи лишився зв'язок, — вирішить `stay_or_exit`.
            Screen::Lock => (self.held || self.silences > 0) && self.busy.is_none(),
            Screen::Setup => false,
        };
        if !stays {
            return self.exit();
        }
        self.away = true;
        // Говорити без вікна — це мікрофон, про який нічого не нагадує.
        self.talk.hang_up();
        self.kill_ui();
        self.respawn_at = None;
        self.step(Event::Lock(LockTrigger::User))
    }

    /// Застосунок запустили знову.
    fn come_back(&mut self) -> Result<(), Fatal> {
        if std::mem::take(&mut self.away) && self.ui.is_none() {
            // Ще не можна — покаже `keep_ui` чи машина, коли профіль закриється.
            self.respawn_at = Some(Instant::now());
        }
        Ok(())
    }

    /// Вийти, щойно профіль буде закрито.
    fn exit(&mut self) -> Result<(), Fatal> {
        self.exit_by = self.exit_by.or_else(|| after(ABANDON));
        self.talk.hang_up();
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
    /// пароль, який він прийняв би, лишився б без відповіді. Поки потік мережі не затих, ядро ще
    /// не заблоковане: у ньому може бути постійний ключ.
    const fn may_show(&self) -> bool {
        self.busy.is_none() && self.machine.awaits_password() && self.silences == 0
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
        let lock = self.wanted.take().map(Task::SetLock);
        let task = lock
            .or_else(|| self.wanted_direct.take().map(Task::SetDirect))
            .or_else(|| self.wanted_theme.take().map(Task::SetTheme))
            .or_else(|| self.designs.take_wanted().map(Task::SetDesign))
            .or_else(|| {
                let Caching { limit, clear } = self.wanted_cache.take()?;
                Some(Task::Cache { limit, clear })
            });
        let Some(task) = task else {
            return Ok(());
        };
        self.asked = true;
        self.keeper.send(task)
    }

    fn tell_design(&mut self) -> Result<(), Fatal> {
        let news = self.designs.news(Instant::now());
        self.tell(&ToUi::Look(news))
    }

    /// Прохання про вигляд від екрана відкритого профілю.
    fn look(&mut self, ask: LookAsk<'_>) -> Result<(), Fatal> {
        match ask {
            LookAsk::Theme(theme) => {
                self.wanted_theme = Some(theme);
                return self.save_wanted();
            }
            LookAsk::Try(text) => self.designs.start(text, Instant::now()),
            // Час вийшов раніше за натискання: діє попередній, і про це вже сказано.
            LookAsk::Keep if !self.designs.keep() => return Ok(()),
            LookAsk::Back if !self.designs.back() => return Ok(()),
            LookAsk::Keep | LookAsk::Back => {}
            LookAsk::Use(text) => self.designs.choose(text.into()),
            LookAsk::Reset => self.designs.reset(),
            LookAsk::Pick => return self.pick_design(),
        }
        self.tell_design()?;
        self.save_wanted()
    }

    /// Показує діалог вибору дизайну. Діалог на екрані один, тож файлу для чату не заважаємо.
    fn pick_design(&mut self) -> Result<(), Fatal> {
        let rests = |until: Instant| Instant::now() < until;
        if self.dialog.is_some()
            || self.design_pick.is_some()
            || self.dialog_rest.is_some_and(rests)
        {
            return self.no_design(FileTrouble::Busy);
        }
        match Dialog::open(&Want::Design) {
            Ok(dialog) => {
                self.dialog = Some(dialog);
                self.design_pick = Some(Pick::Dialog);
                Ok(())
            }
            Err(Lost) => self.no_design(FileTrouble::NoDialog),
        }
    }

    fn no_design(&mut self, why: FileTrouble) -> Result<(), Fatal> {
        self.tell(&ToUi::Look(LookNews::NotPicked(why)))
    }

    fn design_chosen(&mut self, choice: Choice) -> Result<(), Fatal> {
        self.design_pick = None;
        match choice {
            // Кількох портал тут не пропонує.
            Choice::Chosen(paths) => {
                let Some(path) = paths.into_iter().next() else {
                    return self.no_design(FileTrouble::Failed);
                };
                self.design_job = self.design_job.wrapping_add(1) | DESIGN_JOBS;
                self.design_pick = Some(Pick::Reading(self.design_job));
                let most = DESIGN_MAX;
                self.outside
                    .send(self.design_job, Errand::Take { path, most });
                Ok(())
            }
            Choice::Cancelled => self.no_design(FileTrouble::Cancelled),
            Choice::TooMany => self.no_design(FileTrouble::TooMany),
            // Посилання відкриває інший процес: сюди така відповідь прийти не може.
            Choice::Opened | Choice::Failed => self.no_design(FileTrouble::NoDialog),
        }
    }

    /// Прочитане для профілю, який уже закрито, не чекає ніхто.
    fn design_read(&mut self, job: u32, outcome: Outcome) -> Result<(), Fatal> {
        if self.design_pick != Some(Pick::Reading(job)) {
            return Ok(());
        }
        self.design_pick = None;
        match outcome {
            Outcome::Read(bytes) => self.tell(&ToUi::Look(LookNews::Picked(bytes))),
            Outcome::Failed(why) => self.no_design(trouble(why)),
            _ => Ok(()),
        }
    }

    /// Прохання про забрані файли: поки сховище зайняте, наступні додаються до того, що чекає.
    fn cache(&mut self, limit: Option<CacheLimit>, clear: bool) -> Result<(), Fatal> {
        let old = self.wanted_cache.take().unwrap_or_default();
        self.wanted_cache = Some(Caching {
            limit: limit.or(old.limit),
            clear: clear || old.clear,
        });
        self.save_wanted()
    }

    /// Каже екрану, щойно система перемкнулась на темне чи назад.
    fn serve_scheme(&mut self) -> Result<(), Fatal> {
        match self.scheme.as_ref().map(Scheme::next) {
            None | Some(Ok(None)) => Ok(()),
            Some(Ok(Some(dark))) if dark == self.system_dark => Ok(()),
            Some(Ok(Some(dark))) => {
                self.system_dark = dark;
                self.tell(&ToUi::Look(LookNews::SystemDark(dark)))
            }
            // Порталу немає чи він про тему не знає: діє останнє відоме.
            Some(Err(Lost)) => {
                self.killed.extend(self.scheme.take().map(Scheme::kill));
                Ok(())
            }
        }
    }

    /// Передає дзвінку й показує те, що сталося з його процесами.
    fn serve_call(&mut self) -> Result<(), Fatal> {
        self.talk.turn();
        for line in self.talk.take_lines() {
            self.line(line);
        }
        self.killed.extend(self.talk.take_killed());
        if !self.ui.as_ref().is_some_and(|ui| ui.greeted) {
            self.talk.forget_ended();
            return Ok(());
        }
        if let Some(rings) = self.talk.pictures() {
            let news = ToUi::Call(CallNews::Pictures);
            let failed = |ui: &mut Ui| ui.give(&news, rings.into()).is_err();
            if self.ui.as_mut().is_some_and(failed) {
                return self.ui_lost();
            }
        }
        self.talk
            .tell()
            .map_or(Ok(()), |news| self.tell(&ToUi::Call(news)))
    }

    fn line(&mut self, line: Line) {
        // Стільки не прочитаного — потік мережі завис: дзвінка однаково не буде.
        if !self.net.line(line) {
            self.net.order(Order::Hush(self.talk.lose()));
        }
    }

    fn call(&mut self, ask: CallAsk) -> Result<(), Fatal> {
        match ask {
            CallAsk::Direct(on) if self.screen == Screen::Session && self.in_force.is_some() => {
                // Заборона діє одразу, а дозвіл — коли його записано.
                if !on {
                    self.line(Line::Direct(false));
                }
                self.wanted_direct = Some(on);
                self.save_wanted()
            }
            CallAsk::Direct(_) => Ok(()),
            // Дзвонити нема звідки, доки акаунта немає.
            CallAsk::Dial { chat, .. } if self.desk.epoch.is_none() || chat <= 0 => Ok(()),
            ask => {
                self.talk.ask(ask);
                Ok(())
            }
        }
    }

    fn show(&mut self, screen: Screen) -> Result<(), Fatal> {
        self.screen = screen;
        self.respawn_at = None;
        self.kill_ui();
        if self.exit_by.is_some() || self.end.is_some() || self.away {
            return Ok(());
        }
        if screen == Screen::Lock && self.silences > 0 {
            // Покаже `keep_ui`, щойно потік мережі затихне.
            self.respawn_at = Some(Instant::now());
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
        self.designs.window_fell();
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
            Ok(ToCore::Bye) => self.window_closed(),
            // Лише мертве сховище: інакше стерти дані міг би кожен, хто тримає пристрій.
            Ok(ToCore::StartOver) if self.screen == Screen::Lock && self.dead && free => {
                self.dead = false;
                self.busy = Some(Busy::Checking);
                self.keeper.send(Task::IsDead)
            }
            Ok(ToCore::LogOut) if matches!(self.stage, Stage::Account(_)) => {
                self.typed(Order::LogOut);
                Ok(())
            }
            Ok(
                ToCore::Phone(_)
                | ToCore::Qr
                | ToCore::Code(_)
                | ToCore::CloudPassword(_)
                | ToCore::Resend
                | ToCore::Back,
            ) if !matches!(self.stage, Stage::Login(_)) => Ok(()),
            Ok(ToCore::Phone(phone)) => {
                self.typed(Order::Login(Input::Phone(phone.to_owned())));
                Ok(())
            }
            Ok(ToCore::Qr) => {
                self.typed(Order::Login(Input::Qr));
                Ok(())
            }
            Ok(ToCore::Code(code)) => {
                self.typed(Order::Login(Input::Code(code.to_owned())));
                Ok(())
            }
            Ok(ToCore::CloudPassword(password)) => {
                let place = self.keys.buf(password.len()).and_then(|mut place| {
                    place.extend_from_slice(password.as_bytes())?;
                    Ok(place)
                });
                let Ok(place) = place else {
                    let why = LoginRefusal::Failed;
                    return self.tell(&ToUi::LoginRefused { why, wait: 0 });
                };
                self.typed(Order::Login(Input::Password(place)));
                Ok(())
            }
            Ok(ToCore::Resend) => {
                self.typed(Order::Login(Input::Resend));
                Ok(())
            }
            Ok(ToCore::Back) => {
                self.typed(Order::Login(Input::Back));
                Ok(())
            }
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
                self.active();
                Ok(())
            }
            // Перед увімкненою камерою людина є, хоч клавіш і не чіпає (рішення власника
            // 23/12/2026; `SECURITY.md`, інваріант 4). Відлік іде й тепер, тож вікно, що зависло,
            // профілю відкритим не лишить. Блокування екрана не видно — бездіяльність тоді єдина
            // страховка, і камера її не знімає.
            Ok(ToCore::Filming) => {
                if self.talk.films() && self.watch.sees_lock() {
                    self.enforce(self.in_force);
                }
                Ok(())
            }
            // Лише це, а не рух миші над чужим вікном, скасовує відкладене блокування: нового
            // `Blurred` після нього вже не буде (`AUDIT.md` S71).
            Ok(ToCore::Focused) => {
                self.blur_by = None;
                self.active();
                Ok(())
            }
            // Фокус забрав наш власний діалог: людина нікуди не пішла.
            Ok(ToCore::Blurred)
                if self.dialog.is_some() && self.in_force.is_some_and(|now| now.on_blur) =>
            {
                self.blur_by = self.blur_by.or_else(|| after(CHOOSING));
                Ok(())
            }
            Ok(ToCore::Blurred) if self.in_force.is_some_and(|now| now.on_blur) => {
                self.step(Event::Lock(LockTrigger::Backgrounded))
            }
            // Вікно не перед очима: у мережі людини вже немає.
            Ok(ToCore::Blurred) => {
                self.desk.blurred = true;
                if let (Some(epoch), Some(_)) = (self.desk.epoch, self.desk.present.take()) {
                    let _ = self.net.work(epoch, Work::Presence(false));
                }
                Ok(())
            }
            #[cfg(feature = "dev")]
            Ok(ToCore::PutNote(text)) if self.screen == Screen::Session && !self.asked => {
                self.asked = true;
                self.keeper.send(Task::PutNote(text.to_owned()))
            }
            Ok(ToCore::Call(ask)) => self.call(ask),
            // Закритому профілю писати нікуди.
            Ok(ToCore::Look(_)) if self.in_force.is_none() => Ok(()),
            Ok(ToCore::Look(ask)) => self.look(ask),
            Ok(message) => self.chat(&message),
        }
    }

    /// Введене під час входу. Більше за [`TYPED_MAX`] без відповіді не береться: зламаний UI
    /// засипав би сервер запитами від імені людини.
    fn typed(&mut self, order: Order) {
        if self.typed < TYPED_MAX {
            self.typed = self.typed.saturating_add(1);
            self.net.order(order);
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
                header_left: self.left.is_some(),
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
                dead: self.dead,
                not_erased: self.left.is_some(),
            },
        };
        // Першим: інакше темна система бачила б спалах світлого екрана.
        self.tell(&ToUi::Look(LookNews::SystemDark(self.system_dark)))?;
        if self.screen == Screen::Session {
            self.tell(&ToUi::Look(LookNews::Theme(self.theme)))?;
            self.tell_design()?;
        }
        self.tell(&first)?;
        self.talk.greet();
        if self.screen == Screen::Session {
            self.tell(&ToUi::Call(CallNews::Settings {
                direct: self.direct,
            }))?;
            self.tell(&ToUi::Link(self.link))?;
            match &self.stage {
                Stage::Unknown => {}
                Stage::Login(step) => self.tell(&ToUi::Login(step.clone()))?,
                Stage::Account(name) => self.tell(&ToUi::Account(name.clone()))?,
            }
        }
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
            keeps_old: self.session.as_ref().is_some_and(|s| s.keeps_old),
            soft_erase: self
                .session
                .as_ref()
                .is_some_and(|s| s.secret_keys != SecretKeys::Hard),
            secrets_lost: self.session.as_ref().is_some_and(|s| s.secrets_lost),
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

/// Прибирає з черги те, що з новим проханням уже ні до чого.
fn outdate(asks: &mut VecDeque<Ask>, new: &Ask) {
    match new {
        Ask::Open { .. } | Ask::Close => {
            asks.retain(|old| !matches!(old, Ask::Open { .. } | Ask::Close | Ask::Page { .. }));
        }
        Ask::Page { newer, .. } => {
            asks.retain(|old| !matches!(old, Ask::Page { newer: n, .. } if n == newer));
        }
        Ask::Read { chat, .. } => {
            // Прочитане до `Open` — про попередню розмову: у групі з темами чат той самий.
            let turned = |old: &Ask| matches!(old, Ask::Open { .. } | Ask::Close);
            let from = asks.iter().rposition(turned).unwrap_or(0);
            let mut place = 0..;
            asks.retain(|old| {
                let before = place.next().is_some_and(|place| place < from);
                before || !matches!(old, Ask::Read { chat: c, .. } if c == chat)
            });
        }
        Ask::Talk(new) => {
            asks.retain(|old| !matches!(old, Ask::Talk(old) if new.replaces(old)));
        }
        Ask::Duty(new) => {
            asks.retain(|old| !matches!(old, Ask::Duty(old) if new.replaces(old)));
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_erase_is_told_even_without_a_window() {
        for left in [Leftover::Store, Leftover::Header] {
            let end = End::Restart(Some(left));
            assert!(end.unattended() == end);
        }
        assert!(End::Restart(None).unattended() == End::Exit);
        assert!(End::Exit.unattended() == End::Exit);
    }

    #[test]
    fn what_was_read_in_a_topic_outlives_the_next_topic() {
        let open = |topic| {
            let room = Room { chat: 5, topic };
            Ask::Open { room, at: 0 }
        };
        let read = |id| Ask::Read { chat: 5, id };
        let mut asks = VecDeque::new();
        for ask in [read(10), read(11), open(2), read(20), read(21)] {
            outdate(&mut asks, &ask);
            asks.push_back(ask);
        }
        let reads: Vec<_> = asks
            .iter()
            .filter_map(|ask| match ask {
                Ask::Read { id, .. } => Some(*id),
                _ => None,
            })
            .collect();
        assert_eq!(reads, [11, 21]);
    }
}
