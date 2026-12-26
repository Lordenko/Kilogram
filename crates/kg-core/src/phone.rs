//! Процеси дзвінка: рушій, звук і камера (`ARCHITECTURE.md` §1.10; інваріант 17).
//!
//! Хто з ким дзвонить і коли, вирішує [`kg_calls::machine`] у потоці мережі; тут — лише те, що може
//! головний потік: запустити процес, передати йому кадри й убити. Рушій дістає ключ дзвінка тільки
//! після того, як поставив фільтр syscalls, — і про це каже ядро ОС, а не він сам.
//!
//! Усе спільне між процесами — кільця в пам'яті ([`kg_platform_linux::new_ring`]); їх створює ядро,
//! нове на кожен дзвінок. Самих кадрів і звуку ядро не бачить.

pub(crate) mod camera;
pub(crate) mod sound;

use std::ffi::OsString;
use std::io::{ErrorKind, Read, Write};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;

use kg_calls::engine::{BODY_MAX, Link, Order, Start, Word, word};
use kg_platform_linux::{
    Child, ChildCommand, RingKind, Sandbox, call_engine_filter, ipc_pair, new_ring,
};

use crate::ui::Lost;
use sound::{Device, Tune};

/// Імена, за якими процеси знаходять свої кільця; рушій — `third_party/calls/host/main.cpp`.
const MICROPHONE_FD: &str = "KG_MICROPHONE_FD";
const SPEAKER_FD: &str = "KG_SPEAKER_FD";
const CAMERA_FD: &str = "KG_CAMERA_FD";
const SCREEN_FD: &str = "KG_SCREEN_FD";
const MIRROR_FD: &str = "KG_MIRROR_FD";

/// Скільки чекають на рушій. Не читає — завис.
const QUEUE_MAX: usize = 1024 * 1024;
/// Слів процесу звуку за один оберт головного циклу: зламаний сипав би ними без кінця, і
/// блокування чекало б на нього (`AUDIT.md` S91).
const WORDS: usize = 32;

/// Що сталося з процесами дзвінка.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Heard {
    /// Передати співрозмовнику.
    Signal(Vec<u8>),
    Link(Link),
    /// Чи ввімкнені в співрозмовника мікрофон і камера.
    Remote {
        microphone: bool,
        camera: bool,
    },
    /// Рушій упав чи сказав не те.
    EngineLost,
    Device(Device),
    /// Кадри своєї камери пішли — `true`; камери немає чи вона зникла — `false`.
    Camera(bool),
}

/// Кільця одного дзвінка.
struct Rings {
    microphone: OwnedFd,
    speaker: OwnedFd,
    camera: OwnedFd,
    /// Співрозмовник.
    screen: OwnedFd,
    /// Своя камера для вікна.
    mirror: OwnedFd,
}

impl Rings {
    fn new() -> Result<Self, Lost> {
        let ring = |kind| new_ring(kind).map_err(|_| Lost);
        Ok(Self {
            microphone: ring(RingKind::Sound)?,
            speaker: ring(RingKind::Sound)?,
            camera: ring(RingKind::Video)?,
            screen: ring(RingKind::Video)?,
            mirror: ring(RingKind::Video)?,
        })
    }
}

/// Процеси дзвінка, поки він є.
pub(crate) struct Phone {
    rings: Rings,
    engine: Option<Engine>,
    sound: Option<Helper>,
    camera: Option<Helper>,
    tune: Tune,
    /// Убиті, але ще не зібрані: їх забирає викликач.
    killed: Vec<Child>,
}

impl Phone {
    /// Дзвінок почався: гудки чи мелодія. Лише з головного потоку (пастка 1 зони
    /// `kg-platform-linux`).
    ///
    /// Звуку немає — дзвінок однаково є: про це скаже [`Heard::Device`].
    pub(crate) fn new(tune: Tune) -> Result<Self, Lost> {
        let mut phone = Self::silent(Rings::new()?);
        let environment = std::env::vars_os().filter(|(name, _)| name == "XDG_RUNTIME_DIR");
        phone.sound = sound::sandbox()
            .map_err(|_| Lost)
            .and_then(|sandbox| {
                Helper::start(
                    sound::ARGUMENT,
                    sandbox,
                    environment.collect(),
                    [
                        (MICROPHONE_FD, &phone.rings.microphone),
                        (SPEAKER_FD, &phone.rings.speaker),
                    ],
                )
            })
            .ok();
        phone.play(tune);
        Ok(phone)
    }

