//! Обрізати відео, не перекодовуючи: таблиці семплів складаються заново лише з тих, що лишаються.
//! Решти в новому файлі немає зовсім — ні даних, ні рядка в таблиці (`AUDIT.md` D147): сховати її
//! списком правок (`elst`) було б дешевше, але тоді «обрізане» побачив би кожен, хто відкриє файл.
//!
//! Тому й початок стає на ключовий кадр: наступний без нього не розкодувати. Кінець — перед першим
//! кадром, якому показуватись запізно: ті, що чекають на нього, ідуть разом із ним.

use std::ops::Range;

use crate::boxes::{find, inside, narrow};
use crate::send::{Boxes, children, clean, content, copy, put};
use crate::{Movie, Outgoing};

/// Найбільше семплів у доріжці, яку ріжемо: шість годин відео чи звуку.
const SAMPLES: usize = 1 << 20;

/// Семпл, як його описують таблиці; час — в одиницях доріжки.
#[derive(Clone, Copy)]
struct Sample {
    at: u64,
    size: u32,
    /// Коли розкодувати.
    time: i64,
    long: u32,
    /// На скільки пізніше показати.
    shift: i64,
    key: bool,
}

/// Семпли доріжки й місце її на годиннику фільму.
struct Reel {
    video: bool,
    /// Одиниць за секунду.
    scale: i64,
    /// Мілісекунди фільму — це час показу мінус це.
    zero: i64,
    samples: Vec<Sample>,
}

/// Таблиця: перший рядок і числа, по чотири байти.
fn rows(bytes: &[u8], start: usize, columns: usize) -> Option<impl Iterator<Item = &[u8]>> {
    let width = columns.checked_mul(4)?;
    Some(bytes.get(start..)?.chunks_exact(width))
}

fn signed(bytes: &[u8], at: usize) -> Option<i64> {
    let bytes = bytes.get(at..)?.first_chunk::<4>()?;
    Some(i32::from_be_bytes(*bytes).into())
}

/// `value` із `from` одиниць на секунду в `to`.
fn rescale(value: i64, from: i64, to: i64) -> Option<i64> {
    let whole = i128::from(value).checked_mul(to.into())?;
    i64::try_from(whole.checked_div_euclid(from.into())?).ok()
}

/// Час і тривалість у заголовку: версія 0 — по чотири байти, 1 — по вісім. `at` — де одиниці часу.
fn places(header: &[u8], narrow: usize, wide: usize) -> Option<(usize, bool)> {
    match header.first()? {
        0 => Some((narrow, false)),
        1 => Some((wide, true)),
        _ => None,
    }
}

/// Одиниць часу за секунду: у `mvhd` і `mdhd` вони на тому самому місці.
fn scale(header: &[u8]) -> Option<i64> {
    let (at, _) = places(header, 12, 20)?;
    let scale = i64::from(narrow(header, at)?);
    (scale > 0).then_some(scale)
}

/// Переписує тривалість; `narrow` і `wide` — де вона у версіях 0 і 1.
fn lasts(header: &[u8], long: i64, narrow: usize, wide: usize) -> Option<Vec<u8>> {
    let mut header = header.to_vec();
    let (at, is_wide) = places(&header, narrow, wide)?;
    if is_wide {
        let long = u64::try_from(long).ok()?;
        *header.get_mut(at..)?.first_chunk_mut::<8>()? = long.to_be_bytes();
    } else {
        let long = u32::try_from(long).ok()?;
        *header.get_mut(at..)?.first_chunk_mut::<4>()? = long.to_be_bytes();
    }
    Some(header)
}

/// Нуль фільму на годиннику доріжки. Показувати її з середини чи двічі ми не вміємо.
fn zero(bytes: &[u8], track: &Boxes, movie: i64, own: i64) -> Option<i64> {
    let edits = children(bytes, track, b"edts").unwrap_or_default();
    let Some(edits) = content(bytes, &edits, b"elst") else {
        return Some(0);
    };
    let is_wide = *edits.first()? != 0;
    let columns = if is_wide { 5 } else { 3 };
    let (mut waits, mut starts) = (0_i64, None);
    for row in rows(edits, 8, columns)?.take(usize::try_from(narrow(edits, 4)?).ok()?) {
        let (long, media) = if is_wide {
            let long = i64::from_be_bytes(*row.first_chunk()?);
            (long, i64::from_be_bytes(*row.get(8..)?.first_chunk()?))
        } else {
            (narrow(row, 0)?.into(), signed(row, 4)?)
        };
        match (media, starts) {
            (-1, None) => waits = waits.checked_add(rescale(long, movie, own)?)?,
            (0.., None) => starts = Some(media),
            _ => return None,
        }
    }
    starts.unwrap_or(0).checked_sub(waits)
}

