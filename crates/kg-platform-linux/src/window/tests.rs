//! Автомат проти підставних клієнта й композитора. Композитор тут суворий: перевіряє кожне
//! повідомлення за таблицями, як справжній, — номери поспіль, лише живі об'єкти, правильні тіла.

#![allow(clippy::indexing_slicing, clippy::arithmetic_side_effects)]

use std::collections::BTreeMap;
use std::io::Read as _;
use std::os::unix::net::UnixStream;

use super::relay::{Drag, Relay, op};
use super::wire::{Arg, Inbox, Interface, Outbox, span, word, words};
use super::{GivenReader, Holder, WindowLink, WindowLost, WindowNews, tables as t};

const SERVER: u32 = 0xff00_0000;

/// Сказане: кому, що і яке тіло.
type Said = (&'static str, u32, u16, Vec<u8>);

fn message(object: u32, opcode: u16, body: &[u8]) -> Vec<u8> {
    let size = u32::try_from(body.len() + 8).unwrap();
    let mut bytes = words(&[object, size << 16 | u32::from(opcode)]);
    bytes.extend(body);
    bytes
}

fn string(text: &str) -> Vec<u8> {
    let mut body = words(&[u32::try_from(text.len() + 1).unwrap()]);
    body.extend(text.as_bytes());
    body.push(0);
    body.resize(body.len().next_multiple_of(4), 0);
    body
}

/// Один бік: які об'єкти там живі. Однаково годиться і композиторові, і клієнтові.
struct Peer {
    objects: BTreeMap<u32, &'static Interface>,
    /// Прибрані, але номер ще не звільнено.
    gone: Vec<u32>,
}

impl Peer {
    fn new() -> Self {
        Self {
            objects: BTreeMap::from([(1, &t::WL_DISPLAY)]),
            gone: Vec::new(),
        }
    }

    fn one(&self, interface: &'static Interface) -> u32 {
        let mut all = self.all(interface);
        assert_eq!(all.len(), 1, "{}: {all:?}", interface.name);
        all.remove(0)
    }

    fn all(&self, interface: &'static Interface) -> Vec<u32> {
        let same = |(id, known): (&u32, &&'static Interface)| known.is(interface).then_some(*id);
        self.objects.iter().filter_map(same).collect()
    }

    /// Розбирає байти так, як їх зрозумів би цей бік. Незрозуміле — провал перевірки.
    fn hear(&mut self, bytes: &[u8], requests: bool) -> Vec<Said> {
        let mut inbox = Inbox::default();
        inbox.put(bytes);
        let mut said = Vec::new();
        while let Some(head) = inbox.next().unwrap() {
            let body = inbox.body(head).unwrap();
            let interface = self.objects.get(&head.object).copied();
            let interface = interface.unwrap_or_else(|| panic!("no object {}", head.object));
            let messages = if requests {
                interface.requests
            } else {
                interface.events
            };
            let message = &messages[usize::from(head.opcode)];
            let mut at = 0;
            if interface.is(&t::WL_REGISTRY) && requests {
                let name = span(&body, 4).unwrap();
                let known = t::GLOBALS.iter();
                let mut known = known.filter(|g| string(g.name) == body[4..4 + name]);
                let id = word(&body, 8 + name).unwrap();
                self.born(id, known.next().expect("an unknown global"));
                at = body.len();
            }
            let args = if at == 0 { message.args } else { &[] };
            for arg in args {
                at += match arg {
                    Arg::Word => 4,
                    Arg::Bytes => span(&body, at).unwrap(),
                    Arg::Fd => 0,
                    Arg::Object => {
                        let id = word(&body, at).unwrap();
                        let known = id == 0 || self.objects.contains_key(&id);
                        assert!(known, "{} names {id}", interface.name);
                        4
                    }
                    Arg::New(new) => {
                        let id = word(&body, at).unwrap();
                        self.born(id, new);
                        4
                    }
                };
            }
            assert_eq!(at, body.len(), "{} {}", interface.name, head.opcode);
            let name = interface.name;
            if message.ends {
                self.objects.remove(&head.object);
                self.gone.push(head.object);
            }
            if !requests && name == "wl_display" && head.opcode == op::display::DELETE_ID {
                self.objects.remove(&word(&body, 0).unwrap());
            }
            said.push((name, head.object, head.opcode, body));
        }
        said
    }

    fn born(&mut self, id: u32, interface: &'static Interface) {
        assert!(!self.gone.contains(&id), "{id} is not free yet");
        if id < SERVER {
            let known = self.objects.keys().chain(&self.gone);
            let most = known.filter(|id| **id < SERVER).max().unwrap();
            assert!(id <= most + 1, "{id} skips after {most}");
        }
        let old = self.objects.insert(id, interface);
        assert!(old.is_none(), "{id} is taken");
    }
}

struct Bench {
    relay: Relay,
    compositor: Peer,
    client: Peer,
    /// Наступний номер, який вибере клієнт.
    next: u32,
    /// Поверхня самого вікна: клієнт про неї не знає.
    top: u32,
}

/// Клієнт, який показав вікно.
#[derive(Clone, Copy)]
struct Shown {
    root: u32,
    xdg: u32,
    toplevel: u32,
}

impl Bench {
    /// Композитор, який уміє все.
    fn new() -> Self {
        let mut bench = Self {
            relay: Relay::new([1, 2, 3]).unwrap(),
            compositor: Peer::new(),
            client: Peer::new(),
            next: 2,
            top: 0,
        };
        bench.compositor();
        for (name, global) in (1..).zip(t::GLOBALS) {
            bench.announce(name, global.name, global.version);
        }
        bench.announce(900, "zwlr_screencopy_manager_v1", 3);
        assert!(!bench.relay.ready());
        bench.event(3, 0, &words(&[0]));
        assert!(bench.relay.ready());
        bench.compositor();
        bench
    }

    fn announce(&mut self, name: u32, global: &str, version: u32) {
        let body = [words(&[name]), string(global), words(&[version])].concat();
        self.event(2, op::registry::GLOBAL, &body);
    }

    /// Що відтоді почув композитор. Прибране він звільняє одразу.
    fn compositor(&mut self) -> Vec<Said> {
        let said = self.compositor.hear(&self.relay.to_server.take(), true);
        if let [body, ..] = find(&said, "xdg_wm_base", op::wm_base::GET_XDG_SURFACE)[..]
            && self.top == 0
        {
            self.top = word(body, 4).unwrap();
        }
        for id in std::mem::take(&mut self.compositor.gone) {
            if id < SERVER {
                self.event(1, op::display::DELETE_ID, &words(&[id]));
            }
        }
        said
    }

    fn client(&mut self) -> Vec<Said> {
        self.client.hear(&self.relay.to_client.take(), false)
    }

    fn event(&mut self, object: u32, opcode: u16, body: &[u8]) {
        self.relay.from_server.put(&message(object, opcode, body));
        self.relay.serve_server().unwrap();
    }

    fn request(&mut self, object: u32, opcode: u16, body: &[u8]) {
        self.relay.from_client.put(&message(object, opcode, body));
        self.relay.serve_client().unwrap();
    }

    fn id(&mut self) -> u32 {
        self.next += 1;
        self.next - 1
    }

    fn attach(&mut self) {
        self.relay.attach(false).unwrap();
        self.join();
    }

    fn join(&mut self) {
        self.client = Peer::new();
        self.next = 2;
        let registry = self.id();
        self.client.born(registry, &t::WL_REGISTRY);
        self.request(1, op::display::GET_REGISTRY, &words(&[registry]));
    }

    fn bind(&mut self, global: &'static Interface, version: u32) -> u32 {
        let id = self.id();
        self.client.born(id, global);
        let name = (1..).zip(t::GLOBALS).find(|(_, g)| g.is(global)).unwrap().0;
        let body = [words(&[name]), string(global.name), words(&[version, id])].concat();
        self.request(2, op::registry::BIND, &body);
        id
    }

    fn make(&mut self, from: u32, opcode: u16, new: &'static Interface, rest: &[u32]) -> u32 {
        let id = self.id();
        self.client.born(id, new);
        self.request(from, opcode, &words(&[&[id], rest].concat()));
        id
    }

    /// Просить вікно, як GTK: поверхня, ролі й порожній коміт.
    fn window(&mut self) -> Shown {
        let compositor = self.bind(&t::WL_COMPOSITOR, 4);
        let wm = self.bind(&t::XDG_WM_BASE, 6);
        let root = self.make(compositor, 0, &t::WL_SURFACE, &[]);
        let xdg = self.make(wm, op::wm_base::GET_XDG_SURFACE, &t::XDG_SURFACE, &[root]);
        let toplevel = self.make(xdg, op::xdg_surface::GET_TOPLEVEL, &t::XDG_TOPLEVEL, &[]);
        self.request(root, op::surface::COMMIT, &[]);
        Shown {
            root,
            xdg,
            toplevel,
        }
    }

    fn configure(&mut self, width: u32, height: u32, serial: u32) {
        let toplevel = self.compositor.one(&t::XDG_TOPLEVEL);
        let body = words(&[width, height, 0]);
        self.event(toplevel, op::toplevel::CONFIGURE, &body);
        let xdg = self.compositor.one(&t::XDG_SURFACE);
        self.event(xdg, op::xdg_surface::CONFIGURE, &words(&[serial]));
    }

    /// Перший кадр цього розміру, з тінню довкола.
    fn draw(&mut self, shown: Shown, [width, height]: [u32; 2], serial: u32) {
        let shm = self.bind(&t::WL_SHM, 1);
        let pool = self.id();
        self.client.born(pool, &t::WL_SHM_POOL);
        let null = std::fs::File::open("/dev/null").unwrap();
        self.relay.from_client.fds.push_back(null.into());
        self.request(shm, op::shm::CREATE_POOL, &words(&[pool, 64]));
        let shape = [0, 1, 1, 4, 1];
        let buffer = self.make(pool, op::pool::CREATE_BUFFER, &t::WL_BUFFER, &shape);
        self.request(shown.xdg, op::xdg_surface::ACK_CONFIGURE, &words(&[serial]));
        let place = words(&[10, 20, width, height]);
        self.request(shown.xdg, op::xdg_surface::SET_WINDOW_GEOMETRY, &place);
        self.request(shown.root, op::surface::ATTACH, &words(&[buffer, 0, 0]));
        self.request(shown.root, op::surface::COMMIT, &[]);
    }

    /// Вікно на екрані, а в ньому — клієнт.
    fn shown() -> (Self, Shown) {
        let mut bench = Self::new();
        bench.attach();
        let shown = bench.window();
        bench.compositor();
        bench.configure(800, 600, 7);
        bench.draw(shown, [800, 600], 7);
        bench.compositor();
        bench.client();
        (bench, shown)
    }
}

fn find<'a>(said: &'a [Said], name: &str, opcode: u16) -> Vec<&'a [u8]> {
    let same = said
        .iter()
        .filter(|(n, _, o, _)| *n == name && *o == opcode);
    same.map(|(_, _, _, body)| body.as_slice()).collect()
}

