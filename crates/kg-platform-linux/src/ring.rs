//! Кільце в спільній пам'яті: один письменник, один читач, комірки однакового розміру. Через кільця
//! рушій дзвінків бере звук і кадри камери й віддає отримане. Другий бік — `third_party/calls/engine/
//! ring.h`, і розмітка в них одна: заголовок, із зсуву [`DATA`] — комірки.
//!
//! Іншому боку не віримо: він розбирає байти співрозмовника.
//! - Розмір і печатки перевіряємо раз, під час під'єднання: без `F_SEAL_SHRINK` пам'ять урізали б під
//!   нами (`SIGBUS`).
//! - Свій індекс тримаємо в себе, чужий перевіряємо щоразу.
//! - Вміст комірки спершу копіюємо, тоді розбираємо: він може мінятись і під час читання. Тому пам'ять
//!   кільця тут — атомарні слова, а не `&[u8]`: чужий запис посеред нашого читання інакше був би
//!   невизначеною поведінкою.

use std::fmt;
use std::num::NonZeroUsize;
use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

use rustix::event::Timespec;
use rustix::fs::{
    MemfdFlags, SealFlags, fcntl_add_seals, fcntl_get_seals, fstat, ftruncate, memfd_create,
};
use rustix::io::{pread, pwrite};
use rustix::thread::futex;

/// «KGR1».
const MAGIC: u32 = 0x3152_474b;
/// Звідки починаються комірки.
const DATA: usize = 4096;
/// Скільки комірок записано й скільки прочитано: слова по 4 байти, кожне — у своїй лінії кешу.
const HEAD: usize = 64;
const TAIL: usize = 128;
const WORD: usize = size_of::<u64>();

/// Звук: 48 кГц, моно, s16 LE.
pub const SOUND_RATE: u32 = 48_000;
/// Комірка звуку — 10 мс.
pub const SOUND_SLOT: usize = 960;

/// Найбільший кадр.
const PIXELS: usize = 1280 * 720;
/// Перед кадром: ширина, висота, поворот, запас — по `u32` LE.
const PICTURE_HEAD: usize = 16;

/// Що в комірках. Розмір комірки в кожного виду один, тож чуже кільце не під'єднати.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RingKind {
    /// 10 мс звуку.
    Sound,
    /// Кадр I420 із заголовком ([`Picture`]).
    Video,
}

impl RingKind {
    /// Розмір комірки; завжди кратний слову.
    #[must_use]
    pub const fn slot(self) -> usize {
        match self {
            Self::Sound => SOUND_SLOT,
            Self::Video => PICTURE_HEAD + PIXELS * 3 / 2,
        }
    }

    /// Степінь двійки. Звуку — 160 мс: більше чекати нема чого, він застарів би. Кадрів — чотири.
    const fn slots(self) -> u32 {
        match self {
            Self::Sound => 16,
            Self::Video => 4,
        }
    }

    fn size(self) -> usize {
        DATA.saturating_add(self.slot().saturating_mul(self.slots() as usize))
    }
}

/// Кільце не створилось чи не під'єдналось.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RingError;

impl fmt::Display for RingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("кільце спільної пам'яті непридатне")
    }
}

impl std::error::Error for RingError {}

/// Нове кільце; дескриптор роздають тим, хто з ним працює. Печатки не дають змінити розмір нікому,
/// навіть ядру.
///
/// # Errors
/// [`RingError`]: ОС відмовила.
pub fn new_ring(kind: RingKind) -> Result<OwnedFd, RingError> {
    let failed = |_| RingError;
    let flags = MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING;
    let fd = memfd_create("kg-ring", flags).map_err(failed)?;
    let slot = u32::try_from(kind.slot()).map_err(|_| RingError)?;
    let header: Vec<u8> = [MAGIC, slot, kind.slots()]
        .iter()
        .flat_map(|field| field.to_ne_bytes())
        .collect();
    ftruncate(&fd, kind.size() as u64).map_err(failed)?;
    if pwrite(&fd, &header, 0) != Ok(header.len()) {
        return Err(RingError);
    }
    let seals = SealFlags::SHRINK | SealFlags::GROW | SealFlags::SEAL;
    fcntl_add_seals(&fd, seals).map_err(failed)?;
    Ok(fd)
}