/// Семпли доріжки. `None` — таблиці суперечать одна одній чи їх забагато.
fn samples(bytes: &[u8], tables: &Boxes) -> Option<Vec<Sample>> {
    let sizes = content(bytes, tables, b"stsz")?;
    let count = usize::try_from(narrow(sizes, 8)?).ok()?;
    if count == 0 || count > SAMPLES {
        return None;
    }
    let mut samples = Vec::with_capacity(count);
    let same = narrow(sizes, 4)?;
    let mut each = rows(sizes, 12, 1)?;
    for _ in 0..count {
        let size = if same == 0 {
            narrow(each.next()?, 0)?
        } else {
            same
        };
        samples.push(Sample {
            at: 0,
            size,
            time: 0,
            long: 0,
            shift: 0,
            key: find(tables, b"stss").is_none(),
        });
    }

    let mut time = 0_i64;
    let mut left = samples.iter_mut();
    for row in rows(content(bytes, tables, b"stts")?, 8, 2)? {
        let long = narrow(row, 4)?;
        for _ in 0..narrow(row, 0)? {
            let Some(sample) = left.next() else {
                break;
            };
            (sample.time, sample.long) = (time, long);
            time = time.checked_add(long.into())?;
        }
    }
    if left.next().is_some() {
        return None;
    }

    if let Some(shifts) = content(bytes, tables, b"ctts") {
        // Версія 0 каже, що зсув без знака, але програми пишуть у ній і від'ємні.
        let mut left = samples.iter_mut();
        for row in rows(shifts, 8, 2)? {
            let shift = signed(row, 4)?;
            for _ in 0..narrow(row, 0)? {
                let Some(sample) = left.next() else {
                    break;
                };
                sample.shift = shift;
            }
        }
    }
    if let Some(keys) = content(bytes, tables, b"stss") {
        for row in rows(keys, 8, 1)? {
            let number = usize::try_from(narrow(row, 0)?.checked_sub(1)?).ok()?;
            samples.get_mut(number)?.key = true;
        }
    }
    placed(bytes, tables, &mut samples)?;
    Some(samples)
}

/// Де у файлі лежить кожен.
fn placed(bytes: &[u8], tables: &Boxes, samples: &mut [Sample]) -> Option<()> {
    let is_wide = find(tables, b"stco").is_none();
    let (kind, columns) = if is_wide { (b"co64", 2) } else { (b"stco", 1) };
    let groups = content(bytes, tables, b"stsc")?;
    let mut groups = rows(groups, 8, 3)?.peekable();
    let (mut each, mut left) = (0, samples.iter_mut());
    for (number, row) in rows(content(bytes, tables, kind)?, 8, columns)?.enumerate() {
        let number = u32::try_from(number.checked_add(1)?).ok()?;
        if let Some(group) = groups.next_if(|row| narrow(row, 0) == Some(number)) {
            each = narrow(group, 4)?;
        }
        let mut at = if is_wide {
            u64::from_be_bytes(*row.first_chunk()?)
        } else {
            narrow(row, 0)?.into()
        };
        for _ in 0..each {
            let Some(sample) = left.next() else {
                break;
            };
            sample.at = at;
            at = at.checked_add(sample.size.into())?;
        }
    }
    left.next().is_none().then_some(())
}

impl Reel {
    fn new(bytes: &[u8], track: &Boxes, movie: i64) -> Option<Self> {
        let media = children(bytes, track, b"mdia")?;
        let scale = scale(content(bytes, &media, b"mdhd")?)?;
        let info = children(bytes, &media, b"minf")?;
        Some(Self {
            video: content(bytes, &media, b"hdlr")?.get(8..12)? == b"vide",
            scale,
            zero: zero(bytes, track, movie, scale)?,
            samples: samples(bytes, &children(bytes, &info, b"stbl")?)?,
        })
    }