/// Номери, на які зважає автомат, мусять бути саме тими діями, які він має на увазі.
#[test]
fn numbers_match_the_tables() {
    let names = std::fs::read_to_string("src/window/tables.rs").unwrap();
    let place = |interface: &str, events: bool, message: &str| {
        let from = names.find(&format!("name: \"{interface}\"")).unwrap();
        let text = &names[from..];
        let text = &text[..text.find("\n};").unwrap()];
        let (requests, rest) = text.split_once("events:").unwrap();
        let side = if events { rest } else { requests };
        let mut lines = side
            .lines()
            .filter(|line| line.contains("(") && line.contains("// "));
        lines.position(|line| line.ends_with(&format!("// {message}")))
    };
    for (interface, events, message, number) in [
        ("wl_display", false, "sync", op::display::SYNC),
        (
            "wl_display",
            false,
            "get_registry",
            op::display::GET_REGISTRY,
        ),
        ("wl_display", true, "delete_id", op::display::DELETE_ID),
        ("wl_registry", false, "bind", op::registry::BIND),
        ("wl_registry", true, "global", op::registry::GLOBAL),
        (
            "wl_registry",
            true,
            "global_remove",
            op::registry::GLOBAL_REMOVE,
        ),
        (
            "wl_compositor",
            false,
            "create_surface",
            op::compositor::CREATE_SURFACE,
        ),
        (
            "wl_subcompositor",
            false,
            "get_subsurface",
            op::subcompositor::GET_SUBSURFACE,
        ),
        (
            "wl_subsurface",
            false,
            "set_position",
            op::subsurface::SET_POSITION,
        ),
        (
            "wl_subsurface",
            false,
            "set_desync",
            op::subsurface::SET_DESYNC,
        ),
        ("wl_shm", false, "create_pool", op::shm::CREATE_POOL),
        (
            "wl_shm_pool",
            false,
            "create_buffer",
            op::pool::CREATE_BUFFER,
        ),
        ("wl_surface", false, "destroy", op::surface::DESTROY),
        ("wl_surface", false, "attach", op::surface::ATTACH),
        ("wl_surface", false, "damage", op::surface::DAMAGE),
        ("wl_surface", false, "frame", op::surface::FRAME),
        ("wl_surface", false, "commit", op::surface::COMMIT),
        (
            "wp_viewporter",
            false,
            "get_viewport",
            op::viewporter::GET_VIEWPORT,
        ),
        (
            "wp_viewport",
            false,
            "set_destination",
            op::viewport::SET_DESTINATION,
        ),
        ("xdg_wm_base", false, "destroy", op::wm_base::DESTROY),
        (
            "xdg_wm_base",
            false,
            "get_xdg_surface",
            op::wm_base::GET_XDG_SURFACE,
        ),
        ("xdg_wm_base", false, "pong", op::wm_base::PONG),
        ("xdg_wm_base", true, "ping", op::wm_base::PING),
        ("xdg_surface", false, "destroy", op::xdg_surface::DESTROY),
        (
            "xdg_surface",
            false,
            "get_toplevel",
            op::xdg_surface::GET_TOPLEVEL,
        ),
        (
            "xdg_surface",
            false,
            "get_popup",
            op::xdg_surface::GET_POPUP,
        ),
        (
            "xdg_surface",
            false,
            "set_window_geometry",
            op::xdg_surface::SET_WINDOW_GEOMETRY,
        ),
        (
            "xdg_surface",
            false,
            "ack_configure",
            op::xdg_surface::ACK_CONFIGURE,
        ),
        ("xdg_surface", true, "configure", op::xdg_surface::CONFIGURE),
        ("xdg_toplevel", false, "destroy", op::toplevel::DESTROY),
        ("xdg_toplevel", false, "set_title", op::toplevel::SET_TITLE),
        (
            "xdg_toplevel",
            false,
            "set_app_id",
            op::toplevel::SET_APP_ID,
        ),
        (
            "xdg_toplevel",
            false,
            "set_max_size",
            op::toplevel::SET_MAX_SIZE,
        ),
        (
            "xdg_toplevel",
            false,
            "set_min_size",
            op::toplevel::SET_MIN_SIZE,
        ),
        (
            "xdg_toplevel",
            false,
            "set_fullscreen",
            op::toplevel::SET_FULLSCREEN,
        ),
        (
            "xdg_toplevel",
            false,
            "unset_fullscreen",
            op::toplevel::UNSET_FULLSCREEN,
        ),
        ("xdg_toplevel", true, "configure", op::toplevel::CONFIGURE),
        ("xdg_toplevel", true, "close", op::toplevel::CLOSE),
        (
            "xdg_toplevel",
            true,
            "configure_bounds",
            op::toplevel::CONFIGURE_BOUNDS,
        ),
        (
            "xdg_toplevel",
            true,
            "wm_capabilities",
            op::toplevel::WM_CAPABILITIES,
        ),
        ("wl_seat", false, "release", op::seat::RELEASE),
        ("wl_seat", true, "capabilities", op::seat::CAPABILITIES),
        ("wl_seat", true, "name", op::seat::NAME),
        ("wl_keyboard", true, "enter", op::keyboard::ENTER),
        ("wl_keyboard", true, "leave", op::keyboard::LEAVE),
        ("wl_keyboard", true, "key", op::keyboard::KEY),
        (
            "zwp_text_input_v3",
            false,
            "set_cursor_rectangle",
            op::text_input::SET_CURSOR_RECTANGLE,
        ),
        ("zwp_text_input_v3", true, "enter", op::text_input::ENTER),
        ("zwp_text_input_v3", true, "leave", op::text_input::LEAVE),
        (
            "wl_data_device",
            false,
            "start_drag",
            op::data_device::START_DRAG,
        ),
        (
            "wl_data_device",
            true,
            "data_offer",
            op::data_device::DATA_OFFER,
        ),
        ("wl_data_device", true, "enter", op::data_device::ENTER),
        ("wl_data_device", true, "leave", op::data_device::LEAVE),
        ("wl_data_device", true, "motion", op::data_device::MOTION),
        ("wl_data_device", true, "drop", op::data_device::DROP),
        (
            "wl_data_device",
            true,
            "selection",
            op::data_device::SELECTION,
        ),
        ("wl_data_offer", false, "accept", op::data_offer::ACCEPT),
        ("wl_data_offer", false, "receive", op::data_offer::RECEIVE),
        ("wl_data_offer", false, "finish", op::data_offer::FINISH),
        (
            "wl_data_offer",
            false,
            "set_actions",
            op::data_offer::SET_ACTIONS,
        ),
        ("wl_data_offer", true, "offer", op::data_offer::OFFER),
        (
            "wl_data_offer",
            true,
            "source_actions",
            op::data_offer::SOURCE_ACTIONS,
        ),
        ("wl_data_offer", true, "action", op::data_offer::ACTION),
    ] {
        let found = place(interface, events, message);
        assert_eq!(found, Some(usize::from(number)), "{interface}.{message}");
    }
}

