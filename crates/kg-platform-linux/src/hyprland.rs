//! Стіл, на якому стоїть наше вікно, у Hyprland (`AUDIT.md` D87).
//!
//! Після блокування вікно нове, і композитор ставить його туди, де людина зараз. Wayland клієнтові
//! про столи не каже, тож питаємо сам композитор — його сокетом для `hyprctl`.
//!
//! - Сокет синхронний: доки з'єднання відкрите, Hyprland стоїть. Тож запит — один, відповідь —
//!   до кінця, строки короткі, а ходить сюди лише допоміжний потік.
//! - У відповіді є заголовки чужих вікон. Звідти береться лише стіл вікна з нашим pid, решта
//!   відкидається не зберігаючись.
//! - Немає змінної [`SIGNATURE`] — це не Hyprland, і вікно лишається там, де з'явилось.

#![deny(clippy::indexing_slicing, clippy::arithmetic_side_effects)]

use std::ffi::OsStr;
use std::fmt;
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

/// За цією змінною Hyprland упізнають його клієнти.
pub const SIGNATURE: &str = "HYPRLAND_INSTANCE_SIGNATURE";

/// Відповідь готова одразу; довше чекати — тримати весь екран.
const TIMEOUT: Duration = Duration::from_millis(500);
/// Опис сотень вікон.
const ANSWER_MAX: u64 = 1 << 20;
/// Вкладеність відповіді: у справжньої — три рівні.
const DEPTH_MAX: u8 = 16;

/// Чому не вийшло. Подробиць немає: у відповіді можуть бути чужі заголовки (інваріант 8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum HyprlandError {
    /// Помилка сокета; код `errno`, 0 — без коду.
    Os(i32),
    /// Композитор відмовив чи відповів незрозуміло.
    Answer,
}

impl fmt::Display for HyprlandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Os(code) => write!(f, "compositor socket error (errno {code})"),
            Self::Answer => f.write_str("the compositor did not understand"),
        }
    }
}

impl std::error::Error for HyprlandError {}

impl From<io::Error> for HyprlandError {
    fn from(e: io::Error) -> Self {
        Self::Os(e.raw_os_error().unwrap_or(0))
    }
}

/// Стіл, як його звати композиторові. Назву дала людина, тож у `Debug` її немає.
#[derive(Clone, PartialEq, Eq)]
pub struct Workspace(String);

impl fmt::Debug for Workspace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Workspace(..)")
    }
}

impl Workspace {
    /// Звичайний стіл — за номером, названий і прихований — за назвою. Назва йде в команду, яку
    /// Hyprland виконує як Lua, тож усе, чим можна вийти з рядка, — не назва.
    fn new(id: i64, name: &str) -> Option<Self> {
        if id > 0 {
            return Some(Self(id.to_string()));
        }
        let breaks = |c: char| c.is_control() || matches!(c, '\'' | '"' | '\\' | ',' | ';');
        if name.is_empty() || name.contains(breaks) {
            return None;
        }
        let special = name == "special" || name.starts_with("special:");
        let prefix = if special { "" } else { "name:" };
        Some(Self(format!("{prefix}{name}")))
    }

    /// Рядок, яким стіл переживає заміну образу процесу.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.0
    }

    /// Стіл із [`Workspace::name`]. Рядок міг підсунути й хтось інший, тож правила ті самі.
    #[must_use]
    pub fn known(name: &str) -> Option<Self> {
        let id = name.parse().unwrap_or(0);
        let plain = name.strip_prefix("name:").unwrap_or(name);
        Self::new(id, plain).filter(|Self(same)| same == name)
    }
}

/// Сокет запитів одного Hyprland.
#[derive(Clone, Debug)]
pub struct Hyprland {
    socket: PathBuf,
}

impl Hyprland {
    /// Той, у чиєму сеансі нас запущено; `None` — композитор інший.
    #[must_use]
    pub fn ours() -> Option<Self> {
        let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
        let signature = std::env::var_os(SIGNATURE)?;
        Self::at(runtime.into(), &signature)
    }

