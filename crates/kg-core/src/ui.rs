//! UI-процес і канал до нього. Екранів у процесу один: наступний — у свіжому.

use std::collections::VecDeque;
use std::io::{ErrorKind, Write};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Instant;

use kg_ipc::{Buffers, Receiver, SECRET_BODY_MAX, Step, ToCore, ToUi};
use kg_platform_linux::{
    Child, ChildCommand, Sandbox, WAYLAND_FD_ENV, ipc_pair, send_with, ui_environment,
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

/// Сказане, але ще не взяте.
#[derive(Default)]
struct Queue {
    bytes: Vec<u8>,
    sent: usize,
    /// Дескриптори, які йдуть разом із байтом на цьому місці.
    given: VecDeque<(usize, Vec<OwnedFd>)>,
}

impl Queue {
    fn put(&mut self, frame: &[u8], given: Vec<OwnedFd>) -> Result<(), Lost> {
        if self.bytes.len().saturating_add(frame.len()) > QUEUE_MAX {
            return Err(Lost);
        }
        if !given.is_empty() {
            self.given.push_back((self.bytes.len(), given));
        }
        self.bytes.extend_from_slice(frame);
        Ok(())
    }

    fn flush(&mut self, socket: &mut UnixStream) -> Result<(), Lost> {
        while self.sent < self.bytes.len() {
            // До наступних дескрипторів — лише те, що перед ними: пройдені, вони не пішли б ніколи.
            let next = self.given.iter().map(|(at, _)| *at);
            let end = next.filter(|at| *at > self.sent).min();
            let end = end.unwrap_or(self.bytes.len());
            let rest = self.bytes.get(self.sent..end).unwrap_or_default();
            let written = match self.given.front().filter(|(at, _)| *at == self.sent) {
                Some((_, given)) => {
                    let given: Vec<_> = given.iter().map(AsFd::as_fd).collect();
                    send_with(&*socket, rest, &given)
                }
                None => socket.write(rest),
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
        self.bytes = Vec::new();
        self.sent = 0;
        Ok(())
    }
}

pub(crate) struct Ui {
    child: Child,
    socket: UnixStream,
    receiver: Receiver<Bodies>,
    queue: Queue,
    /// Чи привітався: до того ядро нічого не каже.
    pub(crate) greeted: bool,
    pub(crate) since: Instant,
}

impl Ui {
    /// Запускає процес. Лише з головного потоку (пастка 1 зони `kg-platform-linux`). `window` — канал
    /// до тримача вікна: самого композитора процес не бачить (`AUDIT.md` S200).
    pub(crate) fn start(
        program: &Path,
        arena: &Arena,
        window: Option<OwnedFd>,
    ) -> Result<Self, Lost> {
        let (ours, theirs) = ipc_pair().map_err(|_| Lost)?;
        let socket = UnixStream::from(ours);
        socket.set_nonblocking(true).map_err(|_| Lost)?;
        let environment = ui_environment(std::env::vars_os(), false);
        // Landlock є, а набір не склався — не запускаємо: тихо без пісочниці гірше.
        let relaxed = cfg!(feature = "dev");
        let sandbox = Sandbox::ui(relaxed).map_err(|_| Lost)?;
        let command = ChildCommand::new(program).sandbox(sandbox);
        let command = window
            .into_iter()
            .fold(command, |command, fd| command.give(WAYLAND_FD_ENV, fd));
        #[cfg(feature = "dev")]
        let (command, environment) = dev(command, environment);
        let child = command.env(environment).spawn(theirs).map_err(|_| Lost)?;
        Ok(Self {
            child,
            socket,
            receiver: Receiver::new(Bodies(arena.clone())),
            queue: Queue::default(),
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
        self.queue.put(&frame, Vec::new())?;
        self.flush()
    }

    /// Повідомлення, з яким ідуть дескриптори.
    pub(crate) fn give(&mut self, message: &ToUi, given: Vec<OwnedFd>) -> Result<(), Lost> {
        let frame = message.frame().map_err(|_| Lost)?;
        self.queue.put(&frame, given)?;
        self.flush()
    }

    /// Дописує, скільки влазить у сокет.
    pub(crate) fn flush(&mut self) -> Result<(), Lost> {
        self.queue.flush(&mut self.socket)
    }

    pub(crate) const fn has_queued(&self) -> bool {
        !self.queue.bytes.is_empty()
    }

    pub(crate) fn socket(&self) -> BorrowedFd<'_> {
        self.socket.as_fd()
    }

    /// Стає читабельним, коли процес завершився.
    pub(crate) fn pid(&self) -> u32 {
        self.child.id()
    }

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

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io::Read;

    use kg_platform_linux::GivenReader;

    use super::*;

    /// Два дзвінки поспіль, а вікно не читає: дескриптори другого колись пропускало, і з ними —
    /// весь зв'язок із вікном (`AUDIT.md` U26).
    #[test]
    fn every_pair_of_descriptors_goes_with_its_own_message() {
        let (ours, theirs) = ipc_pair().unwrap();
        let mut ours = UnixStream::from(ours);
        ours.set_nonblocking(true).unwrap();
        let null = || File::open("/dev/null").unwrap().into();
        let pair = || vec![null(), null()];
        let filler = vec![0; 1024 * 1024];
        let mut queue = Queue::default();
        for (frame, given) in [
            (filler.as_slice(), Vec::new()),
            (b"first!", pair()),
            (b"second", pair()),
            (b"the rest", Vec::new()),
        ] {
            queue.put(frame, given).unwrap();
        }
        queue.flush(&mut ours).unwrap();
        assert!(queue.sent < filler.len(), "the socket took everything");

        let mut reader = GivenReader::new(theirs);
        let mut part = [0; 4096];
        for _ in 0..filler.len() / part.len() {
            reader.read_exact(&mut part).unwrap();
            queue.flush(&mut ours).unwrap();
        }
        for (frame, pairs) in [(b"first!", 1), (b"second", 1)] {
            let mut text = [0; 6];
            reader.read_exact(&mut text).unwrap();
            assert_eq!(&text, frame);
            assert_eq!(reader.given::<2>().iter().len(), pairs);
        }
        let mut text = [0; 8];
        reader.read_exact(&mut text).unwrap();
        assert_eq!(&text, b"the rest");
        assert!(queue.bytes.is_empty() && queue.given.is_empty());
    }
}
