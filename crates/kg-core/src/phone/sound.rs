//! Процес звуку: посередник між кільцями рушія й PipeWire.
//!
//! Сокет PipeWire дає доступ до звуку всіх програм, тож рушієві, який розбирає байти
//! співрозмовника, його не давати. Тут таких байтів немає: з кільця йде вже готовий звук. З PipeWire
//! говорить `pw-cat`, програма самого PipeWire: власний клієнт протоколу чи прив'язки до його
//! бібліотеки були б новим недовіреним кодом заради двох потоків.
//!
//! Ядро шле байт — що зараз грати ([`Tune`]), назад іде байт, коли щось запрацювало чи зламалось
//! ([`Device`]). Канал закрився — процес завершується, а `pw-cat` — слідом: його канал теж закрито.

use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitCode, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use kg_platform_linux::{
    RingKind, RingReader, RingWriter, SOUND_RATE, SOUND_SLOT, Sandbox, SpawnError,
    enter_child_with, pipewire_socket,
};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::{ioctl_fionbio, ioctl_fionread};
use rustix::pipe::fcntl_setpipe_size;

use super::{MICROPHONE_FD, SPEAKER_FD};

/// Аргумент, за яким бінарник стає цим процесом.
pub(crate) const ARGUMENT: &str = "--call-sound";
const PLAYER: &str = "/usr/bin/pw-cat";

/// Комірка кільця.
const SLOT: Duration = Duration::from_millis(10);
/// Скільки чекати, перш ніж запускати `pw-cat` знову.
const RETRY: Duration = Duration::from_secs(1);
/// Прожив стільки — отже, грає: без PipeWire `pw-cat` виходить одразу.
const WORKS: Duration = Duration::from_millis(500);
/// Скільки спати, коли робити нічого: про нову роботу будять.
const IDLE: Duration = Duration::from_secs(5);
/// Найменше, що дозволяє ядро ОС: типові 64 КіБ — це дві третини секунди затримки.
const PIPE: usize = 4096;

/// Що зараз робить звук.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tune {
    Quiet,
    /// Гудки: чекаємо, доки візьме слухавку той, кому дзвонимо.
    Dial,
    /// Дзвонять нам.
    Ring,
    /// Розмова, мікрофон вимкнено — і не слухає зовсім, а не лише не передає.
    Talk {
        microphone: bool,
    },
}

impl Tune {
    pub(crate) const fn code(self) -> u8 {
        match self {
            Self::Quiet => 0,
            Self::Dial => 1,
            Self::Ring => 2,
            Self::Talk { microphone: false } => 3,
            Self::Talk { microphone: true } => 4,
        }
    }

    const fn from_code(code: u8) -> Self {
        match code {
            1 => Self::Dial,
            2 => Self::Ring,
            3 => Self::Talk { microphone: false },
            4 => Self::Talk { microphone: true },
            _ => Self::Quiet,
        }
    }
}

/// Що процес каже ядру про пристрій.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Device {
    Speaker(bool),
    Microphone(bool),
}

impl Device {
    const fn code(self) -> u8 {
        match self {
            Self::Speaker(false) => 0,
            Self::Speaker(true) => 1,
            Self::Microphone(false) => 2,
            Self::Microphone(true) => 3,
        }
    }

    pub(crate) const fn from_code(code: u8) -> Option<Self> {
        Some(match code {
            0 => Self::Speaker(false),
            1 => Self::Speaker(true),
            2 => Self::Microphone(false),
            3 => Self::Microphone(true),
            _ => return None,
        })
    }
}

/// Пісочниця цього процесу.
pub(crate) fn sandbox() -> Result<Sandbox, SpawnError> {
    let server = pipewire_socket().unwrap_or_else(|| "/nonexistent".into());
    Sandbox::sound(&server, PLAYER.as_ref())
}

struct Shared {
    tune: AtomicU8,
    core: UnixStream,
}

impl Shared {
    fn tune(&self) -> Tune {
        Tune::from_code(self.tune.load(Ordering::Acquire))
    }
}