    fn at(runtime: PathBuf, signature: &OsStr) -> Option<Self> {
        let name = signature.to_str().filter(|name| !name.is_empty())?;
        // Мітка — частина шляху: ні вийти з каталогу, ні вказати інший вона не може.
        let plain = |c: char| c.is_ascii_alphanumeric() || c == '_';
        name.chars().all(plain).then(|| Self {
            socket: runtime.join("hypr").join(name).join(".socket.sock"),
        })
    }

    fn ask(&self, request: &str) -> Result<Vec<u8>, HyprlandError> {
        let mut socket = UnixStream::connect(&self.socket)?;
        socket.set_write_timeout(Some(TIMEOUT))?;
        socket.set_read_timeout(Some(TIMEOUT))?;
        socket.write_all(request.as_bytes())?;
        let mut answer = Vec::new();
        socket.take(ANSWER_MAX).read_to_end(&mut answer)?;
        Ok(answer)
    }

    /// Виконує команду: нову, з Lua, а не зрозумів — стару. Чужої мови Hyprland не виконує, лише
    /// відмовляє.
    fn act(&self, new: &str, old: &str) -> Result<(), HyprlandError> {
        for command in [new, old] {
            let said = self.ask(&format!("/dispatch {command}"))?;
            if said.trim_ascii() == b"ok" {
                return Ok(());
            }
        }
        Err(HyprlandError::Answer)
    }

    /// На якому столі вікно процесу `pid`; `None` — вікна ще немає.
    ///
    /// # Errors
    /// Див. [`HyprlandError`].
    pub fn workspace_of(&self, pid: u32) -> Result<Option<Workspace>, HyprlandError> {
        let answer = self.ask("j/clients")?;
        find_workspace(&answer, pid).ok_or(HyprlandError::Answer)
    }

    /// Переносить вікно на стіл, не йдучи за ним: фокус лишається там, де людина.
    ///
    /// # Errors
    /// Див. [`HyprlandError`].
    pub fn send(&self, pid: u32, to: &Workspace) -> Result<(), HyprlandError> {
        let Workspace(to) = to;
        self.act(
            &format!(
                "hl.dsp.window.move({{ window = 'pid:{pid}', workspace = '{to}', follow = false }})"
            ),
            &format!("movetoworkspacesilent {to},pid:{pid}"),
        )
    }

    /// Показує вікно й дає йому фокус: лише коли людина сама про це попросила.
    ///
    /// # Errors
    /// Див. [`HyprlandError`].
    pub fn raise(&self, pid: u32) -> Result<(), HyprlandError> {
        self.act(
            &format!("hl.dsp.focus({{ window = 'pid:{pid}' }})"),
            &format!("focuswindow pid:{pid}"),
        )
    }
}

/// Стіл вікна процесу `pid` у переліку вікон. Ззовні `None` — це не перелік, всередині — вікна в
/// ньому немає або його стіл не назвати.
#[must_use]
pub fn find_workspace(clients: &[u8], pid: u32) -> Option<Option<Workspace>> {
    let mut json = Json(clients);
    let mut found = None;
    json.array(|json| {
        let (mut whose, mut place) = (None, None);
        json.object(|json, key| {
            match key {
                "pid" => whose = json.integer(),
                "workspace" => place = json.workspace()?,
                _ => json.skip(0)?,
            }
            Some(())
        })?;
        if whose == Some(i64::from(pid)) {
            found = place;
        }
        Some(())
    })?;
    Some(found)
}

/// Рівно стільки JSON, скільки треба для одного поля: заголовки вікон вигадують чужі програми, і
/// шукати поле просто за текстом вони могли б завадити.
struct Json<'a>(&'a [u8]);

