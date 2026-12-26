//! Вікно, яке переживає UI-процеси: його тримає окремий процес — той самий бінарник свіжим образом
//! (`kg_platform_linux::hold_window`; `AUDIT.md` D87, S200).
//!
//! Ядро каже йому, хто малює далі й коли негайно закрити все рівним тлом. Ключів і вмісту чатів у
//! ньому немає, тож він переживає і заміну образу ядра: інакше в суворому режимі вікно зникало б
//! при кожному блокуванні.

use std::ffi::OsString;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use kg_platform_linux::{
    Child, ChildCommand, Color, Sandbox, WindowLink, WindowNews, enter_child, hold_window,
    inherited, ipc_pair, reexec, wayland_socket,
};

use crate::ui::Lost;

/// Аргумент, за яким бінарник стає цим процесом.
pub(crate) const ARGUMENT: &str = "--window";
/// Під цим іменем вікно переходить від образу ядра до наступного.
pub(crate) const INHERITED: &str = "KG_WINDOW";

/// Що треба, щоб знайти композитор.
const ENVIRONMENT: [&str; 2] = ["WAYLAND_DISPLAY", "XDG_RUNTIME_DIR"];

/// Скільки чекати, доки тримач прибере з екрана кадр: довше — він завис, і вікно прибираємо разом
/// із ним (`AUDIT.md` S202).
const COVER: Duration = Duration::from_secs(1);
/// Те саме, доки процес лише стартує: на екрані ще нічого немає.
const START: Duration = Duration::from_secs(10);

pub(crate) struct Window {
    child: Child,
    link: WindowLink,
    /// Накази закрити вікно, про виконання яких тримач іще не сказав.
    covering: u32,
    cover_by: Option<Instant>,
}

impl Window {
    /// Лише з головного потоку (пастка 1 зони `kg-platform-linux`). `None` — композитора немає, і
    /// вікна не буде: так ядро ганяють перевірки.
    pub(crate) fn start(color: Color) -> Result<Option<Self>, Lost> {
        let Some(wayland) = wayland_socket() else {
            return Ok(None);
        };
        let (ours, theirs) = ipc_pair().map_err(|_| Lost)?;
        let socket = UnixStream::from(ours);
        socket.set_nonblocking(true).map_err(|_| Lost)?;
        let sandbox = Sandbox::window(&wayland).map_err(|_| Lost)?;
        let known = |(name, _): &(OsString, _)| ENVIRONMENT.iter().any(|known| name == known);
        let environment: Vec<_> = std::env::vars_os().filter(known).collect();
        let command = ChildCommand::new("/proc/self/exe").arg(ARGUMENT);
        #[cfg(feature = "dev")]
        let (command, environment) = dev(command, environment);
        let command = command.env(environment).sandbox(sandbox);
        let child = command.spawn(theirs).map_err(|_| Lost)?;
        let mut window = Self::new(child, WindowLink::new(socket));
        window.order_cover(color, START)?;
        Ok(Some(window))
    }

    /// Вікно попереднього образу ядра. Лише до першого потоку.
    pub(crate) fn inherit() -> Option<Self> {
        let (socket, child) = inherited(INHERITED)?;
        Some(Self::new(child, WindowLink::new(socket.into())))
    }

    const fn new(child: Child, link: WindowLink) -> Self {
        Self {
            child,
            link,
            covering: 0,
            cover_by: None,
        }
    }

