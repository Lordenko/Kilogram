//! Головний потік ядра: події → [`Machine`] → дії.
//!
//! Ніщо тут не чекає довго: Argon2id і база — у [`Keeper`], а вбитий UI збирається тоді, коли
//! справді завершився. Тому тригер блокування одразу вбиває UI й стає в чергу до сховища; ключі
//! стирає закриття бази. Не закрилась за [`CLOSE`] — ядро береться за свіжий образ. Так само з
//! потоком мережі: не забув постійного ключа за [`QUIET`] — свіжий образ.

mod accounts;
mod guard;
mod music;
mod notes;
mod parcels;
mod places;
mod system;

use std::collections::VecDeque;
use std::os::fd::AsFd;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use kg_calls::machine::{Do as CallDo, Stage as CallStage};
use kg_crypto::wipe_call_stack;
use kg_ipc::{
    ActAsk, BUILD, CACHE_KINDS, CacheKind, CacheLimit, CallAsk, CallNews, ChatRefusal, ChatView,
    DESIGN_MAX, DutyNews, FileAsk, FileNews, FileTrouble, GuardAsk, LOCK_LOOK_LEN, LinkInfo,
    LinkStep, LockPrefs, LoginRefusal, LoginStep, LookAsk, LookNews, Motion, PlayAsk, Posted,
    Refusal, SceneAsk, SceneNews, Status, StudioAsk, StudioNews, SystemAsk, SystemNews, TalkNews,
    ThemeChoice, ToCore, ToUi, WarmAsk, WarmNews, lock_ground,
};
use kg_platform::{LockTrigger, PepperKind};
use kg_platform_linux::{Child, Color, DataDir, Notice, Signals};
use kg_secmem::Arena;
use kg_store::chats::{Change, Room};
use kg_vault::{
    Action, Event, Leftover, LinuxHost, LockMode, LockSettings, Machine, NewPassword, Password,
    SecretKeys, ServerActions, Vault, VaultError, offered_gib, suggested_gib,
};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;

use self::accounts::Tenant;
use self::guard::Safety;
use self::music::Keyboard;
use self::notes::Notes;
use self::places::Places;
use self::system::System;
use crate::call::Talk;
use crate::chats::{Answer, Ask, Dressing, Songs};
use crate::designs::Designs;
use crate::dialog::{Choice, Dialog, Want};
use crate::files::{DIALOG_REST, Do, Shelved, Wish, trouble};
use crate::guard::min_chars;
use crate::keeper::{Keeper, Report, Saved, Task, Welcome, Whom, refusal};
use crate::net::{
    Act, Batch, DutyTold, FAREWELL, Follow, Input, Line, Net, News, Order, Told, Work,
};
use crate::outside::{Errand, Outcome, Outside};
use crate::pace::Pace;
use crate::parcel::Parcel;
use crate::player::{self, Player};
use crate::process::Fatal;
use crate::raise::Raiser;
use crate::scheme::{Scheme, Taste};
use crate::seat::{Seat, Seats};
use crate::system::Settings;
use crate::ui::{Body, Lost, Ui};
use crate::watch::Watch;
use crate::window::Window;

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
/// Сповіщень Telegram, що чекають, доки акаунт покажуть.
const NOTICES_MAX: usize = 8;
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
/// Скільки разів за [`SPAN`] людина може змінити акаунт на екрані.
const TURNS: u32 = 30;
const SPAN: Duration = Duration::from_secs(10);
/// Кадрів UI за один оберт: далі — сигнали й сховище.
const FRAMES: usize = 64;

/// На чому вибір файла дизайну. Він один на профіль, а не на акаунт, тож і читають його від
/// [`Seat::NOBODY`].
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

/// `window_bg` стандартного дизайну: ядро його не розбирає, а звіряє це тест.
const LIGHT: Color = [0xff, 0xff, 0xff];
const DARK: Color = [0x17, 0x21, 0x2b];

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
    /// Вікно, яке лишив попередній образ.
    pub(crate) window: Option<Window>,
    /// Чого просила система, коли він закінчив.
    pub(crate) taste: Taste,
}

/// Що лишилось від роботи.
pub(crate) struct Ended {
    pub(crate) end: End,
    /// Вбиті, але ще не зібрані процеси: `Drop` для них чекає, тож викликач тримає їх, доки новий
    /// образ не замінить цей.
    pub(crate) killed: Vec<Child>,
    /// Вікно, яке лишається на екрані для наступного образу.
    pub(crate) window: Option<Window>,
    /// Чого просить система: доки портал відповість наступному образові, те саме вікно блимнуло б
    /// світлим.
    pub(crate) taste: Taste,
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
    /// Що забути.
    clear: Vec<CacheKind>,
}

