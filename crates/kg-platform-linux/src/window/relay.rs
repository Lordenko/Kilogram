//! Автомат тримача вікна: переписує номери об'єктів між UI-процесом і композитором, а вікно тримає
//! сам. Без вводу-виводу: байти приходять в [`Inbox`], виходять в [`Outbox`].
//!
//! - **Вікно — наше.** Його поверхня — один піксель рівного кольору, розтягнутий на все вікно. Те,
//!   що малює UI, — дочірня поверхня над ним. UI помер — його об'єкти прибрано, і від чатів на
//!   екрані не лишається нічого, а вікно стоїть, де стояло.
//! - **Номери — свої з кожного боку.** Об'єкт, якого немає в таблиці живого клієнта, для нього не
//!   існує; про вікно він говорить зі своїми номерами `xdg_surface` і `xdg_toplevel`.
//! - **Чого немає в `tables.rs`, того клієнт не бачить:** ні знімків екрана, ні віртуальної
//!   клавіатури, ні чужого буфера обміну.
//! - **Перетягнутих файлів клієнт не бачить:** їх бере ядро (`parcels.rs`).
//! - **Клавіш не розбираємо:** їхні події — такі самі байти, як решта.

use std::collections::{HashMap, VecDeque};
use std::os::fd::OwnedFd;

pub(crate) use parcels::Drag;
use parcels::Parcels;

use super::tables as t;
use super::wire::{
    Arg, Broken, Inbox, Interface, Message, Outbox, pixel, put, span, string, text, word, words,
};

mod parcels;

/// Звідси починаються номери, які дає сервер.
const SERVER: u32 = 0xff00_0000;
/// Більше об'єктів вікну не треба, а зламаний клієнт з'їв би пам'ять.
const OBJECTS_MAX: usize = 1 << 16;

/// Номери дій і подій, на які тримач зважає сам; перевіряє їх тест за таблицями.
pub(super) mod op {
    pub(crate) mod display {
        pub(crate) const SYNC: u16 = 0;
        pub(crate) const GET_REGISTRY: u16 = 1;
        pub(crate) const DELETE_ID: u16 = 1;
    }
    pub(crate) mod registry {
        pub(crate) const BIND: u16 = 0;
        pub(crate) const GLOBAL: u16 = 0;
        pub(crate) const GLOBAL_REMOVE: u16 = 1;
    }
    pub(crate) mod compositor {
        pub(crate) const CREATE_SURFACE: u16 = 0;
    }
    pub(crate) mod subcompositor {
        pub(crate) const GET_SUBSURFACE: u16 = 1;
    }
    pub(crate) mod subsurface {
        pub(crate) const SET_POSITION: u16 = 1;
        pub(crate) const SET_DESYNC: u16 = 5;
    }
    pub(crate) mod shm {
        pub(crate) const CREATE_POOL: u16 = 0;
    }
    pub(crate) mod pool {
        pub(crate) const CREATE_BUFFER: u16 = 0;
    }
    pub(crate) mod surface {
        pub(crate) const DESTROY: u16 = 0;
        pub(crate) const ATTACH: u16 = 1;
        pub(crate) const DAMAGE: u16 = 2;
        pub(crate) const FRAME: u16 = 3;
        pub(crate) const COMMIT: u16 = 6;
    }
    pub(crate) mod viewporter {
        pub(crate) const GET_VIEWPORT: u16 = 1;
    }
    pub(crate) mod viewport {
        pub(crate) const SET_DESTINATION: u16 = 2;
    }
    pub(crate) mod wm_base {
        pub(crate) const DESTROY: u16 = 0;
        pub(crate) const GET_XDG_SURFACE: u16 = 2;
        pub(crate) const PONG: u16 = 3;
        pub(crate) const PING: u16 = 0;
    }
    pub(crate) mod xdg_surface {
        pub(crate) const DESTROY: u16 = 0;
        pub(crate) const GET_TOPLEVEL: u16 = 1;
        pub(crate) const GET_POPUP: u16 = 2;
        pub(crate) const SET_WINDOW_GEOMETRY: u16 = 3;
        pub(crate) const ACK_CONFIGURE: u16 = 4;
        pub(crate) const CONFIGURE: u16 = 0;
    }
    pub(crate) mod toplevel {
        pub(crate) const DESTROY: u16 = 0;
        pub(crate) const SET_TITLE: u16 = 2;
        pub(crate) const SET_APP_ID: u16 = 3;
        pub(crate) const SET_MAX_SIZE: u16 = 7;
        pub(crate) const SET_MIN_SIZE: u16 = 8;
        pub(crate) const SET_FULLSCREEN: u16 = 11;
        pub(crate) const UNSET_FULLSCREEN: u16 = 12;
        pub(crate) const CONFIGURE: u16 = 0;
        pub(crate) const CLOSE: u16 = 1;
        pub(crate) const CONFIGURE_BOUNDS: u16 = 2;
        pub(crate) const WM_CAPABILITIES: u16 = 3;
    }
    pub(crate) mod seat {
        pub(crate) const RELEASE: u16 = 3;
        pub(crate) const CAPABILITIES: u16 = 0;
        pub(crate) const NAME: u16 = 1;
    }
    pub(crate) mod keyboard {
        pub(crate) const ENTER: u16 = 1;
        pub(crate) const LEAVE: u16 = 2;
        pub(crate) const KEY: u16 = 3;
    }
    pub(crate) mod data_device {
        pub(crate) const START_DRAG: u16 = 0;
        pub(crate) const DATA_OFFER: u16 = 0;
        pub(crate) const ENTER: u16 = 1;
        pub(crate) const LEAVE: u16 = 2;
        pub(crate) const MOTION: u16 = 3;
        pub(crate) const DROP: u16 = 4;
        pub(crate) const SELECTION: u16 = 5;
    }
    pub(crate) mod data_offer {
        pub(crate) const ACCEPT: u16 = 0;
        pub(crate) const RECEIVE: u16 = 1;
        pub(crate) const FINISH: u16 = 3;
        pub(crate) const SET_ACTIONS: u16 = 4;
        pub(crate) const OFFER: u16 = 0;
        pub(crate) const SOURCE_ACTIONS: u16 = 1;
        pub(crate) const ACTION: u16 = 2;
    }
    pub(crate) mod text_input {
        pub(crate) const SET_CURSOR_RECTANGLE: u16 = 6;
        pub(crate) const ENTER: u16 = 0;
        pub(crate) const LEAVE: u16 = 1;
    }
}

/// Чий об'єкт у композитора.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Owner {
    /// Наш: вікно і те, на чому воно тримається.
    Keeper,
    /// Живого клієнта, під його номером. 0 — клієнт про нього не знає: зникне разом із рештою.
    Client(u32),
    /// Того, кого вже немає: події про нього нікому не потрібні.
    Nobody,
}

/// Об'єкт із боку композитора.
struct Upper {
    interface: &'static Interface,
    version: u32,
    owner: Owner,
    /// `false` — з ним попрощались, але номер ще зайнятий: події в дорозі.
    alive: bool,
    /// Порядок створення: прибирати — з кінця.
    born: u64,
}

/// Об'єкт із боку клієнта.
#[derive(Clone, Copy)]
struct Lower {
    interface: &'static Interface,
    version: u32,
    upper: Upstream,
}

/// Чим об'єкт клієнта є для композитора.
#[derive(Clone, Copy)]
enum Upstream {
    /// Об'єкт із цим номером.
    Is(u32),
    /// Нічим: реєстр веде сам тримач.
    Registry,
    /// `xdg_surface`, про який ще невідомо, вікно це чи підказка; номер — поверхні клієнта.
    Undecided(u32),
}

