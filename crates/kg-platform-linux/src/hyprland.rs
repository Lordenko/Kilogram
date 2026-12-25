//! Показати наше вікно в Hyprland і дати йому фокус: Wayland клієнтові цього не дозволяє, тож
//! просимо сам композитор — його сокетом для `hyprctl`.
//!
//! - Сокет синхронний: доки з'єднання відкрите, Hyprland стоїть. Тож запит — один, відповідь —
//!   до кінця, строки короткі, а ходить сюди лише допоміжний потік.
//! - Немає змінної [`SIGNATURE`] — це не Hyprland, і вікно лишається там, де було.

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
/// Довше за «ok» — уже відмова.
const ANSWER_MAX: u64 = 1 << 10;

/// Чому не вийшло. Без подробиць (інваріант 8).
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

#[cfg(test)]
#[allow(clippy::indexing_slicing, clippy::arithmetic_side_effects)]
mod tests {
    use std::os::unix::net::UnixListener;
    use std::thread;

    use super::*;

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
    fn an_older_version_is_asked_in_its_own_words() {
        let (hyprland, heard) = compositor("raise", &["ok", "Invalid dispatcher", "ok\n"]);
        hyprland.raise(5).unwrap();
        hyprland.raise(5).unwrap();
        assert_eq!(
            heard.join().unwrap(),
            [
                "/dispatch hl.dsp.focus({ window = 'pid:5' })",
                "/dispatch hl.dsp.focus({ window = 'pid:5' })",
                "/dispatch focuswindow pid:5",
            ]
        );
        assert!(matches!(hyprland.raise(1), Err(HyprlandError::Os(_))));
    }

    #[test]
    fn a_silent_compositor_is_not_waited_for() {
        let dir = std::env::temp_dir().join(format!("kg-hypr-mute-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("hypr/one")).unwrap();
        let hyprland = Hyprland::at(dir.clone(), OsStr::new("one")).unwrap();
        let listener = UnixListener::bind(&hyprland.socket).unwrap();
        let begin = std::time::Instant::now();
        assert!(hyprland.raise(1).is_err());
        assert!(begin.elapsed() < TIMEOUT * 4);
        drop(listener);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