    const fn silent(rings: Rings) -> Self {
        Self {
            rings,
            engine: None,
            sound: None,
            camera: None,
            tune: Tune::Quiet,
            killed: Vec::new(),
        }
    }

    /// Дзвінок без жодного процесу: тестам досить знати, що їм сказали б.
    #[cfg(test)]
    pub(crate) fn mock() -> Self {
        Self::silent(Rings::new().unwrap())
    }

    #[cfg(test)]
    pub(crate) const fn tune(&self) -> Tune {
        self.tune
    }

    /// Що тепер грати й чи слухати мікрофон.
    pub(crate) fn play(&mut self, tune: Tune) {
        if self.tune != tune {
            self.tune = tune;
            if let Some(sound) = &mut self.sound {
                // Процес зник — про це скаже `next`.
                let _ = sound.socket.write_all(&[tune.code()]);
            }
        }
    }

    /// Запускає рушій `program`. Звук і камеру вмикає викликач окремо.
    pub(crate) fn start(&mut self, program: &Path, start: Box<Start>) -> Result<(), Lost> {
        self.engine = Some(Engine::start(program, start, &self.rings)?);
        Ok(())
    }

    pub(crate) fn signal(&mut self, data: &[u8]) -> Result<(), Lost> {
        self.order(&Order::Signal(data))
    }

    /// Мікрофон — рушієві. Процесу звуку про нього каже [`Self::play`].
    pub(crate) fn microphone(&mut self, on: bool) -> Result<(), Lost> {
        self.order(&Order::Microphone(on))
    }

    /// Камера. Вимкнена — процесу немає.
    pub(crate) fn camera(&mut self, on: bool) -> Result<(), Lost> {
        if on && self.camera.is_none() {
            self.camera = Some(film(&self.rings.camera, &self.rings.mirror)?);
        } else if !on {
            self.drop_camera();
        }
        let told = self.order(&Order::Camera(on));
        if told.is_err() {
            // Рушій завис, а камера вже знімає: без цього її ніхто б не вимкнув (`AUDIT.md` S91).
            self.drop_camera();
        }
        told
    }

    /// Останні кадри своєї камери зникають разом зі старим кільцем: його тримали лише процес камери
    /// й вікно, а їх уже вбито.
    pub(crate) fn forget_mirror(&mut self) -> Result<(), Lost> {
        self.rings.mirror = new_ring(RingKind::Video).map_err(|_| Lost)?;
        Ok(())
    }

    fn drop_camera(&mut self) {
        self.killed.extend(self.camera.take().map(Helper::kill));
    }

    fn order(&mut self, order: &Order<'_>) -> Result<(), Lost> {
        self.engine
            .as_mut()
            .map_or(Ok(()), |engine| engine.order(order))
    }

    /// Дескриптори, які стають читабельними, коли є що сказати, і чи чекає рушій на запис.
    pub(crate) fn sockets(&self) -> impl Iterator<Item = (BorrowedFd<'_>, bool)> {
        let engine = self
            .engine
            .iter()
            .map(|e| (e.socket.as_fd(), e.has_queued()));
        let helpers = self.sound.iter().chain(&self.camera);
        engine.chain(helpers.map(|helper| (helper.socket.as_fd(), false)))
    }

    /// Усе, що сталося від минулого разу. Не блокує.
    pub(crate) fn turn(&mut self) -> Vec<Heard> {
        let mut heard = Vec::new();
        if let Some(engine) = &mut self.engine
            && engine.turn(self.tune, &mut heard).is_err()
        {
            self.killed
                .extend(self.engine.take().map(|engine| engine.child));
            heard.push(Heard::EngineLost);
        }
        if let Some(sound) = &mut self.sound {
            for _ in 0..WORDS {
                let Some(code) = sound.next() else {
                    break;
                };
                match code.map(Device::from_code) {
                    Ok(Some(device)) => heard.push(Heard::Device(device)),
                    Ok(None) | Err(Lost) => {
                        self.killed.extend(self.sound.take().map(Helper::kill));
                        heard.extend(
                            [Device::Speaker(false), Device::Microphone(false)].map(Heard::Device),
                        );
                        break;
                    }
                }
            }
        }
        if let Some(camera) = &mut self.camera {
            match camera.next() {
                Some(Ok(camera::WORKS)) => heard.push(Heard::Camera(true)),
                Some(_) => {
                    self.drop_camera();
                    let _ = self.order(&Order::Camera(false));
                    heard.push(Heard::Camera(false));
                }
                None => {}
            }
        }
        // Рушій уже мертвий: викликач чекає лише на те, щоб його зібрати.
        for child in &self.killed {
            let _ = child.signal_kill();
        }
        heard
    }