    /// Коли показати семпл, на годиннику доріжки, але від нуля фільму.
    fn shown(&self, sample: &Sample) -> Option<i64> {
        sample
            .time
            .checked_add(sample.shift)?
            .checked_sub(self.zero)
    }

    /// Мілісекунда, на яку припадає час доріжки: те саме число, що чує людина. Порівнювати початок
    /// треба саме в них: повернуте назад, воно вказало б трохи раніше за свій же кадр і забрало б
    /// ще один проміжок із того, що вже відрізали.
    fn millis(&self, time: i64) -> Option<i64> {
        rescale(time, self.scale, 1000)
    }

    /// Лишає кадри від ключового не пізніше за `from` до `to`, мілісекунд; каже, від якого й до
    /// якого часу вийшло, — одиницями доріжки.
    fn keep_frames(&mut self, part: &Range<u32>) -> Option<Range<i64>> {
        let to = rescale(part.end.into(), 1000, self.scale)?;
        let mut first = None;
        for (number, sample) in self.samples.iter().enumerate() {
            if sample.key {
                let shown = self.shown(sample)?;
                // Сховане ще до нас не показуємо (`AUDIT.md` D147); перший видимий беремо, навіть
                // якщо він пізніше: показувати доведеться з нього.
                if shown >= 0 && (first.is_none() || self.millis(shown)? <= part.start.into()) {
                    first = Some((number, shown));
                }
            }
        }
        let (first, start) = first?;
        // Перше, що можна показати, — вже за межею.
        if start >= to {
            return None;
        }
        let mut kept = Vec::new();
        let mut end = start;
        for sample in self.samples.get(first..)? {
            let shown = self.shown(sample)?;
            if shown >= to && !kept.is_empty() {
                break;
            }
            // Показаний раніше за ключовий тримається на кадрах, яких уже немає.
            if shown >= start {
                // Запис екрана тримає один кадр і хвилину, а звук іде до кінця останнього: без межі
                // з ним пішло б і сказане далі.
                let long = i64::from(sample.long).min(to.checked_sub(shown)?.max(1));
                end = end.max(shown.checked_add(long)?);
                kept.push(Sample {
                    long: u32::try_from(long).ok()?,
                    ..*sample
                });
            }
        }
        self.samples = kept;
        Some(start..end)
    }

    /// Лишає звук, що починається в цей час; межі — в одиницях доріжки.
    fn keep_sound(&mut self, part: &Range<i64>) -> Option<()> {
        let mut kept = Vec::new();
        for sample in &self.samples {
            if part.contains(&self.shown(sample)?) {
                kept.push(*sample);
            }
        }
        self.samples = kept;
        Some(())
    }
}

/// Таблиця з однакових підряд: скільки їх і число.
fn runs(values: impl Iterator<Item = u32>) -> Vec<[u32; 2]> {
    let mut runs: Vec<[u32; 2]> = Vec::new();
    for value in values {
        match runs.last_mut() {
            Some([count, last]) if *last == value => *count = count.saturating_add(1),
            _ => runs.push([1, value]),
        }
    }
    runs
}

fn table<const N: usize>(out: &mut Vec<u8>, kind: &[u8; 4], rows: &[[u32; N]]) -> Option<()> {
    put(out, kind, |out| {
        out.extend([0; 4]);
        out.extend(u32::try_from(rows.len()).ok()?.to_be_bytes());
        out.extend(rows.as_flattened().iter().flat_map(|n| n.to_be_bytes()));
        Some(())
    })
}

/// Доріжка, якою вона стала.
struct Cut {
    /// Тривалість в одиницях доріжки.
    long: i64,
    /// На скільки пізніше за перше розкодування показано перший семпл.
    starts: i64,
    tables: Vec<u8>,
}