#[test]
fn a_client_sees_only_what_it_is_allowed_to() {
    let mut bench = Bench::new();
    bench.attach();
    let said = bench.client();
    let names = find(&said, "wl_registry", op::registry::GLOBAL);
    assert_eq!(names.len(), t::GLOBALS.len());
    let spies = |body: &&[u8]| body[4..].starts_with(&string("zwlr_screencopy_manager_v1"));
    assert!(!names.iter().any(spies));
    // І не дістане його, навіть якщо вгадає номер.
    let body = [
        words(&[900]),
        string("zwlr_screencopy_manager_v1"),
        words(&[1, 3]),
    ];
    bench.request(2, op::registry::BIND, &body.concat());
    assert!(!bench.relay.has_client());
    assert!(bench.compositor().is_empty());
}

#[test]
fn the_window_is_not_the_clients() {
    let mut bench = Bench::new();
    bench.attach();
    let shown = bench.window();
    let said = bench.compositor();
    // Поверхня клієнта — дочірня в нашій.
    let family = find(&said, "wl_subcompositor", op::subcompositor::GET_SUBSURFACE);
    assert_eq!(word(family[0], 8), Ok(bench.top));
    assert!(find(&said, "wl_surface", op::surface::ATTACH).is_empty());
    bench.configure(800, 600, 7);
    let said = bench.client();
    let sizes = find(&said, "xdg_toplevel", op::toplevel::CONFIGURE);
    assert_eq!(sizes, [words(&[800, 600, 0])]);
    bench.draw(shown, [800, 600], 7);
    let said = bench.compositor();
    assert_eq!(
        find(&said, "xdg_surface", op::xdg_surface::ACK_CONFIGURE),
        [words(&[7])]
    );
    let geometry = find(&said, "xdg_surface", op::xdg_surface::SET_WINDOW_GEOMETRY);
    assert_eq!(geometry, [words(&[0, 0, 800, 600])]);
    let cover = find(&said, "wp_viewport", op::viewport::SET_DESTINATION);
    assert_eq!(cover, [words(&[800, 600])]);
    // Тінь клієнта лишається за краєм вікна.
    let place = find(&said, "wl_subsurface", op::subsurface::SET_POSITION);
    let back = |by: i32| (-by).cast_unsigned();
    assert_eq!(place, [words(&[back(10), back(20)])]);
    let (_, last, opcode, _) = said.last().unwrap();
    assert_eq!((*last, *opcode), (bench.top, op::surface::COMMIT));
}

