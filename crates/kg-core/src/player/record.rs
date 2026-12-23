//! Запис голосового: мікрофон → хвиля → кодувальник → пам'ять. Ні сирий звук, ні готовий файл диска не
//! торкаються, доки людина не натисне «надіслати»: тоді файл шифрує сховище, як і решту.

use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::time::Duration;

use kg_ipc::{FileTrouble, LEVEL_MAX, PlayTrouble, WAVE_COLUMNS, pack_wave};
use kg_platform_linux::{Child, Decode, channel, decode, microphone};

use super::no_decoder;
use crate::files::Envelope;
use crate::mailbox::{Inbox, Outbox, mailbox};

/// Семплів за мілісекунду: 48 кГц, моно.
const PER_MS: usize = 48;
/// Хвиля збирається з піків по стільки мілісекунд.
const PEAK_MS: usize = 10;
/// Байтів на пік: семпл — два.
const PEAK: usize = PER_MS * PEAK_MS * 2;
/// Як часто казати, скільки записано: у піках.
const TELL: usize = 10;
/// Коротше — випадкове натискання.
const LEAST: u32 = 700;
/// Довше за годину не пишемо: записане лежить у пам'яті.
const MOST: Duration = Duration::from_secs(60 * 60);
/// Година на 32 кбіт/с — 15 МіБ; більше кодувальник не скаже, якщо він цілий.
const BYTES_MAX: u64 = 32 * 1024 * 1024;
/// Тихіше за це хвиля не розтягується на всю висоту: інакше тиша виглядала б криком.
const QUIET: u16 = 2500;

/// Готове голосове.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Recorded {
    /// Ogg Opus.
    pub(crate) bytes: Vec<u8>,
    pub(crate) ms: u32,
    pub(crate) wave: Vec<u8>,
}

/// Що кажуть потоки запису.
enum Word {
    Heard {
        at: u32,
        level: u8,
    },
    /// Звук скінчився.
    Wave {
        ms: u32,
        wave: Vec<u8>,
    },
    /// Кодувальник закрив свій кінець; `None` — сказав забагато чи не прочитався.
    Bytes(Option<Vec<u8>>),
}

/// Чим скінчився запис.
pub(super) enum End {
    /// Мікрофон чи кодувальник зник сам, або минула година. Записане ще тут, і людина може його
    /// надіслати чи забути, але мусить знати, що її вже не чути.
    Stopped {
        at: u32,
    },
    Ready(Envelope, Recorded),
    Failed(PlayTrouble),
}

pub(super) struct Recording {
    microphone: Child,
    encoder: Child,
    words: Inbox<Word>,
    wave: Option<(u32, Vec<u8>)>,
    bytes: Option<Option<Vec<u8>>>,
    /// Куди надіслати, коли все дочитано.
    envelope: Option<Envelope>,
    /// Про те, що запис спинився сам, уже сказано.
    told: bool,
}

impl Recording {
    /// Не вийшло — разом із причиною віддає вже запущеного: чекати на його смерть головному потоку не
    /// можна (правило 12).
    pub(super) fn start() -> Result<Self, (PlayTrouble, Option<Child>)> {
        let failed = |_: std::io::Error| (PlayTrouble::File(FileTrouble::Failed), None);
        let (sound, from_microphone) = channel().map_err(failed)?;
        let (raw, to_encoder) = channel().map_err(failed)?;
        let (coded, from_encoder) = channel().map_err(failed)?;
        let (out, words) = mailbox().map_err(failed)?;
        let theirs = out.clone();
        let thread = |name: &str| std::thread::Builder::new().name(name.into());
        // Двома потоками: кодувальник, чий вихід ніхто не читає, перестав би читати й вхід. Не вийде
        // щось далі — закриються їхні канали, а з ними й потоки.
        thread("kg-recorder")
            .spawn(move || listen(File::from(sound), File::from(to_encoder), &out))
            .map_err(failed)?;
        thread("kg-recorded")
            .spawn(move || theirs.send(Word::Bytes(collect(File::from(coded)))))
            .map_err(failed)?;
        let encoder = decode(Decode::Record, raw, from_encoder);
        let encoder = encoder.map_err(|error| (no_decoder(error), None))?;
        let microphone = match microphone(from_microphone) {
            Ok(microphone) => microphone,
            Err(_) => return Err((PlayTrouble::NoDevice, Some(encoder))),
        };
        Ok(Self {
            microphone,
            encoder,
            words,
            wave: None,
            bytes: None,
            envelope: None,
            told: false,
        })
    }