struct Global {
    name: u32,
    interface: &'static Interface,
    version: u32,
    /// Композитор його вже прибрав: новим не показуємо, а хто встиг побачити, той ще назве.
    live: bool,
}

/// Об'єкти, без яких вікна не зробити.
#[derive(Clone, Copy)]
struct Tools {
    compositor: u32,
    subcompositor: u32,
    shm: u32,
    wm: u32,
    viewporter: u32,
    cover: u32,
}

/// Клавіатура й миша — одні на всіх клієнтів. Поки фокус у нашому вікні, Hyprland шле клавіші лише
/// тому `wl_seat`, який знав, коли фокус прийшов: у другого, взятого після блокування, пароль не
/// набрався б, доки людина не вийде з вікна й не повернеться.
struct Seat {
    upper: u32,
    /// Номер у реєстрі й версія, яку просив клієнт: від неї залежать події.
    global: (u32, u32),
    /// Сказане при першому підключенні: наступному клієнтові повторимо самі.
    told: [Option<Vec<u8>>; 2],
}

/// Чого хоче від вікна композитор.
#[derive(Clone, Default)]
struct Wish {
    size: (u32, u32),
    states: Vec<u8>,
    bounds: Option<(u32, u32)>,
    abilities: Option<Vec<u8>>,
    serial: u32,
}

impl Wish {
    fn is_active(&self) -> bool {
        self.states.as_chunks().0.contains(&ACTIVATED)
    }
}

/// Вікно. Його бачить композитор, і воно переживає клієнтів.
struct Window {
    surface: u32,
    viewport: u32,
    xdg: u32,
    toplevel: u32,
    /// Перший, порожній коміт: з нього композитор починає казати розмір.
    asked: bool,
    /// Чи вже на екрані.
    mapped: bool,
    /// На весь екран його розгорнув клієнт, а не людина через композитор.
    full: bool,
    size: (u32, u32),
    /// Незавершене `xdg_toplevel.configure`: діє з наступним `xdg_surface.configure`.
    coming: Wish,
    wish: Option<Wish>,
    /// Чого ще не підтверджено.
    serials: VecDeque<u32>,
}

/// Вікно очима клієнта.
struct Shown {
    /// Його поверхня: номер у нього й у композитора.
    root: u32,
    surface: u32,
    subsurface: u32,
    xdg: u32,
    toplevel: u32,
    version: u32,
    /// Його перший коміт: далі він чекає на розмір.
    asked: bool,
    told: bool,
    attached: bool,
    /// Чи видно його на екрані.
    drawn: bool,
    /// Чи в нього клавіатура.
    focused: bool,
    acked: Option<u32>,
    /// Де в його поверхні саме вікно: довкола буває тінь.
    geometry: Option<[u32; 4]>,
}

#[derive(Default)]
struct Client {
    lowers: HashMap<u32, Lower>,
    registries: Vec<u32>,
    shown: Option<Shown>,
    /// Фокус, який прийшов раніше за вікно: `enter` чекає, доки буде куди.
    waiting: Vec<(u32, Vec<u8>)>,
    /// Вільні номери, які дає сервер, і наступний.
    spare: Vec<u32>,
    next: u32,
}

pub(crate) struct Relay {
    pub(crate) from_server: Inbox,
    pub(crate) to_server: Outbox,
    pub(crate) from_client: Inbox,
    pub(crate) to_client: Outbox,
    uppers: Vec<Option<Upper>>,
    /// Те, чому номер дав композитор.
    given: HashMap<u32, Upper>,
    free: Vec<u32>,
    births: u64,
    globals: Vec<Global>,
    tools: Option<Tools>,
    seats: Vec<Seat>,
    window: Option<Window>,
    client: Option<Client>,
    /// Кадр попереднього клієнта, доки не намалює наступний, і знак, що той намалював.
    held: Vec<u32>,
    drawn: Option<u32>,
    color: [u8; 3],
    /// Перетягнуте й скопійоване.
    parcels: Parcels,
    /// Вікно просили закрити, а клієнта, якому це сказати, немає.
    closing: bool,
}

/// Назва вікна і його програми — завжди наші, а не сказані клієнтом: їх видно кожній програмі
/// людини, і під екраном блокування теж.
const TITLE: &str = "Kilogram";
const APP_ID: &str = "io.github.lordenko.kilogram";

/// `xdg_toplevel.state`: вікно діє.
const ACTIVATED: [u8; 4] = 4_u32.to_ne_bytes();

/// Номери наших перших об'єктів.
const DISPLAY: u32 = 1;
const REGISTRY: u32 = 2;
const LISTED: u32 = 3;

impl Relay {
    pub(crate) fn new(color: [u8; 3]) -> Result<Self, Broken> {
        let mut relay = Self {
            from_server: Inbox::default(),
            to_server: Outbox::default(),
            from_client: Inbox::default(),
            to_client: Outbox::default(),
            // Нульового об'єкта немає.
            uppers: vec![None],
            given: HashMap::new(),
            free: Vec::new(),
            births: 0,
            globals: Vec::new(),
            tools: None,
            seats: Vec::new(),
            window: None,
            client: None,
            held: Vec::new(),
            drawn: None,
            color,
            parcels: Parcels::default(),
            closing: false,
        };
        relay.mint(&t::WL_DISPLAY, 1, Owner::Keeper)?;
        let registry = relay.mint(&t::WL_REGISTRY, 1, Owner::Keeper)?;
        relay.ask(DISPLAY, op::display::GET_REGISTRY, &[registry])?;
        let listed = relay.mint(&t::WL_CALLBACK, 1, Owner::Keeper)?;
        relay.ask(DISPLAY, op::display::SYNC, &[listed])?;
        Ok(relay)
    }

    /// Чи знає вже композитора: доти клієнтові нема що відповісти.
    pub(crate) const fn ready(&self) -> bool {
        self.tools.is_some()
    }

    pub(crate) const fn has_client(&self) -> bool {
        self.client.is_some()
    }

    /// Композитор, який уміє все: для перевірок і фазингу.
    pub(super) fn meet_everything(&mut self) -> Result<(), Broken> {
        for (name, interface) in (1..).zip(t::GLOBALS) {
            self.globals.push(Global {
                name,
                interface,
                version: interface.version,
                live: true,
            });
        }
        self.equip()
    }

    /// Чи не лишилось на екрані нічого, що намалював клієнт.
    pub(super) fn is_covered(&self) -> bool {
        let uppers = self.uppers.iter().flatten().chain(self.given.values());
        let mut left = uppers.filter(|upper| upper.alive && upper.owner != Owner::Keeper);
        // Прощатись вміють не всі, але видно лише поверхні й буфери.
        let nothing = self.held.is_empty() && !self.has_parcels();
        nothing && left.all(|upper| upper.interface.farewell(upper.version).is_none())
    }

    /// Чи просили закрити вікно, в якому нікого.
    pub(crate) fn take_closing(&mut self) -> bool {
        std::mem::take(&mut self.closing)
    }

    /// Новий клієнт замість попереднього; про `keep` — [`Self::lose`].
    pub(crate) fn attach(&mut self, keep: bool) -> Result<(), Broken> {
        self.lose(keep)?;
        let mut client = Client::default();
        let display = Lower {
            interface: &t::WL_DISPLAY,
            version: 1,
            upper: Upstream::Is(DISPLAY),
        };
        client.lowers.insert(DISPLAY, display);
        self.client = Some(client);
        Ok(())
    }