#[test]
fn a_lost_client_leaves_the_window_and_nothing_in_it() {
    let (mut bench, _) = Bench::shown();
    let window = bench.compositor.one(&t::XDG_TOPLEVEL);
    bench.relay.lose(false).unwrap();
    bench.compositor();
    assert_eq!(bench.compositor.one(&t::WL_SURFACE), bench.top);
    assert!(bench.compositor.all(&t::WL_SUBSURFACE).is_empty());
    // Лишилось саме тло.
    assert_eq!(bench.compositor.all(&t::WL_BUFFER).len(), 1);
    for _ in 0..3 {
        bench.attach();
        let shown = bench.window();
        let said = bench.client();
        // Композитор мовчить: вікно він уже має, тож розмір каже тримач.
        let sizes = find(&said, "xdg_toplevel", op::toplevel::CONFIGURE);
        assert_eq!(sizes, [words(&[800, 600, 0])]);
        bench.draw(shown, [800, 600], 7);
        let said = bench.compositor();
        // Удруге того самого не підтверджують: це помилка протоколу.
        assert!(find(&said, "xdg_surface", op::xdg_surface::ACK_CONFIGURE).is_empty());
        assert_eq!(bench.compositor.one(&t::XDG_TOPLEVEL), window);
    }
}

#[test]
fn a_kept_frame_waits_for_the_next_one() {
    let (mut bench, _) = Bench::shown();
    bench.relay.lose(true).unwrap();
    bench.compositor();
    let frame = bench.compositor.all(&t::WL_SURFACE);
    assert_eq!(frame.len(), 2, "the frame is gone at once");
    bench.attach();
    let shown = bench.window();
    let before = bench.compositor.objects.clone();
    bench.draw(shown, [800, 600], 7);
    let said = bench.compositor();
    assert!(
        frame
            .iter()
            .all(|id| bench.compositor.objects.contains_key(id))
    );
    // Новий кадр справді на екрані.
    let asked = find(&said, "wl_surface", op::surface::FRAME);
    assert!(!before.contains_key(&word(asked[0], 0).unwrap()));
    bench.event(word(asked[0], 0).unwrap(), 0, &words(&[0]));
    let said = bench.compositor();
    assert_eq!(find(&said, "wl_surface", op::surface::DESTROY).len(), 1);
    assert_eq!(bench.compositor.all(&t::WL_SUBSURFACE).len(), 1);
}

#[test]
fn a_cover_waits_for_no_one() {
    for keep in [false, true] {
        let (mut bench, _) = Bench::shown();
        if keep {
            bench.relay.lose(true).unwrap();
        }
        bench.relay.cover([9, 9, 9]).unwrap();
        let said = bench.compositor();
        assert_eq!(bench.compositor.one(&t::WL_SURFACE), bench.top);
        assert!(!bench.relay.has_client());
        // І одразу новим кольором.
        assert_eq!(find(&said, "wl_surface", op::surface::ATTACH).len(), 1);
        assert_eq!(bench.compositor.all(&t::WL_BUFFER).len(), 1);
    }
}