    pub(super) fn ready(&self) -> BorrowedFd<'_> {
        self.words.as_fd()
    }

    /// Досить слухати. Файл готовий, коли кодувальник договорить.
    pub(super) fn send(&mut self, envelope: Envelope) {
        if self.envelope.is_none() {
            self.deafen();
            self.envelope = Some(envelope);
        }
    }

    /// Людина вже надіслала: лишилось дочекатись кодувальника.
    pub(super) const fn is_leaving(&self) -> bool {
        self.envelope.is_some()
    }

    fn deafen(&self) {
        // Помилка тут — лише «такого pidfd немає», а він наш.
        let _ = self.microphone.signal_kill();
    }

    pub(super) fn into_children(self) -> [Child; 2] {
        [self.microphone, self.encoder]
    }

    /// Останнє почуте і, якщо все скінчилось, чим саме.
    pub(super) fn turn(&mut self) -> (Option<(u32, u8)>, Option<End>) {
        let mut heard = None;
        // Обидва потоки зникли — усе, що мали, вони вже сказали.
        while let Ok(Some(word)) = self.words.next() {
            match word {
                Word::Heard { at, level } => heard = Some((at, level)),
                Word::Wave { ms, wave } => self.wave = Some((ms, wave)),
                Word::Bytes(bytes) => self.bytes = Some(bytes),
            }
        }
        (heard, self.end())
    }

    fn end(&mut self) -> Option<End> {
        if self.wave.is_none() && self.bytes.is_none() {
            return None;
        }
        // Скінчилось одне — не потрібне й друге: без кодувальника слухати нема куди.
        self.deafen();
        let ms = self.wave.as_ref().map(|(ms, _)| *ms)?;
        // Мікрофон нічого не дав, і ніхто його не спиняв.
        if ms == 0 && self.envelope.is_none() {
            return Some(End::Failed(PlayTrouble::NoDevice));
        }
        let coded = self.bytes.as_ref()?;
        if ms >= LEAST && coded.as_ref().is_none_or(Vec::is_empty) {
            return Some(End::Failed(PlayTrouble::File(FileTrouble::Failed)));
        }
        if self.envelope.is_none() {
            let told = std::mem::replace(&mut self.told, true);
            return (!told).then_some(End::Stopped { at: ms });
        }
        if ms < LEAST {
            return Some(End::Failed(PlayTrouble::TooShort));
        }
        let (envelope, (ms, wave)) = (self.envelope.take()?, self.wave.take()?);
        let bytes = self.bytes.take()??;
        Some(End::Ready(envelope, Recorded { bytes, ms, wave }))
    }
}

fn collect(coded: File) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let most = BYTES_MAX.saturating_add(1);
    coded.take(most).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= BYTES_MAX).then_some(bytes)
}