impl Cut {
    fn new(samples: &[Sample], described: &[u8], video: bool) -> Option<Self> {
        let first = samples.first()?;
        let last = samples.last()?;
        // Викинуте з середини лишає по собі довший попередній: час решти від цього не рушить.
        let next = samples.iter().skip(1).map(|next| next.time);
        let ends = next.chain([last.time.checked_add(last.long.into())?]);
        let mut longs = Vec::with_capacity(samples.len());
        for (sample, end) in samples.iter().zip(ends) {
            longs.push(u32::try_from(end.checked_sub(sample.time)?).ok()?);
        }
        // Зсув — без знака: таку таблицю читають усі.
        let least = samples.iter().map(|sample| sample.shift).min()?.min(0);
        let mut shifts = Vec::with_capacity(samples.len());
        for sample in samples {
            shifts.push(u32::try_from(sample.shift.checked_sub(least)?).ok()?);
        }
        let mut tables = Vec::new();
        copy(&mut tables, b"stsd", described)?;
        table(&mut tables, b"stts", &runs(longs.into_iter()))?;
        if shifts.iter().any(|shift| *shift != 0) {
            table(&mut tables, b"ctts", &runs(shifts.iter().copied()))?;
        }
        if video && !samples.iter().all(|sample| sample.key) {
            let numbered = (1_u32..).zip(samples).filter(|(_, sample)| sample.key);
            let keys: Vec<[u32; 1]> = numbered.map(|(number, _)| [number]).collect();
            table(&mut tables, b"stss", &keys)?;
        }
        chunks(&mut tables, samples)?;
        Some(Self {
            long: last
                .time
                .checked_add(last.long.into())?
                .checked_sub(first.time)?,
            starts: first.shift.checked_sub(least)?,
            tables,
        })
    }
}

/// Шматок — це семпли, що лежать у файлі один за одним.
fn chunks(out: &mut Vec<u8>, samples: &[Sample]) -> Option<()> {
    let mut starts: Vec<u64> = Vec::new();
    let mut counts: Vec<u32> = Vec::new();
    let mut end = None;
    for sample in samples {
        match counts.last_mut() {
            Some(count) if end == Some(sample.at) => *count = count.checked_add(1)?,
            _ => {
                starts.push(sample.at);
                counts.push(1);
            }
        }
        end = Some(sample.at.checked_add(sample.size.into())?);
    }
    let mut groups: Vec<[u32; 3]> = Vec::new();
    for (number, count) in (1_u32..).zip(&counts) {
        if groups.last().is_none_or(|[_, last, _]| last != count) {
            groups.push([number, *count, 1]);
        }
    }
    table(out, b"stsc", &groups)?;
    put(out, b"stsz", |out| {
        out.extend([0; 8]);
        out.extend(u32::try_from(samples.len()).ok()?.to_be_bytes());
        out.extend(samples.iter().flat_map(|sample| sample.size.to_be_bytes()));
        Some(())
    })?;
    let near: Option<Vec<[u32; 1]>> = { starts.iter() }
        .map(|at| u32::try_from(*at).ok().map(|at| [at]))
        .collect();
    if let Some(near) = near {
        return table(out, b"stco", &near);
    }
    put(out, b"co64", |out| {
        out.extend([0; 4]);
        out.extend(u32::try_from(starts.len()).ok()?.to_be_bytes());
        out.extend(starts.iter().flat_map(|at| at.to_be_bytes()));
        Some(())
    })
}

/// Доріжка `track` лише із семплами `reel`; `waits` — на скільки вона починається пізніше за
/// фільм, одиницями фільму. Разом із нею — її тривалість у них же.
fn rebuilt(
    bytes: &[u8],
    track: &Boxes,
    reel: &Reel,
    movie: i64,
    waits: i64,
) -> Option<(Vec<u8>, i64)> {
    let media = children(bytes, track, b"mdia")?;
    let info = children(bytes, &media, b"minf")?;
    let samples = children(bytes, &info, b"stbl")?;
    let cut = Cut::new(
        &reel.samples,
        content(bytes, &samples, b"stsd")?,
        reel.video,
    )?;
    let long = rescale(cut.long, reel.scale, movie)?;
    let whole = long.checked_add(waits)?;
    let mut edits = Vec::new();
    if waits > 0 {
        edits.push([u32::try_from(waits).ok()?, u32::MAX, 0x1_0000]);
    }
    edits.push([
        u32::try_from(long).ok()?,
        u32::try_from(cut.starts).ok()?,
        0x1_0000,
    ]);
    let mut out = Vec::new();
    put(&mut out, b"trak", |out| {
        let header = lasts(content(bytes, track, b"tkhd")?, whole, 20, 28)?;
        copy(out, b"tkhd", &header)?;
        put(out, b"edts", |out| table(out, b"elst", &edits))?;
        put(out, b"mdia", |out| {
            let clock = lasts(content(bytes, &media, b"mdhd")?, cut.long, 16, 24)?;
            copy(out, b"mdhd", &clock)?;
            copy(out, b"hdlr", content(bytes, &media, b"hdlr")?)?;
            put(out, b"minf", |out| {
                for kind in [b"vmhd", b"smhd", b"dinf"] {
                    if let Some(whole) = content(bytes, &info, kind) {
                        copy(out, kind, whole)?;
                    }
                }
                copy(out, b"stbl", &cut.tables)
            })
        })
    })?;
    Some((out, whole))
}

