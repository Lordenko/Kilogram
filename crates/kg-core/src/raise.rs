//! Показує вікно, коли людина натиснула сповіщення. Окремий потік — бо композитор відповідає не
//! раніше, ніж схоче, а головний не чекає ні на кого.

use std::io;
use std::sync::mpsc;

use kg_platform_linux::hyprland::Hyprland;

/// Ручка головного потоку. Композитор не той або потоку немає — тиша: вікно лишається, де було.
pub(crate) struct Raiser(Option<mpsc::Sender<u32>>);

impl Raiser {
    pub(crate) fn start() -> io::Result<Self> {
        let Some(hyprland) = Hyprland::ours() else {
            return Ok(Self(None));
        };
        let (to, orders) = mpsc::channel();
        std::thread::Builder::new()
            .name("kg-raise".into())
            .spawn(move || {
                for pid in orders {
                    let _ = hyprland.raise(pid);
                }
            })?;
        Ok(Self(Some(to)))
    }

    /// Показати вікно процесу `pid` й дати йому фокус.
    pub(crate) fn raise(&self, pid: u32) {
        if let Some(to) = &self.0 {
            let _ = to.send(pid);
        }
    }
}