impl Json<'_> {
    /// Наступний значущий байт, не забираючи його.
    fn peek(&mut self) -> Option<u8> {
        self.0 = self.0.trim_ascii_start();
        self.0.first().copied()
    }

    fn eat(&mut self, expected: u8) -> Option<()> {
        (self.peek()? == expected).then(|| self.0 = self.0.get(1..).unwrap_or_default())
    }

    /// Елементи між дужками через кому.
    fn list(
        &mut self,
        [open, close]: [u8; 2],
        mut each: impl FnMut(&mut Self) -> Option<()>,
    ) -> Option<()> {
        self.eat(open)?;
        if self.peek()? == close {
            return self.eat(close);
        }
        loop {
            each(self)?;
            if self.peek()? == close {
                return self.eat(close);
            }
            self.eat(b',')?;
        }
    }

    fn array(&mut self, each: impl FnMut(&mut Self) -> Option<()>) -> Option<()> {
        self.list(*b"[]", each)
    }

    fn object(&mut self, mut each: impl FnMut(&mut Self, &str) -> Option<()>) -> Option<()> {
        self.list(*b"{}", |json| {
            let key = json.string()?;
            json.eat(b':')?;
            each(json, &key)
        })
    }

    /// Рядок. Екрановане всередині лишається як є: назва столу з ним однаково не годиться.
    fn string(&mut self) -> Option<String> {
        self.eat(b'"')?;
        let mut escaped = false;
        let end = self.0.iter().position(|&b| {
            let ends = b == b'"' && !escaped;
            escaped = b == b'\\' && !escaped;
            ends
        })?;
        let (text, rest) = self.0.split_at_checked(end)?;
        self.0 = rest.get(1..)?;
        Some(String::from_utf8_lossy(text).into_owned())
    }

    /// Число, `true`, `false` чи `null`: усе до роздільника.
    fn word(&mut self) -> Option<&str> {
        self.peek()?;
        let ends = |b: &u8| matches!(b, b',' | b']' | b'}') || b.is_ascii_whitespace();
        let end = self.0.iter().position(ends).unwrap_or(self.0.len());
        let (word, rest) = self.0.split_at_checked(end).filter(|_| end > 0)?;
        self.0 = rest;
        std::str::from_utf8(word).ok()
    }

    fn integer(&mut self) -> Option<i64> {
        self.word()?.parse().ok()
    }

    fn workspace(&mut self) -> Option<Option<Workspace>> {
        let (mut id, mut name) = (0, String::new());
        self.object(|json, key| {
            match key {
                "id" => id = json.integer()?,
                "name" => name = json.string()?,
                _ => json.skip(0)?,
            }
            Some(())
        })?;
        Some(Workspace::new(id, &name))
    }

    fn skip(&mut self, depth: u8) -> Option<()> {
        let deeper = depth.checked_add(1).filter(|depth| *depth < DEPTH_MAX)?;
        match self.peek()? {
            b'"' => self.string().map(|_| ()),
            b'[' => self.array(|json| json.skip(deeper)),
            b'{' => self.object(|json, _| json.skip(deeper)),
            _ => self.word().map(|_| ()),
        }
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, clippy::arithmetic_side_effects)]
mod tests {
    use std::os::unix::net::UnixListener;
    use std::thread;

    use super::*;