    /// Клієнта більше немає. `keep` — лишити його останній кадр, доки не намалює наступний.
    pub(crate) fn lose(&mut self, keep: bool) -> Result<(), Broken> {
        self.from_client = Inbox::default();
        self.to_client = Outbox::default();
        let Some(client) = self.client.take() else {
            return Ok(());
        };
        let keep = keep && client.shown.is_some_and(|shown| shown.drawn);
        self.uncover()?;
        self.forget_parcels()?;
        // Розгорнув його клієнт, якого вже немає: згорнути більше нікому.
        if let Some(window) = self.window.as_mut().filter(|window| window.full) {
            window.full = false;
            let toplevel = window.toplevel;
            self.ask(toplevel, op::toplevel::UNSET_FULLSCREEN, &[])?;
        }
        let mut left: Vec<(u64, u32)> = Vec::new();
        let small = (0..).zip(&mut self.uppers);
        let small = small.filter_map(|(id, upper)| Some((id, upper.as_mut()?)));
        let given = self.given.iter_mut().map(|(id, upper)| (*id, upper));
        for (id, upper) in small.chain(given) {
            if matches!(upper.owner, Owner::Client(_)) {
                upper.owner = Owner::Nobody;
                if upper.alive {
                    left.push((upper.born, id));
                }
            }
        }
        // Спершу молодше: дочірнє прибирають раніше за те, на чому воно тримається.
        left.sort_unstable_by(|a, b| b.cmp(a));
        for (_, id) in left {
            if keep && self.is_picture(id) {
                self.held.push(id);
            } else {
                self.part_with(id)?;
            }
        }
        Ok(())
    }

    /// Прибирає з екрана все, крім рівного тла цього кольору.
    pub(crate) fn cover(&mut self, color: [u8; 3]) -> Result<(), Broken> {
        self.lose(false)?;
        self.uncover()?;
        // Межі розміру — того, хто вже не малює: наступному вони не вказ. Діють із комітом.
        if let Some(window) = self.window.as_ref() {
            let (toplevel, mapped) = (window.toplevel, window.mapped);
            self.ask(toplevel, op::toplevel::SET_MIN_SIZE, &[0, 0])?;
            self.ask(toplevel, op::toplevel::SET_MAX_SIZE, &[0, 0])?;
            if mapped {
                self.commit_window()?;
            }
        }
        self.ground(color)
    }

    /// Рівне тло — цього кольору. Того, хто малює, не чіпає.
    pub(crate) fn ground(&mut self, color: [u8; 3]) -> Result<(), Broken> {
        if color == self.color {
            return Ok(());
        }
        self.color = color;
        let Some(tools) = &mut self.tools else {
            return Ok(());
        };
        let old = tools.cover;
        let shm = tools.shm;
        let cover = self.paint(shm)?;
        if let Some(tools) = &mut self.tools {
            tools.cover = cover;
        }
        if self.window.as_ref().is_some_and(|window| window.mapped) {
            self.put_cover()?;
            self.commit_window()?;
        }
        self.part_with(old)
    }

    /// Кадр, який ще тримали.
    fn uncover(&mut self) -> Result<(), Broken> {
        self.drawn = None;
        for id in std::mem::take(&mut self.held) {
            self.part_with(id)?;
        }
        Ok(())
    }

    /// Чи належить об'єкт до того, що видно на екрані.
    fn is_picture(&self, id: u32) -> bool {
        const PICTURE: [&Interface; 6] = [
            &t::WL_SURFACE,
            &t::WL_SUBSURFACE,
            &t::WL_BUFFER,
            &t::WP_VIEWPORT,
            &t::WP_LINUX_DRM_SYNCOBJ_SURFACE_V1,
            &t::WP_LINUX_DRM_SYNCOBJ_TIMELINE_V1,
        ];
        let upper = self.upper(id);
        upper.is_some_and(|upper| PICTURE.iter().any(|known| upper.interface.is(known)))
    }

    // Об'єкти композитора.

    fn upper(&self, id: u32) -> Option<&Upper> {
        if id >= SERVER {
            return self.given.get(&id);
        }
        self.uppers.get(usize::try_from(id).ok()?)?.as_ref()
    }

    fn upper_mut(&mut self, id: u32) -> Option<&mut Upper> {
        if id >= SERVER {
            return self.given.get_mut(&id);
        }
        self.uppers.get_mut(usize::try_from(id).ok()?)?.as_mut()
    }

    fn birth(&mut self, interface: &'static Interface, version: u32, owner: Owner) -> Upper {
        self.births = self.births.saturating_add(1);
        Upper {
            interface,
            version,
            owner,
            alive: true,
            born: self.births,
        }
    }

    /// Номер для нового об'єкта. Композитор вимагає номерів поспіль, тож звільнені — спершу.
    fn mint(
        &mut self,
        interface: &'static Interface,
        version: u32,
        owner: Owner,
    ) -> Result<u32, Broken> {
        let upper = self.birth(interface, version, owner);
        if let Some(id) = self.free.pop() {
            let at = usize::try_from(id).map_err(|_| Broken)?;
            *self.uppers.get_mut(at).ok_or(Broken)? = Some(upper);
            return Ok(id);
        }
        if self.uppers.len() >= OBJECTS_MAX {
            return Err(Broken);
        }
        let id = u32::try_from(self.uppers.len()).map_err(|_| Broken)?;
        self.uppers.push(Some(upper));
        Ok(id)
    }

    fn ask(&mut self, object: u32, opcode: u16, body: &[u32]) -> Result<(), Broken> {
        self.to_server.say(object, opcode, words(body), None)
    }

    /// Прощається з об'єктом, якщо протокол дає як. Номер звільнить композитор.
    fn part_with(&mut self, id: u32) -> Result<(), Broken> {
        let Some(upper) = self.upper_mut(id).filter(|upper| upper.alive) else {
            return Ok(());
        };
        let Some(farewell) = upper.interface.farewell(upper.version) else {
            return Ok(());
        };
        upper.alive = false;
        self.ask(id, farewell, &[])
    }

    // Вікно.

    fn listed(&self, interface: &'static Interface) -> Result<&Global, Broken> {
        let known = |global: &&Global| global.live && global.interface.is(interface);
        self.globals.iter().find(known).ok_or(Broken)
    }

    fn bind(
        &mut self,
        name: u32,
        interface: &'static Interface,
        version: u32,
        owner: Owner,
    ) -> Result<u32, Broken> {
        let id = self.mint(interface, version, owner)?;
        let mut body = words(&[name]);
        body.extend(string(interface.name)?);
        body.extend(words(&[version, id]));
        self.to_server
            .say(REGISTRY, op::registry::BIND, body, None)?;
        Ok(id)
    }

