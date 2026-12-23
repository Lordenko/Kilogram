//! Відео, яке надсилають як відео. Камера кладе у файл не лише кадри: місце й час зйомки, модель
//! телефона, доріжку координат. Вишукувати таке — програти першій же новій камері, тож тут навпаки:
//! індекс складаємо заново з того, що потрібно для показу, а з даних беремо лише байти, на які він
//! посилається. Решти в надісланому немає зовсім.
//!
//! Індекс при цьому стає першим, тож співрозмовник почне дивитись, не чекаючи на весь файл.

use std::ops::Range;

use crate::boxes::{find, inside, narrow};
use crate::{Feed, Movie};

/// Найбільше шматків, на які розпадаються дані, коли з-поміж них щось прибрано.
const RANGES: usize = 1 << 18;
/// Сторона кадру, понад яку це вже не відео.
const SIDE_MAX: u32 = 16_384;
/// `und`: мова доріжки — теж слово про людину.
const NO_LANGUAGE: [u8; 2] = [0x55, 0xc4];

/// Чим відео піде.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outgoing {
    /// Новий файл: `head`, а за ним — діапазони старого.
    pub feed: Feed,
    /// Сторони на екрані: повернуте камерою вже повернуто.
    pub sides: (u16, u16),
    /// Тривалість, мілісекунд.
    pub length: u32,
    /// Чи є звук.
    pub sound: bool,
}

impl Outgoing {
    /// Довжина нового файла.
    #[must_use]
    pub fn size(&self) -> Option<u64> {
        let head = u64::try_from(self.feed.head.len()).ok();
        self.feed.ranges.iter().fold(head, |size, range| {
            size?.checked_add(range.end.checked_sub(range.start)?)
        })
    }
}

/// Новий файл по шматках, від початку до кінця.
pub struct Cut {
    head: std::vec::IntoIter<u8>,
    ranges: std::vec::IntoIter<Range<u64>>,
    rest: Range<u64>,
}

impl Cut {
    /// Ріже `feed`.
    #[must_use]
    pub fn new(feed: Feed) -> Self {
        Self {
            head: feed.head.into_iter(),
            ranges: feed.ranges.into_iter(),
            rest: 0..0,
        }
    }

    /// Наступні `len` байтів: готові, а за ними — з яких місць старого файла взяти решту. Менше
    /// буває лише в кінці.
    pub fn next(&mut self, len: usize) -> (Vec<u8>, Vec<Range<u64>>) {
        let head: Vec<u8> = self.head.by_ref().take(len).collect();
        let mut left = u64::try_from(len.saturating_sub(head.len())).unwrap_or(0);
        let mut ranges = Vec::new();
        while left > 0 {
            if self.rest.is_empty() {
                let Some(next) = self.ranges.next() else {
                    break;
                };
                self.rest = next;
                continue;
            }
            let end = self.rest.start.saturating_add(left).min(self.rest.end);
            left = left.saturating_sub(end.saturating_sub(self.rest.start));
            ranges.push(self.rest.start..end);
            self.rest.start = end;
        }
        (head, ranges)
    }
}

impl Movie {
    /// Те саме відео без усього, що не потрібне для показу. `None` — такого ми не вміємо зібрати
    /// (інший кодек, фрагменти, звук, якого довелося б позбутись): піти воно може лише файлом.
    #[must_use]
    pub fn outgoing(&self) -> Option<Outgoing> {
        let (index, sides) = clean(&self.index)?;
        let movie = Self::read(index, self.size).ok()?;
        let ranges = movie.spans()?;
        Some(Outgoing {
            sides,
            length: movie.length(),
            sound: movie.has_sound(),
            feed: Feed {
                head: movie.head(&ranges)?,
                ranges,
            },
        })
    }

    /// Байти файла, на які посилається індекс: за зростанням і без перекриттів.
    fn spans(&self) -> Option<Vec<Range<u64>>> {
        let mut spans = Vec::new();
        for track in &self.tracks {
            track.spans(&self.index, &mut spans)?;
        }
        spans.sort_unstable_by_key(|range| range.start);
        let mut whole: Vec<Range<u64>> = Vec::new();
        for span in spans {
            match whole.last_mut() {
                Some(last) if span.start <= last.end => last.end = last.end.max(span.end),
                _ => whole.push(span),
            }
        }
        let inside = whole.last().is_some_and(|last| last.end <= self.size);
        (inside && whole.len() <= RANGES).then_some(whole)
    }
}

