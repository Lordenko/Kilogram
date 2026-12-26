//! Розкладка MP4 із недовірених байтів (інваріант 10): де в файлі індекс (`moov`) і які байти
//! потрібні, щоб грати від будь-якого місця.
//!
//! Навіщо. Декодує FFmpeg в окремому процесі, а файл отримує каналом: прочитати його самому нізвідки
//! (`AUDIT.md` S141). У каналі назад не повернешся, тож відео з індексом у кінці не грало б зовсім,
//! а перемотка читала б усе від початку. Тому індекс іде першим, а за ним — лише потрібне: зміщення в
//! індексі переписуються так, ніби решти ніколи й не було ([`Movie::from`]).
//!
//! Самих кадрів і звуку тут не розбираємо, лише таблиці зміщень. Файл обманює — у гіршому разі
//! декодер прочитає не те й скаже, що не вміє: за межі файла звідси не вийде жоден діапазон.
#![forbid(unsafe_code)]
#![deny(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

mod boxes;
mod find;
mod round;
mod send;
mod song;
mod trim;

#[cfg(test)]
#[expect(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    reason = "тестове відео — з наших же чисел"
)]
mod tests;

use std::fmt;
use std::ops::Range;

use boxes::{Tables, big, narrow, tables};

pub use find::{Finder, Next};
pub use round::round;
pub use send::{Cut, Outgoing};
pub use song::{Song, Sort, song};

/// Найбільший індекс: дві години відео — кілька мегабайтів. Проходить його головний потік ядра, тож
/// зайвий запас тут — це затримка блокування.
pub const INDEX_MAX: usize = 16 << 20;
/// Стільки перших даних іде завжди: з них декодер дізнається, що це за потоки. Удвічі більше, ніж він
/// на це бере (`-probesize`): між семплами буває й чуже.
const PROBE: u64 = 512 << 10;
/// На скільки раніше за відео брати звук: AAC починає грати не з першого ж кадру.
const EARLIER: u64 = 500;
/// Що це за файл, каже перша коробка; наша — найпростіша.
const START: &[u8; 32] = b"\0\0\0\x20ftypisom\0\0\x02\0isomiso2avc1mp41";
/// Довжина заголовка `mdat` із 64-бітною довжиною.
const DATA_HEADER: usize = 16;

/// Чому файл не розібрати.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MovieError {
    /// Не MP4, або індекс у ньому зіпсовано.
    Damaged,
    /// Індекс більший за [`INDEX_MAX`].
    TooLarge,
}

impl fmt::Display for MovieError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Damaged => "movie is damaged",
            Self::TooLarge => "movie index is too large",
        })
    }
}

impl std::error::Error for MovieError {}

/// Що дати декодеру: спершу `head`, а за ним — ці байти файла, по порядку.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Feed {
    /// Індекс із переписаними зміщеннями.
    pub head: Vec<u8>,
    /// Діапазони файла.
    pub ranges: Vec<Range<u64>>,
    /// Потрібне місце лежить у каналі далі, ніж перші дані: до нього декодер перемотує. `false` —
    /// мусить читати підряд і відкидати зайве: перемотка починає з місця, яке він уже прочитав,
    /// розпізнаючи потоки, а в каналі назад не вернутись.
    pub jump: bool,
}

/// Індекс відео.
#[derive(Clone, PartialEq, Eq)]
pub struct Movie {
    /// Довжина файла.
    size: u64,
    /// Коробка `moov` цілком.
    index: Vec<u8>,
    tracks: Vec<Tables>,
    /// Де в індексі написано вид решти доріжок.
    others: Vec<usize>,
}

impl fmt::Debug for Movie {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let tracks = self.tracks.len();
        f.debug_struct("Movie")
            .field("tracks", &tracks)
            .finish_non_exhaustive()
    }
}

impl Movie {
    /// Розбирає індекс, який знайшов [`Finder`]; `size` — довжина всього файла.
    ///
    /// # Errors
    /// [`MovieError`].
    pub fn read(index: Vec<u8>, size: u64) -> Result<Self, MovieError> {
        if index.len() > INDEX_MAX {
            return Err(MovieError::TooLarge);
        }
        let (tracks, others) = tables(&index).ok_or(MovieError::Damaged)?;
        if tracks.is_empty() {
            return Err(MovieError::Damaged);
        }
        Ok(Self {
            size,
            index,
            tracks,
            others,
        })
    }

    /// Чи є відео.
    #[must_use]
    pub fn has_video(&self) -> bool {
        self.tracks.iter().any(|track| track.video)
    }

    /// Чи є звук.
    #[must_use]
    pub fn has_sound(&self) -> bool {
        self.tracks.iter().any(|track| !track.video)
    }

    /// Скільки триває, мілісекунд: найдовша доріжка.
    #[must_use]
    pub fn length(&self) -> u32 {
        self.longest(|_| true)
    }

    /// Скільки тривають самі кадри: звук у файлі буває й довшим.
    #[must_use]
    pub fn picture_length(&self) -> u32 {
        self.longest(|track| track.video)
    }

