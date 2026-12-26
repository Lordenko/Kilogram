//! Кружечок: із FLV, який кодувальник пише в канал, — звичайний MP4 з індексом на початку. Сам FFmpeg
//! пише індекс, лише вернувшись назад у файлі, а файла в нас немає (інваріант 1); фрагментований MP4
//! він пише й у канал, але показують такий не всі застосунки.

use crate::START;
use crate::send::{avc_setup, copy, described, put};

/// Одиниць часу за секунду в доріжці кадрів і скільки їх триває кадр: 25 на секунду.
const PICTURE_CLOCK: u32 = 12_800;
const PICTURE_STEP: u32 = 512;
/// Те саме про звук: семпли й блок AAC. Першим іде блок розгону, якого в мікрофоні не було.
const SOUND_CLOCK: u32 = 48_000;
const SOUND_STEP: u32 = 1024;
/// Шматків у файлі: хвилина — це 1500 кадрів і 2800 блоків звуку.
const SAMPLES: usize = 1 << 14;
/// Заголовок `mdat`.
const DATA_HEAD: usize = 8;
/// Одиничний поворот.
const MATRIX: [u32; 9] = [0x1_0000, 0, 0, 0, 0x1_0000, 0, 0, 0, 0x4000_0000];

/// Доріжка майбутнього файла.
#[derive(Default)]
struct Reel {
    /// Чим її розкодувати.
    setup: Vec<u8>,
    /// Де в даних кожен семпл і скільки в ньому байтів.
    places: Vec<(usize, usize)>,
    /// Котрі семпли розкодовуються самі, від 1.
    keys: Vec<u32>,
}

fn three(bytes: &[u8], at: usize) -> Option<usize> {
    let bytes = bytes.get(at..)?.first_chunk::<3>()?;
    let [high, middle, low] = bytes.map(u32::from);
    usize::try_from(high << 16 | middle << 8 | low).ok()
}

/// Кадр без службових записів: кодувальник кладе туди свою назву й налаштування.
fn frame(mut units: &[u8], data: &mut Vec<u8>) -> Option<()> {
    while let Some((len, rest)) = units.split_first_chunk::<4>() {
        let (unit, rest) =
            rest.split_at_checked(usize::try_from(u32::from_be_bytes(*len)).ok()?)?;
        // 6 — SEI, 9 — межа кадру: показу вони не потрібні.
        if !matches!(unit.first()? & 0x1f, 6 | 9) {
            data.extend(len);
            data.extend(unit);
        }
        units = rest;
    }
    units.is_empty().then_some(())
}

/// Квадратне відео зі стороною `side` із того, що сказав кодувальник: H.264 без B-кадрів, 25 кадрів за
/// секунду, і AAC. `None` — це не воно або в ньому чогось бракує.
#[must_use]
pub fn round(flv: &[u8], side: u16) -> Option<Vec<u8>> {
    let (mut picture, mut sound, mut data) = (Reel::default(), Reel::default(), Vec::new());
    let mut rest = flv.strip_prefix(b"FLV")?.get(10..)?;
    while let Some((&kind, _)) = rest.split_first() {
        let len = three(rest, 1)?;
        let end = len.checked_add(11)?;
        let (tag, after) = rest.split_at_checked(end)?;
        rest = after.get(4..)?;
        let body = tag.get(11..)?;
        let reel = match kind {
            8 => &mut sound,
            9 => &mut picture,
            _ => continue,
        };
        let (&what, start) = (body.first()?, data.len());
        match (kind, body.get(1)?) {
            (8, 0) => reel.setup = body.get(2..)?.to_vec(),
            (9, 0) => reel.setup = body.get(5..)?.to_vec(),
            (8, 1) => data.extend(body.get(2..)?),
            (9, 1) => frame(body.get(5..)?, &mut data)?,
            _ => continue,
        }
        let len = data.len().checked_sub(start)?;
        if len > 0 {
            reel.places.push((start, len));
            if what >> 4 == 1 {
                reel.keys.push(u32::try_from(reel.places.len()).ok()?);
            }
        }
        if reel.places.len() > SAMPLES {
            return None;
        }
    }
    let first = picture.keys.first() == Some(&1);
    // Довжини перед частинами кадру — по 4 байти: інакше `frame` прочитав би не те.
    let lengths = picture.setup.get(4)? & 3 == 3;
    if !first || !lengths || sound.places.is_empty() || sound.setup.is_empty() {
        return None;
    }
    let frames = u32::try_from(picture.places.len()).ok()?;
    let millis = frames.checked_mul(PICTURE_STEP)?.checked_mul(10)? / (PICTURE_CLOCK / 100);
    // Довжина індексу не залежить від чисел у ньому, тож спершу складаємо його з будь-якими.
    let draft = index(&picture, &sound, side, millis, 0)?;
    let base = START.len().checked_add(draft.len())?;
    let base = base.checked_add(DATA_HEAD)?;
    let mut out = START.to_vec();
    out.extend(index(&picture, &sound, side, millis, base)?);
    copy(&mut out, b"mdat", &data)?;
    Some(out)
}

fn words(all: &[u32]) -> Vec<u8> {
    all.iter().flat_map(|word| word.to_be_bytes()).collect()
}