    /// Кільця з кадрами для вікна: співрозмовник і своя камера.
    pub(crate) fn pictures(&self) -> Option<[OwnedFd; 2]> {
        let Rings { screen, mirror, .. } = &self.rings;
        Some([screen.try_clone().ok()?, mirror.try_clone().ok()?])
    }

    /// Вбиті процеси, які ще треба зібрати.
    pub(crate) fn take_killed(&mut self) -> Vec<Child> {
        std::mem::take(&mut self.killed)
    }

    /// Кінець дзвінка: вбиває все, не чекаючи (`AUDIT.md` D30). Прощається зі співрозмовником
    /// сервер, а не рушій.
    pub(crate) fn hang_up(mut self) -> Vec<Child> {
        self.killed
            .extend(self.engine.take().map(|engine| engine.child));
        self.killed.extend(self.sound.take().map(Helper::kill));
        self.drop_camera();
        for child in &self.killed {
            // Помилка — лише «такого pidfd немає», а він наш; `Drop` спробує ще раз.
            let _ = child.signal_kill();
        }
        self.killed
    }
}

/// Процес рушія.
struct Engine {
    child: Child,
    socket: UnixStream,
    read: Vec<u8>,
    queue: Vec<u8>,
    sent: usize,
    /// Ключ і сервери, доки рушій не готовий.
    start: Option<Box<Start>>,
}

impl Engine {
    fn start(program: &Path, start: Box<Start>, rings: &Rings) -> Result<Self, Lost> {
        let (ours, theirs) = ipc_pair().map_err(|_| Lost)?;
        let socket = UnixStream::from(ours);
        socket.set_nonblocking(true).map_err(|_| Lost)?;
        let sandbox = Sandbox::engine(program).map_err(|_| Lost)?;
        let mut command = ChildCommand::new(program).sandbox(sandbox);
        for (name, ring) in [
            (MICROPHONE_FD, &rings.microphone),
            (SPEAKER_FD, &rings.speaker),
            (CAMERA_FD, &rings.camera),
            (SCREEN_FD, &rings.screen),
        ] {
            command = command.give(name, ring.try_clone().map_err(|_| Lost)?);
        }
        let filter = call_engine_filter().map_err(|_| Lost)?;
        let filter = Order::Filter(&filter).frame().ok_or(Lost)?;
        let child = command.spawn(theirs).map_err(|_| Lost)?;
        let mut engine = Self {
            child,
            socket,
            read: Vec::new(),
            queue: Vec::new(),
            sent: 0,
            start: Some(start),
        };
        // Кілька кілобайтів у порожній буфер свіжого сокета влазять завжди.
        if engine.socket.write_all(&filter).is_err() {
            engine.child.signal_kill().map_err(|_| Lost)?;
            return Err(Lost);
        }
        Ok(engine)
    }

    fn order(&mut self, order: &Order<'_>) -> Result<(), Lost> {
        let frame = order.frame().ok_or(Lost)?;
        if self.queue.len().saturating_add(frame.len()) > QUEUE_MAX {
            return Err(Lost);
        }
        self.queue.extend_from_slice(&frame);
        // До `Config` рушій інших наказів не чекає: вони йдуть слідом за ним.
        if self.start.is_some() {
            return Ok(());
        }
        self.flush()
    }

    fn has_queued(&self) -> bool {
        self.start.is_none() && self.sent < self.queue.len()
    }

    /// Дописує, скільки влазить у сокет.
    fn flush(&mut self) -> Result<(), Lost> {
        while let Some(rest) = self.queue.get(self.sent..).filter(|rest| !rest.is_empty()) {
            match self.socket.write(rest) {
                Ok(0) => return Err(Lost),
                Ok(n) => self.sent = self.sent.saturating_add(n),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(()),
                Err(_) => return Err(Lost),
            }
        }
        self.queue = Vec::new();
        self.sent = 0;
        Ok(())
    }