/// Переливає звук у кодувальник і дорогою рахує хвилю.
fn listen(mut sound: File, mut encoder: File, words: &Outbox<Word>) {
    let mut wave = Wave::default();
    let mut part = vec![0; PEAK];
    while wave.ms() < u32::try_from(MOST.as_millis()).unwrap_or(u32::MAX) {
        // Повний пік або кінець: канал віддає скільки є.
        let mut filled = 0;
        while let Some(rest) = part.get_mut(filled..).filter(|rest| !rest.is_empty()) {
            match sound.read(rest) {
                Ok(0) => break,
                Ok(n) => filled = filled.saturating_add(n),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        let Some(whole) = part.get(..PEAK).filter(|_| filled == PEAK) else {
            break;
        };
        wave.add(whole);
        if encoder.write_all(whole).is_err() {
            break;
        }
        if wave.peaks.len().is_multiple_of(TELL) {
            let (at, level) = (wave.ms(), wave.level());
            words.send(Word::Heard { at, level });
        }
    }
    // Закрите чує кодувальник: далі він дописує файл.
    drop(encoder);
    words.send(Word::Wave {
        ms: wave.ms(),
        wave: pack_wave(&wave.columns()),
    });
}

/// Найгучніше за кожні [`PEAK_MS`] мілісекунд.
#[derive(Default)]
struct Wave {
    peaks: Vec<u16>,
}

impl Wave {
    fn add(&mut self, sound: &[u8]) {
        let samples = sound.as_chunks::<2>().0.iter();
        let peak = samples.map(|sample| i16::from_le_bytes(*sample).unsigned_abs());
        self.peaks.push(peak.max().unwrap_or(0));
    }

    fn ms(&self) -> u32 {
        u32::try_from(self.peaks.len().saturating_mul(PEAK_MS)).unwrap_or(u32::MAX)
    }

    /// Стовпчик для екрана: останні [`TELL`] піків.
    fn level(&self) -> u8 {
        let last = self.peaks.iter().rev().take(TELL).copied().max();
        column(last.unwrap_or(0), u16::MAX / 4)
    }

    /// Уся хвиля, розтягнута на висоту, як це роблять офіційні клієнти.
    fn columns(&self) -> [u8; WAVE_COLUMNS] {
        let len = self.peaks.len();
        let mut columns = [0_u16; WAVE_COLUMNS];
        let place = |n: usize| n.saturating_mul(len) / WAVE_COLUMNS;
        for (n, to) in columns.iter_mut().enumerate() {
            let from = place(n);
            // Коротший за сто піків запис ділить один пік на кілька стовпчиків.
            let end = place(n.saturating_add(1)).max(from.saturating_add(1));
            let part = self.peaks.get(from..end.min(len)).unwrap_or_default();
            *to = part.iter().copied().max().unwrap_or(0);
        }
        let sum: u64 = columns.iter().map(|peak| u64::from(*peak)).sum();
        // 1,8 середнього: 18 / 10 / 100.
        let top = sum.saturating_mul(18).div_euclid(1000);
        let top = u16::try_from(top).unwrap_or(u16::MAX).max(QUIET);
        columns.map(|peak| column(peak, top))
    }
}

fn column(peak: u16, top: u16) -> u8 {
    let height = u32::from(peak).saturating_mul(LEVEL_MAX.into());
    let height = height.checked_div(top.into()).unwrap_or(0);
    u8::try_from(height).unwrap_or(LEVEL_MAX).min(LEVEL_MAX)
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, clippy::arithmetic_side_effects)]
mod tests {
    use super::*;

    fn wave(peaks: &[i16]) -> Wave {
        let mut wave = Wave::default();
        for peak in peaks {
            let mut sound = vec![0; PEAK];
            sound[10..12].copy_from_slice(&peak.to_le_bytes());
            wave.add(&sound);
        }
        wave
    }

    #[test]
    fn a_wave_shows_where_it_was_loud() {
        let mut peaks = vec![0; 500];
        peaks[250..260].fill(i16::MIN);
        let wave = wave(&peaks);
        assert_eq!(wave.ms(), 5000);
        let columns = wave.columns();
        assert_eq!((columns[49], columns[52]), (0, 0));
        assert_eq!(columns[50..52], [LEVEL_MAX; 2]);
    }

    #[test]
    fn silence_and_short_sounds_have_a_wave_too() {
        assert_eq!(Wave::default().columns(), [0; WAVE_COLUMNS]);
        assert_eq!(wave(&[0; 300]).columns(), [0; WAVE_COLUMNS]);
        // Шепіт лишається шепотом.
        let whisper = wave(&[200; 300]).columns();
        assert!(whisper.iter().all(|column| (1..5).contains(column)));
        let short = wave(&[20_000; 7]).columns();
        assert!(short.iter().all(|column| *column > 10));
        assert_eq!(wave(&[i16::MAX; 20]).level(), LEVEL_MAX);
    }
}
