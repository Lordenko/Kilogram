//! Запис кружечка: камера й мікрофон → кодувальник → пам'ять. На диск — нічого, доки людина не
//! надішле: тоді файл шифрує сховище (інваріант 1). Знімає окремий процес, як і в дзвінку, а кадри
//! приходять кільцем спільної пам'яті.
//!
//! Час веде мікрофон: на кожні 40 мс звуку — один кадр, найсвіжіший із тих, що є. Камера, яка знімає
//! повільніше чи нерівно, звуку від кадрів не відсуне.

use std::fs::File;
use std::io::Write;
use std::os::fd::OwnedFd;
use std::time::Duration;

use kg_ipc::{COVER_MAX, FileTrouble, PlayTrouble, pack_wave};
use kg_platform_linux::{
    Child, Decode, Picture, ROUND_SIDE, RingKind, RingReader, TAPE_RATE, TAPE_SOUND, channel,
    decode, microphone, new_ring, tape_frame, tape_head, tape_sound,
};

use super::no_decoder;
use super::record::{PEAK, Recording, Wave, Word, collect, filled};
use crate::mailbox::{Outbox, mailbox};
use crate::phone::{Helper, film};

/// Довший Telegram кружечком не вважає.
const MOST: Duration = Duration::from_secs(60);
/// І важчий теж.
const BYTES_MAX: u64 = 12 * 1024 * 1024;
/// Котрий кадр — обкладинка: на перших камера ще звикає до світла.
const COVER_AT: u32 = TAPE_RATE / 2;
/// Скільки чекати на перший кадр: без нього запис не почався б і не скінчився ніколи.
const WARMING: u32 = TAPE_RATE * 10;
/// Як часто казати, скільки записано: у кадрах.
const TELL: u32 = 3;

/// Те, чого в голосового немає.
pub(super) struct Lens {
    /// `None` — уже вимкнена.
    pub(super) camera: Option<Helper>,
    pub(super) still: Child,
    /// Камера зникла сама.
    pub(super) blind: bool,
    /// Обкладинка, JPEG; порожня — не вийшла, і кружечок піде без неї.
    pub(super) cover: Option<Vec<u8>>,
}

/// Чому не почалось і кого вже запущено: чекати на їхню смерть головному потоку не можна.
type Refused = (PlayTrouble, Vec<Child>);

/// Починає писати; разом із записом — кільце камери для вікна.
pub(super) fn start() -> Result<(Recording, OwnedFd), Refused> {
    let mut started = Vec::new();
    match begin(&mut started) {
        Ok(begun) => Ok(begun),
        Err(why) => Err((why, started)),
    }
}

fn begin(started: &mut Vec<Child>) -> Result<(Recording, OwnedFd), PlayTrouble> {
    let failed = PlayTrouble::File(FileTrouble::Failed);
    let os = |_: std::io::Error| failed;
    let (sound, from_microphone) = channel().map_err(os)?;
    let (raw, to_encoder) = channel().map_err(os)?;
    let (coded, from_encoder) = channel().map_err(os)?;
    let (one, to_still) = channel().map_err(os)?;
    let (jpeg, from_still) = channel().map_err(os)?;
    let frames = new_ring(RingKind::Video).map_err(|_| failed)?;
    let mirror = new_ring(RingKind::Video).map_err(|_| failed)?;
    let ring = RingReader::attach(&frames, RingKind::Video).map_err(|_| failed)?;
    let (out, words) = mailbox().map_err(os)?;
    let (coder, painter) = (out.clone(), out.clone());
    let thread = |name: &str| std::thread::Builder::new().name(name.into());
    // Не вийде щось далі — закриються їхні канали, а з ними й потоки.
    thread("kg-recorder")
        .spawn(move || {
            let tape = [File::from(to_encoder), File::from(to_still)];
            follow(File::from(sound), tape, ring, &out);
        })
        .map_err(os)?;
    thread("kg-recorded")
        .spawn(move || {
            let flv = collect(File::from(coded), BYTES_MAX);
            let movie = flv.and_then(|flv| kg_movie::round(&flv, ROUND_SIDE));
            coder.send(Word::Bytes(movie));
        })
        .map_err(os)?;
    thread("kg-recorded")
        .spawn(move || {
            let jpeg = collect(File::from(jpeg), COVER_MAX as u64);
            painter.send(Word::Cover(jpeg.unwrap_or_default()));
        })
        .map_err(os)?;
    let encoder = decode(Decode::Round, raw, from_encoder).map_err(no_decoder)?;
    started.push(encoder);
    let still = decode(Decode::Still, one, from_still).map_err(no_decoder)?;
    started.push(still);
    let camera = film(&frames, &mirror).map_err(|_| PlayTrouble::NoCamera)?;
    let microphone = match microphone(from_microphone) {
        Ok(microphone) => microphone,
        Err(_) => {
            started.push(camera.kill());
            return Err(PlayTrouble::NoDevice);
        }
    };
    let (Some(still), Some(encoder)) = (started.pop(), started.pop()) else {
        return Err(failed);
    };
    let lens = Lens {
        camera: Some(camera),
        still,
        blind: false,
        cover: None,
    };
    let recording = Recording::new(microphone, encoder, words, Some(lens));
    Ok((recording, mirror))
}