    fn turn(&mut self, tune: Tune, heard: &mut Vec<Heard>) -> Result<(), Lost> {
        if self.start.is_none() {
            self.flush()?;
        }
        self.fill()?;
        let mut done = 0_usize;
        // Усе прочитане — одразу: сокет уже порожній, і про решту ніхто не нагадав би. Межа — розмір
        // буфера у `fill`.
        while let Some((word, len)) =
            word(self.read.get(done..).unwrap_or_default()).map_err(|_| Lost)?
        {
            done = done.saturating_add(len);
            match word {
                Word::Ready(_) => self.ready(tune)?,
                // Ключа ще не дали, а він уже говорить.
                _ if self.start.is_some() => return Err(Lost),
                Word::Signal(data) => heard.push(Heard::Signal(data)),
                Word::Link(link) => heard.push(Heard::Link(link)),
                Word::Remote { microphone, camera } => {
                    heard.push(Heard::Remote { microphone, camera });
                }
            }
        }
        self.read.drain(..done.min(self.read.len()));
        Ok(())
    }

    /// Рушій поставив фільтр. Чи справді — каже ядро ОС; лише тоді він дістає ключ.
    fn ready(&mut self, tune: Tune) -> Result<(), Lost> {
        let start = self.start.take().ok_or(Lost)?;
        if !self.child.is_filtered() {
            return Err(Lost);
        }
        // Просто в сокет: копія ключа в черзі пережила б відправлення. Буфер порожній, а кадр
        // менший за нього, тож запис не обривається.
        let on = tune == Tune::Talk { microphone: true };
        start.write(on, &mut self.socket).map_err(|_| Lost)?;
        self.flush()
    }

    /// Читає, скільки є, але не більше одного найдовшого кадру за раз.
    fn fill(&mut self) -> Result<(), Lost> {
        let mut part = [0; 16 * 1024];
        while self.read.len() <= BODY_MAX {
            match self.socket.read(&mut part) {
                Ok(0) => return Err(Lost),
                Ok(n) => self
                    .read
                    .extend_from_slice(part.get(..n).unwrap_or_default()),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(()),
                Err(_) => return Err(Lost),
            }
        }
        Ok(())
    }
}

/// Вмикає камеру: її кадри йдуть в обидва кільця. Лише з головного потоку.
pub(crate) fn film(frames: &OwnedFd, mirror: &OwnedFd) -> Result<Helper, Lost> {
    let sandbox = Sandbox::camera().map_err(|_| Lost)?;
    Helper::start(
        camera::ARGUMENT,
        sandbox,
        camera::permission(),
        [(CAMERA_FD, frames), (MIRROR_FD, mirror)],
    )
}

/// Посередник: цей самий бінарник, але свіжий образ без ключів, як у процесу діалогу файлів.
pub(crate) struct Helper {
    child: Child,
    socket: UnixStream,
}

impl Helper {
    fn start(
        argument: &str,
        sandbox: Sandbox,
        environment: Vec<(OsString, OsString)>,
        rings: [(&'static str, &OwnedFd); 2],
    ) -> Result<Self, Lost> {
        let (ours, theirs) = ipc_pair().map_err(|_| Lost)?;
        let socket = UnixStream::from(ours);
        socket.set_nonblocking(true).map_err(|_| Lost)?;
        let mut command = ChildCommand::new("/proc/self/exe")
            .arg(argument)
            .env(environment)
            .sandbox(sandbox);
        for (name, ring) in rings {
            command = command.give(name, ring.try_clone().map_err(|_| Lost)?);
        }
        let child = command.spawn(theirs).map_err(|_| Lost)?;
        Ok(Self { child, socket })
    }

    pub(crate) fn ready(&self) -> BorrowedFd<'_> {
        self.socket.as_fd()
    }

    /// Наступний байт; `None` — поки немає, [`Lost`] — процес зник.
    pub(crate) fn next(&mut self) -> Option<Result<u8, Lost>> {
        let mut code = [0];
        match self.socket.read(&mut code) {
            Ok(1) => Some(Ok(code[0])),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => None,
            _ => Some(Err(Lost)),
        }
    }

    pub(crate) fn kill(self) -> Child {
        let _ = self.child.signal_kill();
        self.child
    }
}

/// Процеси дзвінка для живої перевірки (`tests/calls.rs`): справжні рушій і його запуск, а звук і
/// камеру грає тест — просто в кільця.
#[cfg(feature = "dev")]
pub struct CallTrial {
    phone: Phone,
    microphone: kg_platform_linux::RingWriter,
    speaker: kg_platform_linux::RingReader,
    camera: kg_platform_linux::RingWriter,
    screen: kg_platform_linux::RingReader,
}

/// Що сталося, очима тесту.
#[cfg(feature = "dev")]
#[derive(Debug, PartialEq, Eq)]
pub enum TrialHeard {
    Signal(Vec<u8>),
    Link(Link),
    Remote {
        microphone: bool,
        camera: bool,
    },
    EngineLost,
    /// Динамік запрацював чи зламався.
    Speaker(bool),
    Microphone(bool),
}

#[cfg(feature = "dev")]
impl CallTrial {
    /// Запускає рушій. Лише з головного потоку.
    #[must_use]
    pub fn start(program: &Path, start: Box<Start>) -> Option<Self> {
        use kg_platform_linux::{RingReader, RingWriter};
        let rings = Rings::new().ok()?;
        let mut phone = Phone::silent(rings);
        phone.tune = Tune::Talk { microphone: true };
        phone.start(program, start).ok()?;
        let rings = &phone.rings;
        Some(Self {
            microphone: RingWriter::attach(&rings.microphone, RingKind::Sound).ok()?,
            speaker: RingReader::attach(&rings.speaker, RingKind::Sound).ok()?,
            camera: RingWriter::attach(&rings.camera, RingKind::Video).ok()?,
            screen: RingReader::attach(&rings.screen, RingKind::Video).ok()?,
            phone,
        })
    }