    /// Бере в композитора все, без чого вікна не буде. Немає чогось — працювати ні з чим.
    fn equip(&mut self) -> Result<(), Broken> {
        let mut take = |interface: &'static Interface| {
            let global = self.listed(interface)?;
            let (name, version) = (global.name, global.version);
            self.bind(name, interface, version, Owner::Keeper)
        };
        let compositor = take(&t::WL_COMPOSITOR)?;
        let subcompositor = take(&t::WL_SUBCOMPOSITOR)?;
        let shm = take(&t::WL_SHM)?;
        let wm = take(&t::XDG_WM_BASE)?;
        let viewporter = take(&t::WP_VIEWPORTER)?;
        let cover = self.paint(shm)?;
        self.tools = Some(Tools {
            compositor,
            subcompositor,
            shm,
            wm,
            viewporter,
            cover,
        });
        Ok(())
    }

    /// Буфер на один піксель тла.
    fn paint(&mut self, shm: u32) -> Result<u32, Broken> {
        const XRGB8888: u32 = 1;
        let pool = self.mint(&t::WL_SHM_POOL, 1, Owner::Keeper)?;
        let memory = pixel(self.color).map_err(|_| Broken)?;
        self.to_server
            .say(shm, op::shm::CREATE_POOL, words(&[pool, 4]), Some(memory))?;
        let buffer = self.mint(&t::WL_BUFFER, 1, Owner::Keeper)?;
        let shape = [buffer, 0, 1, 1, 4, XRGB8888];
        self.ask(pool, op::pool::CREATE_BUFFER, &shape)?;
        self.part_with(pool)?;
        Ok(buffer)
    }

    fn open(&mut self) -> Result<(), Broken> {
        let tools = self.tools.ok_or(Broken)?;
        let version = |id| self.upper(id).map_or(1, |upper| upper.version);
        let (compositor, wm) = (version(tools.compositor), version(tools.wm));
        let surface = self.mint(&t::WL_SURFACE, compositor, Owner::Keeper)?;
        let create = op::compositor::CREATE_SURFACE;
        self.ask(tools.compositor, create, &[surface])?;
        let viewport = self.mint(&t::WP_VIEWPORT, 1, Owner::Keeper)?;
        let get = op::viewporter::GET_VIEWPORT;
        self.ask(tools.viewporter, get, &[viewport, surface])?;
        let xdg = self.mint(&t::XDG_SURFACE, wm, Owner::Keeper)?;
        self.ask(tools.wm, op::wm_base::GET_XDG_SURFACE, &[xdg, surface])?;
        let toplevel = self.mint(&t::XDG_TOPLEVEL, wm, Owner::Keeper)?;
        self.ask(xdg, op::xdg_surface::GET_TOPLEVEL, &[toplevel])?;
        for (opcode, name) in [
            (op::toplevel::SET_TITLE, TITLE),
            (op::toplevel::SET_APP_ID, APP_ID),
        ] {
            self.to_server.say(toplevel, opcode, string(name)?, None)?;
        }
        self.window = Some(Window {
            surface,
            viewport,
            xdg,
            toplevel,
            asked: false,
            mapped: false,
            full: false,
            size: (0, 0),
            coming: Wish::default(),
            wish: None,
            serials: VecDeque::new(),
        });
        Ok(())
    }

    fn close(&mut self) -> Result<(), Broken> {
        let Some(window) = self.window.take() else {
            return Ok(());
        };
        self.uncover()?;
        for id in [window.toplevel, window.xdg, window.viewport, window.surface] {
            self.part_with(id)?;
        }
        Ok(())
    }

    fn commit_window(&mut self) -> Result<(), Broken> {
        let surface = self.window.as_ref().ok_or(Broken)?.surface;
        self.ask(surface, op::surface::COMMIT, &[])
    }

    fn put_cover(&mut self) -> Result<(), Broken> {
        const ALL: u32 = i32::MAX.cast_unsigned();
        let surface = self.window.as_ref().ok_or(Broken)?.surface;
        let cover = self.tools.ok_or(Broken)?.cover;
        self.ask(surface, op::surface::ATTACH, &[cover, 0, 0])?;
        self.ask(surface, op::surface::DAMAGE, &[0, 0, ALL, ALL])
    }

    /// Підтверджує композиторові розмір і розтягує на нього тло; діє з комітом.
    fn fit(&mut self, size: (u32, u32), serial: Option<u32>) -> Result<(), Broken> {
        let window = self.window.as_mut().ok_or(Broken)?;
        let (xdg, viewport) = (window.xdg, window.viewport);
        // Підтвердити можна лише те, про що казали, і лише раз.
        let at = serial.and_then(|serial| window.serials.iter().position(|s| *s == serial));
        if let Some(at) = at {
            window.serials.drain(..=at);
        }
        let resized = window.size != size || !window.mapped;
        window.size = size;
        if let (Some(_), Some(serial)) = (at, serial) {
            self.ask(xdg, op::xdg_surface::ACK_CONFIGURE, &[serial])?;
        }
        if resized {
            let (width, height) = size;
            let whole = [0, 0, width, height];
            self.ask(xdg, op::xdg_surface::SET_WINDOW_GEOMETRY, &whole)?;
            self.ask(viewport, op::viewport::SET_DESTINATION, &[width, height])?;
        }
        Ok(())
    }

    /// Композитор договорив, яким хоче бачити вікно.
    fn wished(&mut self, serial: u32) -> Result<(), Broken> {
        let window = self.window.as_mut().ok_or(Broken)?;
        window.coming.serial = serial;
        window.wish = Some(window.coming.clone());
        window.serials.push_back(serial);
        let (mapped, size) = (window.mapped, window.size);
        let wanted = window.coming.size;
        let shown = self.client.as_ref().and_then(|c| c.shown.as_ref());
        let (asked, drawn) = shown.map_or((false, false), |s| (s.asked, s.drawn));
        if mapped && !drawn {
            // Малювати ще нікому, а вікно вже інше: тло мусить лишатись на всьому.
            let size = if wanted == (0, 0) { size } else { wanted };
            self.fit(size, Some(serial))?;
            self.commit_window()?;
        }
        if asked { self.tell() } else { Ok(()) }
    }

    /// Клавіатура прийшла до вікна чи пішла з нього. Після `hyprlock` Hyprland повертає її мовчки: вікно
    /// в нього далі не діє, хоч клавіші йдуть, і поле пароля стояло б без фокуса.
    fn focus_moved(&mut self, focused: bool) -> Result<(), Broken> {
        let wish = self.window.as_ref().and_then(|w| w.wish.as_ref());
        let silent = wish.is_some_and(|wish| !wish.is_active());
        let shown = self.client()?.shown.as_mut();
        let moved = shown.is_some_and(|s| std::mem::replace(&mut s.focused, focused) != focused);
        if silent && moved { self.tell() } else { Ok(()) }
    }

    /// Каже клієнтові, яким композитор хоче бачити вікно.
    fn tell(&mut self) -> Result<(), Broken> {
        let Some(window) = &self.window else {
            return Ok(());
        };
        let Some(mut wish) = window.wish.clone() else {
            return Ok(());
        };
        let Some(shown) = self.client.as_mut().and_then(|c| c.shown.as_mut()) else {
            return Ok(());
        };
        // Новому клієнтові «вирішуй сам» означало б інший розмір того самого вікна.
        let own = wish.size == (0, 0) && window.mapped && !shown.drawn;
        let (width, height) = if own { window.size } else { wish.size };
        shown.told = true;
        let (xdg, toplevel, version) = (shown.xdg, shown.toplevel, shown.version);
        let to = &mut self.to_client;
        if let Some((width, height)) = wish.bounds.filter(|_| version >= 4) {
            let body = words(&[width, height]);
            to.say(toplevel, op::toplevel::CONFIGURE_BOUNDS, body, None)?;
        }
        if let Some(abilities) = wish.abilities.take().filter(|_| version >= 5) {
            to.say(toplevel, op::toplevel::WM_CAPABILITIES, abilities, None)?;
        }
        if shown.focused && !wish.is_active() {
            wish.states.extend(ACTIVATED);
        }
        let len = u32::try_from(wish.states.len()).map_err(|_| Broken)?;
        let mut body = words(&[width, height, len]);
        body.extend(wish.states);
        to.say(toplevel, op::toplevel::CONFIGURE, body, None)?;
        let serial = words(&[wish.serial]);
        to.say(xdg, op::xdg_surface::CONFIGURE, serial, None)
    }

    // Від клієнта.

    /// Переказує композиторові все, що клієнт договорив. Помилка клієнта — кінець лише клієнтові.
    pub(crate) fn serve_client(&mut self) -> Result<(), Broken> {
        self.requests().or_else(|Broken| self.lose(false))
    }

    fn requests(&mut self) -> Result<(), Broken> {
        while self.client.is_some()
            && let Some(head) = self.from_client.next()?
        {
            let body = self.from_client.body(head)?;
            self.request(head.object, head.opcode, body)?;
        }
        Ok(())
    }

    fn client(&mut self) -> Result<&mut Client, Broken> {
        self.client.as_mut().ok_or(Broken)
    }

    fn lower(&mut self, id: u32) -> Result<Lower, Broken> {
        self.client()?.lowers.get(&id).copied().ok_or(Broken)
    }

    fn request(&mut self, object: u32, opcode: u16, body: Vec<u8>) -> Result<(), Broken> {
        let lower = self.lower(object)?;
        let message = lower.interface.requests.get(usize::from(opcode));
        let message = message.ok_or(Broken)?;
        if message.since > lower.version {
            return Err(Broken);
        }
        let kind = lower.interface;
        if kind.is(&t::WL_DISPLAY) && opcode == op::display::GET_REGISTRY {
            return self.get_registry(word(&body, 0)?);
        }
        if kind.is(&t::WL_REGISTRY) {
            return self.bind_for_client(&body);
        }
        if kind.is(&t::XDG_WM_BASE) {
            match opcode {
                op::wm_base::DESTROY => return self.forget(object),
                op::wm_base::GET_XDG_SURFACE => {
                    let (id, surface) = (word(&body, 0)?, word(&body, 4)?);
                    let upper = Upstream::Undecided(surface);
                    if !self.lower(surface)?.interface.is(&t::WL_SURFACE) {
                        return Err(Broken);
                    }
                    return self.adopt(id, &t::XDG_SURFACE, lower.version, upper);
                }
                _ => {}
            }
        }
        if kind.is(&t::WL_SEAT) && opcode == op::seat::RELEASE {
            return self.forget(object);
        }
        if kind.is(&t::WL_DATA_DEVICE) && opcode == op::data_device::START_DRAG {
            // Перетягнуте на вікно бере ядро, а це був би шлях від самого UI.
            return Ok(());
        }
        if let Upstream::Undecided(surface) = lower.upper {
            return self.decide(object, surface, opcode, body);
        }
        let shown = self.client()?.shown.as_mut();
        if let Some(shown) = shown {
            if object == shown.xdg {
                match opcode {
                    op::xdg_surface::DESTROY => return self.forget(object),
                    op::xdg_surface::SET_WINDOW_GEOMETRY => {
                        shown.geometry = Some(rectangle(&body)?);
                        return Ok(());
                    }
                    op::xdg_surface::ACK_CONFIGURE => {
                        shown.acked = Some(word(&body, 0)?);
                        return Ok(());
                    }
                    _ => return Err(Broken),
                }
            }
            if object == shown.toplevel && opcode == op::toplevel::DESTROY {
                // Вікно закрили самі: наступний клієнт почне з нового.
                let (subsurface, xdg, root) = (shown.subsurface, shown.xdg, shown.root);
                let client = self.client()?;
                client.shown = None;
                if let Some(lower) = client.lowers.get_mut(&xdg) {
                    lower.upper = Upstream::Undecided(root);
                }
                self.part_with(subsurface)?;
                self.close()?;
                return self.forget(object);
            }
            let names = [op::toplevel::SET_TITLE, op::toplevel::SET_APP_ID];
            if object == shown.toplevel && names.contains(&opcode) {
                return Ok(());
            }
            if object == shown.root {
                match opcode {
                    op::surface::ATTACH => shown.attached = word(&body, 0)? != 0,
                    op::surface::COMMIT => return self.commit(),
                    // Протокол вимагає спершу прибрати `xdg_toplevel`.
                    op::surface::DESTROY => return Err(Broken),
                    _ => {}
                }
            }
            let full = match opcode {
                op::toplevel::SET_FULLSCREEN => Some(true),
                op::toplevel::UNSET_FULLSCREEN => Some(false),
                _ => None,
            };
            let full = full.filter(|_| object == shown.toplevel);
            if let Some((window, full)) = self.window.as_mut().zip(full) {
                window.full = full;
            }
        }
        self.pass(lower, object, opcode, message, body)
    }

    /// Те, чим вікно є для композитора, — наше, а не поверхня клієнта.
    fn stand_in(&self, kind: &'static Interface, lower: u32, upper: u32) -> u32 {
        let shown = self.client.as_ref().and_then(|c| c.shown.as_ref());
        let is_root = shown.is_some_and(|shown| shown.root == lower);
        match &self.window {
            Some(window) if is_root && kind.is(&t::ORG_KDE_KWIN_SERVER_DECORATION_MANAGER) => {
                window.surface
            }
            _ => upper,
        }
    }

    /// Звичайна дія: ті самі слова, але з номерами композитора.
    fn pass(
        &mut self,
        lower: Lower,
        object: u32,
        opcode: u16,
        message: &'static Message,
        mut body: Vec<u8>,
    ) -> Result<(), Broken> {
        let Upstream::Is(upper) = lower.upper else {
            return Err(Broken);
        };
        if lower.interface.is(&t::ZWP_TEXT_INPUT_V3)
            && opcode == op::text_input::SET_CURSOR_RECTANGLE
        {
            self.shift(&mut body)?;
        }
        let mut given = Vec::new();
        let mut born = Vec::new();
        let mut at = 0_usize;
        for arg in message.args {
            let len = match arg {
                Arg::Word => 4,
                Arg::Bytes => span(&body, at)?,
                Arg::Fd => {
                    let fd = self.from_client.fds.pop_front();
                    given.push(fd.ok_or(Broken)?);
                    0
                }
                Arg::Object => {
                    let id = word(&body, at)?;
                    if id != 0 {
                        let Upstream::Is(upper) = self.lower(id)?.upper else {
                            return Err(Broken);
                        };
                        let upper = self.stand_in(lower.interface, id, upper);
                        put(&mut body, at, upper)?;
                    }
                    4
                }
                Arg::New(interface) => {
                    born.push((at, *interface));
                    4
                }
            };
            at = at.checked_add(len).ok_or(Broken)?;
        }
        if at != body.len() {
            return Err(Broken);
        }
        // Номер композитора — лише для того, що справді до нього піде: пропущених він не прощає.
        for (at, interface) in born {
            let id = self.fresh(word(&body, at)?)?;
            let version = lower.version.min(interface.version);
            let upper = self.mint(interface, version, Owner::Client(id))?;
            self.adopt(id, interface, version, Upstream::Is(upper))?;
            put(&mut body, at, upper)?;
        }
        self.to_server.say(upper, opcode, body, given)?;
        if message.ends {
            if let Some(upper) = self.upper_mut(upper) {
                upper.alive = false;
            }
            let client = self.client()?;
            client.lowers.remove(&object);
            client.waiting.retain(|(waits, _)| *waits != upper);
            if object >= SERVER {
                client.spare.push(object);
            }
            if lower.interface.is(&t::WL_DATA_DEVICE) {
                self.forget_device(upper)?;
            }
        }
        Ok(())
    }

    /// Номер нового об'єкта вибирає клієнт, і двох однакових не буває.
    fn fresh(&mut self, id: u32) -> Result<u32, Broken> {
        let lowers = &self.client()?.lowers;
        let free = !lowers.contains_key(&id) && lowers.len() < OBJECTS_MAX;
        (id > DISPLAY && id < SERVER && free)
            .then_some(id)
            .ok_or(Broken)
    }

    /// Новий об'єкт клієнта.
    fn adopt(
        &mut self,
        id: u32,
        interface: &'static Interface,
        version: u32,
        upper: Upstream,
    ) -> Result<(), Broken> {
        let id = self.fresh(id)?;
        let lower = Lower {
            interface,
            version,
            upper,
        };
        self.client()?.lowers.insert(id, lower);
        Ok(())
    }

    /// Об'єкт, якого композитор не знав: звільнити номер, крім нас, нікому.
    fn forget(&mut self, id: u32) -> Result<(), Broken> {
        self.client()?.lowers.remove(&id);
        let body = words(&[id]);
        self.to_client
            .say(DISPLAY, op::display::DELETE_ID, body, None)?;
        Ok(())
    }

    fn get_registry(&mut self, id: u32) -> Result<(), Broken> {
        self.adopt(id, &t::WL_REGISTRY, 1, Upstream::Registry)?;
        self.client()?.registries.push(id);
        for global in self.globals.iter().filter(|global| global.live) {
            let body = announce(global)?;
            self.to_client.say(id, op::registry::GLOBAL, body, None)?;
        }
        Ok(())
    }

    fn bind_for_client(&mut self, body: &[u8]) -> Result<(), Broken> {
        let name = word(body, 0)?;
        let after = span(body, 4)?.checked_add(4).ok_or(Broken)?;
        let version = word(body, after)?;
        let id = word(body, after.checked_add(4).ok_or(Broken)?)?;
        let global = self.globals.iter().find(|global| global.name == name);
        let global = global.ok_or(Broken)?;
        let (interface, most) = (global.interface, global.version);
        if text(body, 4)? != interface.name.as_bytes() || version == 0 || version > most {
            return Err(Broken);
        }
        self.fresh(id)?;
        if interface.is(&t::WL_SEAT) {
            return self.seat(id, name, version);
        }
        let wm = self.tools.ok_or(Broken)?.wm;
        let upper = if interface.is(&t::XDG_WM_BASE) {
            // Вікно тримається на нашому, тож і підказки мусять бути від нього.
            wm
        } else {
            // Старіший `wl_output` нічим прибрати, а новіше в ньому — лише додані події: їх клієнтові
            // не переказуємо.
            let whole = interface.is(&t::WL_OUTPUT) || interface.is(&t::WL_SHM);
            let version = if whole { most } else { version };
            self.bind(name, interface, version, Owner::Client(id))?
        };
        self.adopt(id, interface, version, Upstream::Is(upper))
    }

    fn seat(&mut self, id: u32, name: u32, version: u32) -> Result<(), Broken> {
        let global = (name, version);
        let known = self.seats.iter().find(|seat| seat.global == global);
        let Some(known) = known else {
            let upper = self.bind(name, &t::WL_SEAT, version, Owner::Keeper)?;
            self.seats.push(Seat {
                upper,
                global,
                told: [None, None],
            });
            return self.adopt(id, &t::WL_SEAT, version, Upstream::Is(upper));
        };
        let (upper, told) = (known.upper, known.told.clone());
        self.adopt(id, &t::WL_SEAT, version, Upstream::Is(upper))?;
        let news = [op::seat::CAPABILITIES, op::seat::NAME];
        for (opcode, body) in news.into_iter().zip(told) {
            if let Some(body) = body {
                self.to_client.say(id, opcode, body, None)?;
            }
        }
        Ok(())
    }

    /// Змінилось щось у самому `wl_seat`: кажемо кожному, хто його бачить.
    fn seated(&mut self, upper: u32, opcode: u16, body: &[u8]) -> Result<(), Broken> {
        let seat = self.seats.iter_mut().find(|seat| seat.upper == upper);
        let told = seat.and_then(|seat| seat.told.get_mut(usize::from(opcode)));
        *told.ok_or(Broken)? = Some(body.to_vec());
        let lowers = self.client.iter().flat_map(|client| &client.lowers);
        let sees = |lower: &Lower| matches!(lower.upper, Upstream::Is(id) if id == upper);
        for (id, _) in lowers.filter(|(_, lower)| sees(lower)) {
            self.to_client.say(*id, opcode, body.to_vec(), None)?;
        }
        Ok(())
    }

    /// `xdg_surface` дістає роль.
    fn decide(
        &mut self,
        object: u32,
        surface: u32,
        opcode: u16,
        body: Vec<u8>,
    ) -> Result<(), Broken> {
        let version = self.lower(object)?.version;
        let Upstream::Is(below) = self.lower(surface)?.upper else {
            return Err(Broken);
        };
        match opcode {
            op::xdg_surface::DESTROY => self.forget(object),
            op::xdg_surface::GET_TOPLEVEL => {
                // Вікно в застосунка одне.
                if self.client()?.shown.is_some() {
                    return Err(Broken);
                }
                let id = word(&body, 0)?;
                self.show(object, surface, below, id, version)
            }
            op::xdg_surface::GET_POPUP => {
                let wm = self.tools.ok_or(Broken)?.wm;
                let xdg = self.mint(&t::XDG_SURFACE, version, Owner::Client(object))?;
                self.ask(wm, op::wm_base::GET_XDG_SURFACE, &[xdg, below])?;
                let decided = Lower {
                    interface: &t::XDG_SURFACE,
                    version,
                    upper: Upstream::Is(xdg),
                };
                self.client()?.lowers.insert(object, decided);
                self.request(object, opcode, body)
            }
            _ => Err(Broken),
        }
    }

    /// Клієнт просить вікно — дістає наше.
    fn show(
        &mut self,
        xdg: u32,
        root: u32,
        surface: u32,
        toplevel: u32,
        version: u32,
    ) -> Result<(), Broken> {
        if self.window.is_none() {
            self.open()?;
        }
        let window = self.window.as_ref().ok_or(Broken)?;
        let (parent, own_xdg, own) = (window.surface, window.xdg, window.toplevel);
        self.adopt(toplevel, &t::XDG_TOPLEVEL, version, Upstream::Is(own))?;
        let subcompositor = self.tools.ok_or(Broken)?.subcompositor;
        let subsurface = self.mint(&t::WL_SUBSURFACE, 1, Owner::Client(0))?;
        let family = [subsurface, surface, parent];
        self.ask(subcompositor, op::subcompositor::GET_SUBSURFACE, &family)?;
        // Свої кадри клієнт показує сам, не чекаючи на коміт вікна.
        self.ask(subsurface, op::subsurface::SET_DESYNC, &[])?;
        let client = self.client()?;
        let decided = Lower {
            interface: &t::XDG_SURFACE,
            version,
            upper: Upstream::Is(own_xdg),
        };
        client.lowers.insert(xdg, decided);
        client.shown = Some(Shown {
            root,
            surface,
            subsurface,
            xdg,
            toplevel,
            version,
            asked: false,
            told: false,
            attached: false,
            drawn: false,
            focused: false,
            acked: None,
            geometry: None,
        });
        Ok(())
    }

    /// Клієнт показує кадр свого вікна: разом із ним міняється й саме вікно.
    fn commit(&mut self) -> Result<(), Broken> {
        let window = self.window.as_mut().ok_or(Broken)?;
        let first = !std::mem::replace(&mut window.asked, true);
        let size = window.size;
        let mapped = window.mapped;
        let client = self.client.as_mut().ok_or(Broken)?;
        let shown = client.shown.as_mut().ok_or(Broken)?;
        shown.asked = true;
        let surface = shown.surface;
        if !shown.told {
            self.ask(surface, op::surface::COMMIT, &[])?;
            if first {
                self.commit_window()?;
            }
            self.tell()?;
            return Ok(());
        }
        let appears = shown.attached && !shown.drawn;
        shown.drawn |= appears;
        let acked = shown.acked.take_if(|_| mapped || appears);
        let [x, y, width, height] = shown.geometry.unwrap_or([0, 0, size.0, size.1]);
        let subsurface = shown.subsurface;
        if width == 0 || height == 0 {
            return Err(Broken);
        }
        let changes = acked.is_some() || appears || (width, height) != size;
        if appears && !self.held.is_empty() {
            // Старий кадр зникне, коли новий справді буде на екрані.
            let done = self.mint(&t::WL_CALLBACK, 1, Owner::Keeper)?;
            self.ask(surface, op::surface::FRAME, &[done])?;
            self.drawn = Some(done);
        }
        self.ask(surface, op::surface::COMMIT, &[])?;
        if !changes || !(mapped || appears) {
            return Ok(());
        }
        self.fit((width, height), acked)?;
        let place = [x.wrapping_neg(), y.wrapping_neg()];
        self.ask(subsurface, op::subsurface::SET_POSITION, &place)?;
        if !mapped {
            self.put_cover()?;
            if let Some(window) = &mut self.window {
                window.mapped = true;
            }
        }
        self.commit_window()?;
        if appears {
            self.focus()?;
        }
        Ok(())
    }

    /// Прямокутник поля вводу — у координатах поверхні з фокусом, а це вікно.
    fn shift(&mut self, body: &mut [u8]) -> Result<(), Broken> {
        let shown = self.client()?.shown.as_ref();
        if let Some([x, y, ..]) = shown.and_then(|shown| shown.geometry) {
            put(body, 0, word(body, 0)?.wrapping_sub(x))?;
            put(body, 4, word(body, 4)?.wrapping_sub(y))?;
        }
        Ok(())
    }

    /// Вікно з'явилось — фокус, що прийшов раніше, дістається йому.
    fn focus(&mut self) -> Result<(), Broken> {
        for (id, body) in std::mem::take(&mut self.client()?.waiting) {
            let Some(upper) = self.upper(id) else {
                continue;
            };
            let enter = if upper.interface.is(&t::WL_KEYBOARD) {
                op::keyboard::ENTER
            } else {
                op::text_input::ENTER
            };
            self.event(id, enter, body)?;
        }
        Ok(())
    }

    // Від композитора.

    /// Переказує клієнтові все, що композитор договорив. Помилка — вікна більше немає.
    pub(crate) fn serve_server(&mut self) -> Result<(), Broken> {
        while let Some(head) = self.from_server.next()? {
            let body = self.from_server.body(head)?;
            self.event(head.object, head.opcode, body)?;
        }
        Ok(())
    }

    fn event(&mut self, object: u32, opcode: u16, body: Vec<u8>) -> Result<(), Broken> {
        let upper = self.upper(object).ok_or(Broken)?;
        let (interface, owner) = (upper.interface, upper.owner);
        let (version, alive) = (upper.version, upper.alive);
        let message = interface.events.get(usize::from(opcode)).ok_or(Broken)?;
        if interface.is(&t::WL_DISPLAY) {
            return match opcode {
                op::display::DELETE_ID => self.deleted(word(&body, 0)?),
                _ => Err(Broken),
            };
        }
        let mut given = Vec::new();
        let fds = message.args.iter().filter(|arg| matches!(arg, Arg::Fd));
        for _ in fds {
            let fd = self.from_server.fds.pop_front();
            given.push(fd.ok_or(Broken)?);
        }
        match owner {
            Owner::Keeper => self.own(object, interface, opcode, &body),
            Owner::Client(lower) if alive => {
                self.tell_client(object, lower, opcode, message, body, given)
            }
            Owner::Client(_) | Owner::Nobody => self.orphans(message, version, &body),
        }
    }

    /// Композитор звільнив номер.
    fn deleted(&mut self, id: u32) -> Result<(), Broken> {
        let at = usize::try_from(id).map_err(|_| Broken)?;
        let upper = self.uppers.get_mut(at).ok_or(Broken)?;
        let upper = upper.take().ok_or(Broken)?;
        self.free.push(id);
        let Owner::Client(lower) = upper.owner else {
            return Ok(());
        };
        let Some(client) = self.client.as_mut().filter(|_| lower != 0) else {
            return Ok(());
        };
        client.lowers.remove(&lower);
        let body = words(&[lower]);
        self.to_client
            .say(DISPLAY, op::display::DELETE_ID, body, None)
    }

    /// Подія про наше.
    fn own(
        &mut self,
        object: u32,
        interface: &'static Interface,
        opcode: u16,
        body: &[u8],
    ) -> Result<(), Broken> {
        if interface.is(&t::WL_REGISTRY) {
            return match opcode {
                op::registry::GLOBAL => self.appeared(body),
                op::registry::GLOBAL_REMOVE => self.gone(word(body, 0)?),
                _ => Err(Broken),
            };
        }
        if interface.is(&t::WL_CALLBACK) {
            if object == LISTED && self.tools.is_none() {
                return self.equip();
            }
            if self.drawn == Some(object) {
                return self.uncover();
            }
            return Ok(());
        }
        if interface.is(&t::XDG_WM_BASE) && opcode == op::wm_base::PING {
            return self.pinged(object, word(body, 0)?);
        }
        if interface.is(&t::WL_SEAT) {
            return self.seated(object, opcode, body);
        }
        if interface.is(&t::WL_DATA_OFFER) {
            return self.described(object, opcode, body);
        }
        let Some(window) = &mut self.window else {
            return Ok(());
        };
        if object == window.xdg && opcode == op::xdg_surface::CONFIGURE {
            return self.wished(word(body, 0)?);
        }
        if object != window.toplevel {
            return Ok(());
        }
        match opcode {
            op::toplevel::CONFIGURE => {
                window.coming.size = (word(body, 0)?, word(body, 4)?);
                // Без довжини: стан можна дописати.
                window.coming.states = body.get(12..).ok_or(Broken)?.to_vec();
            }
            op::toplevel::CONFIGURE_BOUNDS => {
                window.coming.bounds = Some((word(body, 0)?, word(body, 4)?));
            }
            op::toplevel::WM_CAPABILITIES => window.coming.abilities = Some(body.to_vec()),
            op::toplevel::CLOSE => {
                let shown = self.client.as_ref().and_then(|c| c.shown.as_ref());
                if let Some(shown) = shown.filter(|shown| shown.told) {
                    let to = shown.toplevel;
                    return self
                        .to_client
                        .say(to, op::toplevel::CLOSE, Vec::new(), None);
                }
                self.closing = true;
            }
            _ => {}
        }
        Ok(())
    }

    fn appeared(&mut self, body: &[u8]) -> Result<(), Broken> {
        let name = word(body, 0)?;
        let after = span(body, 4)?.checked_add(4).ok_or(Broken)?;
        let version = word(body, after)?;
        let known = text(body, 4)?;
        let known = t::GLOBALS.iter().find(|g| g.name.as_bytes() == known);
        let Some(interface) = known.filter(|_| version > 0) else {
            return Ok(());
        };
        let global = Global {
            name,
            interface,
            version: version.min(interface.version),
            live: true,
        };
        for registry in self.client.iter().flat_map(|c| &c.registries) {
            let body = announce(&global)?;
            self.to_client
                .say(*registry, op::registry::GLOBAL, body, None)?;
        }
        self.globals.push(global);
        Ok(())
    }

    fn gone(&mut self, name: u32) -> Result<(), Broken> {
        let global = self.globals.iter_mut().find(|global| global.name == name);
        let Some(global) = global.filter(|global| global.live) else {
            return Ok(());
        };
        global.live = false;
        for registry in self.client.iter().flat_map(|c| &c.registries) {
            let body = words(&[name]);
            self.to_client
                .say(*registry, op::registry::GLOBAL_REMOVE, body, None)?;
        }
        Ok(())
    }

    /// «Ти живий?» — питають вікно, тож відповідає той, хто в ньому малює. Нікого — ми.
    fn pinged(&mut self, wm: u32, serial: u32) -> Result<(), Broken> {
        let drawn = |client: &&Client| client.shown.as_ref().is_some_and(|s| s.drawn);
        let client = self.client.as_ref().filter(drawn);
        let base = client.and_then(|client| {
            let mut known = client.lowers.iter();
            known.find(|(_, lower)| lower.interface.is(&t::XDG_WM_BASE))
        });
        let Some((base, _)) = base else {
            return self.ask(wm, op::wm_base::PONG, &[serial]);
        };
        let body = words(&[serial]);
        self.to_client.say(*base, op::wm_base::PING, body, None)
    }

    /// Подія про об'єкт клієнта: ті самі слова, але з його номерами.
    fn tell_client(
        &mut self,
        object: u32,
        lower: u32,
        opcode: u16,
        message: &'static Message,
        mut body: Vec<u8>,
        given: Vec<OwnedFd>,
    ) -> Result<(), Broken> {
        // Про те, чого клієнт не знає (наша дочірня поверхня), говорити нема з ким.
        let known = self.client()?.lowers.get(&lower).copied();
        let Some(known) = known.filter(|known| message.since <= known.version) else {
            return self.orphans(message, 1, &body);
        };
        let interface = known.interface;
        if self.waits(object, interface, opcode, &body)? {
            return Ok(());
        }
        if interface.is(&t::WL_DATA_DEVICE) && self.handed(object, known.version, opcode, &body)? {
            return Ok(());
        }
        let window = self.window.as_ref().map(|window| window.surface);
        let mut at = 0_usize;
        let mut born = Vec::new();
        for arg in message.args {
            let len = match arg {
                Arg::Word => 4,
                Arg::Bytes => span(&body, at)?,
                Arg::Fd => 0,
                Arg::Object => {
                    let id = word(&body, at)?;
                    if id != 0 {
                        let Some(id) = self.known_to_client(id, window, interface) else {
                            // Про чуже — екран попереднього клієнта чи голе тло — мовчимо.
                            return self.orphans(message, known.version, &body);
                        };
                        put(&mut body, at, id)?;
                    }
                    4
                }
                Arg::New(interface) => {
                    born.push((at, *interface));
                    4
                }
            };
            at = at.checked_add(len).ok_or(Broken)?;
        }
        if at != body.len() {
            return Err(Broken);
        }
        for (at, interface) in born {
            let id = word(&body, at)?;
            let version = known.version.min(interface.version);
            let lower = self.lend(interface, version, id)?;
            let upper = self.birth(interface, version, Owner::Client(lower));
            self.given.insert(id, upper);
            put(&mut body, at, lower)?;
        }
        self.to_client.say(lower, opcode, body, given)?;
        match opcode {
            op::keyboard::ENTER if interface.is(&t::WL_KEYBOARD) => self.focus_moved(true),
            op::keyboard::LEAVE if interface.is(&t::WL_KEYBOARD) => self.focus_moved(false),
            _ => Ok(()),
        }
    }

    /// Номер, який об'єктові дає сервер, — для клієнта це ми.
    fn lend(
        &mut self,
        interface: &'static Interface,
        version: u32,
        upper: u32,
    ) -> Result<u32, Broken> {
        if upper < SERVER || self.given.len() >= OBJECTS_MAX {
            return Err(Broken);
        }
        let client = self.client()?;
        let id = client.spare.pop().unwrap_or_else(|| {
            let next = client.next;
            client.next = next.saturating_add(1);
            SERVER.saturating_add(next)
        });
        let lower = Lower {
            interface,
            version,
            upper: Upstream::Is(upper),
        };
        client.lowers.insert(id, lower);
        Ok(id)
    }

    fn known_to_client(
        &self,
        id: u32,
        window: Option<u32>,
        interface: &'static Interface,
    ) -> Option<u32> {
        if Some(id) == window {
            // Фокус клавіатури — у вікна, тобто для клієнта — в його поверхні. Вказівник над голим
            // тлом — ні над чим.
            let focus = interface.is(&t::WL_KEYBOARD) || interface.is(&t::ZWP_TEXT_INPUT_V3);
            let shown = self.client.as_ref()?.shown.as_ref()?;
            return (focus && shown.drawn).then_some(shown.root);
        }
        match self.upper(id)? {
            Upper {
                owner: Owner::Client(lower),
                alive: true,
                ..
            } if *lower != 0 => Some(*lower),
            _ => None,
        }
    }

    /// Чи відкладено подію: фокус прийшов, а вікна в клієнта ще немає.
    fn waits(
        &mut self,
        object: u32,
        interface: &'static Interface,
        opcode: u16,
        body: &[u8],
    ) -> Result<bool, Broken> {
        let (keyboard, input) = (
            interface.is(&t::WL_KEYBOARD),
            interface.is(&t::ZWP_TEXT_INPUT_V3),
        );
        if !keyboard && !input {
            return Ok(false);
        }
        let client = self.client()?;
        if client.shown.as_ref().is_some_and(|shown| shown.drawn) {
            return Ok(false);
        }
        let (enters, leaves) = if keyboard {
            (op::keyboard::ENTER, op::keyboard::LEAVE)
        } else {
            (op::text_input::ENTER, op::text_input::LEAVE)
        };
        if opcode == enters || opcode == leaves {
            client.waiting.retain(|(waits, _)| *waits != object);
        }
        if opcode == enters {
            client.waiting.push((object, body.to_vec()));
        }
        // Клавіша, натиснута до вікна, — не для нього.
        let key = keyboard && opcode == op::keyboard::KEY;
        Ok(opcode == enters || opcode == leaves || key)
    }

    /// Об'єкти, які композитор створив для того, кого вже немає: одразу прощаємось.
    fn orphans(
        &mut self,
        message: &'static Message,
        version: u32,
        body: &[u8],
    ) -> Result<(), Broken> {
        let mut at = 0_usize;
        for arg in message.args {
            let len = match arg {
                Arg::Word | Arg::Object => 4,
                Arg::Bytes => span(body, at)?,
                Arg::Fd => 0,
                Arg::New(interface) => {
                    let id = word(body, at)?;
                    if id < SERVER || self.given.len() >= OBJECTS_MAX {
                        return Err(Broken);
                    }
                    let version = version.min(interface.version);
                    let upper = self.birth(interface, version, Owner::Nobody);
                    self.given.insert(id, upper);
                    self.part_with(id)?;
                    4
                }
            };
            at = at.checked_add(len).ok_or(Broken)?;
        }
        Ok(())
    }
}

fn rectangle(body: &[u8]) -> Result<[u32; 4], Broken> {
    Ok([
        word(body, 0)?,
        word(body, 4)?,
        word(body, 8)?,
        word(body, 12)?,
    ])
}

/// `wl_registry.global`.
fn announce(global: &Global) -> Result<Vec<u8>, Broken> {
    let name = global.interface.name;
    let len = u32::try_from(name.len()).map_err(|_| Broken)?;
    let mut body = words(&[global.name, len.saturating_add(1)]);
    body.extend(name.as_bytes());
    body.push(0);
    body.resize(body.len().next_multiple_of(4), 0);
    body.extend(words(&[global.version]));
    Ok(body)
}