/// Останній кадр камери. Розміру вона посеред запису не міняє, а зміниться — такий кадр не наш:
/// кодувальникові його названо один раз.
#[derive(Default)]
struct Frame {
    sides: Option<(u32, u32)>,
    bytes: Vec<u8>,
}

impl Frame {
    /// Бере найсвіжіший. Повертає початок запису, коли кадр перший.
    fn take(&mut self, ring: &mut RingReader, cell: &mut [u8]) -> Option<Vec<u8>> {
        ring.skip_to_last(1);
        let read = ring.pop(cell).then(|| Picture::read(cell));
        let (picture, planes) = read.flatten()?;
        let sides = (picture.width, picture.height);
        let mut head = None;
        if self.sides.is_none() {
            head = Some(tape_head(picture)?);
            self.sides = Some(sides);
        }
        if self.sides == Some(sides) {
            self.bytes.clear();
            for plane in planes {
                self.bytes.extend_from_slice(plane);
            }
        }
        head
    }

    fn write(&self, to: &mut File) -> std::io::Result<()> {
        to.write_all(&tape_frame(self.bytes.len()))?;
        to.write_all(&self.bytes)
    }
}

/// Складає кадри й звук для кодувальника й дорогою рахує гучність.
fn follow(
    mut sound: File,
    [mut encoder, still]: [File; 2],
    mut ring: RingReader,
    words: &Outbox<Word>,
) {
    let (mut wave, mut frame) = (Wave::default(), Frame::default());
    let (mut cell, mut part) = (vec![0; RingKind::Video.slot()], vec![0; TAPE_SOUND]);
    let mut still = Some(still);
    let (mut done, mut waited) = (0_u32, 0_u32);
    while Duration::from_millis(wave.ms().into()) < MOST && filled(&mut sound, &mut part) {
        if let Some(head) = frame.take(&mut ring, &mut cell) {
            let both = still.iter_mut().chain([&mut encoder]);
            // Обкладинка не вийшла — не біда, а без кодувальника скінчить уже наступний запис.
            both.for_each(|to| drop(to.write_all(&head)));
        }
        if frame.sides.is_none() {
            // Мікрофон озивається раніше за камеру: сказане до першого кадру не наше.
            waited = waited.saturating_add(1);
            if waited < WARMING {
                continue;
            }
            words.send(Word::Blind);
            break;
        }
        done = done.saturating_add(1);
        if done >= COVER_AT
            && let Some(mut still) = still.take()
        {
            let _ = frame.write(&mut still);
        }
        let mut write = || {
            frame.write(&mut encoder)?;
            encoder.write_all(&tape_sound())?;
            encoder.write_all(&part)
        };
        if write().is_err() {
            break;
        }
        part.chunks(PEAK).for_each(|peak| wave.add(peak));
        if done.is_multiple_of(TELL) {
            let (at, level) = (wave.ms(), wave.level());
            words.send(Word::Heard { at, level });
        }
    }
    // Закрите чує кодувальник: далі він дописує файл.
    drop((encoder, still));
    words.send(Word::Wave {
        ms: wave.ms(),
        wave: pack_wave(&wave.columns()),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Камера ввімкнулась і мовчить: запис мусить скінчитись сам, інакше вона й мікрофон лишились би
    /// ввімкненими.
    #[test]
    fn a_camera_without_frames_ends_the_round() {
        let ring = new_ring(RingKind::Video).unwrap();
        let ring = RingReader::attach(&ring, RingKind::Video).unwrap();
        let (sound, microphone) = channel().unwrap();
        let heard = std::thread::spawn(move || {
            let mut microphone = File::from(microphone);
            // Довше за строк; слухати перестали — і добре.
            (0..WARMING * 2).try_for_each(|_| microphone.write_all(&[0; TAPE_SOUND]))
        });
        let tape = [channel().unwrap(), channel().unwrap()].map(|(_, to)| File::from(to));
        let (out, words) = mailbox().unwrap();
        follow(File::from(sound), tape, ring, &out);
        assert!(heard.join().unwrap().is_err());
        assert!(matches!(words.next(), Ok(Some(Word::Blind))));
        assert!(matches!(words.next(), Ok(Some(Word::Wave { ms: 0, .. }))));
    }
}