#[test]
fn keys_go_to_the_client_only_after_it_is_seen() {
    let mut bench = Bench::new();
    for round in 0..2 {
        bench.attach();
        let seat = bench.bind(&t::WL_SEAT, 5);
        let keyboard = bench.make(seat, 1, &t::WL_KEYBOARD, &[]);
        let shown = bench.window();
        let said = bench.compositor();
        // Клавіатура — та сама в обох: інакше Hyprland клавіш новій не слав би.
        let seats = find(&said, "wl_registry", op::registry::BIND);
        let named = |body: &&&[u8]| body[4..].starts_with(&string("wl_seat"));
        assert_eq!(seats.iter().filter(named).count(), 1 - round);
        let seat = bench.compositor.one(&t::WL_SEAT);
        if round == 0 {
            bench.event(seat, op::seat::CAPABILITIES, &words(&[3]));
            bench.event(seat, op::seat::NAME, &string("seat0"));
        }
        let said = bench.client();
        assert_eq!(
            find(&said, "wl_seat", op::seat::CAPABILITIES),
            [words(&[3])]
        );
        assert_eq!(find(&said, "wl_seat", op::seat::NAME), [string("seat0")]);
        let keys = bench.compositor.one(&t::WL_KEYBOARD);
        let enter = words(&[5, bench.top, 0]);
        bench.event(keys, op::keyboard::ENTER, &enter);
        bench.event(keys, op::keyboard::KEY, &words(&[6, 0, 30, 1]));
        assert!(bench.client().iter().all(|(_, id, ..)| *id != keyboard));
        if round == 0 {
            bench.configure(800, 600, 7);
        }
        bench.draw(shown, [800, 600], 7);
        bench.compositor();
        let said = bench.client();
        assert_eq!(
            find(&said, "wl_keyboard", op::keyboard::ENTER),
            [words(&[5, shown.root, 0])]
        );
        assert!(find(&said, "wl_keyboard", op::keyboard::KEY).is_empty());
        bench.event(keys, op::keyboard::KEY, &words(&[8, 0, 30, 1]));
        assert_eq!(
            find(&bench.client(), "wl_keyboard", op::keyboard::KEY).len(),
            1
        );
    }
}

/// Після `hyprlock` Hyprland повертає клавіатуру, а що вікно знову діє, не каже.
#[test]
fn a_window_with_the_keyboard_is_active() {
    let mut bench = Bench::new();
    bench.attach();
    let seat = bench.bind(&t::WL_SEAT, 5);
    bench.make(seat, 1, &t::WL_KEYBOARD, &[]);
    let shown = bench.window();
    bench.compositor();
    bench.configure(800, 600, 7);
    bench.draw(shown, [800, 600], 7);
    bench.compositor();
    bench.client();
    let keys = bench.compositor.one(&t::WL_KEYBOARD);
    let top = bench.top;
    let states = |bench: &mut Bench| {
        let said = bench.client();
        let told = find(&said, "xdg_toplevel", op::toplevel::CONFIGURE);
        told.iter()
            .map(|body| body[8..].to_vec())
            .collect::<Vec<_>>()
    };
    bench.event(keys, op::keyboard::ENTER, &words(&[8, top, 0]));
    assert_eq!(states(&mut bench), [words(&[4, 4])]);
    bench.event(keys, op::keyboard::LEAVE, &words(&[9, top]));
    assert_eq!(states(&mut bench), [words(&[0])]);
    // Композитор, який каже це сам, удруге цього не почує.
    let window = bench.compositor.one(&t::XDG_TOPLEVEL);
    let body = words(&[800, 600, 8, 1, 4]);
    bench.event(window, op::toplevel::CONFIGURE, &body);
    let xdg = bench.compositor.one(&t::XDG_SURFACE);
    bench.event(xdg, op::xdg_surface::CONFIGURE, &words(&[10]));
    assert_eq!(states(&mut bench), [words(&[8, 1, 4])]);
    bench.event(keys, op::keyboard::ENTER, &words(&[11, top, 0]));
    assert!(states(&mut bench).is_empty());
}

#[test]
fn an_empty_window_follows_the_compositor() {
    let (mut bench, shown) = Bench::shown();
    bench.configure(500, 400, 8);
    // Поки клієнт малює, відповідає він.
    assert!(bench.compositor().is_empty());
    bench.request(shown.root, op::surface::COMMIT, &[]);
    bench.relay.lose(false).unwrap();
    bench.compositor();
    bench.configure(0, 0, 9);
    bench.configure(300, 200, 10);
    let said = bench.compositor();
    assert_eq!(
        find(&said, "xdg_surface", op::xdg_surface::ACK_CONFIGURE),
        [words(&[9]), words(&[10])]
    );
    let cover = find(&said, "wp_viewport", op::viewport::SET_DESTINATION);
    assert_eq!(cover, [words(&[300, 200])]);
    // «Вирішуй сам» для нового клієнта — розмір, який вікно вже має.
    bench.configure(0, 0, 11);
    bench.attach();
    bench.window();
    let sizes = bench.client();
    let sizes = find(&sizes, "xdg_toplevel", op::toplevel::CONFIGURE);
    assert_eq!(sizes, [words(&[300, 200, 0])]);
}

#[test]
fn a_ping_and_a_close_find_who_can_answer() {
    let (mut bench, shown) = Bench::shown();
    let wm = bench.compositor.one(&t::XDG_WM_BASE);
    let window = bench.compositor.one(&t::XDG_TOPLEVEL);
    bench.event(wm, op::wm_base::PING, &words(&[41]));
    bench.event(window, op::toplevel::CLOSE, &[]);
    let said = bench.client();
    assert_eq!(
        find(&said, "xdg_wm_base", op::wm_base::PING),
        [words(&[41])]
    );
    assert_eq!(find(&said, "xdg_toplevel", op::toplevel::CLOSE).len(), 1);
    assert!(!bench.relay.take_closing());
    assert!(bench.compositor().is_empty());
    let base = bench.client.one(&t::XDG_WM_BASE);
    bench.request(base, op::wm_base::PONG, &words(&[41]));
    let said = bench.compositor();
    assert_eq!(
        find(&said, "xdg_wm_base", op::wm_base::PONG),
        [words(&[41])]
    );

    bench.relay.lose(false).unwrap();
    bench.compositor();
    bench.event(wm, op::wm_base::PING, &words(&[42]));
    let said = bench.compositor();
    assert_eq!(
        find(&said, "xdg_wm_base", op::wm_base::PONG),
        [words(&[42])]
    );
    bench.event(window, op::toplevel::CLOSE, &[]);
    assert!(bench.relay.take_closing());

    // Клієнт закрив вікно сам.
    bench.attach();
    let shown = Shown { ..shown };
    let again = bench.window();
    assert_eq!(again.toplevel, shown.toplevel);
    bench.request(again.toplevel, op::toplevel::DESTROY, &[]);
    bench.request(again.xdg, op::xdg_surface::DESTROY, &[]);
    bench.compositor();
    assert!(bench.compositor.all(&t::XDG_TOPLEVEL).is_empty());
    assert!(bench.relay.has_client());
}