fn index(picture: &Reel, sound: &Reel, side: u16, millis: u32, base: usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    put(&mut out, b"moov", |out| {
        // Часу, коли знято, немає. Далі — швидкість, гучність і номер наступної доріжки.
        let mut head = words(&[0, 0, 0, 1000, millis, 0x1_0000, 0x0100_0000, 0, 0]);
        head.extend(words(&MATRIX));
        head.extend(words(&[0, 0, 0, 0, 0, 0, 3]));
        copy(out, b"mvhd", &head)?;

        let side = side.to_be_bytes();
        let entry = [
            &[0, 0, 0, 0, 0, 0, 0, 1],
            &[0; 16][..],
            &side,
            &side,
            // 72 точки на дюйм, один кадр на семпл, без назви кодувальника, 24 біти кольору.
            &words(&[0x48_0000, 0x48_0000, 0]),
            &[0, 1],
            &[0; 32],
            &[0, 24, 0xff, 0xff],
        ];
        let mut entry = entry.concat();
        copy(&mut entry, b"avcC", &avc_setup(&picture.setup)?)?;
        let sides = u32::from(u16::from_be_bytes(side)) << 16;
        let shape = Shape {
            number: 1,
            sides,
            handler: *b"vide",
            kind: *b"avc1",
            clock: PICTURE_CLOCK,
            step: PICTURE_STEP,
            skipped: 0,
        };
        shape.track(out, picture, &entry, millis, base)?;

        // Моно, 16 бітів.
        let entry = [
            &[0, 0, 0, 0, 0, 0, 0, 1],
            &[0; 8][..],
            &[0, 1, 0, 16, 0, 0, 0, 0],
            &words(&[SOUND_CLOCK << 16]),
        ];
        let mut entry = entry.concat();
        // AAC, потік звуку, а далі — розміри, яких ніхто не читає.
        let codec = [&[0x40, 0x15][..], &[0; 11], &described(5, &sound.setup)?].concat();
        let stream = [&[0, 0, 0][..], &described(4, &codec)?, &[6, 1, 2]].concat();
        let stream = [&[0; 4][..], &described(3, &stream)?].concat();
        copy(&mut entry, b"esds", &stream)?;
        let shape = Shape {
            number: 2,
            sides: 0,
            handler: *b"soun",
            kind: *b"mp4a",
            clock: SOUND_CLOCK,
            step: SOUND_STEP,
            skipped: SOUND_STEP,
        };
        shape.track(out, sound, &entry, millis, base)
    })?;
    Some(out)
}

/// Чим доріжки різняться.
struct Shape {
    number: u32,
    sides: u32,
    handler: [u8; 4],
    kind: [u8; 4],
    clock: u32,
    step: u32,
    /// Скільки на початку не грати.
    skipped: u32,
}

impl Shape {
    fn track(
        &self,
        out: &mut Vec<u8>,
        reel: &Reel,
        entry: &[u8],
        millis: u32,
        base: usize,
    ) -> Option<()> {
        let count = u32::try_from(reel.places.len()).ok()?;
        let sounds = self.sides == 0;
        put(out, b"trak", |out| {
            // Доріжку ввімкнено, і вона — частина фільму.
            let volume = if sounds { 0x0100_0000 } else { 0 };
            let mut head = words(&[3, 0, 0, self.number, 0, millis, 0, 0, 0, volume]);
            head.extend(words(&MATRIX));
            head.extend(words(&[self.sides, self.sides]));
            copy(out, b"tkhd", &head)?;
            let edits = words(&[0, 1, millis, self.skipped, 0x1_0000]);
            put(out, b"edts", |out| copy(out, b"elst", &edits))?;
            put(out, b"mdia", |out| {
                let length = count.checked_mul(self.step)?;
                // `und`: мови немає.
                let clock = words(&[0, 0, 0, self.clock, length, 0x55c4_0000]);
                copy(out, b"mdhd", &clock)?;
                copy(
                    out,
                    b"hdlr",
                    &[&[0; 8], &self.handler[..], &[0; 13]].concat(),
                )?;
                put(out, b"minf", |out| {
                    if sounds {
                        copy(out, b"smhd", &[0; 8])?;
                    } else {
                        copy(out, b"vmhd", &[0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0])?;
                    }
                    put(out, b"dinf", |out| {
                        put(out, b"dref", |out| {
                            out.extend(words(&[0, 1]));
                            copy(out, b"url ", &[0, 0, 0, 1])
                        })
                    })?;
                    put(out, b"stbl", |out| {
                        put(out, b"stsd", |out| {
                            out.extend(words(&[0, 1]));
                            copy(out, &self.kind, entry)
                        })?;
                        copy(out, b"stts", &words(&[0, 1, count, self.step]))?;
                        if !sounds {
                            let mut keys = words(&[0, u32::try_from(reel.keys.len()).ok()?]);
                            keys.extend(words(&reel.keys));
                            copy(out, b"stss", &keys)?;
                        }
                        // Кожен семпл — окремо: звук і кадри лежать упереміш, як їх і читати.
                        copy(out, b"stsc", &words(&[0, 1, 1, 1, 1]))?;
                        let (mut sizes, mut places) = (words(&[0, 0, count]), words(&[0, count]));
                        for (start, len) in &reel.places {
                            let start = u32::try_from(start.checked_add(base)?).ok()?;
                            places.extend(start.to_be_bytes());
                            sizes.extend(u32::try_from(*len).ok()?.to_be_bytes());
                        }
                        copy(out, b"stsz", &sizes)?;
                        copy(out, b"stco", &places)
                    })
                })
            })
        })
    }
}