    fn longest(&self, which: impl Fn(&Tables) -> bool) -> u32 {
        let tracks = self.tracks.iter().filter(|track| which(track));
        let longest = tracks.map(|track| track.length(&self.index)).max();
        u32::try_from(longest.unwrap_or(0)).unwrap_or(u32::MAX)
    }

    /// Що дати декодеру, щоб він грав від місця `at` мілісекунд.
    ///
    /// # Errors
    /// [`MovieError::Damaged`] — зміщення ведуть не в цей файл.
    pub fn from(&self, at: u32) -> Result<Feed, MovieError> {
        self.feed(u64::from(at)).ok_or(MovieError::Damaged)
    }

    fn feed(&self, at: u64) -> Option<Feed> {
        let index = self.index.as_slice();
        // Декодер почне з ключового кадру не пізніше за `at`, а звук — з того самого часу.
        let video = self.tracks.iter().find(|track| track.video);
        let key = video.and_then(|track| track.key_before(index, at));
        let (sample, time) = key.unwrap_or((0, at));
        let mut first = u64::MAX;
        let mut start = u64::MAX;
        for track in &self.tracks {
            let sample = if track.video {
                sample
            } else {
                track.sample_at(index, time.saturating_sub(EARLIER))
            };
            first = first.min(track.chunk(index, 0)?);
            start = start.min(track.chunk(index, track.chunk_of(index, sample))?);
        }
        // Дочитавши останній кадр, декодер пропускає в каналі решту даних — тобто читає її: усе, що
        // лежить далі, сервер віддавав би ні на що.
        let end = self
            .end()
            .filter(|end| (start..=self.size).contains(end) && *end != start);
        let end = end.unwrap_or(self.size);
        // Доріжки бувають і впереміш, і одна за одною: перший шматок найдальшої може лежати далі.
        let whole = first.min(start)..end;
        // Семпл декодер дочитує до кінця, хоч би який він був: кадр 4K буває більшим за весь початок.
        // Обірваний на межі, він забрав би й перші байти того, до чого ми перемотуємо.
        let edge = first.checked_add(PROBE)?;
        let ends = self.tracks.iter().map(|t| t.end_of(index, first..edge));
        let edge = ends.fold(edge, u64::max);
        let jump = start > edge;
        let ranges = if jump {
            vec![first..edge, start..end]
        } else {
            vec![whole]
        };
        if ranges.iter().any(|range| range.start >= range.end) {
            return None;
        }
        let head = self.head(&ranges)?;
        Some(Feed { head, ranges, jump })
    }

    /// Де закінчується останній семпл того, що граємо. `None` — індекс цього не каже.
    fn end(&self) -> Option<u64> {
        let mut spans = Vec::new();
        for track in &self.tracks {
            track.spans(&self.index, &mut spans)?;
        }
        spans.iter().map(|span| span.end).max()
    }

    /// Індекс, у якому зміщення показують на місце тих самих байтів у каналі.
    fn head(&self, ranges: &[Range<u64>]) -> Option<Vec<u8>> {
        let mut head = START.to_vec();
        let moov = head.len();
        head.extend(&self.index);
        // Доріжки часу чи координат з телефона: їхні зміщення лишились би старими, а декодер, щойно
        // побачить таку, шукатиме її байти там, куди в каналі вже не повернутись.
        for at in &self.others {
            let kind = moov.checked_add(*at)?;
            head.get_mut(kind..kind.checked_add(4)?)?
                .copy_from_slice(b"free");
        }
        let data = u64::try_from(head.len().checked_add(DATA_HEADER)?).ok()?;
        // Де в каналі починається кожен діапазон.
        let mut starts = Vec::with_capacity(ranges.len());
        let mut end = data;
        for range in ranges {
            starts.push(end);
            end = end.checked_add(range.end.checked_sub(range.start)?)?;
        }
        for track in &self.tracks {
            for number in 0..track.chunks {
                let at = track.chunk(&self.index, number)?;
                let next = ranges.partition_point(|range| range.end <= at);
                let place = match ranges.get(next).zip(starts.get(next)) {
                    Some((range, start)) if range.contains(&at) => {
                        start.checked_add(at.checked_sub(range.start)?)?
                    }
                    _ => 0,
                };
                let (from, wide) = track.chunk_place(number)?;
                let from = from.checked_add(moov)?;
                if wide {
                    head.get_mut(from..from.checked_add(8)?)?
                        .copy_from_slice(&place.to_be_bytes());
                } else {
                    // Переставлене не далі, ніж було, крім індексу, що був у кінці: файл на 4 ГіБ із
                    // 32-бітними зміщеннями міг би й не влізти.
                    let place = u32::try_from(place).ok()?;
                    head.get_mut(from..from.checked_add(4)?)?
                        .copy_from_slice(&place.to_be_bytes());
                }
            }
        }
        let len = end
            .checked_sub(data)?
            .checked_add(u64::try_from(DATA_HEADER).ok()?)?;
        head.extend(1_u32.to_be_bytes());
        head.extend(b"mdat");
        head.extend(len.to_be_bytes());
        Some(head)
    }
}

/// Число з індексу: чотири чи вісім байтів.
fn number(bytes: &[u8], at: usize, wide: bool) -> Option<u64> {
    if wide {
        big(bytes, at)
    } else {
        narrow(bytes, at).map(u64::from)
    }
}