#[test]
fn a_menu_hangs_on_our_window() {
    let (mut bench, shown) = Bench::shown();
    let compositor = bench.client.one(&t::WL_COMPOSITOR);
    let wm = bench.client.one(&t::XDG_WM_BASE);
    let surface = bench.make(compositor, 0, &t::WL_SURFACE, &[]);
    let place = bench.make(wm, 1, &t::XDG_POSITIONER, &[]);
    let get = op::wm_base::GET_XDG_SURFACE;
    let xdg = bench.make(wm, get, &t::XDG_SURFACE, &[surface]);
    let get = op::xdg_surface::GET_POPUP;
    bench.make(xdg, get, &t::XDG_POPUP, &[shown.xdg, place]);
    let window = bench.compositor.one(&t::XDG_SURFACE);
    let said = bench.compositor();
    let popup = find(&said, "xdg_surface", op::xdg_surface::GET_POPUP);
    assert_eq!(word(popup[0], 4), Ok(window));

    // Рамку просять для вікна, а не для того, що в ньому.
    let frames = bench.bind(&t::ORG_KDE_KWIN_SERVER_DECORATION_MANAGER, 1);
    let one = &t::ORG_KDE_KWIN_SERVER_DECORATION;
    bench.make(frames, 0, one, &[shown.root]);
    let said = bench.compositor();
    let framed = find(&said, "org_kde_kwin_server_decoration_manager", 0);
    assert_eq!(word(framed[0], 4), Ok(bench.top));
}

#[test]
fn news_for_a_lost_client_is_not_heard_by_the_next() {
    let (mut bench, _) = Bench::shown();
    let seat = bench.bind(&t::WL_SEAT, 5);
    let manager = bench.bind(&t::WL_DATA_DEVICE_MANAGER, 3);
    let device = bench.make(manager, 1, &t::WL_DATA_DEVICE, &[seat]);
    // Хай композитор ще не знає, що клієнта немає.
    let bytes = bench.relay.to_server.take();
    bench.compositor.hear(&bytes, true);
    let above = bench.compositor.one(&t::WL_DATA_DEVICE);
    let offer = |bench: &mut Bench, id: u32| {
        bench.compositor.objects.insert(id, &t::WL_DATA_OFFER);
        bench.event(above, 0, &words(&[id]));
        bench.event(id, 0, &string("text/plain"));
    };
    offer(&mut bench, SERVER);
    // Чим вона є, ще не сказано, тож клієнт про неї не чув.
    assert!(bench.client().is_empty());
    bench.event(above, op::data_device::SELECTION, &words(&[SERVER]));
    let said = bench.client();
    assert_eq!(said[0].1, device);
    let offers = bench.client.all(&t::WL_DATA_OFFER);
    assert_eq!(offers.len(), 1);
    assert_eq!(find(&said, "wl_data_offer", 0), [string("text/plain")]);
    let selected = find(&said, "wl_data_device", op::data_device::SELECTION);
    assert_eq!(selected, [words(&offers)]);
    bench.attach();
    offer(&mut bench, SERVER + 1);
    assert!(find(&bench.client(), "wl_data_offer", 0).is_empty());
    bench.compositor();
    // Обидві прибрано: інакше композитор тримав би їх, доки живе вікно.
    assert!(bench.compositor.all(&t::WL_DATA_OFFER).is_empty());
}

#[test]
fn a_client_out_of_order_loses_its_place_and_not_the_window() {
    type Act<'a> = &'a dyn Fn(&mut Bench, Shown);
    let broken: [Act<'_>; 8] = [
        &|bench, _| bench.request(4000, 0, &[]),
        &|bench, shown| bench.request(shown.root, 77, &[]),
        // Дія новіша за версію, яку клієнт узяв сам.
        &|bench, shown| bench.request(shown.root, 10, &words(&[1, 1])),
        &|bench, shown| bench.request(shown.root, op::surface::ATTACH, &words(&[0])),
        // Номер, який уже зайнято.
        &|bench, _| bench.request(1, op::display::SYNC, &words(&[2])),
        &|bench, _| bench.request(1, op::display::SYNC, &words(&[SERVER])),
        // Дескриптор, якого не дали.
        &|bench, _| {
            let shm = bench.client.all(&t::WL_SHM)[0];
            bench.request(shm, op::shm::CREATE_POOL, &words(&[4000, 64]));
        },
        &|bench, shown| {
            let place = words(&[0, 0, 0, 0]);
            bench.request(shown.xdg, op::xdg_surface::SET_WINDOW_GEOMETRY, &place);
            bench.request(shown.root, op::surface::COMMIT, &[]);
        },
    ];
    for (number, broken) in broken.iter().enumerate() {
        let (mut bench, shown) = Bench::shown();
        broken(&mut bench, shown);
        assert!(!bench.relay.has_client(), "{number}");
        bench.compositor();
        assert_eq!(bench.compositor.one(&t::WL_SURFACE), bench.top, "{number}");
        assert_eq!(bench.compositor.all(&t::XDG_TOPLEVEL).len(), 1, "{number}");
    }
}

