//! Таблиці індексу. Кожна лишається на своєму місці в байтах: тут — лише де вона й скільки в ній
//! рядків, тож мільйон семплів нічого не виділяє.

use std::ops::Range;

/// Найбільше доріжок зі звуком чи відео: далі — субтитри й обкладинки, яких не граємо.
const TRACKS: usize = 8;
/// Коробок у коробці.
const INSIDE: usize = 64;

pub(crate) fn narrow(bytes: &[u8], at: usize) -> Option<u32> {
    let bytes = bytes.get(at..)?.first_chunk::<4>()?;
    Some(u32::from_be_bytes(*bytes))
}

pub(crate) fn big(bytes: &[u8], at: usize) -> Option<u64> {
    let bytes = bytes.get(at..)?.first_chunk::<8>()?;
    Some(u64::from_be_bytes(*bytes))
}

/// Коробки в діапазоні: назва й місце вмісту.
pub(crate) fn inside(bytes: &[u8], mut range: Range<usize>) -> Vec<([u8; 4], Range<usize>)> {
    let mut found = Vec::new();
    while found.len() < INSIDE {
        let Some((kind, content)) = one(bytes, &range) else {
            break;
        };
        range.start = content.end;
        found.push((kind, content));
    }
    found
}

fn one(bytes: &[u8], range: &Range<usize>) -> Option<([u8; 4], Range<usize>)> {
    let at = range.start;
    let kind = at.checked_add(4)?;
    let kind = *bytes.get(kind..)?.first_chunk::<4>()?;
    let (len, header) = match narrow(bytes, at)? {
        0 => (range.end.checked_sub(at)?, 8),
        1 => (usize::try_from(big(bytes, at.checked_add(8)?)?).ok()?, 16),
        len => (usize::try_from(len).ok()?, 8),
    };
    let end = at.checked_add(len).filter(|end| *end <= range.end)?;
    let start = at.checked_add(header).filter(|start| *start <= end)?;
    Some((kind, start..end))
}

/// Таблиця: перший рядок і скільки їх.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Table {
    at: usize,
    rows: usize,
}

impl Table {
    /// Рядки по `width` байтів; `skip` — що ще перед лічильником, після версії й прапорців.
    fn new(bytes: &[u8], range: &Range<usize>, width: usize) -> Option<Self> {
        let count = range.start.checked_add(4)?;
        let rows = usize::try_from(narrow(bytes, count)?).ok()?;
        let at = count.checked_add(4)?;
        let end = at.checked_add(rows.checked_mul(width)?)?;
        (end <= range.end).then_some(Self { at, rows })
    }

    /// Число рядка: `width` — байтів у рядку, `column` — котре з чотирибайтових чисел.
    fn get(self, bytes: &[u8], row: usize, width: usize, column: usize) -> Option<u64> {
        let row = (row < self.rows).then_some(row)?;
        let at = row.checked_mul(width)?.checked_add(self.at)?;
        narrow(bytes, at.checked_add(column.checked_mul(4)?)?).map(u64::from)
    }
}

/// Доріжка: звук чи відео.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Tables {
    pub(crate) video: bool,
    /// Одиниць часу за секунду.
    scale: u64,
    /// Семплів — тривалість.
    times: Table,
    /// Перший шматок — семплів у ньому.
    groups: Table,
    /// Номери ключових кадрів; `None` — ключові всі.
    keys: Option<Table>,
    offsets: Table,
    /// Зміщення — по вісім байтів.
    wide: bool,
    pub(crate) chunks: usize,
    /// Довжини семплів. Щоб грати, вони не потрібні, тож і без них це не помилка.
    sizes: Option<Sizes>,
}

/// Довжини семплів: одна на всіх або в кожного своя.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sizes {
    Same(u64),
    Each(Table),
}

impl Sizes {
    fn new(bytes: &[u8], range: &Range<usize>) -> Option<Self> {
        let same = range.start.checked_add(4)?;
        match narrow(bytes, same)? {
            0 => Table::new(bytes, &(same..range.end), 4).map(Self::Each),
            same => Some(Self::Same(u64::from(same))),
        }
    }

    /// Скільки байтів у `count` семплах від `first`.
    fn of(self, bytes: &[u8], first: u64, count: u64) -> Option<u64> {
        match self {
            Self::Same(each) => each.checked_mul(count),
            Self::Each(table) => {
                let first = usize::try_from(first).ok()?;
                let end = first.checked_add(usize::try_from(count).ok()?)?;
                if end > table.rows {
                    return None;
                }
                (first..end).try_fold(0_u64, |all, row| {
                    all.checked_add(table.get(bytes, row, 4, 0)?)
                })
            }
        }
    }
}

pub(crate) fn find<'a>(
    boxes: &'a [([u8; 4], Range<usize>)],
    kind: &[u8; 4],
) -> Option<&'a Range<usize>> {
    boxes
        .iter()
        .find(|(name, _)| name == kind)
        .map(|(_, range)| range)
}