/// Під'єднана пам'ять кільця.
struct Map {
    at: NonNull<AtomicU64>,
    /// У словах.
    len: usize,
    kind: RingKind,
}

// SAFETY: пам'ять — власна, знімає її лише `Drop`, а доступ до неї — тільки через атомарні слова.
unsafe impl Send for Map {}

impl Map {
    fn attach(fd: impl AsFd, kind: RingKind) -> Result<Self, RingError> {
        let failed = |_| RingError;
        let seals = fcntl_get_seals(&fd).map_err(failed)?;
        if !seals.contains(SealFlags::SHRINK | SealFlags::GROW) {
            return Err(RingError);
        }
        let size = kind.size();
        if u64::try_from(fstat(&fd).map_err(failed)?.st_size) != Ok(size as u64) {
            return Err(RingError);
        }
        let mut header = [0; 12];
        if pread(&fd, &mut header, 0) != Ok(header.len()) {
            return Err(RingError);
        }
        let expected = [MAGIC, kind.slot() as u32, kind.slots()];
        if header
            .as_chunks::<4>()
            .0
            .iter()
            .map(|f| u32::from_ne_bytes(*f))
            .ne(expected)
        {
            return Err(RingError);
        }
        let length = NonZeroUsize::new(size).ok_or(RingError)?;
        // SAFETY: нове відображення за адресою, яку обирає ядро ОС: наявної пам'яті виклик не чіпає.
        // Дескриптор відкритий (`fd` живе протягом виклику).
        let at = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                length.get(),
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd.as_fd().as_raw_fd(),
                0,
            )
        };
        if at == libc::MAP_FAILED {
            return Err(RingError);
        }
        Ok(Self {
            at: NonNull::new(at.cast()).ok_or(RingError)?,
            len: size / WORD,
            kind,
        })
    }

    fn words(&self) -> &[AtomicU64] {
        // SAFETY: `at` — початок відображення на `len` слів (вирівняне за сторінкою), яке живе, доки
        // живе `self`; розмір файла під ним запечатано. Нулі й будь-які інші байти — дійсне
        // `AtomicU64`, а чужі записи до атомарних слів — не гонка даних.
        unsafe { std::slice::from_raw_parts(self.at.as_ptr(), self.len) }
    }

    /// Лічильник за зсувом [`HEAD`] чи [`TAIL`].
    fn index(&self, offset: usize) -> &AtomicU32 {
        debug_assert!(offset < DATA && offset.is_multiple_of(WORD));
        // SAFETY: зсув — одна з двох сталих, у межах відображення.
        let at = unsafe { self.at.as_ptr().byte_add(offset) };
        // SAFETY: зсув кратний слову, тож вказівник вирівняний; відображення живе, доки живе `self`,
        // а цих байтів ніхто не читає словами по 8.
        unsafe { AtomicU32::from_ptr(at.cast()) }
    }

    fn slot(&self, index: u32) -> &[AtomicU64] {
        let words = self.kind.slot() / WORD;
        let place = (index % self.kind.slots()) as usize;
        let from = DATA / WORD + place * words;
        self.words().get(from..from + words).unwrap_or_default()
    }

    /// Каже іншому боку, що лічильник змінився. Без `PRIVATE`: чекає інший процес.
    fn advance(&self, offset: usize, value: u32) {
        let index = self.index(offset);
        index.store(value, Ordering::Release);
        let _ = futex::wake(index, futex::Flags::empty(), u32::MAX >> 1);
    }

    fn wait(&self, offset: usize, seen: u32, timeout: Duration) {
        let timeout = Timespec {
            tv_sec: timeout.as_secs().try_into().unwrap_or(1),
            tv_nsec: timeout.subsec_nanos().into(),
        };
        // Чому прокинулись — байдуже: викликач однаково дивиться на лічильник знову.
        let _ = futex::wait(
            self.index(offset),
            futex::Flags::empty(),
            seen,
            Some(&timeout),
        );
    }
}