#[test]
fn a_new_ground_leaves_the_client_alone() {
    let (mut bench, _) = Bench::shown();
    bench.compositor();
    bench.relay.ground([9, 9, 9]).unwrap();
    let said = bench.compositor();
    assert_eq!(find(&said, "wl_surface", op::surface::ATTACH).len(), 1);
    assert_eq!(find(&said, "wl_surface", op::surface::DESTROY).len(), 0);
    assert!(bench.relay.has_client());
    // І тому, хто ще лише стартує, — теж.
    let mut bench = Bench::new();
    bench.relay.attach(false).unwrap();
    bench.relay.ground([7, 7, 7]).unwrap();
    assert!(bench.relay.has_client());
    bench.join();
    bench.window();
    assert!(bench.relay.has_client());
}

#[test]
fn the_name_of_the_window_is_not_the_clients() {
    let (mut bench, shown) = Bench::shown();
    bench.compositor();
    for opcode in [op::toplevel::SET_TITLE, op::toplevel::SET_APP_ID] {
        bench.request(shown.toplevel, opcode, &string("what the chat says"));
    }
    assert!(bench.relay.has_client());
    assert!(bench.compositor().is_empty());
    // Межі розміру — теж не спадок.
    bench.request(
        shown.toplevel,
        op::toplevel::SET_MAX_SIZE,
        &words(&[10, 10]),
    );
    bench.compositor();
    bench.relay.cover([1, 2, 3]).unwrap();
    let said = bench.compositor();
    for opcode in [op::toplevel::SET_MAX_SIZE, op::toplevel::SET_MIN_SIZE] {
        assert_eq!(
            find(&said, "xdg_toplevel", opcode),
            [words(&[0, 0]).as_slice()]
        );
    }
}

/// Відео на весь екран не лишає таким екрана блокування. Розгорнутого людиною не чіпаємо.
#[test]
fn a_full_screen_ends_with_the_client_who_asked_for_it() {
    let unset = |said: &[Said]| {
        let name = op::toplevel::UNSET_FULLSCREEN;
        find(said, "xdg_toplevel", name).len()
    };
    for (asks, expected) in [
        (&[][..], 0),
        (&[op::toplevel::SET_FULLSCREEN][..], 1),
        (
            &[op::toplevel::SET_FULLSCREEN, op::toplevel::UNSET_FULLSCREEN],
            0,
        ),
    ] {
        for keep in [None, Some(false), Some(true)] {
            let (mut bench, shown) = Bench::shown();
            for opcode in asks {
                let output: &[u32] = match *opcode {
                    op::toplevel::SET_FULLSCREEN => &[0],
                    _ => &[],
                };
                bench.request(shown.toplevel, *opcode, &words(output));
            }
            bench.compositor();
            match keep {
                None => bench.relay.cover([1, 2, 3]).unwrap(),
                Some(keep) => bench.relay.lose(keep).unwrap(),
            }
            assert_eq!(unset(&bench.compositor()), expected);
            bench.relay.cover([1, 2, 3]).unwrap();
            assert_eq!(unset(&bench.compositor()), 0);
        }
    }
}

#[test]
fn a_cover_is_confirmed_once_the_compositor_has_it() {
    let pair = || UnixStream::pair().unwrap();
    let ((server, compositor), (core, holder)) = (pair(), pair());
    for socket in [&server, &core, &holder] {
        socket.set_nonblocking(true).unwrap();
    }
    let link = WindowLink::new(core);
    let mut holder = Holder {
        relay: Relay::new([0; 3]).unwrap(),
        server,
        core: GivenReader::new(holder.try_clone().unwrap()),
        news: holder,
        order: Vec::new(),
        client: None,
        keep: false,
        covered: 0,
    };
    link.cover([1, 2, 3]).unwrap();
    link.cover([4, 5, 6]).unwrap();
    assert!(holder.turn().unwrap());
    // Композитор ще не чув.
    assert_eq!(link.news(), Ok(WindowNews::default()));
    holder.flush().unwrap();
    let covered = WindowNews {
        closing: false,
        covered: 2,
        ..WindowNews::default()
    };
    assert_eq!(link.news(), Ok(covered));
    drop(holder);
    assert_eq!(link.news(), Err(WindowLost));
    drop(compositor);
}

#[test]
fn what_is_sent_is_wiped_though_more_is_waiting() {
    let (ours, theirs) = UnixStream::pair().unwrap();
    ours.set_nonblocking(true).unwrap();
    let mut out = Outbox::default();
    let body = vec![7; 60_000];
    for object in 1..40 {
        out.say(object, 0, body.clone(), None).unwrap();
    }
    let all = out.len();
    out.flush(&ours).unwrap();
    // Лишилось рівно те, чого сокет не взяв, і читач дістане все підряд.
    let left = out.len();
    assert!(left > 0 && left < all);
    let mut got = Vec::new();
    let mut part = vec![0; 1 << 16];
    while got.len() < all {
        let read = (&theirs).read(&mut part).unwrap();
        got.extend_from_slice(&part[..read]);
        out.flush(&ours).unwrap();
    }
    assert_eq!(out.len(), 0);
    let step = 60_008;
    let starts = got.chunks(step).map(|one| word(one, 0).unwrap());
    assert!(starts.eq(1..40));
}

/// Клієнт із буфером обміну, і `wl_data_device` з боку композитора.
fn with_clipboard() -> (Bench, u32, u32) {
    let (mut bench, _) = Bench::shown();
    let seat = bench.bind(&t::WL_SEAT, 5);
    let manager = bench.bind(&t::WL_DATA_DEVICE_MANAGER, 3);
    let device = bench.make(manager, 1, &t::WL_DATA_DEVICE, &[seat]);
    bench.compositor();
    let above = bench.compositor.one(&t::WL_DATA_DEVICE);
    (bench, device, above)
}