/// Доріжки індексу й місця, де написано вид решти: їх декодеру не показуємо. `None` — індекс
/// зіпсований.
pub(crate) fn tables(bytes: &[u8]) -> Option<(Vec<Tables>, Vec<usize>)> {
    let all = one(bytes, &(0..bytes.len())).filter(|(kind, _)| kind == b"moov")?;
    let (mut tracks, mut others) = (Vec::new(), Vec::new());
    let mut begin = all.1.start;
    for (kind, range) in inside(bytes, all.1) {
        let place = begin.checked_add(4)?;
        begin = range.end;
        if kind != *b"trak" {
            continue;
        }
        match track(bytes, range)?.filter(|_| tracks.len() < TRACKS) {
            Some(track) => tracks.push(track),
            None => others.push(place),
        }
    }
    Some((tracks, others))
}

/// `Some(None)` — доріжка, якої не граємо.
#[expect(clippy::option_option, reason = "зіпсоване й непотрібне — різне")]
fn track(bytes: &[u8], range: Range<usize>) -> Option<Option<Tables>> {
    let track = inside(bytes, range);
    let media = inside(bytes, find(&track, b"mdia")?.clone());
    let handler = find(&media, b"hdlr")?.start.checked_add(8)?;
    let video = match bytes.get(handler..)?.first_chunk::<4>()? {
        b"vide" => true,
        b"soun" => false,
        _ => return Some(None),
    };
    let header = find(&media, b"mdhd")?;
    let scale = header.start.checked_add(match bytes.get(header.start)? {
        0 => 12,
        _ => 20,
    })?;
    let info = inside(bytes, find(&media, b"minf")?.clone());
    let all = inside(bytes, find(&info, b"stbl")?.clone());
    let (offsets, wide) = match find(&all, b"stco") {
        Some(range) => (Table::new(bytes, range, 4)?, false),
        None => (Table::new(bytes, find(&all, b"co64")?, 8)?, true),
    };
    if offsets.rows == 0 {
        // Семпли — у фрагментах далі, або їх немає зовсім.
        return Some(None);
    }
    Some(Some(Tables {
        video,
        scale: u64::from(narrow(bytes, scale)?).max(1),
        times: Table::new(bytes, find(&all, b"stts")?, 8)?,
        groups: Table::new(bytes, find(&all, b"stsc")?, 12)?,
        keys: match find(&all, b"stss") {
            Some(range) => Some(Table::new(bytes, range, 4)?),
            None => None,
        },
        offsets,
        wide,
        chunks: offsets.rows,
        sizes: find(&all, b"stsz").and_then(|range| Sizes::new(bytes, range)),
    }))
}

impl Tables {
    fn millis(&self, time: u64) -> u64 {
        time.saturating_mul(1000)
            .checked_div(self.scale)
            .unwrap_or(0)
    }

    /// Тривалість, мілісекунд.
    pub(crate) fn length(&self, bytes: &[u8]) -> u64 {
        let mut all = 0_u64;
        for row in 0..self.times.rows {
            let get = |column| self.times.get(bytes, row, 8, column).unwrap_or(0);
            all = all.saturating_add(get(0).saturating_mul(get(1)));
        }
        self.millis(all)
    }

    /// Семпл, який звучить чи видно о `at` мілісекунд, від нуля.
    pub(crate) fn sample_at(&self, bytes: &[u8], at: u64) -> u64 {
        let wanted = at.saturating_mul(self.scale) / 1000;
        let (mut sample, mut time) = (0_u64, 0_u64);
        for row in 0..self.times.rows {
            let get = |column| self.times.get(bytes, row, 8, column).unwrap_or(0);
            let (count, each) = (get(0), get(1));
            let end = time.saturating_add(count.saturating_mul(each));
            if end > wanted {
                let more = wanted.saturating_sub(time).checked_div(each).unwrap_or(0);
                return sample.saturating_add(more);
            }
            (sample, time) = (sample.saturating_add(count), end);
        }
        // Далі кінця — останній.
        sample.saturating_sub(1)
    }

    /// Коли починається семпл, мілісекунд.
    fn time_of(&self, bytes: &[u8], wanted: u64) -> u64 {
        let (mut sample, mut time) = (0_u64, 0_u64);
        for row in 0..self.times.rows {
            let get = |column| self.times.get(bytes, row, 8, column).unwrap_or(0);
            let (count, each) = (get(0), get(1));
            let part = wanted.saturating_sub(sample).min(count);
            time = time.saturating_add(part.saturating_mul(each));
            sample = sample.saturating_add(count);
            if sample > wanted {
                break;
            }
        }
        self.millis(time)
    }

    /// Останній ключовий кадр не пізніше за `at` і його час.
    pub(crate) fn key_before(&self, bytes: &[u8], at: u64) -> Option<(u64, u64)> {
        let mut sample = self.sample_at(bytes, at);
        if let Some(keys) = self.keys {
            let key = |row| keys.get(bytes, row, 4, 0);
            // Перший номер, більший за потрібний: номери йдуть від одиниці й зростають.
            let (mut low, mut high) = (0, keys.rows);
            while low < high {
                let middle = low.midpoint(high);
                if key(middle)? > sample.saturating_add(1) {
                    high = middle;
                } else {
                    low = middle.checked_add(1)?;
                }
            }
            let number = low.checked_sub(1).and_then(key).unwrap_or(1);
            sample = number.saturating_sub(1);
        }
        Some((sample, self.time_of(bytes, sample)))
    }