    /// Як відповідає Hyprland 0.57.2, без зайвих полів. Чужий заголовок вдає з себе наше вікно.
    const CLIENTS: &str = r#"[{
    "address": "0x55d0", "mapped": true, "at": [22, 60], "size": [1, 2],
    "workspace": { "id": 3, "name": "3" },
    "class": "browser", "title": "\"}, {\"pid\": 77, \"workspace\": {\"id\": 9, \"name\": \"9\"}",
    "pid": 41, "grouped": [], "tags": ["a", {"b": null}]
},{
    "address": "0x55d1", "workspace": { "id": -1337, "name": "листи й решта" }, "pid": 77
},{
    "workspace": { "id": -98, "name": "special:kilogram" }, "pid": 78
},{
    "workspace": { "id": -5, "name": "a'}) os.exit() --" }, "pid": 79
}]
"#;

    fn found(pid: u32) -> Option<String> {
        find_workspace(CLIENTS.as_bytes(), pid)
            .unwrap()
            .map(|Workspace(name)| name)
    }

    #[test]
    fn only_our_own_window_is_found() {
        assert_eq!(found(41).as_deref(), Some("3"));
        assert_eq!(found(77).as_deref(), Some("name:листи й решта"));
        assert_eq!(found(78).as_deref(), Some("special:kilogram"));
        // Назвою з лапкою можна було б дописати команду композиторові.
        assert_eq!(found(79), None);
        assert_eq!(found(80), None);
        assert_eq!(find_workspace(b"[]", 1), Some(None));
    }

    #[test]
    fn a_workspace_survives_a_new_image_of_the_process() {
        for pid in [41, 77, 78] {
            let place = find_workspace(CLIENTS.as_bytes(), pid).unwrap().unwrap();
            assert_eq!(Workspace::known(place.name()), Some(place));
        }
        let foreign = [
            "",
            "0",
            "-5",
            "+3",
            "3 ",
            "mail",
            "name:",
            "name:special:x",
            "name:a'b",
            "special:a;b",
        ];
        for name in foreign {
            assert_eq!(Workspace::known(name), None, "{name}");
        }
    }

    #[test]
    fn broken_lists_are_refused() {
        for cut in 0..CLIENTS.trim_end().len() {
            let part = &CLIENTS.as_bytes()[..cut];
            assert_eq!(find_workspace(part, 41), None, "{cut}");
        }
        let deep = format!("[{{\"a\": {}1{}}}]", "[".repeat(40), "]".repeat(40));
        assert_eq!(find_workspace(deep.as_bytes(), 1), None);
        assert_eq!(find_workspace(b"unknown request", 1), None);
    }

    #[test]
    fn the_socket_is_that_of_our_session() {
        let at = |name: &str| Hyprland::at("/run/user/1".into(), OsStr::new(name));
        let socket = at("11cb_17_4").unwrap().socket;
        assert_eq!(
            socket,
            PathBuf::from("/run/user/1/hypr/11cb_17_4/.socket.sock")
        );
        for name in ["", "..", "../x", "/tmp"] {
            assert!(at(name).is_none(), "{name}");
        }
    }

    /// Композитор, який на кожен запит відповідає наступним із `answers` і повертає почуте.
    fn compositor(
        name: &str,
        answers: &'static [&str],
    ) -> (Hyprland, thread::JoinHandle<Vec<String>>) {
        let dir = std::env::temp_dir().join(format!("kg-hypr-{name}-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("hypr/one")).unwrap();
        let hyprland = Hyprland::at(dir.clone(), OsStr::new("one")).unwrap();
        let listener = UnixListener::bind(&hyprland.socket).unwrap();
        let heard = thread::spawn(move || {
            let mut heard = Vec::new();
            for answer in answers {
                let (mut peer, _) = listener.accept().unwrap();
                let mut request = [0; 256];
                let n = peer.read(&mut request).unwrap();
                heard.push(String::from_utf8(request[..n].to_vec()).unwrap());
                peer.write_all(answer.as_bytes()).unwrap();
            }
            std::fs::remove_dir_all(dir).unwrap();
            heard
        });
        (hyprland, heard)
    }

    #[test]
    fn a_window_is_moved_without_following_it() {
        let (hyprland, heard) = compositor("move", &[CLIENTS, "ok", "Invalid dispatcher", "ok\n"]);
        let place = hyprland.workspace_of(78).unwrap().unwrap();
        hyprland.send(5, &place).unwrap();
        // Старіша версія Lua не знає.
        hyprland.raise(5).unwrap();
        assert_eq!(
            heard.join().unwrap(),
            [
                "j/clients",
                "/dispatch hl.dsp.window.move({ window = 'pid:5', workspace = 'special:kilogram', \
                 follow = false })",
                "/dispatch hl.dsp.focus({ window = 'pid:5' })",
                "/dispatch focuswindow pid:5",
            ]
        );
        assert!(matches!(
            hyprland.workspace_of(1),
            Err(HyprlandError::Os(_))
        ));
    }

    #[test]
    fn a_silent_compositor_is_not_waited_for() {
        let dir = std::env::temp_dir().join(format!("kg-hypr-mute-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("hypr/one")).unwrap();
        let hyprland = Hyprland::at(dir.clone(), OsStr::new("one")).unwrap();
        let listener = UnixListener::bind(&hyprland.socket).unwrap();
        let begin = std::time::Instant::now();
        assert!(hyprland.workspace_of(1).is_err());
        assert!(begin.elapsed() < TIMEOUT * 4);
        drop(listener);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