    pub(crate) fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Стає читабельним, коли є звістка або процес зник.
    pub(crate) fn socket(&self) -> BorrowedFd<'_> {
        self.link.as_fd()
    }

    /// Канал для нового UI: далі малює він.
    pub(crate) fn invite(&self) -> Result<OwnedFd, Lost> {
        let (ours, theirs) = ipc_pair().map_err(|_| Lost)?;
        self.link.attach(&ours).map_err(|_| Lost)?;
        Ok(theirs)
    }

    /// Останній кадр того, хто зараз у вікні, лишити до першого кадру наступного.
    pub(crate) fn keep(&self) -> Result<(), Lost> {
        self.link.keep().map_err(|_| Lost)
    }

    /// Негайно лишити саме тло. Не чекає: чи виконано, каже [`Self::listen`].
    pub(crate) fn cover(&mut self, color: Color) -> Result<(), Lost> {
        self.order_cover(color, COVER)
    }

    /// Лише перефарбувати тло: хто малює чи ось-ось почне, лишається.
    pub(crate) fn ground(&self, color: Color) -> Result<(), Lost> {
        self.link.ground(color).map_err(|_| Lost)
    }

    fn order_cover(&mut self, color: Color, within: Duration) -> Result<(), Lost> {
        self.link.cover(color).map_err(|_| Lost)?;
        self.covering = self.covering.saturating_add(1);
        let by = Instant::now().checked_add(within);
        self.cover_by = [self.cover_by, by].into_iter().flatten().min();
        Ok(())
    }

    /// Доки тримач мусить озватись.
    pub(crate) const fn deadline(&self) -> Option<Instant> {
        self.cover_by
    }

    /// Відпущені над вікном файли: чужа програма запише їх шляхи в `to`, повз UI.
    pub(crate) fn take_drop(&self, to: &OwnedFd) -> Result<(), Lost> {
        self.link.take_drop(to).map_err(|_| Lost)
    }

    /// Відпущене прочитано чи не потрібне: чужа програма більше не чекає.
    pub(crate) fn end_drop(&self) -> Result<(), Lost> {
        self.link.end_drop().map_err(|_| Lost)
    }

    /// Скопійована картинка — в `to`. Немає її — `to` просто закриється.
    pub(crate) fn paste(&self, to: &OwnedFd) -> Result<(), Lost> {
        self.link.paste(to).map_err(|_| Lost)
    }

    /// Що сталось без нашої волі. Помилка — тримача немає або він завис.
    pub(crate) fn listen(&mut self) -> Result<WindowNews, Lost> {
        let news = self.link.news().map_err(|_| Lost)?;
        self.covering = self.covering.saturating_sub(news.covered);
        if self.covering == 0 {
            self.cover_by = None;
        }
        if self.cover_by.is_some_and(|by| Instant::now() >= by) {
            return Err(Lost);
        }
        Ok(news)
    }

    /// Убиває процес, не чекаючи: збирає його викликач (`AUDIT.md` D30).
    pub(crate) fn kill(self) -> Child {
        // Як в `Ui::kill`: помилка — лише «такого pidfd немає», а він наш.
        let _ = self.child.signal_kill();
        self.child
    }
}

/// Замінює образ ядра свіжим, а вікно лишає тим самим. Повертається лише з помилкою.
pub(crate) fn restart(
    environment: Vec<(OsString, OsString)>,
    window: Option<&Window>,
) -> std::io::Error {
    let kept = window.map(|window| (INHERITED, window.socket(), &window.child));
    reexec(environment, kept)
}

/// Через тримача йде все набране, тож перевірка шукає мітку і в його пам'яті.
#[cfg(feature = "dev")]
fn dev(
    command: ChildCommand,
    mut environment: Vec<(OsString, OsString)>,
) -> (ChildCommand, Vec<(OsString, OsString)>) {
    let watched = crate::process::dev::DUMPABLE;
    environment.extend(std::env::var_os(watched).map(|value| (watched.into(), value)));
    (
        command.output(kg_platform_linux::Output::Inherit),
        environment,
    )
}

/// Сам процес. Запущений не ядром — мовчки код 2.
pub(crate) fn serve() -> ExitCode {
    let Ok(core) = enter_child() else {
        return ExitCode::from(2);
    };
    if rustix::thread::set_name(c"kilogram-window").is_err() {
        return ExitCode::FAILURE;
    }
    #[cfg(feature = "dev")]
    if std::env::var_os(crate::process::dev::DUMPABLE).is_some() {
        use rustix::process::{DumpableBehavior, set_dumpable_behavior};
        let _ = set_dumpable_behavior(DumpableBehavior::Dumpable);
    }
    match hold_window(core) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}