impl Drop for Map {
    fn drop(&mut self) {
        // SAFETY: рівно той діапазон, який повернув `mmap`; позик на нього вже немає — вони не
        // переживають `self`.
        unsafe { libc::munmap(self.at.as_ptr().cast(), self.len * WORD) };
    }
}

/// Бік, що пише.
pub struct RingWriter {
    map: Map,
    head: u32,
}

impl RingWriter {
    /// # Errors
    /// [`RingError`]: це не кільце такого виду.
    pub fn attach(fd: impl AsFd, kind: RingKind) -> Result<Self, RingError> {
        let map = Map::attach(fd, kind)?;
        // Камеру за дзвінок умикають не раз, і щоразу пише новий процес: він продовжує лічбу.
        let head = map.index(HEAD).load(Ordering::Acquire);
        Ok(Self { map, head })
    }

    /// Кладе комірку; коротшу доповнює нулями. `false` — читач не встигає (чи зламаний) або `cell`
    /// завелика, і її втрачено.
    pub fn push(&mut self, cell: &[u8]) -> bool {
        if cell.len() > self.map.kind.slot() || self.queued() >= self.map.kind.slots() {
            return false;
        }
        let mut bytes = cell.chunks(WORD);
        for word in self.map.slot(self.head) {
            let mut next = [0; WORD];
            if let Some(bytes) = bytes.next() {
                next.iter_mut()
                    .zip(bytes)
                    .for_each(|(to, from)| *to = *from);
            }
            word.store(u64::from_ne_bytes(next), Ordering::Relaxed);
        }
        self.head = self.head.wrapping_add(1);
        self.map.advance(HEAD, self.head);
        true
    }

    /// Скільки комірок читач ще не взяв. Чужий лічильник поза можливим дає велике число, тобто
    /// «повне».
    #[must_use]
    pub fn queued(&self) -> u32 {
        let tail = self.map.index(TAIL).load(Ordering::Acquire);
        self.head.wrapping_sub(tail)
    }
}

/// Бік, що читає.
pub struct RingReader {
    map: Map,
    tail: u32,
}

impl RingReader {
    /// # Errors
    /// [`RingError`]: це не кільце такого виду.
    pub fn attach(fd: impl AsFd, kind: RingKind) -> Result<Self, RingError> {
        let map = Map::attach(fd, kind)?;
        let tail = map.index(TAIL).load(Ordering::Acquire);
        Ok(Self { map, tail })
    }

    /// Копіює комірку в `to`: скільки влазить. `false` — порожньо.
    pub fn pop(&mut self, to: &mut [u8]) -> bool {
        if self.available() == 0 {
            return false;
        }
        for (word, to) in self.map.slot(self.tail).iter().zip(to.chunks_mut(WORD)) {
            let bytes = word.load(Ordering::Relaxed).to_ne_bytes();
            to.iter_mut().zip(bytes).for_each(|(to, from)| *to = from);
        }
        self.tail = self.tail.wrapping_add(1);
        self.map.advance(TAIL, self.tail);
        true
    }

    /// Лишає в кільці не більше `keep` найсвіжіших комірок.
    pub fn skip_to_last(&mut self, keep: u32) {
        let extra = self.available().saturating_sub(keep);
        if extra > 0 {
            self.tail = self.tail.wrapping_add(extra);
            self.map.advance(TAIL, self.tail);
        }
    }

    /// Чекає, доки з'явиться комірка, але не довше за `timeout`.
    pub fn wait(&mut self, timeout: Duration) {
        if self.available() == 0 {
            self.map.wait(HEAD, self.tail, timeout);
        }
    }

    /// Чужий лічильник поза можливим — інший бік зламаний: стаємо врівень із ним.
    fn available(&mut self) -> u32 {
        let head = self.map.index(HEAD).load(Ordering::Acquire);
        if head.wrapping_sub(self.tail) > self.map.kind.slots() {
            self.tail = head;
        }
        head.wrapping_sub(self.tail)
    }
}

