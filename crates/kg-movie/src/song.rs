//! Музика: що це за файл і які його байти дати декодеру. Контейнер називаємо ми, за першими байтами, а не
//! відправник за назвою виду: декодерові дозволено розбирати лише один.

use crate::{Finder, Movie, Next};

/// Контейнер музики.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    /// MP3: кадри підряд.
    Mp3,
    /// AAC (ADTS): так само.
    Aac,
    /// MP4: `.m4a`.
    Mp4,
    /// FLAC.
    Flac,
    /// Ogg: Vorbis чи Opus.
    Ogg,
    /// WAV.
    Wav,
}

/// Музика, готова для декодера.
#[derive(Clone, PartialEq, Eq)]
pub struct Song {
    /// Чим її розбирати.
    pub sort: Sort,
    /// Байти, підряд.
    pub bytes: Vec<u8>,
    /// Потрібне місце лежить далі за перші дані ([`Feed::jump`](crate::Feed::jump)).
    pub jump: bool,
}

/// Заголовок ID3v2.
const TAG_HEAD: usize = 10;

/// Скільки займає ID3v2 на початку. Розбирати його нема чого: назву каже повідомлення, а картинка
/// всередині — ще один чужий декодер.
fn tag(bytes: &[u8]) -> usize {
    let head = bytes.first_chunk::<TAG_HEAD>();
    let Some([b'I', b'D', b'3', _, _, flags, size @ ..]) = head else {
        return 0;
    };
    // По 7 біт у байті.
    let size = size
        .iter()
        .fold(0, |size: usize, byte| size << 7 | usize::from(byte & 0x7f));
    let foot = if flags & 0x10 == 0 { 0 } else { TAG_HEAD };
    size.saturating_add(TAG_HEAD).saturating_add(foot)
}

fn sort(bytes: &[u8]) -> Option<Sort> {
    match bytes {
        [b'f', b'L', b'a', b'C', ..] => Some(Sort::Flac),
        [b'O', b'g', b'g', b'S', ..] => Some(Sort::Ogg),
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'A',
            b'V',
            b'E',
            ..,
        ] => Some(Sort::Wav),
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => Some(Sort::Mp4),
        // 11 одиниць поспіль, далі — шар: в ADTS він 0, а в MP3 — третій.
        [0xff, next, ..] if next & 0xf6 == 0xf0 => Some(Sort::Aac),
        [0xff, next, ..] if next & 0xe6 == 0xe2 => Some(Sort::Mp3),
        _ => None,
    }
}

/// Що дати декодеру, щоб музика грала від місця `from` мілісекунд. `None` — цього грати не вміємо.
#[must_use]
pub fn song(mut file: Vec<u8>, from: u32) -> Option<Song> {
    let tag = tag(&file);
    if tag > 0 {
        // Після мітки буває порожнє місце, про яке вона мовчить.
        let rest = file.get(tag..)?;
        let blank = rest.iter().position(|byte| *byte != 0)?;
        file.drain(..tag.checked_add(blank)?);
    }
    let sort = sort(&file)?;
    if sort != Sort::Mp4 {
        return Some(Song {
            sort,
            bytes: file,
            jump: false,
        });
    }
    // Індекс буває й наприкінці, а канал не перемотати.
    let size = u64::try_from(file.len()).ok()?;
    let mut finder = Finder::new(size);
    let mut range = finder.first().ok()?;
    let part = |range: std::ops::Range<u64>| {
        let (start, end) = (usize::try_from(range.start), usize::try_from(range.end));
        file.get(start.ok()?..end.ok()?)
    };
    let movie = loop {
        match finder.take(part(range)?.to_vec()).ok()? {
            Next::Read(next) => range = next,
            Next::Found(index) => break Movie::read(index, size).ok()?,
        }
    };
    if !movie.has_sound() {
        return None;
    }
    let feed = movie.from(from).ok()?;
    let mut bytes = feed.head;
    for range in feed.ranges {
        bytes.extend(part(range)?);
    }
    Some(Song {
        sort,
        bytes,
        jump: feed.jump,
    })
}
