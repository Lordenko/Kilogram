//! UI-процес і канал до нього. Екранів у процесу один: наступний — у свіжому.

use std::collections::VecDeque;
use std::io::{ErrorKind, Write};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Instant;

use kg_ipc::{Buffers, Receiver, SECRET_BODY_MAX, Step, ToCore, ToUi};
use kg_platform_linux::{
    Child, ChildCommand, Sandbox, ipc_pair, send_with, ui_environment, wayland_socket,
};
use kg_secmem::{Arena, SecretArray};

/// Скільки чекають на відправку. UI, що не читає, завис: показане в ньому вже не наше.
const QUEUE_MAX: usize = 4 * 1024 * 1024;

/// UI зник, завис чи порушив протокол. Причина не важлива: відповідь завжди одна.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Lost;

/// Тіло кадру: пароль — у заблокованій пам'яті, решта — в купі.
pub(crate) enum Body {
    Plain(Vec<u8>),
    Secret(SecretArray<SECRET_BODY_MAX>, usize),
}

impl AsRef<[u8]> for Body {
    fn as_ref(&self) -> &[u8] {
        match self {
            Self::Plain(bytes) => bytes,
            Self::Secret(array, len) => array.expose().get(..*len).unwrap_or_default(),
        }
    }
}

impl AsMut<[u8]> for Body {
    fn as_mut(&mut self) -> &mut [u8] {
        match self {
            Self::Plain(bytes) => bytes,
            Self::Secret(array, len) => array.expose_mut().get_mut(..*len).unwrap_or_default(),
        }
    }
}

struct Bodies(Arena);

impl Buffers for Bodies {
    type Buf = Body;

    fn limit(&self, kind: u16) -> Option<usize> {
        ToCore::limit(kind)
    }

    fn take(&mut self, kind: u16, len: usize) -> Option<Body> {
        if ToCore::is_secret(kind) {
            Some(Body::Secret(self.0.array().ok()?, len))
        } else {
            Some(Body::Plain(vec![0; len]))
        }
    }
}

pub(crate) struct Ui {
    child: Child,
    socket: UnixStream,
    receiver: Receiver<Bodies>,
    queue: Vec<u8>,
    sent: usize,
    /// Дескриптори, які йдуть разом із байтом черги на цьому місці.
    given: VecDeque<(usize, [OwnedFd; 2])>,
    /// Чи привітався: до того ядро нічого не каже.
    pub(crate) greeted: bool,
    pub(crate) since: Instant,
}

impl Ui {
    /// Запускає процес. Лише з головного потоку (пастка 1 зони `kg-platform-linux`).
    pub(crate) fn start(program: &Path, arena: &Arena) -> Result<Self, Lost> {
        let (ours, theirs) = ipc_pair().map_err(|_| Lost)?;
        let socket = UnixStream::from(ours);
        socket.set_nonblocking(true).map_err(|_| Lost)?;
        let environment = ui_environment(std::env::vars_os(), false);
        // Landlock є, а набір не склався — не запускаємо: тихо без пісочниці гірше.
        let relaxed = cfg!(feature = "dev");
        let sandbox = Sandbox::ui(wayland_socket().as_deref(), relaxed).map_err(|_| Lost)?;
        let command = ChildCommand::new(program).sandbox(sandbox);
        #[cfg(feature = "dev")]
        let (command, environment) = dev(command, environment);
        let child = command.env(environment).spawn(theirs).map_err(|_| Lost)?;
        Ok(Self {
            child,
            socket,
            receiver: Receiver::new(Bodies(arena.clone())),
            queue: Vec::new(),
            sent: 0,
            given: VecDeque::new(),
            greeted: false,
            since: Instant::now(),
        })
    }

    /// Наступний кадр; `None` — поки немає.
    pub(crate) fn next(&mut self) -> Result<Option<(u16, Body)>, Lost> {
        match self.receiver.read(&mut self.socket) {
            Ok(Step::Frame(kind, body)) => Ok(Some((kind, body))),
            Ok(Step::Pending) => Ok(None),
            Ok(Step::Closed) | Err(_) => Err(Lost),
        }
    }

    pub(crate) fn send(&mut self, message: &ToUi) -> Result<(), Lost> {
        let frame = message.frame().map_err(|_| Lost)?;
        if self.queue.len().saturating_add(frame.len()) > QUEUE_MAX {
            return Err(Lost);
        }
        self.queue.extend_from_slice(&frame);
        self.flush()
    }

    /// Повідомлення, з яким ідуть дескриптори.
    pub(crate) fn give(&mut self, message: &ToUi, given: [OwnedFd; 2]) -> Result<(), Lost> {
        self.given.push_back((self.queue.len(), given));
        self.send(message)
    }

    /// Дописує, скільки влазить у сокет.
    pub(crate) fn flush(&mut self) -> Result<(), Lost> {
        while self.sent < self.queue.len() {
            let next = self.given.front();
            // До дескрипторів — лише те, що перед ними.
            let end = next.map_or(self.queue.len(), |(at, _)| *at);
            let written = if let Some((_, given)) = next.filter(|(at, _)| *at == self.sent) {
                let rest = self.queue.get(self.sent..).unwrap_or_default();
                send_with(&self.socket, rest, &given.each_ref().map(AsFd::as_fd))
            } else {
                let rest = self.queue.get(self.sent..end).unwrap_or_default();
                self.socket.write(rest)
            };
            match written {
                Ok(0) => return Err(Lost),
                Ok(n) => {
                    self.given.pop_front_if(|(at, _)| *at == self.sent);
                    self.sent = self.sent.saturating_add(n);
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(()),
                Err(_) => return Err(Lost),
            }
        }
        // Нова пам'ять, а не `clear`: відправлений текст лишився б у буфері.
        self.queue = Vec::new();
        self.sent = 0;
        Ok(())
    }

    pub(crate) const fn has_queued(&self) -> bool {
        !self.queue.is_empty()
    }

    pub(crate) fn socket(&self) -> BorrowedFd<'_> {
        self.socket.as_fd()
    }

    /// Стає читабельним, коли процес завершився.
    pub(crate) fn exit(&self) -> BorrowedFd<'_> {
        self.child.pidfd()
    }

    pub(crate) fn exited(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }

    /// Убиває процес і закриває канал, не чекаючи: збирає його викликач (`AUDIT.md` D30).
    pub(crate) fn kill(self) -> Child {
        // Помилка тут — лише «такого pidfd немає», а він наш; `Drop` для `Child` спробує ще раз.
        let _ = self.child.signal_kill();
        self.child
    }
}

#[cfg(feature = "dev")]
fn dev(
    command: ChildCommand,
    mut environment: Vec<(std::ffi::OsString, std::ffi::OsString)>,
) -> (ChildCommand, Vec<(std::ffi::OsString, std::ffi::OsString)>) {
    let stub = crate::process::dev::STUB;
    if let Some(path) = std::env::var_os(stub) {
        environment.push((stub.into(), path));
    }
    (
        command.output(kg_platform_linux::Output::Inherit),
        environment,
    )
}