/// Розміри кадру, що лежить у комірці [`RingKind::Video`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picture {
    /// Ширина й висота до повороту, у точках.
    pub width: u32,
    pub height: u32,
    /// На скільки повернути за годинниковою стрілкою: 0, 90, 180 чи 270.
    pub turn: u32,
}

impl Picture {
    /// Заголовок комірки.
    #[must_use]
    pub fn head(self) -> [u8; PICTURE_HEAD] {
        let mut head = [0; PICTURE_HEAD];
        let fields = [self.width, self.height, self.turn];
        for (to, field) in head.as_chunks_mut::<4>().0.iter_mut().zip(fields) {
            *to = field.to_le_bytes();
        }
        head
    }

    /// Кадр і три його площини (Y, U, V) у скопійованій комірці. `None` — заголовок бреше.
    #[must_use]
    pub fn read(slot: &[u8]) -> Option<(Self, [&[u8]; 3])> {
        let (head, body) = slot.split_first_chunk::<PICTURE_HEAD>()?;
        let field = |at: usize| Some(u32::from_le_bytes(*head.as_chunks::<4>().0.get(at)?));
        let picture = Self {
            width: field(0)?,
            height: field(1)?,
            turn: field(2)?,
        };
        let (luma, chroma) = picture.planes()?;
        if picture.turn >= 360 || !picture.turn.is_multiple_of(90) {
            return None;
        }
        let (y, rest) = body.split_at_checked(luma)?;
        let (u, rest) = rest.split_at_checked(chroma)?;
        Some((picture, [y, u, rest.get(..chroma)?]))
    }