/// Дописує коробку; її довжину видно, лише коли вміст уже є.
fn put(
    out: &mut Vec<u8>,
    kind: &[u8; 4],
    fill: impl FnOnce(&mut Vec<u8>) -> Option<()>,
) -> Option<()> {
    let at = out.len();
    out.extend([0; 4]);
    out.extend(kind);
    fill(out)?;
    let len = u32::try_from(out.len().checked_sub(at)?).ok()?;
    let place = out.get_mut(at..at.checked_add(4)?)?;
    place.copy_from_slice(&len.to_be_bytes());
    Some(())
}

fn copy(out: &mut Vec<u8>, kind: &[u8; 4], content: &[u8]) -> Option<()> {
    put(out, kind, |out| {
        out.extend(content);
        Some(())
    })
}

/// Коробка заголовка — рівно своєї довжини й без часу, коли знімали. `lens` — довжини версій 0 і 1.
fn undated(content: &[u8], lens: (usize, usize)) -> Option<Vec<u8>> {
    let (len, times) = match content.first()? {
        0 => (lens.0, 4..12),
        1 => (lens.1, 4..20),
        _ => return None,
    };
    let mut content = content.get(..len)?.to_vec();
    content.get_mut(times)?.fill(0);
    Some(content)
}

type Boxes = Vec<([u8; 4], Range<usize>)>;

fn children(bytes: &[u8], boxes: &Boxes, kind: &[u8; 4]) -> Option<Boxes> {
    Some(inside(bytes, find(boxes, kind)?.clone()))
}

fn content<'a>(bytes: &'a [u8], boxes: &Boxes, kind: &[u8; 4]) -> Option<&'a [u8]> {
    bytes.get(find(boxes, kind)?.clone())
}

/// Індекс лише з потрібного і сторони кадру.
fn clean(index: &[u8]) -> Option<(Vec<u8>, (u16, u16))> {
    let whole = inside(index, 0..index.len());
    let all = children(index, &whole, b"moov")?;
    if find(&all, b"mvex").is_some() {
        // Кадри — у фрагментах далі, а не в цьому індексі.
        return None;
    }
    let header = undated(content(index, &all, b"mvhd")?, (100, 112))?;
    let (mut picture, mut sound, mut silent) = (None, None, false);
    for (_, range) in all.iter().filter(|(kind, _)| kind == b"trak") {
        let track = inside(index, range.clone());
        let Some(media) = children(index, &track, b"mdia") else {
            continue;
        };
        let handler = content(index, &media, b"hdlr")?.get(8..12)?;
        match handler {
            b"vide" if picture.is_none() => picture = Some(film(index, &track, &media)?),
            b"soun" if sound.is_none() => {
                // Другою доріжкою телефон кладе просторовий звук, якого не грає майже ніхто.
                sound = voice(index, &track, &media);
                silent = sound.is_none();
            }
            _ => {}
        }
    }
    let (picture, sides) = picture?;
    if silent {
        return None;
    }
    let mut out = Vec::with_capacity(index.len());
    put(&mut out, b"moov", |out| {
        copy(out, b"mvhd", &header)?;
        out.extend(picture);
        out.extend(sound.unwrap_or_default());
        Some(())
    })?;
    Some((out, sides))
}

fn film(bytes: &[u8], track: &Boxes, media: &Boxes) -> Option<(Vec<u8>, (u16, u16))> {
    let header = undated(content(bytes, track, b"tkhd")?, (84, 96))?;
    let sides = sides(&header)?;
    let samples = samples(bytes, media)?;
    let entry = picture_entry(content(bytes, &samples, b"stsd")?)?;
    let track = rebuilt(bytes, track, media, &header, *b"vide", &entry)?;
    Some((track, sides))
}

fn voice(bytes: &[u8], track: &Boxes, media: &Boxes) -> Option<Vec<u8>> {
    let header = undated(content(bytes, track, b"tkhd")?, (84, 96))?;
    let samples = samples(bytes, media)?;
    let entry = sound_entry(content(bytes, &samples, b"stsd")?)?;
    rebuilt(bytes, track, media, &header, *b"soun", &entry)
}

fn samples(bytes: &[u8], media: &Boxes) -> Option<Boxes> {
    children(bytes, &children(bytes, media, b"minf")?, b"stbl")
}

/// Сторони — після повороту: телефон завжди знімає лежачи, а як його тримали, каже матриця.
fn sides(header: &[u8]) -> Option<(u16, u16)> {
    let from_end = |back: usize| narrow(header, header.len().checked_sub(back)?);
    let side = |back| {
        let side = from_end(back)? >> 16;
        let side = (1..=SIDE_MAX).contains(&side).then_some(side)?;
        u16::try_from(side).ok()
    };
    let (width, height) = (side(8)?, side(4)?);
    // Перше число матриці: нуль — чверть оберту.
    Some(if from_end(44)? == 0 {
        (height, width)
    } else {
        (width, height)
    })
}