/// Процес звуку. Запущений не ядром — мовчки код 2.
pub(crate) fn serve() -> ExitCode {
    let Ok((core, [Some(microphone), Some(speaker)])) =
        enter_child_with([MICROPHONE_FD, SPEAKER_FD])
    else {
        return ExitCode::from(2);
    };
    let (Ok(microphone), Ok(speaker)) = (
        RingWriter::attach(microphone, RingKind::Sound),
        RingReader::attach(speaker, RingKind::Sound),
    ) else {
        return ExitCode::from(2);
    };
    let _ = rustix::thread::set_name(c"kilogram-sound");
    let shared = Arc::new(Shared {
        tune: AtomicU8::new(Tune::Quiet.code()),
        core: core.into(),
    });
    let threads = [
        {
            let shared = Arc::clone(&shared);
            thread::spawn(move || play(speaker, &shared))
        },
        {
            let shared = Arc::clone(&shared);
            thread::spawn(move || record(microphone, &shared))
        },
    ];
    let mut code = [0];
    while (&shared.core).read_exact(&mut code).is_ok() {
        let [code] = code;
        shared.tune.store(code, Ordering::Release);
        threads.iter().for_each(|thread| thread.thread().unpark());
    }
    // Потоки могли застрягти на `pw-cat`: кінець процесу їх не чекає.
    ExitCode::SUCCESS
}

/// Каже ядру лише про зміни. Спершу вважається, що все працює.
struct Health {
    works: bool,
    said: fn(bool) -> Device,
}

impl Health {
    fn set(&mut self, works: bool, shared: &Shared) {
        if self.works != works {
            self.works = works;
            // Ядро зникло — зникнемо й ми, щойно це помітить головний потік.
            let _ = (&shared.core).write_all(&[(self.said)(works).code()]);
        }
    }
}

fn command(mode: &str, role: &str) -> Command {
    let mut command = Command::new(PLAYER);
    command
        .env_clear()
        .envs(std::env::var_os("XDG_RUNTIME_DIR").map(|dir| ("XDG_RUNTIME_DIR", dir)))
        .args([mode, "--raw", "--format", "s16", "--channels", "1"])
        .args(["--rate", &SOUND_RATE.to_string(), "--latency", "20ms"])
        .args(["--media-role", role, "--properties"])
        // Інакше в налаштуваннях звуку стояло б «pw-cat».
        .arg(r#"{ application.name = "Kilogram" node.description = "Kilogram" }"#)
        .arg("-")
        .stderr(Stdio::null());
    command
}

/// `pw-cat`, що живе, доки живе це значення.
struct Running(Child, Instant);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Player {
    running: Running,
    pipe: ChildStdin,
    rings: bool,
}

impl Player {
    fn start(rings: bool) -> Option<Self> {
        let role = if rings {
            "Notification"
        } else {
            "Communication"
        };
        let mut command = command("--playback", role);
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .ok()?;
        let pipe = child.stdin.take();
        let running = Running(child, Instant::now());
        let pipe = pipe?;
        fcntl_setpipe_size(&pipe, PIPE).ok()?;
        Some(Self {
            running,
            pipe,
            rings,
        })
    }

    /// Чи дочитав `pw-cat` усе: далі він чекав би на нас і тріщав.
    fn is_dry(&self) -> bool {
        ioctl_fionread(&self.pipe).is_ok_and(|waits| waits == 0)
    }
}

/// Кільце динаміка й гудки → `pw-cat`. Темп задає він: пише в нього цей потік, доки влазить.
fn play(mut ring: RingReader, shared: &Shared) {
    let mut health = Health {
        works: true,
        said: Device::Speaker,
    };
    let mut player: Option<Player> = None;
    let mut tones = Tones::default();
    let mut cell = [0; SOUND_SLOT];
    loop {
        let tune = shared.tune();
        let rings = tune == Tune::Ring;
        // Дзвінок і розмова — різні потоки: гучність дзвінків людина ставить окремо.
        if tune == Tune::Quiet || player.as_ref().is_some_and(|player| player.rings != rings) {
            player = None;
        }
        if tune == Tune::Quiet {
            ring.skip_to_last(0);
            thread::park_timeout(IDLE);
            continue;
        }
        let Some(out) = player.take().or_else(|| Player::start(rings)) else {
            health.set(false, shared);
            thread::park_timeout(RETRY);
            continue;
        };
        let out = player.insert(out);
        let ready = match tune {
            Tune::Dial | Tune::Ring => {
                tones.next(tune, &mut cell);
                true
            }
            _ => {
                tones = Tones::default();
                ring.wait(SLOT.saturating_mul(2));
                ring.pop(&mut cell) || {
                    cell.fill(0);
                    out.is_dry()
                }
            }
        };
        if ready && out.pipe.write_all(&cell).is_err() {
            player = None;
            health.set(false, shared);
            thread::park_timeout(RETRY);
        } else if out.running.1.elapsed() > WORKS {
            health.set(true, shared);
        }
    }
}

/// `pw-cat` → кільце мікрофона. Вимкнено — процесу немає, і індикатор мікрофона в системі гасне.
fn record(mut ring: RingWriter, shared: &Shared) {
    let mut health = Health {
        works: true,
        said: Device::Microphone,
    };
    let mut recorder: Option<(Running, ChildStdout)> = None;
    let mut pace = Pace::default();
    let mut cell = [0; SOUND_SLOT];
    let mut part = [0; PIPE];
    loop {
        if shared.tune() != (Tune::Talk { microphone: true }) {
            recorder = None;
            pace = Pace::default();
            thread::park_timeout(IDLE);
            continue;
        }
        let Some((running, pipe)) = recorder.take().or_else(start_recorder) else {
            health.set(false, shared);
            thread::park_timeout(RETRY);
            continue;
        };
        let (running, pipe) = recorder.insert((running, pipe));
        let _ = poll(
            &mut [PollFd::new(&pipe.as_fd(), PollFlags::IN)],
            Some(&pace.rest(Instant::now())),
        );
        let alive = match pipe.read(&mut part) {
            Ok(0) => false,
            Ok(n) => {
                pace.feed(part.get(..n).unwrap_or_default(), Instant::now());
                true
            }
            Err(e) => matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted),
        };
        while pace.take(Instant::now(), &mut cell) {
            // Рушій не встигає — слово втрачено: копити його означало б затримку до кінця розмови.
            ring.push(&cell);
        }
        if !alive {
            recorder = None;
            health.set(false, shared);
            thread::park_timeout(RETRY);
        } else if running.1.elapsed() > WORKS {
            health.set(true, shared);
        }
    }
}