    /// Лише процес звуку, без рушія: тест стає на його місце. Лише з головного потоку.
    #[must_use]
    pub fn sound() -> Option<(
        Self,
        kg_platform_linux::RingReader,
        kg_platform_linux::RingWriter,
    )> {
        use kg_platform_linux::{RingReader, RingWriter};
        let phone = Phone::new(Tune::Ring).ok()?;
        let rings = &phone.rings;
        let microphone = RingReader::attach(&rings.microphone, RingKind::Sound).ok()?;
        let speaker = RingWriter::attach(&rings.speaker, RingKind::Sound).ok()?;
        let trial = Self {
            microphone: RingWriter::attach(&rings.microphone, RingKind::Sound).ok()?,
            speaker: RingReader::attach(&rings.speaker, RingKind::Sound).ok()?,
            camera: RingWriter::attach(&rings.camera, RingKind::Video).ok()?,
            screen: RingReader::attach(&rings.screen, RingKind::Video).ok()?,
            phone,
        };
        Some((trial, microphone, speaker))
    }

    /// Розмова; `microphone` — чи нас чути.
    pub fn talk(&mut self, microphone: bool) {
        self.phone.play(Tune::Talk { microphone });
    }

    /// Процес рушія.
    #[must_use]
    pub fn pid(&self) -> Option<u32> {
        self.phone.engine.as_ref().map(|engine| engine.child.id())
    }

    pub fn signal(&mut self, data: &[u8]) -> bool {
        self.phone.signal(data).is_ok()
    }

    /// Каже в мікрофон 10 мс звуку.
    pub fn speak(&mut self, cell: &[u8]) -> bool {
        self.microphone.push(cell)
    }

    /// Наступні 10 мс із динаміка.
    pub fn hear(&mut self, cell: &mut [u8]) -> bool {
        self.speaker.pop(cell)
    }

    pub fn film(&mut self, cell: &[u8]) -> bool {
        self.camera.push(cell)
    }

    pub fn watch(&mut self, cell: &mut [u8]) -> bool {
        self.screen.pop(cell)
    }

    /// Каже рушієві, що камеру ввімкнено: кадри дає сам тест, а не процес камери.
    #[must_use]
    pub fn camera(&mut self, on: bool) -> bool {
        self.phone.order(&Order::Camera(on)).is_ok()
    }

    pub fn turn(&mut self) -> Vec<TrialHeard> {
        let heard = self.phone.turn().into_iter();
        heard
            .filter_map(|heard| match heard {
                Heard::Signal(data) => Some(TrialHeard::Signal(data)),
                Heard::Link(link) => Some(TrialHeard::Link(link)),
                Heard::Remote { microphone, camera } => {
                    Some(TrialHeard::Remote { microphone, camera })
                }
                Heard::EngineLost => Some(TrialHeard::EngineLost),
                Heard::Device(Device::Speaker(works)) => Some(TrialHeard::Speaker(works)),
                Heard::Device(Device::Microphone(works)) => Some(TrialHeard::Microphone(works)),
                Heard::Camera(_) => None,
            })
            .collect()
    }

    /// Кінець дзвінка; повертає, скільки процесів убито й зібрано.
    #[must_use]
    pub fn hang_up(self) -> usize {
        let mut killed = self.phone.hang_up();
        killed
            .iter_mut()
            .map(|child| usize::from(child.wait().is_ok()))
            .sum()
    }
}