impl Bench {
    fn offer(&mut self, device: u32, id: u32, kinds: &[&str]) {
        self.compositor.objects.insert(id, &t::WL_DATA_OFFER);
        self.event(device, op::data_device::DATA_OFFER, &words(&[id]));
        for kind in kinds {
            self.event(id, op::data_offer::OFFER, &string(kind));
        }
        self.event(id, op::data_offer::SOURCE_ACTIONS, &words(&[3]));
    }

    fn drag(&mut self, device: u32, id: u32) {
        let body = words(&[70, self.top, 0, 0, id]);
        self.event(device, op::data_device::ENTER, &body);
        self.event(device, op::data_device::MOTION, &words(&[1, 2, 3]));
    }
}

fn null() -> std::os::fd::OwnedFd {
    std::fs::File::open("/dev/null").unwrap().into()
}

/// Шлях від UI був би шляхом від кого завгодно: про перетягнуте він не чує нічого, а сам
/// перетягнути нічого не може (`AUDIT.md` S240).
#[test]
fn a_dropped_file_goes_past_the_client() {
    let (mut bench, device, above) = with_clipboard();
    bench.offer(above, SERVER, &["text/plain", "text/uri-list"]);
    bench.drag(above, SERVER);
    let said = bench.compositor();
    let accepted = [words(&[70]), string("text/uri-list")].concat();
    let accept = find(&said, "wl_data_offer", op::data_offer::ACCEPT);
    assert_eq!(accept, [accepted]);
    let copies = find(&said, "wl_data_offer", op::data_offer::SET_ACTIONS);
    assert_eq!(copies, [words(&[1, 1])]);
    assert_eq!(bench.relay.take_drags(), [Drag::Over]);
    // Ще не відпустили: брати нічого.
    bench.relay.take_drop(null()).unwrap();
    assert!(bench.compositor().is_empty());

    bench.event(SERVER, op::data_offer::ACTION, &words(&[1]));
    bench.event(above, op::data_device::DROP, &[]);
    bench.event(above, op::data_device::LEAVE, &[]);
    assert_eq!(bench.relay.take_drags(), [Drag::Dropped]);
    bench.relay.take_drop(null()).unwrap();
    let said = bench.compositor();
    let asked = find(&said, "wl_data_offer", op::data_offer::RECEIVE);
    assert_eq!(asked, [string("text/uri-list")]);
    bench.relay.end_drop().unwrap();
    let said = bench.compositor();
    assert_eq!(
        find(&said, "wl_data_offer", op::data_offer::FINISH).len(),
        1
    );
    assert!(bench.compositor.all(&t::WL_DATA_OFFER).is_empty());
    assert!(bench.client().is_empty());

    // Свого клієнт не перетягує.
    let manager = bench.client.one(&t::WL_DATA_DEVICE_MANAGER);
    let source = bench.make(manager, 0, &t::WL_DATA_SOURCE, &[]);
    let root = bench.client.all(&t::WL_SURFACE)[0];
    let drag = words(&[source, root, 0, 5]);
    bench.compositor();
    bench.request(device, op::data_device::START_DRAG, &drag);
    assert!(bench.relay.has_client());
    assert!(bench.compositor().is_empty());
}

#[test]
fn only_files_are_taken_and_only_while_there_is_someone_to_take_them() {
    let (mut bench, _, above) = with_clipboard();
    bench.offer(above, SERVER, &["text/plain"]);
    bench.drag(above, SERVER);
    let said = bench.compositor();
    let accept = find(&said, "wl_data_offer", op::data_offer::ACCEPT);
    assert_eq!(accept, [words(&[70, 0])]);
    bench.event(above, op::data_device::DROP, &[]);
    assert!(bench.relay.take_drags().is_empty());

    // Понесли далі.
    bench.offer(above, SERVER + 1, &["text/uri-list"]);
    bench.drag(above, SERVER + 1);
    bench.event(above, op::data_device::LEAVE, &[]);
    assert_eq!(bench.relay.take_drags(), [Drag::Over, Drag::Away]);

    // Відпустили, а вікно вже закрили.
    bench.offer(above, SERVER + 2, &["text/uri-list"]);
    bench.drag(above, SERVER + 2);
    bench.event(above, op::data_device::DROP, &[]);
    bench.relay.cover([1, 2, 3]).unwrap();
    assert!(bench.relay.is_covered());
    bench.compositor();
    bench.relay.take_drop(null()).unwrap();
    assert!(bench.compositor().is_empty());
    assert!(bench.compositor.all(&t::WL_DATA_OFFER).is_empty());
}

#[test]
fn a_copied_picture_is_given_to_the_core_and_the_client_keeps_the_clipboard() {
    let (mut bench, _, above) = with_clipboard();
    let received = |bench: &mut Bench| {
        bench.relay.paste(null()).unwrap();
        let said = bench.compositor();
        let kinds = find(&said, "wl_data_offer", op::data_offer::RECEIVE);
        kinds.first().map(|kind| kind.to_vec())
    };
    let select = |bench: &mut Bench, id: u32| {
        bench.event(above, op::data_device::SELECTION, &words(&[id]));
        bench.compositor();
    };
    bench.offer(above, SERVER, &["image/jpeg", "image/png", "text/html"]);
    // Чим вона є, ще не сказано.
    assert_eq!(received(&mut bench), None);
    select(&mut bench, SERVER);
    assert_eq!(received(&mut bench), Some(string("image/png")));
    let said = bench.client();
    assert_eq!(find(&said, "wl_data_offer", 0).len(), 3);

    // Клієнт із нею попрощався.
    let offer = bench.client.one(&t::WL_DATA_OFFER);
    bench.request(offer, 2, &[]);
    bench.compositor();
    assert_eq!(received(&mut bench), None);

    bench.offer(above, SERVER + 1, &["text/plain"]);
    select(&mut bench, SERVER + 1);
    assert_eq!(received(&mut bench), None);
    bench.offer(above, SERVER + 2, &["image/jpeg"]);
    select(&mut bench, SERVER + 2);
    assert_eq!(received(&mut bench), Some(string("image/jpeg")));
    select(&mut bench, 0);
    assert_eq!(received(&mut bench), None);
}