fn start_recorder() -> Option<(Running, ChildStdout)> {
    let mut command = command("--record", "Communication");
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    let pipe = child.stdout.take();
    let running = Running(child, Instant::now());
    let pipe = pipe?;
    ioctl_fionbio(&pipe, true).ok()?;
    Some((running, pipe))
}

/// Розкладає порції в рівний потік комірок. `pw-cat` віддає звук по 4 КіБ, тобто по 43 мс, а
/// придушення луни в рушії чекає на рівний темп.
#[derive(Default)]
struct Pace {
    waits: VecDeque<u8>,
    next: Option<Instant>,
}

impl Pace {
    /// Більше не копити: стара мова лише додала б затримки.
    const MOST: usize = 12 * SOUND_SLOT;

    fn feed(&mut self, bytes: &[u8], now: Instant) {
        self.waits.extend(bytes);
        let extra = self.waits.len().saturating_sub(Self::MOST);
        // Парне число: пів семпла перетворило б решту на шум.
        self.waits
            .drain(..extra.next_multiple_of(2).min(self.waits.len()));
        self.next.get_or_insert(now);
    }

    /// Наступна комірка, якщо їй час.
    fn take(&mut self, now: Instant, cell: &mut [u8; SOUND_SLOT]) -> bool {
        let Some(next) = self.next.filter(|next| *next <= now) else {
            return false;
        };
        if self.waits.len() < SOUND_SLOT {
            // Лічба почнеться знову з наступної порції: так темп сам іде за годинником пристрою.
            self.next = None;
            return false;
        }
        cell.iter_mut()
            .zip(self.waits.drain(..SOUND_SLOT))
            .for_each(|(to, from)| *to = from);
        self.next = next.checked_add(SLOT);
        true
    }

    /// Скільки спати до наступної.
    fn rest(&self, now: Instant) -> Timespec {
        let rest = self.next.map_or(RETRY, |next| next.duration_since(now));
        Timespec {
            tv_sec: 0,
            tv_nsec: rest.min(Duration::from_millis(100)).subsec_nanos().into(),
        }
    }
}

/// Гудки й мелодія дзвінка: синтез замість файлів.
#[derive(Default)]
struct Tones {
    /// Семплів від початку.
    at: u32,
    phase: u16,
}

impl Tones {
    /// Гучність дзвінка; гудки — вдвічі тихіші.
    const LOUD: i32 = 12_000;
    /// Плавний початок і кінець тону, семплів: без них чути клацання.
    const EDGE: u32 = SOUND_RATE / 200;

    fn next(&mut self, tune: Tune, cell: &mut [u8; SOUND_SLOT]) {
        for sample in cell.as_chunks_mut::<2>().0 {
            *sample = self.sample(tune).to_le_bytes();
            self.at = self.at.wrapping_add(1);
        }
    }