    /// Розміри площини яскравості й кожної з двох кольорових. `None` — такого кадру не буває.
    fn planes(self) -> Option<(usize, usize)> {
        let (width, height) = (self.width as usize, self.height as usize);
        // Межа — до сум: інакше добуток міг би переповнитись.
        let luma = width
            .checked_mul(height)
            .filter(|n| (1..=PIXELS).contains(n))?;
        Some((luma, width.div_ceil(2) * height.div_ceil(2)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(kind: RingKind) -> (OwnedFd, RingWriter, RingReader) {
        let fd = new_ring(kind).unwrap();
        let writer = RingWriter::attach(&fd, kind).unwrap();
        let reader = RingReader::attach(&fd, kind).unwrap();
        (fd, writer, reader)
    }

    #[test]
    fn cells_arrive_in_order_and_whole() {
        let (_fd, mut writer, mut reader) = pair(RingKind::Sound);
        let mut got = vec![0; SOUND_SLOT];
        assert!(!reader.pop(&mut got));
        for round in 0..100_u8 {
            let mut cell: Vec<u8> = (0..SOUND_SLOT).map(|n| n as u8 ^ round).collect();
            cell.truncate(SOUND_SLOT - usize::from(round));
            assert!(writer.push(&cell));
            assert!(reader.pop(&mut got));
            cell.resize(SOUND_SLOT, 0);
            assert_eq!(got, cell);
        }
        assert_eq!(writer.queued(), 0);
    }

    #[test]
    fn full_ring_loses_the_newest() {
        let (_fd, mut writer, mut reader) = pair(RingKind::Sound);
        let taken = (0..40_u8)
            .filter(|n| writer.push(&[*n; SOUND_SLOT]))
            .count();
        assert_eq!(taken, 16);
        reader.skip_to_last(3);
        let mut got = vec![0; SOUND_SLOT];
        let left: Vec<u8> = std::iter::from_fn(|| reader.pop(&mut got).then(|| got[0])).collect();
        assert_eq!(left, [13, 14, 15]);
        assert!(!writer.push(&[0; SOUND_SLOT + 1]));
    }

    #[test]
    fn a_lying_neighbour_changes_nothing_but_the_picture() {
        let (_fd, mut writer, mut reader) = pair(RingKind::Sound);
        let mut got = vec![0; SOUND_SLOT];
        // Письменник, що «записав» більше, ніж є комірок, і читач, що «прочитав» незаписане.
        for lie in [17, 1000, u32::MAX / 2] {
            reader.map.advance(HEAD, reader.tail.wrapping_add(lie));
            assert!(!reader.pop(&mut got));
            writer.map.advance(TAIL, writer.head.wrapping_add(lie));
            assert!(!writer.push(&[1]));
        }
    }

    /// Камеру вимкнули й увімкнули, екран блокування змінив вікно: з кільцем працює вже інший
    /// процес.
    #[test]
    fn a_new_process_goes_on_from_where_the_old_one_stopped() {
        let (fd, mut writer, mut reader) = pair(RingKind::Sound);
        let mut got = [0; 1];
        for round in 0..50_u8 {
            assert!(writer.push(&[round]) && writer.push(&[round ^ 0xff]));
            assert!(reader.pop(&mut got) && got == [round]);
            writer = RingWriter::attach(&fd, RingKind::Sound).unwrap();
            reader = RingReader::attach(&fd, RingKind::Sound).unwrap();
            assert!(reader.pop(&mut got) && got == [round ^ 0xff]);
        }
    }

    #[test]
    fn only_a_sealed_ring_of_the_same_kind_attaches() {
        let sound = new_ring(RingKind::Sound).unwrap();
        assert!(RingReader::attach(&sound, RingKind::Video).is_err());
        assert!(ftruncate(&sound, 0).is_err());
        let size = RingKind::Sound.size() as u64;
        let flags = MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING;
        let bare = memfd_create("bare", flags).unwrap();
        ftruncate(&bare, size).unwrap();
        let header = {
            let mut header = [0; 12];
            pread(&sound, &mut header, 0).unwrap();
            header
        };
        pwrite(&bare, &header, 0).unwrap();
        assert!(RingWriter::attach(&bare, RingKind::Sound).is_err());
        fcntl_add_seals(&bare, SealFlags::SHRINK | SealFlags::GROW).unwrap();
        assert!(RingWriter::attach(&bare, RingKind::Sound).is_ok());
        pwrite(&bare, &[0], 0).unwrap();
        assert!(RingWriter::attach(&bare, RingKind::Sound).is_err());
    }

    #[test]
    fn reader_wakes_up_for_a_cell() {
        let (_fd, mut writer, mut reader) = pair(RingKind::Sound);
        let started = std::time::Instant::now();
        let thread = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            writer.push(&[1])
        });
        reader.wait(Duration::from_secs(20));
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!(thread.join().unwrap());
        assert!(reader.pop(&mut [0]));
    }

    #[test]
    fn pictures_do_not_reach_outside_their_cell() {
        let head = |width, height, turn| {
            Picture {
                width,
                height,
                turn,
            }
            .head()
        };
        let mut slot = vec![7; RingKind::Video.slot()];
        slot[..PICTURE_HEAD].copy_from_slice(&head(1280, 720, 90));
        let (picture, [y, u, v]) = Picture::read(&slot).unwrap();
        assert_eq!((picture.width, picture.turn), (1280, 90));
        assert_eq!(
            (y.len(), u.len(), v.len()),
            (1280 * 720, 640 * 360, 640 * 360)
        );
        // Непарний розмір: кольорові площини округлено вгору.
        slot[..PICTURE_HEAD].copy_from_slice(&head(3, 5, 0));
        assert_eq!(Picture::read(&slot).unwrap().1.map(<[u8]>::len), [15, 6, 6]);
        for (width, height, turn) in [
            (0, 5, 0),
            (5, 0, 0),
            (1280, 721, 0),
            (u32::MAX, u32::MAX, 0),
            // Довга смужка: точок не більше, але кольорових площин не вміщує комірка.
            (921_600, 1, 0),
            (4, 4, 45),
            (4, 4, 360),
        ] {
            slot[..PICTURE_HEAD].copy_from_slice(&head(width, height, turn));
            assert!(Picture::read(&slot).is_none(), "{width}x{height} {turn}");
        }
        assert!(Picture::read(&[0; 4]).is_none());
    }
}