/// Новий індекс і час, від якого й до якого в ньому показано, мілісекунд.
fn trimmed(index: &[u8], part: &Range<u32>) -> Option<(Vec<u8>, Range<u32>)> {
    let whole = inside(index, 0..index.len());
    let all = children(index, &whole, b"moov")?;
    let header = content(index, &all, b"mvhd")?;
    let movie = scale(header)?;
    let mut reels = Vec::new();
    for (_, range) in all.iter().filter(|(kind, _)| kind == b"trak") {
        let track = inside(index, range.clone());
        let reel = Reel::new(index, &track, movie)?;
        reels.push((track, reel));
    }
    let film = reels.iter_mut().find(|(_, reel)| reel.video)?;
    let own = film.1.scale;
    let shown = film.1.keep_frames(part)?;
    let mut tracks = Vec::new();
    let mut long = 0_i64;
    for (track, reel) in &mut reels {
        let mut waits = 0;
        if !reel.video {
            let start = rescale(shown.start, own, reel.scale)?;
            reel.keep_sound(&(start..rescale(shown.end, own, reel.scale)?))?;
            // Звук скінчився раніше, ніж почалось обране.
            let Some(first) = reel.samples.first() else {
                continue;
            };
            let late = reel.shown(first)?.checked_sub(start)?;
            waits = rescale(late, reel.scale, movie)?;
        }
        let (track, lasts) = rebuilt(index, track, reel, movie, waits)?;
        tracks.extend(track);
        long = long.max(lasts);
    }
    let mut out = Vec::with_capacity(index.len());
    put(&mut out, b"moov", |out| {
        copy(out, b"mvhd", &lasts(header, long, 16, 24)?)?;
        out.extend(tracks);
        Some(())
    })?;
    let start = rescale(shown.start, own, 1000)?;
    // Кінець — угору, щоб повторене назад число лишало ті самі кадри.
    let end = rescale(shown.end.checked_neg()?, own, 1000)?.checked_neg()?;
    let millis = |time: i64| u32::try_from(time.max(0)).ok();
    Some((out, millis(start)?..millis(end)?))
}

impl Movie {
    /// Те саме, що [`Movie::outgoing`], але лише відео від `part.start` до `part.end`, мілісекунд, і
    /// час, від якого й до якого вийшло насправді: початок — на ключовому кадрі. `None` — такого
    /// зібрати не вміємо.
    #[must_use]
    pub fn outgoing_part(&self, part: &Range<u32>) -> Option<(Outgoing, Range<u32>)> {
        if part.is_empty() {
            return None;
        }
        let (index, sides) = clean(&self.index)?;
        let (index, part) = trimmed(&index, part)?;
        Some((self.assembled(index, sides)?, part))
    }
}

/// Доріжка індексу: коли показати кожен семпл, мілісекунд, і чи він ключовий.
#[cfg(test)]
pub(crate) fn shown(index: &[u8], video: bool) -> Option<Vec<(i64, bool)>> {
    let whole = inside(index, 0..index.len());
    let all = children(index, &whole, b"moov")?;
    let movie = scale(content(index, &all, b"mvhd")?)?;
    let tracks = all.iter().filter(|(kind, _)| kind == b"trak");
    let mut reels =
        tracks.filter_map(|(_, range)| Reel::new(index, &inside(index, range.clone()), movie));
    let reel = reels.find(|reel| reel.video == video)?;
    { reel.samples.iter() }
        .map(|sample| Some((rescale(reel.shown(sample)?, reel.scale, 1000)?, sample.key)))
        .collect()
}
