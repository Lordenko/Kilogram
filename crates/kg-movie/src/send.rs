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
/// `und`: мова доріжки — теж слово про людину. Далі — зарезервоване.
const NO_LANGUAGE: [u8; 4] = [0x55, 0xc4, 0, 0];
/// Таблиці семплів, без яких відео не показати.
const TABLES: [&[u8; 4]; 7] = [
    b"stts", b"ctts", b"stss", b"stsc", b"stsz", b"stco", b"co64",
];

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
        self.assembled(index, sides)
    }

    /// Новий файл із байтів цього за вже чистим індексом.
    pub(crate) fn assembled(&self, index: Vec<u8>, sides: (u16, u16)) -> Option<Outgoing> {
        let movie = Self::read(index, self.size).ok()?;
        let ranges = movie.spans()?;
        Some(Outgoing {
            sides,
            length: movie.length(),
            sound: movie.has_sound(),
            feed: Feed {
                head: movie.head(&ranges)?,
                ranges,
                jump: false,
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
pub(crate) fn put(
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

pub(crate) fn copy(out: &mut Vec<u8>, kind: &[u8; 4], content: &[u8]) -> Option<()> {
    put(out, kind, |out| {
        out.extend(content);
        Some(())
    })
}

/// Коробка заголовка — рівно своєї довжини, без часу, коли знімали, і без зарезервованого: його не
/// читає ніхто, а писати туди може хто завгодно. `lens` — довжини версій 0 і 1, `blank` —
/// зарезервовані місця, від кінця.
fn plain(content: &[u8], lens: (usize, usize), blank: &[Range<usize>]) -> Option<Vec<u8>> {
    let (len, times) = match content.first()? {
        0 => (lens.0, 4..12),
        1 => (lens.1, 4..20),
        _ => return None,
    };
    let mut content = content.get(..len)?.to_vec();
    content.get_mut(times)?.fill(0);
    for back in blank {
        let place = len.checked_sub(back.end)?..len.checked_sub(back.start)?;
        content.get_mut(place)?.fill(0);
    }
    Some(content)
}

fn track_header(content: &[u8]) -> Option<Vec<u8>> {
    let mut header = plain(content, (84, 96), &[44..46, 52..60])?;
    // Між номером доріжки й тривалістю.
    let reserved = if header.first()? == &0 {
        16..20
    } else {
        24..28
    };
    header.get_mut(reserved)?.fill(0);
    Some(header)
}

/// Таблиця рівно до останнього рядка: дописане далі ніхто не читає, але побачити міг би кожен.
fn exact<'a>(kind: &[u8; 4], content: &'a [u8]) -> Option<&'a [u8]> {
    let (start, width): (usize, usize) = match kind {
        b"stts" | b"ctts" | b"co64" => (8, 8),
        b"stss" | b"stco" => (8, 4),
        b"stsc" => (8, 12),
        b"elst" => (8, if content.first()? == &0 { 12 } else { 20 }),
        // Одна довжина на всіх — рядків немає.
        b"stsz" => (12, if narrow(content, 4)? == 0 { 4 } else { 0 }),
        _ => return None,
    };
    let rows = usize::try_from(narrow(content, start.checked_sub(4)?)?).ok()?;
    content.get(..rows.checked_mul(width)?.checked_add(start)?)
}

fn short(bytes: &[u8], at: usize) -> Option<usize> {
    let bytes = bytes.get(at..)?.first_chunk::<2>()?;
    Some(u16::from_be_bytes(*bytes).into())
}

/// Де кінчаються `count` наборів параметрів від `at`: перед кожним — його довжина.
fn after_sets(bytes: &[u8], at: usize, count: usize) -> Option<usize> {
    (0..count).try_fold(at, |at, _| {
        at.checked_add(2)?.checked_add(short(bytes, at)?)
    })
}

/// Налаштування H.264: самі набори параметрів, без дописаного за ними.
pub(crate) fn avc_setup(content: &[u8]) -> Option<Vec<u8>> {
    let mut end = 5_usize;
    for mask in [0x1f, 0xff] {
        let count = content.get(end)? & mask;
        end = after_sets(content, end.checked_add(1)?, count.into())?;
    }
    // Профілі від High кажуть ще й про глибину кольору; старі програми цього не писали.
    if matches!(content.get(1)?, 100 | 110 | 122 | 144) && content.len() > end {
        let count = *content.get(end.checked_add(3)?)?;
        end = after_sets(content, end.checked_add(4)?, count.into())?;
    }
    Some(content.get(..end)?.to_vec())
}

/// Налаштування HEVC: лише VPS, SPS і PPS. Поруч кодер кладе й розповідь про себе.
pub(crate) fn hevc_setup(content: &[u8]) -> Option<Vec<u8>> {
    let mut out = content.get(..22)?.to_vec();
    let (mut kept, mut sets, mut at) = (0_u8, Vec::<u8>::new(), 23_usize);
    for _ in 0..*content.get(22)? {
        let start = at;
        let count = short(content, at.checked_add(1)?)?;
        at = after_sets(content, at.checked_add(3)?, count)?;
        let array = content.get(start..at)?;
        if (32..=34).contains(&(array.first()? & 0x3f)) {
            sets.extend(array);
            kept = kept.checked_add(1)?;
        }
    }
    out.push(kept);
    out.extend(sets);
    Some(out)
}

/// Перший опис MPEG-4 у `bytes`: вид, вміст і решта за ним.
fn descriptor(bytes: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (kind, mut rest) = bytes.split_first()?;
    let mut len = 0_usize;
    for _ in 0..4 {
        let (byte, more) = rest.split_first()?;
        rest = more;
        len = len.checked_mul(128)?.checked_add((byte & 0x7f).into())?;
        if byte & 0x80 == 0 {
            break;
        }
    }
    let (content, rest) = rest.split_at_checked(len)?;
    Some((*kind, content, rest))
}

pub(crate) fn described(kind: u8, content: &[u8]) -> Option<Vec<u8>> {
    let len = u32::try_from(content.len()).ok()?.to_be_bytes();
    // Довжина — по сім бітів; наші описи коротші за 128 байтів, інакше це не налаштування.
    let [0, 0, 0, len @ 0..=0x7f] = len else {
        return None;
    };
    Some([&[kind, len], content].concat())
}

/// Налаштування звуку: лише вид кодека й те, з чим його запускати. Поруч буває адреса, мова й права.
pub(crate) fn sound_setup(content: &[u8]) -> Option<Vec<u8>> {
    let (3, stream, _) = descriptor(content.get(4..)?)? else {
        return None;
    };
    let flags = *stream.get(2)?;
    let mut at = 3_usize;
    if flags & 0x80 != 0 {
        at = at.checked_add(2)?;
    }
    if flags & 0x40 != 0 {
        let len = usize::from(*stream.get(at)?);
        at = at.checked_add(1)?.checked_add(len)?;
    }
    if flags & 0x20 != 0 {
        at = at.checked_add(2)?;
    }
    let (4, codec, _) = descriptor(stream.get(at..)?)? else {
        return None;
    };
    let (codec, more) = codec.split_at_checked(13)?;
    let mut codec = codec.to_vec();
    // У MP3 налаштувань немає.
    if let Some((5, start, _)) = descriptor(more) {
        codec.extend(described(5, start)?);
    }
    let stream = [&[0; 3], &*described(4, &codec)?, &[6, 1, 2]].concat();
    Some([&[0; 4], &*described(3, &stream)?].concat())
}

pub(crate) type Boxes = Vec<([u8; 4], Range<usize>)>;

pub(crate) fn children(bytes: &[u8], boxes: &Boxes, kind: &[u8; 4]) -> Option<Boxes> {
    Some(inside(bytes, find(boxes, kind)?.clone()))
}

pub(crate) fn content<'a>(bytes: &'a [u8], boxes: &Boxes, kind: &[u8; 4]) -> Option<&'a [u8]> {
    bytes.get(find(boxes, kind)?.clone())
}

/// Індекс лише з потрібного і сторони кадру.
pub(crate) fn clean(index: &[u8]) -> Option<(Vec<u8>, (u16, u16))> {
    let whole = inside(index, 0..index.len());
    let all = children(index, &whole, b"moov")?;
    if find(&all, b"mvex").is_some() {
        // Кадри — у фрагментах далі, а не в цьому індексі.
        return None;
    }
    let header = plain(content(index, &all, b"mvhd")?, (100, 112), &[4..28, 64..74])?;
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
    let header = track_header(content(bytes, track, b"tkhd")?)?;
    let sides = sides(&header)?;
    let samples = samples(bytes, media)?;
    let entry = picture_entry(content(bytes, &samples, b"stsd")?)?;
    let track = rebuilt(bytes, track, media, &header, *b"vide", &entry)?;
    Some((track, sides))
}

fn voice(bytes: &[u8], track: &Boxes, media: &Boxes) -> Option<Vec<u8>> {
    let header = track_header(content(bytes, track, b"tkhd")?)?;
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
    let mut clock = plain(content(bytes, media, b"mdhd")?, (24, 36), &[])?;
    *clock.last_chunk_mut::<4>()? = NO_LANGUAGE;
    let mut out = Vec::new();
    put(&mut out, b"trak", |out| {
        copy(out, b"tkhd", header)?;
        // З якого місця доріжка починається: без цього звук розійдеться з кадрами.
        let edits = children(bytes, track, b"edts").unwrap_or_default();
        if let Some(edits) = content(bytes, &edits, b"elst") {
            let edits = exact(b"elst", edits)?;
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
                    // Місць дві таблиці не буває; де є обидві, читаємо першу.
                    let narrow = find(&samples, b"stco").is_some();
                    for kind in TABLES {
                        let table = content(bytes, &samples, kind);
                        if let Some(table) = table.filter(|_| !narrow || kind != b"co64") {
                            copy(out, kind, exact(kind, table)?)?;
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
    let (kind, bytes) = entry(description)?;
    let boxes = inside(bytes, 78..bytes.len());
    let (name, setup) = match &kind {
        b"avc1" | b"avc3" => (b"avcC", avc_setup(content(bytes, &boxes, b"avcC")?)?),
        b"hvc1" | b"hev1" => (b"hvcC", hevc_setup(content(bytes, &boxes, b"hvcC")?)?),
        _ => return None,
    };
    let mut header = bytes.get(..78)?.to_vec();
    // Виробник, назва кодера й зарезервоване.
    for place in [0..6, 8..24, 36..40, 42..74] {
        header.get_mut(place)?.fill(0);
    }
    // Кольори — числами; профіль ICC називає ще й пристрій.
    let color = content(bytes, &boxes, b"colr").and_then(|color| match color.get(..4)? {
        b"nclx" => color.get(..11),
        b"nclc" => color.get(..10),
        _ => None,
    });
    let pixels = content(bytes, &boxes, b"pasp").and_then(|pixels| pixels.get(..8));
    let mut out = Vec::new();
    put(&mut out, &kind, |out| {
        out.extend(header);
        copy(out, name, &setup)?;
        for (kind, more) in [(b"colr", color), (b"pasp", pixels)] {
            if let Some(more) = more {
                copy(out, kind, more)?;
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
    let setup = sound_setup(content.get(setup.clone())?)?;
    let (channels, rate) = (content.get(16..18)?, content.get(24..28)?);
    let mut out = Vec::new();
    put(&mut out, b"mp4a", |out| {
        out.extend([0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0]);
        out.extend(channels);
        out.extend([0, 16, 0, 0, 0, 0]);
        out.extend(rate);
        copy(out, b"esds", &setup)
    })?;
    Some(out)
}