    /// У якому шматку семпл, від нуля.
    pub(crate) fn chunk_of(&self, bytes: &[u8], wanted: u64) -> usize {
        let last = self.chunks.saturating_sub(1);
        let mut seen = 0_u64;
        for row in 0..self.groups.rows {
            let get = |row, column| self.groups.get(bytes, row, 12, column);
            let first = get(row, 0).unwrap_or(1).saturating_sub(1);
            let each = get(row, 1).unwrap_or(0);
            let next = row.checked_add(1).and_then(|row| get(row, 0));
            let next = next.map_or(u64::MAX, |next| next.saturating_sub(1));
            let more = wanted.saturating_sub(seen).checked_div(each).unwrap_or(0);
            let chunk = first.saturating_add(more);
            if chunk < next {
                return usize::try_from(chunk).map_or(last, |chunk| chunk.min(last));
            }
            let chunks = next.saturating_sub(first);
            seen = seen.saturating_add(chunks.saturating_mul(each));
        }
        last
    }

    /// Де закінчується семпл, що починається в `place` останнім. Кроків — не більше, ніж там байтів.
    pub(crate) fn end_of(&self, bytes: &[u8], place: Range<u64>) -> u64 {
        let near = |chunk: &usize| {
            let at = self.chunk(bytes, *chunk);
            at.filter(|at| place.contains(at)).map(|at| (at, *chunk))
        };
        let last = (0..self.chunks).filter_map(|chunk| near(&chunk)).max();
        let (Some((mut at, chunk)), Some(sizes)) = (last, self.sizes) else {
            return 0;
        };
        let mut sample = self.first_in(bytes, chunk);
        while at < place.end {
            match sizes.of(bytes, sample, 1) {
                Some(len) if len > 0 => at = at.saturating_add(len),
                _ => break,
            }
            sample = sample.saturating_add(1);
        }
        at
    }

    /// Номер першого семпла в шматку, від нуля.
    fn first_in(&self, bytes: &[u8], chunk: usize) -> u64 {
        let wanted = u64::try_from(chunk).unwrap_or(u64::MAX);
        let mut seen = 0_u64;
        for row in 0..self.groups.rows {
            let get = |row, column| self.groups.get(bytes, row, 12, column);
            let first = get(row, 0).unwrap_or(1).saturating_sub(1);
            let each = get(row, 1).unwrap_or(0);
            let next = row.checked_add(1).and_then(|row| get(row, 0));
            let next = next.map_or(u64::MAX, |next| next.saturating_sub(1));
            let chunks = next.min(wanted).saturating_sub(first);
            seen = seen.saturating_add(chunks.saturating_mul(each));
            if next > wanted {
                break;
            }
        }
        seen
    }

    /// Дописує, де у файлі лежить кожен шматок. `None` — таблиці суперечать одна одній.
    pub(crate) fn spans(&self, bytes: &[u8], into: &mut Vec<Range<u64>>) -> Option<()> {
        let sizes = self.sizes?;
        let mut sample = 0_u64;
        let mut chunk = 1_u64;
        let chunks = u64::try_from(self.chunks).ok()?;
        for row in 0..self.groups.rows {
            let get = |row, column| self.groups.get(bytes, row, 12, column);
            let (first, each) = (get(row, 0)?, get(row, 1)?);
            let next = match row.checked_add(1).and_then(|row| get(row, 0)) {
                Some(next) => next,
                None => chunks.checked_add(1)?,
            };
            // Рядки йдуть підряд і лише вперед: інакше зіпсований файл ганяв би нас колами.
            if first != chunk || next <= first || next > chunks.checked_add(1)? {
                return None;
            }
            while chunk < next {
                let at = self.chunk(bytes, usize::try_from(chunk.checked_sub(1)?).ok()?)?;
                let len = sizes.of(bytes, sample, each)?;
                if len > 0 {
                    into.push(at..at.checked_add(len)?);
                }
                sample = sample.checked_add(each)?;
                chunk = chunk.checked_add(1)?;
            }
        }
        (chunk > chunks).then_some(())
    }

    /// Де в індексі лежить зміщення шматка і чи воно по вісім байтів.
    pub(crate) fn chunk_place(&self, chunk: usize) -> Option<(usize, bool)> {
        let chunk = (chunk < self.chunks).then_some(chunk)?;
        let at = chunk.checked_mul(if self.wide { 8 } else { 4 })?;
        Some((self.offsets.at.checked_add(at)?, self.wide))
    }

    /// Де у файлі шматок.
    pub(crate) fn chunk(&self, bytes: &[u8], chunk: usize) -> Option<u64> {
        let (at, wide) = self.chunk_place(chunk)?;
        crate::number(bytes, at, wide)
    }
}