/// Чати акаунта очима головного потоку: лише те, що ще не віддано сховищу. Після блокування — порожньо.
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
    /// Де людина спинилась у розмовах.
    places: Places,
    typing: Option<Instant>,
    present: Option<Instant>,
    /// Сповіщення самого Telegram, що прийшли, поки на екрані був інший акаунт: показати їх —
    /// умова API.
    notices: Vec<ToUi>,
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
    system: System,
    /// Системні сповіщення.
    notes: Notes,
    /// Вікно, спільне для всіх UI-процесів; `None` — його закрито, або композитора немає.
    window: Option<Window>,
    raiser: Raiser,
    wanted_cache: Option<Caching>,
    direct: bool,
    /// Екран безпеки: паролі й пристрої.
    safety: Safety,
    /// І яка тема.
    wanted_theme: Option<ThemeChoice>,
    theme: ThemeChoice,
    /// Те саме про рух.
    wanted_motion: Option<Motion>,
    motion: Motion,
    designs: Designs,
    /// Кольори екрана блокування; порожньо — стандартні. Одні на всі профілі: про те, який
    /// відкрито, вони не кажуть нічого (інваріант 6).
    lock_look: Vec<u8>,
    wanted_lock_look: Option<Vec<u8>>,
    /// Раніше за цей час дизайну не вибирають: щойно на екрані був інший діалог.
    dialog_rest: Option<Instant>,
    /// Файл дизайну, який людина вибирає, і номер доручення прочитати його.
    design_pick: Option<Pick>,
    design_job: u32,
    /// Процес, що стежить за темою системи, і чого вона просить.
    scheme: Option<Scheme>,
    taste: Taste,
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
    /// Акаунт, для якого ядро працює цієї миті. Поза [`Self::at`] — той, що на екрані.
    me: Tenant,
    others: Vec<Tenant>,
    /// Хто на екрані. Решта йому не каже нічого.
    shown: Seat,
    /// Хто був на ньому перед входом, який триває.
    before: Seat,
    seats: Seats,
    /// Скільки разів UI ще не відповів, що побачив інший акаунт: доти його прохання — про
    /// попередній (`AUDIT.md` S163).
    arriving: u32,
    /// Скільки разів людина міняла акаунт на екрані останнім часом.
    turns: Pace,
    /// З кого починати наступного разу і що про це вже записано.
    active: (Option<Seat>, Option<Seat>),
    /// Де людина спинилась у чатах акаунтів, яких уже забуто: записати перед закриттям бази.
    left_places: Vec<(Seat, kg_store::chats::Places)>,
    /// Чи вводили в цьому вікні пароль від хмари.
    typed_secret: bool,
    /// Чи застарів показаний список акаунтів.
    stale: bool,
    /// Вікно не перед очима: сервер не мусить думати інакше.
    blurred: bool,
    /// Файли людини: окремий потік, бо диск може й не відповісти.
    outside: Outside,
    /// Діалог вибору файла на екрані.
    dialog: Option<Dialog>,
    /// Сайт, який саме відкриває портал. На відміну від вибору файла, блокування при втраті
    /// фокуса він не відкладає: людина пішла в браузер.
    opener: Option<(Dialog, LinkInfo)>,
    /// Раніше за цей час наступного посилання не відкриваємо.
    opener_rest: Option<Instant>,
    /// Перетягнуте чи скопійоване, яке ще пише чужа програма.
    parcel: Option<Parcel>,
    /// Дзвінок. Блокування онлайн його не обриває.
    talk: Talk,
    /// Голосові, запис і відеостікери.
    player: Player,
    keyboard: Keyboard,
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
    /// Чиї акаунти заблоковане ядро тримає на зв'язку.
    held: Vec<Seat>,
    /// Чиї щілини для листів воно ще має.
    slits: Vec<Seat>,
    /// Чи блокуємось онлайн, тобто чи буде кому слухати листи секретних чатів.
    listens: bool,
    /// Наступне закриття профілю — без запису про переглянуте.
    forgets_views: bool,
    /// Вікно закрито, ядро лишилось у фоні (`ARCHITECTURE.md` §1.8).
    away: bool,
    /// Заголовок не прочитати ніколи (`AUDIT.md` D43).
    dead: bool,
    /// Чип відповів, що ключа цього сховища в ньому немає.
    key_gone: bool,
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
            window,
            taste,
        } = start;
        // Заголовок, що не читається, — це сховище, але пошкоджене: скаже про це екран
        // блокування, а не рядок у stderr, якого ніхто не побачить.
        let exists = vault.exists().unwrap_or(true);
        let dead = vault.is_dead();
        let wait = vault.wait();
        let safety = Safety::new(vault.halt());
        let lock_look = vault.lock_look(LOCK_LOOK_LEN);
        let mut free = vault.host().dir().free_space().map_err(Fatal::Data)?;
        if !exists {
            free = free.saturating_add(unfinished(vault.host().dir()));
        }
        let (machine, actions) = Machine::new(exists);
        let seats = Seats::default();
        let mut daemon = Self {
            signals,
            watch: Watch::start()?,
            keeper: Keeper::start(vault, arena.clone(), keys.clone(), seats.clone())?,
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
            system: System::new(),
            notes: Notes::new(),
            window,
            raiser: Raiser::start()?,
            wanted_cache: None,
            direct: false,
            safety,
            wanted_theme: None,
            theme: ThemeChoice::default(),
            wanted_motion: None,
            motion: Motion::default(),
            designs: Designs::default(),
            lock_look,
            wanted_lock_look: None,
            dialog_rest: None,
            design_pick: None,
            design_job: 0,
            // Не запустився — діє світла.
            scheme: Scheme::start().ok(),
            taste,
            unseen: false,
            in_force: None,
            idle_at: None,
            wait_until: after(wait),
            crashes: 0,
            respawn_at: None,
            close_by: None,
            stuck: false,
            me: Tenant::nobody(),
            others: Vec::new(),
            shown: Seat::NOBODY,
            before: Seat::NOBODY,
            seats,
            arriving: 0,
            turns: Pace::new(TURNS, SPAN),
            active: (None, None),
            left_places: Vec::new(),
            typed_secret: false,
            stale: false,
            blurred: false,
            dialog: None,
            opener: None,
            opener_rest: None,
            parcel: None,
            talk: Talk::new(engine),
            player: Player::new(),
            keyboard: Keyboard::default(),
            blur_by: None,
            server: ServerActions::NONE,
            silences: 0,
            parting_by: None,
            quiet_by: None,
            hung: false,
            held: Vec::new(),
            slits: Vec::new(),
            listens: false,
            forgets_views: false,
            away: false,
            dead,
            key_gone: false,
            left,
            exit_by: None,
            fatal: None,
            end: None,
        };
        daemon.perform(actions)?;
        Ok(daemon)
    }

    pub(crate) fn run(mut self) -> Result<Ended, Fatal> {
        let (end, broken) = loop {
            if let Some(end) = self.finished() {
                break (end, None);
            }
            // Помилка тут — у самому циклі: закрити профіль як слід уже нікому, тож потік сховища
            // відпускає його сам, а `finish` на це чекає.
            let turn = self.turn();
            // Крізь цей потік іде текст повідомлень і файлів, а після блокування стек живе далі
            // (`AUDIT.md` S265).
            wipe_call_stack();
            if let Err(e) = turn {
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

    #[inline(never)]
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
            let (seat, news) = news;
            self.news(seat, news)?;
        }
        self.serve_notes()?;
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
        self.serve_window()?;
        self.serve_ui()?;
        self.serve_call()?;
        // Перед файлами: програвачу потрібні саме вони.
        self.serve_player()?;
        self.serve_keys()?;
        self.serve_parcel();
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

    fn finish(mut self, end: End) -> Ended {
        self.kill_ui();
        if end == End::Exit {
            self.close_window();
        }
        // Свіжий образ номерів сповіщень не знатиме: не прибрані зараз, лишились би на екрані.
        if let Some(bell) = self.notes.take_bell() {
            bell.stop(PART);
        }
        self.killed.extend(self.scheme.take().map(Scheme::kill));
        self.talk.hush();
        self.killed.extend(self.talk.take_killed());
        let hopeless = self.stuck || self.busy == Some(Busy::Creating);
        self.forget_accounts();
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
        Ended {
            end,
            killed: self.killed,
            window: self.window,
            taste: self.taste,
        }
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
        if let Some(parcel) = &self.parcel {
            fds.push(PollFd::from_borrowed_fd(parcel.socket(), PollFlags::IN));
        }
        if let Some(bell) = self.notes.bell() {
            fds.push(PollFd::from_borrowed_fd(bell.ready(), PollFlags::IN));
        }
        if let Some(keys) = self.keyboard.keys() {
            fds.push(PollFd::from_borrowed_fd(keys.ready(), PollFlags::IN));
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
        if let Some(window) = &self.window {
            fds.push(PollFd::from_borrowed_fd(window.socket(), PollFlags::IN));
        }
        for (socket, writes) in self.talk.sockets() {
            let mut flags = PollFlags::IN;
            flags.set(PollFlags::OUT, writes);
            fds.push(PollFd::from_borrowed_fd(socket, flags));
        }
        let played = self.player.fds();
        fds.extend(played.map(|(fd, writes)| {
            let flags = if writes {
                PollFlags::OUT
            } else {
                PollFlags::IN
            };
            PollFd::from_borrowed_fd(fd, flags)
        }));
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
            self.files_deadline(),
            self.designs.until(),
            self.player.deadline(),
            self.watch.deadline(),
            self.window.as_ref().and_then(Window::deadline),
            self.parcel.as_ref().and_then(Parcel::deadline),
        ];
        let nearest = deadlines.into_iter().flatten().min();
        let timeout = nearest.map(|d| timespec(d.duration_since(Instant::now())));
        match poll(&mut fds, timeout.as_ref()) {
            Ok(_) | Err(Errno::INTR) => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    fn step(&mut self, event: Event) -> Result<(), Fatal> {
        if matches!(event, Event::Lock(LockTrigger::Panic)) {
            self.drop_places();
        }
        let actions = self.machine.on(event);
        self.perform(actions)
    }

    fn perform(&mut self, actions: Vec<Action>) -> Result<(), Fatal> {
        let mut actions = actions.into_iter().peekable();
        while let Some(action) = actions.next() {
            match action {
                // Попередній процес уб'є `show`, лишивши його кадр до першого нового.
                Action::KillUi if actions.peek() == Some(&Action::StartUi) => {}
                Action::StartSetup => self.show(Screen::Setup)?,
                Action::StartLockScreen => self.show(Screen::Lock)?,
                Action::StartUi => self.show(Screen::Session)?,
                Action::KillUi => self.kill_ui(),
                Action::Open => self.keeper.send(Task::Open)?,
                Action::ForgetViews => self.forgets_views = true,
                Action::CloseStore => {
                    self.hush_notes();
                    self.enforce(None);
                    let active = self.take_active();
                    self.forget_accounts();
                    self.talk.cover();
                    // Перемкнули й одразу заблокували: вибір мусить пережити блокування.
                    if let Some(wanted) = self.wanted.take() {
                        self.keeper.send(Task::SetLock(wanted))?;
                    }
                    if let Some(wanted) = self.wanted_direct.take() {
                        self.keeper.send(Task::SetDirect(wanted))?;
                    }
                    if let Some(wanted) = self.safety.close() {
                        self.keeper.send(wanted)?;
                    }
                    for wanted in self.system.close() {
                        self.keeper.send(wanted)?;
                    }
                    if let Some(active) = active {
                        self.keeper.send(active)?;
                    }
                    let places = std::mem::take(&mut self.left_places);
                    if !places.is_empty() {
                        self.keeper.send(Task::Places(places))?;
                    }
                    if let Some(wanted) = self.wanted_theme.take() {
                        self.keeper.send(Task::SetTheme(wanted))?;
                    }
                    if let Some(wanted) = self.wanted_motion.take() {
                        self.keeper.send(Task::SetMotion(wanted))?;
                    }
                    // «Очистити» й одразу заблокувати — теж очистити.
                    if let Some(Caching { limit, clear }) = self.wanted_cache.take() {
                        self.keeper.send(Task::Cache { limit, clear })?;
                    }
                    let mut designs = std::mem::take(&mut self.designs);
                    if let Some(wanted) = designs.take_wanted() {
                        self.keeper.send(Task::SetDesign(wanted))?;
                    }
                    if let Some(wanted) = self.wanted_lock_look.take() {
                        self.keeper.send(Task::SetLockLook(wanted))?;
                    }
                    if designs.has_fallen() {
                        self.keeper.send(Task::PauseDesign)?;
                    }
                    self.close_by = after(CLOSE);
                    self.keeper.send(Task::Close {
                        online: self.listens,
                        views: !std::mem::take(&mut self.forgets_views),
                    })?;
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
                    if let Some(route) = self.system.route_wanted() {
                        self.net.order(Order::Route(route));
                    }
                    self.silence(true);
                }
                Action::StopNetwork | Action::WipeOnline => {
                    self.shut_slits()?;
                    self.silence(false);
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
                self.key_gone = refusal(why) == Refusal::ChipGone;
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
                (self.dead, self.key_gone) = (false, false);
                self.notes.clear();
                // Пароль щойно ввели: людина перед вікном, доки воно не скаже інакше.
                self.blurred = false;
                let settings = welcome.settings;
                self.server = std::mem::replace(&mut welcome.server, ServerActions::NONE);
                let residents = std::mem::take(&mut welcome.accounts);
                let active = welcome.active.take();
                self.direct = welcome.direct;
                self.system.now = std::mem::replace(&mut welcome.system, Settings::NONE);
                self.safety.erase_after = welcome.erase_after;
                self.safety.reminds = welcome.reminds;
                self.theme = welcome.theme;
                self.motion = welcome.motion;
                let design = std::mem::take(&mut welcome.design);
                self.designs = Designs::opened(&design, welcome.design_paused);
                self.session = Some(welcome);
                self.enforce(Some(settings));
                let who = residents.iter().filter(|own| !own.reserve);
                let who = who.map(|own| (own.seat, (own.account.dc, own.account.user_id)));
                self.net.reseat(who.collect());
                if self.screen == Screen::Setup {
                    // Щойно створене сховище починає зі стандартного вигляду, і файл уже прибрано.
                    self.lock_look.clear();
                }
                // Після прощання з попереднім профілем: його дії машина ставить у чергу першими.
                self.step(Event::Opened(settings))?;
                self.open_accounts(residents, active)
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
                self.lock_look.clear();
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
            Report::System(setting, done) => self.system_saved(setting, done),
            Report::Guarded(done) => self.guarded(done),
            Report::ErasesAfter(after) => self.erases_after(after),
            Report::SecretKeys(keys) => {
                if let Some(session) = &mut self.session {
                    session.secret_keys = keys;
                }
                self.tell_status()
            }
            // Прибирання дійшло до межі, яку людина вибрала щойно.
            Report::Trimmed { used, limit, full } => {
                if self.wanted_cache.is_some() || self.in_force.is_none() {
                    return Ok(());
                }
                self.tell(&ToUi::File(FileNews::Cache { used, limit, full }))
            }
            Report::Cache { used, limit, full } => {
                self.asked = false;
                let stale = self.wanted_cache.is_some();
                self.save_wanted()?;
                if stale || self.in_force.is_none() {
                    return Ok(());
                }
                self.tell(&ToUi::File(FileNews::Cache { used, limit, full }))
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
            Report::Motion(saved) => {
                self.asked = false;
                self.motion = saved.unwrap_or(self.motion);
                let stale = self.wanted_motion.is_some();
                self.save_wanted()?;
                if stale || self.in_force.is_none() {
                    return Ok(());
                }
                self.tell(&ToUi::Scene(SceneNews::Motion(self.motion)))
            }
            Report::LockLook(record) => {
                self.asked = false;
                self.lock_look = record;
                let stale = self.wanted_lock_look.is_some();
                self.save_wanted()?;
                if stale || self.in_force.is_none() {
                    return Ok(());
                }
                self.tell_lock_look()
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
            Report::Closed(places) => {
                for (seat, place) in places {
                    self.slits.push(seat);
                    if self.listens {
                        self.net.at(seat, Act::Letters(Some(place)));
                    }
                }
                self.match_slits()?;
                self.session = None;
                self.close_by = None;
                // Вибір — теж із профілю: екран пароля його не показує.
                self.theme = ThemeChoice::default();
                self.motion = Motion::default();
                // Секретів у закритого ядра немає. Є — хтось забув їх відпустити, і стерти їх
                // може лише новий образ.
                let forgotten = self.arena.in_use() != 0;
                self.step(Event::Closed)?;
                if forgotten && self.machine.awaits_password() {
                    self.end = Some(End::Restart(None));
                }
                Ok(())
            }
            Report::Letters(seat, kept) => {
                let act = if kept { Act::Kept } else { Act::Letters(None) };
                self.net.at(seat, act);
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
            Report::Chip { min_chars, places } => {
                self.asked = false;
                if self.screen != Screen::Setup {
                    return Ok(());
                }
                self.tell(&ToUi::System(SystemNews::Chip { min_chars, places }))
            }
            Report::Erased { old_opens } => {
                self.lock_look.clear();
                self.step(Event::Erased {
                    header_left: old_opens,
                })
            }
            Report::NotErased => self.step(Event::EraseFailed),
            // Профіль уже закривають — нема й кому: потік мережі вийшов із незаписаного сам.
            Report::AccountSaved(..) if self.in_force.is_none() => Ok(()),
            // Людина пішла з входу, поки він записувався: мережа вийшла, тож і запису не місце.
            Report::AccountSaved(seat, Saved::Done(..)) if !self.seats().contains(&seat) => {
                self.keeper.send(Task::RemoveAccount(seat))
            }
            Report::AccountSaved(seat, saved) => self.at(seat, |own| own.account_saved(saved)),
            Report::Chat {
                seat,
                to,
                epoch,
                answer,
                unread,
            } => {
                if to == Whom::Asked {
                    self.asked = false;
                }
                self.save_wanted()?;
                self.at(seat, |own| {
                    if to == Whom::Applied {
                        own.me.desk.applying = false;
                    }
                    if let Some(unread) = unread {
                        own.counted(unread);
                    }
                    own.answer(epoch, answer)
                })
            }
            Report::File((seat, job), shelved) => self.at(seat, |own| {
                own.me.files.shelved(job, shelved);
                Ok(())
            }),
            Report::Posted(posted, job) => {
                self.report(*posted)?;
                self.report(Report::File(job, Shelved::Sent))
            }
            Report::Follow(seat, follow) => self.at(seat, |own| {
                own.me.desk.applying = false;
                if own.me.desk.epoch.is_some() {
                    own.follow(Some(follow));
                }
                Ok(())
            }),
            #[cfg(feature = "dev")]
            Report::Note(text) => {
                self.asked = false;
                self.save_wanted()?;
                self.tell(&ToUi::Note(text))
            }
        }
    }

    /// Після цього в потоці мережі не лишається постійних ключів; `online` — хто може, лишається на
    /// зв'язку. Не сталося за [`QUIET`] — ядро береться за свіжий образ.
    fn silence(&mut self, online: bool) {
        self.net.hush(online);
        self.silences = self.silences.saturating_add(1);
        self.quiet_by = after(QUIET);
        self.forget_accounts();
    }

    fn close_opener(&mut self) {
        if let Some((opener, _)) = self.opener.take() {
            self.killed.push(opener.kill());
        }
    }

    /// Просить портал відкрити сайт. Попереднє, на яке він ще не відповів, кидає: одного вікна
    /// вибору браузера досить.
    fn open_link(&mut self, link: LinkInfo) -> Result<(), Fatal> {
        // Це новий процес і вікно браузера: зламаний UI засипав би ними екран (`AUDIT.md` S131).
        if self.opener_rest.is_some_and(|rest| Instant::now() < rest) {
            return self.tell_link(link, LinkStep::Failed);
        }
        self.opener_rest = after(DIALOG_REST);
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

    /// Починає чати акаунта, якого мережа вже має. Не прочитались — чатів не буде, доки профіль
    /// не відкриють знову.
    fn follow(&mut self, follow: Option<Follow>) {
        let Some(mut follow) = follow else {
            return;
        };
        let loads = std::mem::take(&mut follow.loads);
        let Tenant {
            seat, desk, files, ..
        } = &mut self.me;
        desk.epoch = Some(follow.epoch);
        desk.batches.clear();
        desk.present = None;
        files.follow(&mut follow.snapshot.outbox, loads);
        self.net.at(*seat, Act::Follow(Box::new(follow)));
        self.present();
    }

    fn active(&mut self) {
        self.enforce(self.in_force);
        self.blurred = false;
        self.noticed();
        self.present();
    }

    /// Людина тут, у показаному акаунті: сервер мусить знати, але не щосекунди. В інших її немає.
    fn present(&mut self) {
        let fresh = |at: Instant| at.elapsed() < PRESENT;
        let desk = &mut self.me.desk;
        if let Some(epoch) = desk.epoch
            && self.me.seat == self.shown
            && !self.blurred
            && !desk.present.is_some_and(fresh)
        {
            desk.present = Some(Instant::now());
            let _ = self.net.work(self.me.seat, epoch, Work::Presence(true));
        }
    }

    /// Віддає UI й мережі те, що відповіло сховище. Профіль уже закривають — нікому: новий процес
    /// UI — це екран блокування.
    fn answer(&mut self, epoch: u32, answer: Answer) -> Result<(), Fatal> {
        if self.in_force.is_none() || self.me.desk.epoch.is_none() {
            return Ok(());
        }
        self.ring(answer.rings, &answer.calm);
        self.me.desk.stale |= answer.list;
        let mut once = answer.once;
        for new in answer.loads {
            self.me.files.load(new);
        }
        let mut lost = false;
        for work in answer.works {
            match &work {
                Work::Send(out) => {
                    let once = once.take_if(|(random, _)| *random == out.random);
                    self.me.files.send(out, once.map(|(_, bytes)| bytes));
                }
                Work::Cancel(random) => self.me.files.settled(*random),
                _ => {}
            }
            let asked = match &work {
                Work::Edit { chat, id, .. } => Some((*chat, (*id).into())),
                Work::Delete { chat, .. } => Some((*chat, 0)),
                _ => None,
            };
            let (posting, unsaid) = (work.posting(), work.lost());
            if !self.net.work(self.me.seat, epoch, work) {
                lost = true;
                if let Some(told) = unsaid {
                    self.keeper.send(Task::Told(self.me.seat, vec![told]))?;
                } else if let Some(number) = posting {
                    self.refuse_post(number)?;
                }
                if let Some((chat, edit)) = asked {
                    self.refuse_chat(chat, edit)?;
                }
            }
        }
        if lost {
            self.keeper.send(Task::Restart(self.me.seat))?;
        }
        // Поки ядро вирішувало, на екрані міг опинитись інший акаунт: чужого посилання не відкриваємо.
        if let Some(link) = answer.open.filter(|_| self.me.seat == self.shown) {
            self.open_link(link)?;
        }
        if let Some(Songs { chat, id, list }) = answer.songs
            && self.me.seat == self.shown
        {
            self.player.songs(chat, id, list);
        }
        let mut tell = answer.tell;
        if self.me.seat != self.shown {
            let notice = |told: &mut ToUi| matches!(told, ToUi::Talk(TalkNews::Notice(_)));
            let notices = &mut self.me.desk.notices;
            notices.extend(tell.extract_if(.., notice));
            notices.truncate(NOTICES_MAX);
        }
        tell.iter().try_for_each(|told| self.tell(told))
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

    /// Нове відкладене чи опитування далі ядра не пішло.
    fn refuse_post(&mut self, number: u32) -> Result<(), Fatal> {
        let why = Some(ChatRefusal::TooMany);
        self.tell(&ToUi::Duty(DutyNews::Posted(Posted { number, why })))
    }

    /// Дає сховищу наступне: одне прохання UI на всіх і по одному пакету змін на акаунт.
    fn serve_chats(&mut self) -> Result<(), Fatal> {
        if self.in_force.is_none() {
            return Ok(());
        }
        for seat in self.seats() {
            self.at(seat, Self::serve_desk)?;
        }
        self.serve_list()
    }

    fn serve_desk(&mut self) -> Result<(), Fatal> {
        let seat = self.me.seat;
        let desk = &mut self.me.desk;
        if !desk.applying
            && let Some(batch) = desk.batches.pop_front()
        {
            desk.applying = true;
            self.keeper.send(Task::Apply(seat, batch))?;
        }
        if self.asked {
            return Ok(());
        }
        // Новий список — коли UI прочитав попередній: у жвавому акаунті він змінюється частіше,
        // ніж його встигають показати.
        let reads = self.ui.as_ref().is_some_and(|ui| !ui.has_queued());
        let ask = desk.asks.pop_front().or_else(|| {
            let (view, first, count) = desk.window.filter(|_| desk.stale && reads)?;
            desk.stale = false;
            Some(Ask::List { view, first, count })
        });
        if let Some(ask) = ask {
            self.asked = true;
            self.keeper.send(Task::Chat(seat, Box::new(ask)))?;
        }
        Ok(())
    }

    fn serve_player(&mut self) -> Result<(), Fatal> {
        self.player
            .turn(self.ui.as_ref().is_some_and(|ui| !ui.has_queued()));
        self.killed.extend(self.player.take_killed());
        self.act()
    }

    /// Робить усе, що просить програвач. Лише для акаунта на екрані: грає й пише тільки він.
    fn act(&mut self) -> Result<(), Fatal> {
        if self.me.seat != self.shown {
            return Ok(());
        }
        while let Some(act) = self.player.next() {
            match act {
                player::Act::Fetch { chat, id, need } => self.me.files.play(chat, id, need),
                player::Act::Leave { chat, id } => self.me.files.unplay(chat, id),
                player::Act::Tell(news) => self.tell(&ToUi::Play(news))?,
                player::Act::Show(news, frames) => {
                    let news = ToUi::Play(news);
                    let failed = |ui: &mut Ui| ui.give(&news, vec![frames]).is_err();
                    if self.ui.as_mut().is_some_and(failed) {
                        self.ui_lost()?;
                    }
                }
                player::Act::Lens(ring) => {
                    let news = ToUi::Studio(StudioNews::Lens);
                    let failed = |ui: &mut Ui| ui.give(&news, vec![ring]).is_err();
                    if self.ui.as_mut().is_some_and(failed) {
                        self.ui_lost()?;
                    }
                }
                player::Act::Studio(news) => self.tell(&ToUi::Studio(news))?,
                player::Act::Songs { chat, id } => self.ask(Ask::Songs { chat, id })?,
                player::Act::Heard { chat, id } => self.ask(Ask::Heard { chat, id })?,
                player::Act::Film { chat, id, need } => self.me.files.film(chat, id, need),
                player::Act::Unfilm { chat, id } => self.me.files.unfilm(chat, id),
                player::Act::Read {
                    film,
                    tape,
                    from,
                    len,
                } => self.me.files.read(film, tape, from, len),
                player::Act::Unread { film } => self.me.files.unread(film),
                player::Act::Covered { job, shot } => {
                    self.me.files.covered(job, shot.map(|shot| *shot));
                }
                // Цього програвач назовні не віддає: убиває сам.
                player::Act::Bury(child) => self.killed.push(child),
            }
        }
        self.killed.extend(self.player.take_killed());
        Ok(())
    }

    /// Записане голосове — у чергу того акаунта, де його записали. Дорогу туди може тримати
    /// попередній файл: тоді — згодом.
    fn post_voice(&mut self) {
        let seat = self.me.seat;
        if let Some((envelope, voice)) = self.player.ready(seat)
            && let Err(voice) = self.me.files.send_voice(envelope.clone(), voice)
        {
            self.player.keep(seat, envelope, voice);
        }
    }

    /// Робить усе, що просять файли в дорозі: по шматку на роботу, далі — чекати на відповіді.
    fn serve_files(&mut self) -> Result<(), Fatal> {
        while let Some(((seat, job), outcome)) = self.outside.next()? {
            if seat == Seat::NOBODY {
                self.design_read(job, outcome)?;
                continue;
            }
            self.at(seat, |own| {
                own.me.files.outcome(job, outcome);
                Ok(())
            })?;
        }
        // Діалог — про того, хто на екрані, або про дизайн: разом з акаунтом зникає й він.
        if let Some(choice) = self.dialog.as_mut().and_then(Dialog::next) {
            self.end_dialog();
            if self.design_pick == Some(Pick::Dialog) {
                self.design_chosen(choice)?;
            } else {
                self.me.files.chosen(choice);
            }
        }
        self.seats()
            .into_iter()
            .try_for_each(|seat| self.at(seat, Self::serve_jobs))
    }

    fn serve_jobs(&mut self) -> Result<(), Fatal> {
        loop {
            if self.in_force.is_none() || self.me.desk.epoch.is_none() {
                return Ok(());
            }
            self.post_voice();
            // Шматок картинки — лише коли UI прочитав попередній: інакше черга росла б, скільки
            // важить картинка.
            let free = self.ui.as_ref().is_some_and(|ui| !ui.has_queued());
            self.me.files.turn(free, self.system.loads_wanted());
            let mut idle = true;
            while let Some(what) = self.me.files.next() {
                idle = false;
                self.carry_out(what)?;
            }
            if idle || self.ui.is_none() {
                return Ok(());
            }
        }
    }

    fn carry_out(&mut self, what: Do) -> Result<(), Fatal> {
        let seat = self.me.seat;
        match what {
            Do::Shelf(job, shelf) => {
                let task = Task::File((seat, job), Box::new(shelf));
                self.keeper.send(task)
            }
            Do::Net(piece) => {
                self.net.piece(seat, piece);
                Ok(())
            }
            Do::Outside(job, errand) => {
                self.outside.send((seat, job), errand);
                Ok(())
            }
            Do::Tell(news) => self.tell(&ToUi::File(news)),
            Do::Hang(news) => self.tell(&ToUi::Scene(news)),
            Do::VoiceSent(trouble) => {
                self.player.sent(seat, seat == self.shown, trouble);
                self.act()
            }
            // Номери чатів у різних акаунтів однакові: чуже програвач узяв би за своє.
            Do::Cover { .. }
            | Do::NoCover
            | Do::Trimmed { .. }
            | Do::Play(_)
            | Do::NotPlayed { .. }
            | Do::Film(_)
            | Do::NotFilmed { .. }
            | Do::Part { .. }
                if seat != self.shown =>
            {
                Ok(())
            }
            Do::Play(reel) => {
                self.player.take(*reel);
                self.act()
            }
            Do::NotPlayed { chat, id, why } => {
                self.player.no_file(chat, id, why);
                self.act()
            }
            Do::Film(print) => {
                self.player.film(&print);
                self.act()
            }
            Do::NotFilmed { chat, id, why } => {
                self.player.no_film(chat, id, why);
                self.act()
            }
            Do::Part {
                film,
                from,
                part,
                fresh,
            } => {
                self.player.part(film, from, part, fresh);
                self.act()
            }
            Do::Cover {
                job,
                place,
                size,
                part,
            } => {
                self.player.cover(job, place, size, part);
                self.act()
            }
            Do::Trimmed { place, part } => {
                self.tell(&ToUi::Studio(StudioNews::Trimmed { place, part }))
            }
            Do::NoCover => {
                self.player.uncover();
                self.act()
            }
            Do::Work(work) => {
                let epoch = self.me.desk.epoch;
                let sent = epoch.is_some_and(|epoch| self.net.work(seat, epoch, work));
                // Без цього повідомлення чекало б на свій файл вічно.
                if sent {
                    Ok(())
                } else {
                    self.keeper.send(Task::Restart(seat))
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
                self.miss_design()?;
                let want = match &wish {
                    Wish::Save(name) => Want::Save { name },
                    Wish::Open { many } => Want::Open { many: *many },
                };
                match Dialog::open(&want) {
                    Ok(dialog) => self.dialog = Some(dialog),
                    Err(Lost) => self.me.files.chosen(Choice::Failed),
                }
                Ok(())
            }
        }
    }

    /// Ставить прохання в чергу. Нове того самого виду заступає старе, а дій понад
    /// [`ASKS_MAX`] не беремо: зламаний UI засипав би пам'ять.
    fn ask(&mut self, ask: Ask) -> Result<(), Fatal> {
        let asks = &mut self.me.desk.asks;
        outdate(asks, &ask);
        if asks.len() < ASKS_MAX {
            asks.push_back(ask);
            return Ok(());
        }
        if let Some(number) = ask.posting() {
            self.refuse_post(number)?;
        }
        if let Some(missed) = ask.missed() {
            self.tell(&missed)?;
        }
        if let Ask::Songs { chat, id } = ask {
            self.player.no_songs(chat, id);
        }
        let edit = ask.edit();
        ask.chat()
            .map_or(Ok(()), |chat| self.refuse_chat(chat, edit))
    }

    /// Що UI хоче від чатів. Акаунта вже немає — нічого: повідомлення запізнилось.
    fn chat(&mut self, message: &ToCore<'_>) -> Result<(), Fatal> {
        let (true, Some(epoch)) = (self.screen == Screen::Session, self.me.desk.epoch) else {
            return Ok(());
        };
        let mut ask = match *message {
            ToCore::Chats { view, first, count } => {
                self.me.desk.window = Some((view, first, count));
                self.me.desk.stale = true;
                return Ok(());
            }
            ToCore::Typing { chat } => {
                let fresh = |at: Instant| at.elapsed() < TYPING;
                if !self.me.desk.typing.is_some_and(fresh) {
                    self.me.desk.typing = Some(Instant::now());
                    let room = self.me.desk.shown(chat);
                    let _ = self.net.work(self.me.seat, epoch, Work::Typing(room));
                }
                return Ok(());
            }
            ToCore::OpenChat { chat, at } => Ask::Open {
                room: chat.into(),
                at,
                peek: false,
            },
            ToCore::Warm(WarmAsk::Place(spot)) => {
                // Запізніле: розмову вже закрито. Про невідкриту UI не каже нічого.
                let room = places::room_of(spot);
                if self.me.desk.room.is_some_and(|open| open.is_same(room)) {
                    self.me.desk.places.stand(spot);
                }
                return Ok(());
            }
            ToCore::CloseChat => Ask::Close,
            ToCore::Page { chat, from, newer } => Ask::Page { chat, from, newer },
            ToCore::Send {
                chat,
                topic,
                reply,
                quiet,
                marks,
                text,
            } => Ask::Send {
                room: Room { chat, topic },
                reply,
                quiet,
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
            ToCore::Act(ActAsk::Replace {
                chat,
                id,
                marks,
                text,
            }) => {
                self.me.files.replace((chat, id), text, marks);
                return Ok(());
            }
            ToCore::Act(ask) => ask.into(),
            ToCore::Delete { chat, id, for_all } => Ask::Delete {
                chat,
                ids: vec![id],
                for_all,
            },
            ToCore::Reach(ask) => ask.into(),
            ToCore::Scene(SceneAsk::Photo { wall }) => {
                self.me.files.ask_wall(wall);
                return Ok(());
            }
            ToCore::Scene(ask) => match Dressing::of(ask) {
                Some(dressing) => Ask::Scene(dressing),
                None => return Ok(()),
            },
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
            ToCore::Panel(ask) => return self.panel(ask),
            ToCore::Studio(StudioAsk::Loads(rules)) => return self.set_loads(rules),
            ToCore::Studio(StudioAsk::Trim { place, from, to }) => {
                self.me.files.trim(place, from, to);
                return Ok(());
            }
            ToCore::Studio(StudioAsk::Round) => {
                self.player.round(self.me.seat, self.talk.is_on());
                return self.act();
            }
            ToCore::Studio(StudioAsk::Music(ask)) => {
                self.player.music(ask);
                return self.act();
            }
            ToCore::File(FileAsk::SetCache(limit)) => return self.cache(Some(limit), &[]),
            ToCore::File(FileAsk::ClearCache(kind)) => {
                let kinds = match &kind {
                    Some(kind) => std::slice::from_ref(kind),
                    None => &CACHE_KINDS,
                };
                return self.cache(None, kinds);
            }
            ToCore::File(FileAsk::AskCache) => return self.cache(None, &[]),
            ToCore::File(ask) => {
                if matches!(ask, FileAsk::OpenOnce { .. } | FileAsk::CloseOnce) {
                    self.player.close_once(self.me.files.once());
                    self.act()?;
                }
                if matches!(ask, FileAsk::Unpick) {
                    self.forget_parcel();
                }
                let chat = match ask {
                    FileAsk::SendPicked { chat, .. } => chat,
                    _ => 0,
                };
                let topic = self.me.desk.shown(chat).topic;
                self.me.files.ask(ask, topic);
                return Ok(());
            }
            ToCore::Play(ask) => {
                let chat = match ask {
                    PlayAsk::SendRecord { chat, .. } => chat,
                    _ => 0,
                };
                let topic = self.me.desk.shown(chat).topic;
                self.player.ask(self.me.seat, ask, topic);
                return self.act();
            }
            _ => return Ok(()),
        };
        match &mut ask {
            Ask::Open { room, at, .. } => {
                self.come_to(*room, at)?;
                self.me.files.attend(Some(room.chat));
            }
            Ask::Close => {
                self.me.desk.room = None;
                self.me.files.attend(None);
            }
            _ => {}
        }
        self.ask(ask)
    }

    /// Розмову відкривають. Без місця (`at` — 0) вона стає там, де людина спинилась; а в уже
    /// відкритій це означає «до кінця».
    fn come_to(&mut self, room: Room, at: &mut i64) -> Result<(), Fatal> {
        let desk = &mut self.me.desk;
        let fresh = !desk.room.replace(room).is_some_and(|old| old.is_same(room));
        let Some(place) = desk.places.of(room).filter(|_| fresh && *at == 0) else {
            return Ok(());
        };
        *at = place.id.into();
        self.tell(&ToUi::Warm(WarmNews::Stood(place)))
    }

    fn news(&mut self, seat: Seat, news: News) -> Result<(), Fatal> {
        let news = match news {
            News::Quiet { held, parting } => {
                self.silences = self.silences.saturating_sub(1);
                self.held = held;
                if parting {
                    self.parting_by = after(FAREWELL);
                }
                if self.silences == 0 {
                    self.quiet_by = None;
                    self.hung = false;
                }
                self.match_slits()?;
                return self.stay_or_exit();
            }
            // Розмова триває й тоді, коли профіль закривають, а новини вбитої мають стару мітку.
            News::Call(tag, what) => {
                let stage = match &*what {
                    CallDo::Show(shown) => Some((shown.stage, shown.peer.user)),
                    _ => None,
                };
                let rings = self.talk.news(tag, *what);
                // «Дзвонять» — лише від дзвінка, який ще діє; «уже ні» не зашкодить і запізніле.
                if let Some((stage, user)) =
                    stage.filter(|(stage, _)| rings || *stage != CallStage::Incoming)
                {
                    self.call_is(stage, (tag, user));
                }
                // Вікно закрито, а дзвонять: показати хоча б екран блокування.
                return if rings { self.come_back() } else { Ok(()) };
            }
            News::Caller { tag, user, name } => {
                self.calls((tag, user), &name);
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
            News::Letters(letters) => self.keeper.send(Task::Letters(seat, letters)),
            News::Stirred { loud } => {
                self.stirred(loud);
                Ok(())
            }
            News::Expired => {
                self.held.retain(|own| *own != seat);
                self.match_slits()?;
                self.stay_or_exit()
            }
            // Акаунт, якого тут не лишили ([`crate::keeper::Saved::Same`]), нарешті вийшов.
            News::LoggedOut(_) if !self.seats().contains(&seat) => {
                self.net.leave(seat);
                Ok(())
            }
            news => self.at(seat, |own| own.account_news(news)),
        }
    }

    /// Новина про акаунт, для якого ядро зараз працює.
    fn account_news(&mut self, news: News) -> Result<(), Fatal> {
        match news {
            News::Link(link) => {
                self.me.link = link;
                self.tell(&ToUi::Link(link))
            }
            News::Login(step) => {
                self.me.typed = 0;
                self.me.stage = Stage::Login(step.clone());
                self.tell(&ToUi::Login(step))
            }
            News::Refused { why, wait } => {
                self.me.typed = 0;
                self.tell(&ToUi::LoginRefused { why, wait })
            }
            News::LoggedIn(account) => self.logged_in(account),
            News::Batch(batch) => {
                let Tenant { desk, files, .. } = &mut self.me;
                if desk.epoch != Some(batch.epoch) {
                    return Ok(());
                }
                for change in &batch.changes {
                    if let Change::Sent { random, .. } | Change::SendFailed { random } = change {
                        files.settled(*random);
                    }
                }
                let last = desk.batches.back_mut();
                let last = last.filter(|last| last.epoch == batch.epoch);
                match last.filter(|last| last.changes.len() < CHANGES_MAX) {
                    // Одним записом: на диск — раз, а порядок той самий.
                    Some(last) => last.changes.extend(batch.changes),
                    None => desk.batches.push_back(batch),
                }
                Ok(())
            }
            News::Told { epoch, told } if self.me.desk.epoch == Some(epoch) => {
                for told in &told {
                    if let Told::Again(random) = told {
                        self.me.files.again(*random);
                    }
                }
                self.keeper.send(Task::Told(self.me.seat, told))
            }
            // Синхронізація вже інша, але відповідь на набране — та сама: іншої UI не дочекається.
            News::Told { told, .. } => {
                let mut kept = Vec::new();
                for told in told {
                    match told {
                        Told::Duty(told) => {
                            if let DutyTold::Posted { number, why } = *told {
                                self.tell(&ToUi::Duty(DutyNews::Posted(Posted { number, why })))?;
                            }
                        }
                        // Те саме про кнопки й запити до ботів: удруге їх не питають.
                        told @ Told::Reach(_) => kept.push(told),
                        _ => {}
                    }
                }
                if kept.is_empty() {
                    return Ok(());
                }
                self.keeper.send(Task::Told(self.me.seat, kept))
            }
            News::Devices(devices) => self.devices(devices),
            News::DeviceRefused { why, wait } => self.devices_refused(why, wait),
            News::TwoFactor { missing } => self.two_factor(missing),
            News::Privacy { now, refused } => self.privacy(now, refused),
            News::Me { name, premium } => self.renamed(name, premium),
            News::LoggedOut(why) => self.signed_out(why),
            News::Passed(job, passed) => {
                self.me.files.passed(job, passed);
                Ok(())
            }
            News::Line(dc, key) if self.me.saved => {
                self.keeper.send(Task::SaveLine(self.me.seat, dc, key))
            }
            News::Line(..)
            | News::Letters(_)
            | News::Stirred { .. }
            | News::Expired
            | News::Quiet { .. }
            | News::Call(..)
            | News::Caller { .. } => Ok(()),
        }
    }

    /// Листів більше не буде: заблоковане ядро не мусить пам'ятати, де на диску скриньки.
    fn shut_slits(&mut self) -> Result<(), Fatal> {
        self.listens = false;
        self.slits.clear();
        self.keeper.send(Task::ShutSlit(None))
    }

    /// Те саме про тих, хто на зв'язку не лишився. Хто лишився, відомо, лише коли потік мережі
    /// затих.
    fn match_slits(&mut self) -> Result<(), Fatal> {
        if self.silences > 0 {
            return Ok(());
        }
        let (held, listens) = (&self.held, self.listens);
        let gone = |seat: &mut Seat| !listens || !held.contains(seat);
        for seat in self.slits.extract_if(.., gone) {
            self.keeper.send(Task::ShutSlit(Some(seat)))?;
        }
        Ok(())
    }

    /// Ядру без вікна й без зв'язку робити нічого.
    fn stay_or_exit(&mut self) -> Result<(), Fatal> {
        if self.away && self.held.is_empty() {
            return self.exit();
        }
        Ok(())
    }

    /// Вікно закрито. Акаунт є й профіль блокується онлайн — ядро лишається у фоні, інакше не
    /// приходили б дзвінки.
    fn window_closed(&mut self) -> Result<(), Fatal> {
        let online = |now: LockSettings| now.mode == LockMode::Online;
        let stays = match self.screen {
            Screen::Session if self.in_force.is_some() => {
                self.in_force.is_some_and(online) && self.has_account()
            }
            // Заблоковано чи саме блокується: вікно стоїть і тоді, тож закрити його встигають. Чи
            // лишився зв'язок, ще невідомо — вирішить `stay_or_exit`.
            Screen::Session | Screen::Lock => {
                (!self.held.is_empty() || self.silences > 0) && self.busy.is_none()
            }
            Screen::Setup => false,
        };
        if !stays {
            return self.exit();
        }
        self.away = true;
        // Говорити без вікна — це мікрофон, про який нічого не нагадує.
        self.talk.hang_up();
        self.kill_ui();
        self.close_window();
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
        self.step(Event::Lock(LockTrigger::User))?;
        if self.ui.is_none() {
            // Порожнє вікно, доки закривається база, — ні до чого.
            self.close_window();
        }
        Ok(())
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
            .or_else(|| self.wanted_motion.take().map(Task::SetMotion))
            .or_else(|| self.designs.take_wanted().map(Task::SetDesign))
            .or_else(|| self.wanted_lock_look.take().map(Task::SetLockLook))
            .or_else(|| {
                let Caching { limit, clear } = self.wanted_cache.take()?;
                if !clear.is_empty() {
                    self.me.files.forget_copies(&clear);
                }
                Some(Task::Cache { limit, clear })
            });
        let task = task.or_else(|| self.safety.next());
        let task = task.or_else(|| self.system.next());
        let Some(task) = task else {
            return Ok(());
        };
        self.asked = true;
        self.keeper.send(task)
    }

    fn tell_design(&mut self) -> Result<(), Fatal> {
        let news = self.designs.news(Instant::now());
        self.tell_all(&ToUi::Look(news))
    }

    fn tell_lock_look(&mut self) -> Result<(), Fatal> {
        let record = self.lock_look.clone();
        self.tell_all(&ToUi::Look(LookNews::Lock(record)))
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
            LookAsk::Lock(record) => {
                self.wanted_lock_look = Some(record.to_vec());
                return self.save_wanted();
            }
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
        self.tell_all(&ToUi::Look(LookNews::NotPicked(why)))
    }

    /// Діалог закрили ми самі: екран дизайну чекав би на файл вічно.
    fn miss_design(&mut self) -> Result<(), Fatal> {
        let asked = self.design_pick.take_if(|pick| *pick == Pick::Dialog);
        asked.map_or(Ok(()), |_| self.no_design(FileTrouble::Cancelled))
    }

    fn design_chosen(&mut self, choice: Choice) -> Result<(), Fatal> {
        self.design_pick = None;
        match choice {
            // Кількох портал тут не пропонує.
            Choice::Chosen(paths) => {
                let Some(path) = paths.into_iter().next() else {
                    return self.no_design(FileTrouble::Failed);
                };
                self.design_job = self.design_job.wrapping_add(1);
                self.design_pick = Some(Pick::Reading(self.design_job));
                let most = DESIGN_MAX;
                let job = (Seat::NOBODY, self.design_job);
                self.outside.send(job, Errand::Take { path, most });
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
            Outcome::Read(bytes) => self.tell_all(&ToUi::Look(LookNews::Picked(bytes))),
            Outcome::Failed(why) => self.no_design(trouble(why)),
            _ => Ok(()),
        }
    }

    /// Прохання про забрані файли: поки сховище зайняте, наступні додаються до того, що чекає.
    fn cache(&mut self, limit: Option<CacheLimit>, kinds: &[CacheKind]) -> Result<(), Fatal> {
        let mut old = self.wanted_cache.take().unwrap_or_default();
        old.clear.retain(|kind| !kinds.contains(kind));
        old.clear.extend(kinds);
        self.wanted_cache = Some(Caching {
            limit: limit.or(old.limit),
            clear: old.clear,
        });
        self.save_wanted()
    }

    /// Каже екрану, щойно система перемкнулась на темне чи назад.
    fn serve_scheme(&mut self) -> Result<(), Fatal> {
        match self.scheme.as_ref().map(Scheme::next) {
            None | Some(Ok(None)) => Ok(()),
            Some(Ok(Some(taste))) => {
                let old = std::mem::replace(&mut self.taste, taste);
                if old.calm != taste.calm {
                    self.tell(&ToUi::Scene(SceneNews::Calm(taste.calm)))?;
                }
                if old.dark == taste.dark {
                    return Ok(());
                }
                // Вікно вже є, а намалювати в ньому ще нікому: інакше в темній системі воно
                // світилось би, доки UI стартує. Самого UI не чіпати: він уже під'єднаний.
                let color = self.curtain();
                let refused = |window: &Window| window.ground(color).is_err();
                if self.window.as_ref().is_some_and(refused) {
                    self.close_window();
                }
                self.tell(&ToUi::Look(LookNews::SystemDark(taste.dark)))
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
        if !self.net.line(self.shown, line) {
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
            CallAsk::Dial { chat, .. } if self.me.desk.epoch.is_none() || chat <= 0 => Ok(()),
            ask => {
                if matches!(ask, CallAsk::Dial { .. } | CallAsk::Answer { .. }) {
                    // Камера одна, а музику в розмові чув би й співрозмовник.
                    self.player.drop_round();
                    self.player.pause_music();
                    self.act()?;
                }
                self.talk.ask(ask);
                // Одразу: дзвонять із того акаунта, що на екрані зараз, а не після перемикання.
                for line in self.talk.take_lines() {
                    self.line(line);
                }
                Ok(())
            }
        }
    }

    fn show(&mut self, screen: Screen) -> Result<(), Fatal> {
        self.screen = screen;
        self.respawn_at = None;
        self.typed_secret = false;
        // Відкрито: доки профіль малюється, хай лишається те, що було, а не порожнє вікно.
        let kept = |window: &Window| window.keep().is_ok();
        if screen == Screen::Session && self.window.as_ref().is_some_and(kept) {
            self.end_ui();
        } else {
            self.kill_ui();
        }
        if self.exit_by.is_some() || self.end.is_some() || self.away {
            return Ok(());
        }
        if screen == Screen::Lock && self.silences > 0 {
            // Покаже `keep_ui`, щойно потік мережі затихне.
            self.respawn_at = Some(Instant::now());
            return Ok(());
        }
        match self.start_ui() {
            Ok(ui) => {
                self.ui = Some(ui);
                Ok(())
            }
            Err(Lost) => self.ui_lost(),
        }
    }

    /// Свіжий UI-процес у тому самому вікні.
    fn start_ui(&mut self) -> Result<Ui, Lost> {
        if self.window.is_none() {
            self.window = Window::start(self.curtain())?;
        }
        let invited = self.window.as_ref().map(Window::invite).transpose();
        if invited.is_err() {
            // Не слухає — завис чи зник: наступна спроба почне з нового.
            self.close_window();
        }
        Ui::start(&self.program, &self.arena, invited?)
    }

    /// Колір вікна, в якому нікого: тло екрана блокування, тож він з'являється без спалаху.
    fn curtain(&self) -> Color {
        let standard = if self.taste.dark { DARK } else { LIGHT };
        lock_ground(&self.lock_look, self.taste.dark).unwrap_or(standard)
    }

    /// Закриває все, що показував UI, і вбиває його. Чекати на смерть процесу нема чого: вікно не його.
    fn kill_ui(&mut self) {
        self.cover();
        self.end_ui();
    }

    /// Зафарбовує вікно: від того, що показував UI, не лишається нічого.
    fn cover(&mut self) {
        let color = self.curtain();
        if self
            .window
            .as_mut()
            .is_some_and(|w| w.cover(color).is_err())
        {
            self.close_window();
        }
    }

    fn close_window(&mut self) {
        self.killed.extend(self.window.take().map(Window::kill));
    }

    /// Що сталось із вікном без нашої волі.
    fn serve_window(&mut self) -> Result<(), Fatal> {
        match self.window.as_mut().map(Window::listen) {
            Some(Ok(news)) => {
                self.dragged(news.dragging, news.dropped)?;
                if news.closing {
                    return self.window_closed();
                }
                Ok(())
            }
            // Разом із процесом зникає й вікно, хоч би що в ньому лишалось.
            Some(Err(Lost)) => {
                self.close_window();
                self.ui_lost()
            }
            None => Ok(()),
        }
    }

    fn end_ui(&mut self) {
        // Кому це несли, того вже немає; програмі, з якої тягли, про це скаже тримач.
        self.parcel = None;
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
            if self.crashes > 1 {
                // Двічі поспіль — може, річ не в UI: зламаний попередник міг зайняти в тримача всі
                // номери об'єктів (S202).
                self.close_window();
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
            // Ні текст, ні вихід не мусять дістатись акаунту, якого людина ще не бачила.
            Ok(message) if self.arriving > 0 && is_about_account(&message) => Ok(()),
            // Відповідь однакова для будь-якого пароля, бо перевірки не було.
            Ok(ToCore::Create { .. } | ToCore::Unlock { .. })
                if free && self.watch.falling_asleep() =>
            {
                self.refuse(Refusal::Failed)
            }
            Ok(ToCore::Create {
                gib,
                bind,
                password,
            }) if self.screen == Screen::Setup && free => {
                if !self.sizes().contains(&gib) {
                    return self.ui_lost();
                }
                let pepper = if bind {
                    PepperKind::Tpm2
                } else {
                    PepperKind::None
                };
                match NewPassword::new(&self.arena, password, pepper) {
                    Ok(password) => {
                        self.busy = Some(Busy::Creating);
                        self.step(Event::Password)?;
                        self.keeper.send(Task::Create {
                            password,
                            gib,
                            bind,
                        })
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
            Ok(ToCore::StartOver)
                if self.screen == Screen::Lock && (self.dead || self.key_gone) && free =>
            {
                (self.dead, self.key_gone) = (false, false);
                self.busy = Some(Busy::Checking);
                self.keeper.send(Task::IsDead)
            }
            Ok(ToCore::LogOut) if matches!(self.me.stage, Stage::Account(_)) => {
                self.typed(Act::LogOut);
                Ok(())
            }
            Ok(
                ToCore::Phone(_)
                | ToCore::Qr
                | ToCore::Code(_)
                | ToCore::CloudPassword(_)
                | ToCore::Resend
                | ToCore::Back,
            ) if !matches!(self.me.stage, Stage::Login(_)) => Ok(()),
            Ok(ToCore::Phone(phone)) => {
                self.typed(Act::Login(Input::Phone(phone.to_owned())));
                Ok(())
            }
            Ok(ToCore::Qr) => {
                self.typed(Act::Login(Input::Qr));
                Ok(())
            }
            Ok(ToCore::Code(code)) => {
                self.typed(Act::Login(Input::Code(code.to_owned())));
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
                self.typed(Act::Login(Input::Password(place)));
                self.typed_secret = true;
                Ok(())
            }
            Ok(ToCore::Resend) => {
                self.typed(Act::Login(Input::Resend));
                Ok(())
            }
            Ok(ToCore::Back) => {
                self.typed(Act::Login(Input::Back));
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
                // Свіжому вікну того самого профілю казати про них удруге нічого.
                if let Some(session) = &mut self.session {
                    session.failed_before = 0;
                }
                self.keeper.send(Task::FailuresSeen)
            }
            // Профіль може вже закриватись: тоді ні відкладати, ні блокувати нічого.
            Ok(ToCore::Active) => {
                self.active();
                Ok(())
            }
            // Перед увімкненою камерою чи відео, яке грає, людина є, хоч клавіш і не чіпає (рішення
            // власника 23/12/2026 і 24/12/2026; `SECURITY.md`, інваріант 4). Відлік іде й тепер, тож
            // вікно, що зависло, профілю відкритим не лишить. Блокування екрана не видно —
            // бездіяльність тоді єдина страховка, і її не знімає ніщо.
            Ok(ToCore::Filming) => {
                if (self.talk.films() || self.player.plays()) && self.watch.sees_lock() {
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
                self.blurred = true;
                self.absent();
                Ok(())
            }
            #[cfg(feature = "dev")]
            Ok(ToCore::PutNote(text)) if self.screen == Screen::Session && !self.asked => {
                self.asked = true;
                self.keeper.send(Task::PutNote(text.to_owned()))
            }
            Ok(ToCore::Call(ask)) => self.call(ask),
            Ok(ToCore::Guard(ask)) => self.guard(ask),
            Ok(ToCore::System(ask)) => self.system(ask),
            // Закритому профілю писати нікуди.
            Ok(ToCore::Look(_)) if self.in_force.is_none() => Ok(()),
            Ok(ToCore::Look(ask)) => self.look(ask),
            Ok(ToCore::Scene(SceneAsk::Motion(motion))) => {
                if self.in_force.is_none() {
                    return Ok(());
                }
                self.wanted_motion = Some(motion);
                self.save_wanted()
            }
            Ok(message) => self.chat(&message),
        }
    }

    /// Введене під час входу. Більше за [`TYPED_MAX`] без відповіді не береться: зламаний UI
    /// засипав би сервер запитами від імені людини.
    fn typed(&mut self, act: Act) {
        if self.me.typed < TYPED_MAX {
            self.me.typed = self.me.typed.saturating_add(1);
            self.net.at(self.me.seat, act);
        }
    }

    /// Каже новому процесу, який він екран.
    fn greet(&mut self) -> Result<(), Fatal> {
        if let Some(ui) = &mut self.ui {
            ui.greeted = true;
        }
        self.arriving = 0;
        self.told = self.status();
        let first = match (self.screen, &self.session) {
            (Screen::Setup, _) => ToUi::Setup {
                min_chars: min_chars(PepperKind::None),
                suggested: suggested_gib(self.free, min_gib()).unwrap_or(0),
                header_left: self.left.is_some(),
                sizes: self.sizes(),
            },
            (Screen::Session, Some(session)) => ToUi::Session {
                failed_before: session.failed_before,
                erase_after_lost: session.erase_after_lost,
                min_chars: min_chars(session.pepper),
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
        self.tell(&ToUi::Look(LookNews::SystemDark(self.taste.dark)))?;
        self.tell(&ToUi::Scene(SceneNews::Calm(self.taste.calm)))?;
        self.tell_lock_look()?;
        if self.screen == Screen::Session {
            self.tell(&ToUi::Scene(SceneNews::Motion(self.motion)))?;
            self.tell(&ToUi::Look(LookNews::Theme(self.theme)))?;
            self.tell_design()?;
        }
        self.tell(&first)?;
        if self.screen == Screen::Setup {
            // Чип відповідає не одразу, а екран чекати не мусить.
            self.look_at_chip(Task::LookAtChip)?;
        }
        self.talk.greet();
        if self.screen == Screen::Session {
            self.tell(&ToUi::Call(CallNews::Settings {
                direct: self.direct,
            }))?;
            self.greet_safety()?;
            self.greet_system()?;
            self.greet_account()?;
            self.greet_outcome()?;
            self.resume()?;
            self.open_noted()?;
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

    /// Каже UI про акаунт, для якого ядро зараз працює. Не він на екрані — нічого.
    fn tell(&mut self, message: &ToUi) -> Result<(), Fatal> {
        if self.me.seat != self.shown {
            return Ok(());
        }
        self.tell_all(message)
    }

    /// Каже UI, якщо він є: відповідь, що запізнилась до нового екрана, нікому не потрібна.
    fn tell_all(&mut self, message: &ToUi) -> Result<(), Fatal> {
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

/// Чи стосується прохання того акаунта, що на екрані. Нове повідомлення — про нього, доки тут не
/// сказано інакше.
const fn is_about_account(message: &ToCore<'_>) -> bool {
    #[cfg(feature = "dev")]
    if matches!(message, ToCore::PutNote(_)) {
        return false;
    }
    !matches!(
        message,
        ToCore::Hello { .. }
            | ToCore::Create { .. }
            | ToCore::Unlock { .. }
            | ToCore::StartOver
            | ToCore::Lock
            | ToCore::Bye
            | ToCore::SetLock(_)
            | ToCore::Seen
            | ToCore::Look(_)
            | ToCore::Scene(SceneAsk::Motion(_))
            | ToCore::Active
            | ToCore::Filming
            | ToCore::Focused
            | ToCore::Blurred
            // Розмова одна на всіх, і лише новий дзвінок — від когось.
            | ToCore::Call(
                CallAsk::Answer { .. }
                    | CallAsk::HangUp
                    | CallAsk::Microphone(_)
                    | CallAsk::Camera(_)
                    | CallAsk::Direct(_)
            )
            | ToCore::System(
                SystemAsk::SetProxy(_)
                    | SystemAsk::UseProxy(_)
                    | SystemAsk::ForgetProxy
                    | SystemAsk::Notify(_)
                    | SystemAsk::FreeChip { .. }
            )
            | ToCore::Studio(StudioAsk::Loads(_))
            | ToCore::Guard(
                GuardAsk::ChangePassword { .. }
                    | GuardAsk::AddDuress { .. }
                    | GuardAsk::RemoveDuress { .. }
                    | GuardAsk::CreateHidden { .. }
                    | GuardAsk::Reserve { .. }
                    | GuardAsk::Switch(_)
                    | GuardAsk::AddAccount
                    | GuardAsk::Arrived
                    | GuardAsk::Left
                    | GuardAsk::EraseAfter { .. }
                    | GuardAsk::RemindLater
            )
    )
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
        Ask::Act(new) => {
            asks.retain(|old| !matches!(old, Ask::Act(old) if new.replaces(old)));
        }
        Ask::Stock(new) => {
            asks.retain(|old| !matches!(old, Ask::Stock(old) if new.replaces(old)));
        }
        Ask::Reach(new) => {
            asks.retain(|old| !matches!(old, Ask::Reach(old) if new.replaces(old)));
        }
        Ask::Songs { .. } => asks.retain(|old| !matches!(old, Ask::Songs { .. })),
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
    fn an_empty_window_is_of_the_colour_of_the_lock_screen() {
        let standard = kg_theme::encode(&kg_theme::standard().unwrap());
        for (dark, color) in [(false, LIGHT), (true, DARK)] {
            let record = kg_theme::lock_colors(&standard, Some(dark));
            assert_eq!(lock_ground(&record, false), Some(color));
            assert_eq!(lock_ground(&record, true), Some(color));
        }
        // Своя тема — у кожному місці своя.
        let (_, contrast) = kg_theme::BUILT_IN.last().unwrap();
        let contrast = kg_theme::encode(&kg_theme::read(contrast).0.unwrap());
        let record = kg_theme::lock_colors(&contrast, None);
        assert_ne!(lock_ground(&record, false), lock_ground(&record, true));
    }

    #[test]
    fn what_was_read_in_a_topic_outlives_the_next_topic() {
        let open = |topic| {
            let room = Room { chat: 5, topic };
            Ask::Open {
                room,
                at: 0,
                peek: false,
            }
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