    fn sample(&mut self, tune: Tune) -> i16 {
        const QUARTER: u32 = SOUND_RATE / 4;
        let ring = tune == Tune::Ring;
        // Секунда звуку; далі тиша: 4 с у гудків, як у телефонній мережі Європи, 2 с у дзвінка.
        let period = if ring { 3 } else { 5 };
        let place = self
            .at
            .checked_rem(SOUND_RATE.saturating_mul(period))
            .unwrap_or(0);
        if place >= SOUND_RATE {
            self.phase = 0;
            return 0;
        }
        let (hertz, within, long) = match (ring, place / QUARTER % 2) {
            (false, _) => (425, place, SOUND_RATE),
            (true, 0) => (784, place % QUARTER, QUARTER),
            (true, _) => (988, place % QUARTER, QUARTER),
        };
        let step = (hertz << 16_u32) / SOUND_RATE;
        self.phase = self.phase.wrapping_add(u16::try_from(step).unwrap_or(0));
        // Півхвилі параболою: від синуса на слух не відрізнити, а чисел із комою не треба.
        let half = i32::from(self.phase & 0x7fff);
        let wave = half.saturating_mul(0x8000_i32.saturating_sub(half)) / 0x2000;
        let wave = if self.phase & 0x8000 == 0 {
            wave
        } else {
            wave.saturating_neg()
        };
        let edge = within.min(long.saturating_sub(within)).min(Self::EDGE);
        let loud = if ring { Self::LOUD } else { Self::LOUD / 2 };
        let loud = loud.saturating_mul(i32::try_from(edge).unwrap_or(0)) / 240;
        i16::try_from(wave.saturating_mul(loud) / 0x8000).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_come_back() {
        for tune in [
            Tune::Quiet,
            Tune::Dial,
            Tune::Ring,
            Tune::Talk { microphone: false },
            Tune::Talk { microphone: true },
        ] {
            assert_eq!(Tune::from_code(tune.code()), tune);
        }
        for works in [false, true] {
            for device in [Device::Speaker(works), Device::Microphone(works)] {
                assert_eq!(Device::from_code(device.code()), Some(device));
            }
        }
        assert_eq!(Device::from_code(4), None);
    }

    /// Порції по 4 КіБ раз на 42,7 мс — як у `pw-cat` — стають комірками не рідше, ніж раз на 25 мс,
    /// і жоден байт не губиться.
    #[test]
    fn chunks_become_an_even_flow() {
        let start = Instant::now();
        let (mut pace, mut cell) = (Pace::default(), [0; SOUND_SLOT]);
        let (mut fed, mut taken, mut last) = (0_u64, 0_u64, None::<u64>);
        for ms in 0..10_000_u64 {
            let now = start + Duration::from_millis(ms);
            while fed * 4096 * 1000 / 96_000 <= ms {
                pace.feed(&[7; 4096], now);
                fed += 1;
            }
            let mut burst = 0;
            while pace.take(now, &mut cell) {
                taken += 1;
                burst += 1;
                assert!(last.is_none_or(|last| ms - last <= 25), "{ms}");
                last = Some(ms);
            }
            assert!(burst <= 1, "{ms}: {burst}");
        }
        let waits = pace.waits.len() as u64;
        assert_eq!(taken * SOUND_SLOT as u64 + waits, fed * 4096);
        assert!(waits < 2 * 4096, "{waits}");
    }

    #[test]
    fn old_speech_is_dropped_by_whole_samples() {
        let (mut pace, now) = (Pace::default(), Instant::now());
        pace.feed(&vec![1; Pace::MOST], now);
        pace.feed(&[2; 3], now);
        assert_eq!(pace.waits.len(), Pace::MOST - 1);
        assert!(pace.waits.iter().rev().take(3).all(|byte| *byte == 2));
    }

    #[test]
    fn tones_sound_and_rest() {
        let second = |tune: Tune, skip: usize| {
            let mut tones = Tones::default();
            let mut cell = [0; SOUND_SLOT];
            (0..skip * 100).for_each(|_| tones.next(tune, &mut cell));
            let mut loudest = 0;
            for _ in 0..100 {
                tones.next(tune, &mut cell);
                let samples = cell
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|s| i16::from_le_bytes(*s));
                loudest = loudest.max(samples.map(i16::unsigned_abs).max().unwrap());
            }
            loudest
        };
        assert!((5_000..=6_000).contains(&second(Tune::Dial, 0)));
        assert!((11_000..=12_000).contains(&second(Tune::Ring, 0)));
        assert_eq!((second(Tune::Dial, 1), second(Tune::Dial, 4)), (0, 0));
        assert!(second(Tune::Dial, 5) > 5_000 && second(Tune::Ring, 3) > 11_000);
        // Без стрибків: клацання чути навіть у тихому гудку.
        let (mut tones, mut before) = (Tones::default(), 0);
        for _ in 0..SOUND_RATE * 2 {
            let now = i32::from(tones.sample(Tune::Ring));
            tones.at += 1;
            assert!((now - before).abs() < 2_500, "{before} → {now}");
            before = now;
        }
    }
}