fn rebuilt(
    bytes: &[u8],
    track: &Boxes,
    media: &Boxes,
    header: &[u8],
    handler: [u8; 4],
    entry: &[u8],
) -> Option<Vec<u8>> {
    let samples = samples(bytes, media)?;
    let mut clock = undated(content(bytes, media, b"mdhd")?, (24, 36))?;
    let language = clock.len().checked_sub(4)?;
    clock
        .get_mut(language..language.checked_add(2)?)?
        .copy_from_slice(&NO_LANGUAGE);
    let mut out = Vec::new();
    put(&mut out, b"trak", |out| {
        copy(out, b"tkhd", header)?;
        // З якого місця доріжка починається: без цього звук розійдеться з кадрами.
        let edits = children(bytes, track, b"edts").unwrap_or_default();
        if let Some(edits) = content(bytes, &edits, b"elst") {
            put(out, b"edts", |out| copy(out, b"elst", edits))?;
        }
        put(out, b"mdia", |out| {
            copy(out, b"mdhd", &clock)?;
            // Без назви доріжки: у ній буває модель телефона.
            copy(out, b"hdlr", &[&[0; 8], &handler[..], &[0; 13]].concat())?;
            put(out, b"minf", |out| {
                if handler == *b"vide" {
                    copy(out, b"vmhd", &[0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0])?;
                } else {
                    copy(out, b"smhd", &[0; 8])?;
                }
                // Дані — в цьому ж файлі; шляхів до інших не беремо.
                put(out, b"dinf", |out| {
                    put(out, b"dref", |out| {
                        out.extend([0, 0, 0, 0, 0, 0, 0, 1]);
                        copy(out, b"url ", &[0, 0, 0, 1])
                    })
                })?;
                put(out, b"stbl", |out| {
                    put(out, b"stsd", |out| {
                        out.extend([0, 0, 0, 0, 0, 0, 0, 1]);
                        out.extend(entry);
                        Some(())
                    })?;
                    for (kind, range) in &samples {
                        let known: [&[u8; 4]; 8] = [
                            b"stts", b"ctts", b"cslg", b"stss", b"stsc", b"stsz", b"stco", b"co64",
                        ];
                        if known.contains(&kind) {
                            copy(out, kind, bytes.get(range.clone())?)?;
                        }
                    }
                    Some(())
                })
            })
        })
    })?;
    Some(out)
}

/// Єдиний опис семплів: назва кодека й вміст.
fn entry(description: &[u8]) -> Option<([u8; 4], &[u8])> {
    if narrow(description, 4)? != 1 {
        return None;
    }
    let (kind, range) = inside(description, 8..description.len())
        .into_iter()
        .next()?;
    Some((kind, description.get(range)?))
}

fn picture_entry(description: &[u8]) -> Option<Vec<u8>> {
    let (kind, content) = entry(description)?;
    let setup: &[u8; 4] = match &kind {
        b"avc1" | b"avc3" => b"avcC",
        b"hvc1" | b"hev1" => b"hvcC",
        _ => return None,
    };
    let mut header = content.get(..78)?.to_vec();
    // Виробник і назва кодера.
    header.get_mut(8..24)?.fill(0);
    header.get_mut(42..74)?.fill(0);
    let boxes = inside(content, 78..content.len());
    find(&boxes, setup)?;
    let mut out = Vec::new();
    put(&mut out, &kind, |out| {
        out.extend(header);
        for (kind, range) in boxes {
            if kind == *setup || [*b"colr", *b"pasp"].contains(&kind) {
                copy(out, &kind, content.get(range)?)?;
            }
        }
        Some(())
    })?;
    Some(out)
}

/// `QuickTime` кладе звук у ширший опис; за межами Apple його читають не всі, тож пишемо звичайний.
fn sound_entry(description: &[u8]) -> Option<Vec<u8>> {
    let (kind, content) = entry(description)?;
    let start = match content.get(8..10)? {
        [0, 0] => 28,
        [0, 1] => 44,
        _ => return None,
    };
    if kind != *b"mp4a" {
        return None;
    }
    let boxes = inside(content, start..content.len());
    let wave = children(content, &boxes, b"wave").unwrap_or_default();
    let setup = find(&boxes, b"esds").or_else(|| find(&wave, b"esds"))?;
    let (channels, rate) = (content.get(16..18)?, content.get(24..28)?);
    let mut out = Vec::new();
    put(&mut out, b"mp4a", |out| {
        out.extend([0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0]);
        out.extend(channels);
        out.extend([0, 16, 0, 0, 0, 0]);
        out.extend(rate);
        copy(out, b"esds", content.get(setup.clone())?)
    })?;
    Some(out)
}
