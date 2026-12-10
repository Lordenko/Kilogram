//! Формат медіафайла v1 (ARCHITECTURE.md §5): сіль 16 Б ‖ чанки STREAM.
//!
//! - Ключ чанків K = HKDF-SHA256(salt = сіль, ikm = FK, info = `kg/media/v1`). FK — випадковий
//!   ключ файла в рядку бази; похідний ключ відділяє домен міткою з версією й лишається
//!   унікальним на файл, навіть якщо FK колись повториться. K не виходить із крейта: API бере
//!   FK і виводить K із солі самого файла на час одного чанка, тож один K не потрапить у два
//!   записи, а ключ одного файла — у читання іншого.
//! - Відкритий потік: L (u64 LE) ‖ дані (L Б) ‖ нулі до Padmé(L + 8) Б — розмір файла видає
//!   лише O(log log L) бітів довжини (інваріант 18). Потік ріжеться на чанки по 64 КіБ.
//! - Чанк i — ChaCha20-Poly1305 з nonce 0⁷ ‖ i (u32 BE) ‖ прапорець «останній» і порожнім AAD:
//!   STREAM за eprint 2015/189, розкладка nonce як у `StreamBE32`. Ключ унікальний на файл, тож
//!   унікальність nonce дає лічильник, а прапорець і лічильник ловлять перестановку й обрізання
//!   по межі чанка. Обрізання всередині ловить звірка Padmé(L + 8) з довжиною файла.
//! - Магії й версії у відкритому вигляді немає (`AUDIT.md` S7): версію задає мітка HKDF.

use core::fmt;
use core::ops::Range;

use chacha20poly1305::aead::{AeadInOut, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce, Tag};
use zeroize::{Zeroize, Zeroizing};

use crate::hkdf::hkdf_sha256;
use crate::stack::{CALL_WIPE, wipe_stack};
use crate::{CryptoError, Entropy, KEY_LEN, label, padme};

/// Сіль на початку файла.
pub const MEDIA_SALT_LEN: usize = 16;
/// Відкритий текст повного чанка.
pub const CHUNK_LEN: usize = 65_536;
/// Тег Poly1305 після кожного чанка.
pub const TAG_LEN: usize = 16;
/// Запечатаний повний чанк: буфер такого розміру вміщує будь-який чанк.
pub const SEALED_CHUNK_LEN: usize = CHUNK_LEN + TAG_LEN;
/// Найбільший медіафайл: 64 GiB.
pub const MAX_MEDIA_LEN: u64 = 1 << 36;

const SALT: u64 = MEDIA_SALT_LEN as u64;
const CHUNK: u64 = CHUNK_LEN as u64;
const TAG: u64 = TAG_LEN as u64;
const SEALED: u64 = SEALED_CHUNK_LEN as u64;
/// Поле довжини L на початку потоку.
const LEN_FIELD: u64 = 8;

/// Ключ чанків файла з ключем `fk` і сіллю `salt`.
pub(crate) fn media_key(
    fk: &[u8; KEY_LEN],
    salt: &[u8; MEDIA_SALT_LEN],
    out: &mut [u8; KEY_LEN],
) -> Result<(), CryptoError> {
    hkdf_sha256(salt, fk, label::MEDIA, out)
}

/// Шифр чанків файла на час одного виклику `f`: ключ виводиться в буфер, що стирається, шифр
/// стирає свою копію в `Drop` (фіча `zeroize`), а кадри шифру з ключовим потоком накриває
/// стирання стека.
fn with_cipher<T>(
    fk: &[u8; KEY_LEN],
    salt: &[u8; MEDIA_SALT_LEN],
    f: impl FnOnce(&ChaCha20Poly1305) -> Result<T, CryptoError>,
) -> Result<T, CryptoError> {
    let result = cipher_call(fk, salt, f);
    wipe_stack::<CALL_WIPE>();
    result
}

#[inline(never)]
fn cipher_call<T>(
    fk: &[u8; KEY_LEN],
    salt: &[u8; MEDIA_SALT_LEN],
    f: impl FnOnce(&ChaCha20Poly1305) -> Result<T, CryptoError>,
) -> Result<T, CryptoError> {
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    media_key(fk, salt, &mut key)?;
    let cipher = ChaCha20Poly1305::new(<&Key>::from(&*key));
    f(&cipher)
}

/// Розкладка файла з даними довжини L: скільки чанків, де кожен лежить і які байти даних несе.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct MediaLayout {
    len: u64,
    padded: u64,
    chunks: u32,
}

/// Без точної L: її Padmé якраз ховає, а налагоджувальний вивід потрапляє в логи (інваріанти 8,
/// 18). Довжина потоку й кількість чанків і так видно з розміру файла.
impl fmt::Debug for MediaLayout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MediaLayout")
            .field("padded", &self.padded)
            .field("chunks", &self.chunks)
            .finish_non_exhaustive()
    }
}

impl MediaLayout {
    /// Розкладка для даних довжини `len`.
    ///
    /// # Errors
    /// [`CryptoError::TooLarge`] — понад [`MAX_MEDIA_LEN`].
    pub fn for_len(len: u64) -> Result<Self, CryptoError> {
        if len > MAX_MEDIA_LEN {
            return Err(CryptoError::TooLarge);
        }
        let padded = len
            .checked_add(LEN_FIELD)
            .and_then(padme)
            .ok_or(CryptoError::TooLarge)?;
        let chunks = u32::try_from(padded.div_ceil(CHUNK)).map_err(|_| CryptoError::TooLarge)?;
        Ok(Self {
            len,
            padded,
            chunks,
        })
    }

    /// Довжина даних L.
    #[must_use]
    pub const fn len(&self) -> u64 {
        self.len
    }

    /// Чи порожні дані.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Кількість чанків.
    #[must_use]
    pub const fn chunk_count(&self) -> u32 {
        self.chunks
    }

    /// Розмір файла: сіль, потік і тег на кожен чанк. Залежить лише від Padmé(L + 8).
    #[must_use]
    pub fn file_len(&self) -> u64 {
        // Не більше ~7·10¹⁰ при L ≤ 2^36: насичення лише для лінта, переповнення немає.
        SALT.saturating_add(self.padded)
            .saturating_add(TAG.saturating_mul(u64::from(self.chunks)))
    }

    /// Розмір запечатаного чанка `i`: відкритий текст і тег.
    #[must_use]
    pub fn sealed_len(&self, i: u32) -> Option<usize> {
        let plain = self.plain_range(i)?;
        usize::try_from(plain.end.checked_sub(plain.start)?.checked_add(TAG)?).ok()
    }

    /// Де у файлі лежить запечатаний чанк `i`.
    #[must_use]
    pub fn chunk_file_range(&self, i: u32) -> Option<Range<u64>> {
        let start = SALT.checked_add(u64::from(i).checked_mul(SEALED)?)?;
        let len = u64::try_from(self.sealed_len(i)?).ok()?;
        Some(start..start.checked_add(len)?)
    }

    /// Які байти даних (зміщення від початку даних) несе чанк `i`. Чанк лише з доповненням дає
    /// порожній діапазон у кінці даних.
    #[must_use]
    pub fn chunk_data_range(&self, i: u32) -> Option<Range<u64>> {
        self.data_in_chunk(i).map(|(data, _)| data)
    }

    /// Де лежить байт даних `offset`: номер чанка й зміщення в його відкритому тексті — тому
    /// самому буфері, який повертають [`open_media`] і [`MediaReader::open_chunk`].
    #[must_use]
    pub fn locate(&self, offset: u64) -> Option<(u32, usize)> {
        if offset >= self.len {
            return None;
        }
        let position = offset.checked_add(LEN_FIELD)?;
        let chunk = u32::try_from(position.checked_div(CHUNK)?).ok()?;
        let within = usize::try_from(position.checked_rem(CHUNK)?).ok()?;
        Some((chunk, within))
    }

    /// Відрізок потоку, який несе чанк `i`.
    fn plain_range(&self, i: u32) -> Option<Range<u64>> {
        if i >= self.chunks {
            return None;
        }
        let start = u64::from(i).checked_mul(CHUNK)?;
        let end = start.checked_add(CHUNK)?.min(self.padded);
        Some(start..end)
    }

    /// Дані в чанку `i`: діапазон у даних і діапазон у відкритому тексті чанка.
    fn data_in_chunk(&self, i: u32) -> Option<(Range<u64>, Range<usize>)> {
        let plain = self.plain_range(i)?;
        let data_end = LEN_FIELD.checked_add(self.len)?;
        let lo = plain.start.max(LEN_FIELD).min(data_end);
        let hi = plain.end.min(data_end).max(lo);
        let data = lo.checked_sub(LEN_FIELD)?..hi.checked_sub(LEN_FIELD)?;
        let in_chunk = |at: u64| usize::try_from(at.saturating_sub(plain.start)).ok();
        Some((data, in_chunk(lo)?..in_chunk(hi)?))
    }

    /// Чи послідовна довжина файла: сіль, ціла кількість чанків, у кожного хоч байт тексту, і
    /// потік має довжину, яку може дати Padmé. Повертає довжину потоку й кількість чанків.
    fn shape_of(file_len: u64) -> Result<(u64, u32), CryptoError> {
        let body = file_len.checked_sub(SALT).ok_or(CryptoError::Malformed)?;
        let chunks = body.div_ceil(SEALED);
        let tail = body.checked_rem(SEALED).ok_or(CryptoError::Malformed)?;
        if chunks == 0 || (tail != 0 && tail <= TAG) {
            return Err(CryptoError::Malformed);
        }
        let padded = TAG
            .checked_mul(chunks)
            .and_then(|tags| body.checked_sub(tags))
            .filter(|padded| *padded >= LEN_FIELD && padme(*padded) == Some(*padded))
            .ok_or(CryptoError::Malformed)?;
        let chunks = u32::try_from(chunks).map_err(|_| CryptoError::Malformed)?;
        Ok((padded, chunks))
    }
}

/// Запис медіафайла: лише послідовно, довжина відома наперед.
///
/// Порядок: [`MediaWriter::salt`] — перші 16 Б файла; далі [`MediaWriter::seal_next`] для
/// кожного чанка. Ні FK, ні ключа чанків запис не тримає: FK передають у кожен виклик з арени
/// викликача, а ключ чанків виводиться з нього й солі цього запису на час одного чанка. Помилка
/// під час запису означає зіпсований файл: пиши новий, з новою сіллю, а не той самий чанк ще раз.
#[derive(Debug)]
pub struct MediaWriter {
    layout: MediaLayout,
    salt: [u8; MEDIA_SALT_LEN],
    next: u32,
}

impl MediaWriter {
    /// Новий запис даних довжини `len` з випадковою сіллю.
    ///
    /// # Errors
    /// [`CryptoError::TooLarge`], [`CryptoError::Entropy`].
    pub fn new(len: u64, rng: &mut dyn Entropy) -> Result<Self, CryptoError> {
        let layout = MediaLayout::for_len(len)?;
        let mut salt = [0u8; MEDIA_SALT_LEN];
        rng.fill(&mut salt)?;
        Ok(Self {
            layout,
            salt,
            next: 0,
        })
    }

    /// Розкладка файла.
    #[must_use]
    pub const fn layout(&self) -> &MediaLayout {
        &self.layout
    }

    /// Сіль — перші байти файла.
    #[must_use]
    pub const fn salt(&self) -> &[u8; MEDIA_SALT_LEN] {
        &self.salt
    }

    /// Скільки байтів даних чекає наступний чанк; `None` — усі чанки записано.
    #[must_use]
    pub fn next_data_len(&self) -> Option<usize> {
        let (_, in_chunk) = self.layout.data_in_chunk(self.next)?;
        Some(in_chunk.len())
    }

    /// Запечатує наступний чанк ключем файла `fk` у `work` і повертає, скільки байтів із нього
    /// записати у файл. `data` — рівно [`MediaWriter::next_data_len`] наступних байтів даних.
    ///
    /// # Errors
    /// [`CryptoError::OutOfOrder`] — усі чанки вже записано; [`CryptoError::WrongLength`] — не
    /// та довжина `data`. Обидві — до шифрування, тож повторити виклик можна. Після будь-якої
    /// помилки `work` обнулено.
    pub fn seal_next(
        &mut self,
        fk: &[u8; KEY_LEN],
        data: &[u8],
        work: &mut [u8; SEALED_CHUNK_LEN],
    ) -> Result<usize, CryptoError> {
        wiped_on_error(work, |work| self.seal_into(fk, data, work))
    }

    fn seal_into(
        &mut self,
        fk: &[u8; KEY_LEN],
        data: &[u8],
        work: &mut [u8; SEALED_CHUNK_LEN],
    ) -> Result<usize, CryptoError> {
        let i = self.next;
        let (_, in_chunk) = self
            .layout
            .data_in_chunk(i)
            .ok_or(CryptoError::OutOfOrder)?;
        let sealed_len = self.layout.sealed_len(i).ok_or(CryptoError::OutOfOrder)?;
        if data.len() != in_chunk.len() {
            return Err(CryptoError::WrongLength);
        }
        let plain_len = sealed_len
            .checked_sub(TAG_LEN)
            .ok_or(CryptoError::Malformed)?;
        let (plain, rest) = work
            .split_at_mut_checked(plain_len)
            .ok_or(CryptoError::WrongLength)?;
        let tag_out = rest.get_mut(..TAG_LEN).ok_or(CryptoError::WrongLength)?;
        plain.fill(0);
        if i == 0 {
            plain
                .first_chunk_mut::<8>()
                .ok_or(CryptoError::WrongLength)?
                .copy_from_slice(&self.layout.len.to_le_bytes());
        }
        plain
            .get_mut(in_chunk)
            .ok_or(CryptoError::WrongLength)?
            .copy_from_slice(data);
        // Номер чанка витрачається до шифрування: повторний виклик з тим самим nonce, але іншими
        // даними розкрив би XOR обох відкритих текстів.
        self.next = i.checked_add(1).ok_or(CryptoError::TooLarge)?;
        let last = self.next == self.layout.chunks;
        let tag = with_cipher(fk, &self.salt, |cipher| {
            cipher
                .encrypt_inout_detached(&chunk_nonce(i, last), &[], plain.into())
                .map_err(|_| CryptoError::TooLarge)
        })?;
        tag_out.copy_from_slice(tag.as_slice());
        Ok(sealed_len)
    }

    /// Чи всі чанки записано.
    #[must_use]
    pub const fn is_finished(&self) -> bool {
        self.next >= self.layout.chunks
    }
}

/// Відкритий медіафайл: сіль і розкладка, звірена з L усередині чанка 0. Створює його лише
/// [`open_media`], тож розкладку з бази чи кешу на місце звіреної не підсунеш: інакше чанк 0
/// відкрився б з L′ ≠ L, якщо Padmé(L′ + 8) = Padmé(L + 8), і віддав би нулі доповнення як дані.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaReader {
    layout: MediaLayout,
    salt: [u8; MEDIA_SALT_LEN],
}

impl MediaReader {
    /// Розкладка файла.
    #[must_use]
    pub const fn layout(&self) -> &MediaLayout {
        &self.layout
    }

    /// Відкриває чанк `i` ключем файла `fk` у `work`. Повертає діапазон даних у `work`.
    ///
    /// # Errors
    /// [`CryptoError::OutOfOrder`] — чанка `i` у файлі немає; [`CryptoError::WrongLength`] —
    /// `sealed` не тієї довжини; [`CryptoError::Unauthentic`] — чужий чанк, не на своєму місці
    /// чи змінений. Після будь-якої помилки `work` обнулено.
    pub fn open_chunk(
        &self,
        fk: &[u8; KEY_LEN],
        i: u32,
        sealed: &[u8],
        work: &mut [u8; SEALED_CHUNK_LEN],
    ) -> Result<Range<usize>, CryptoError> {
        wiped_on_error(work, |work| {
            let (_, in_chunk) = self
                .layout
                .data_in_chunk(i)
                .ok_or(CryptoError::OutOfOrder)?;
            if Some(sealed.len()) != self.layout.sealed_len(i) {
                return Err(CryptoError::WrongLength);
            }
            let last = i.checked_add(1) == Some(self.layout.chunks);
            open_into(fk, &self.salt, i, last, sealed, work)?;
            Ok(in_chunk)
        })
    }
}

/// Скільки байтів чанка 0 прочитати перед [`open_media`]: вони йдуть одразу після солі.
///
/// # Errors
/// [`CryptoError::Malformed`] — файла такої довжини цей формат не дає.
pub fn first_sealed_len(file_len: u64) -> Result<usize, CryptoError> {
    let (padded, _) = MediaLayout::shape_of(file_len)?;
    usize::try_from(padded.min(CHUNK))
        .ok()
        .and_then(|plain| plain.checked_add(TAG_LEN))
        .ok_or(CryptoError::Malformed)
}

/// Відкриває файл довжини `file_len` ключем файла `fk` за його сіллю (перші 16 Б) і чанком 0:
/// `sealed` — [`first_sealed_len`] байтів після солі. Повертає читача решти чанків і діапазон
/// даних у `work`.
///
/// # Errors
/// [`CryptoError::Malformed`] — довжина файла не з цього формату чи не збігається з L усередині
/// (обрізання, дописування); [`CryptoError::Unauthentic`] — інший ключ або дані змінено;
/// [`CryptoError::WrongLength`] — `sealed` не тієї довжини. Після будь-якої помилки `work`
/// обнулено: у ньому міг лишитись відкритий текст попереднього чанка.
pub fn open_media(
    fk: &[u8; KEY_LEN],
    salt: &[u8; MEDIA_SALT_LEN],
    file_len: u64,
    sealed: &[u8],
    work: &mut [u8; SEALED_CHUNK_LEN],
) -> Result<(MediaReader, Range<usize>), CryptoError> {
    wiped_on_error(work, |work| {
        let (padded, chunks) = MediaLayout::shape_of(file_len)?;
        if sealed.len() != first_sealed_len(file_len)? {
            return Err(CryptoError::WrongLength);
        }
        open_into(fk, salt, 0, chunks == 1, sealed, work)?;
        let layout = work
            .first_chunk::<8>()
            .map(|len| u64::from_le_bytes(*len))
            .and_then(|len| MediaLayout::for_len(len).ok())
            .filter(|layout| layout.padded == padded && layout.chunks == chunks)
            .ok_or(CryptoError::Malformed)?;
        let (_, in_chunk) = layout.data_in_chunk(0).ok_or(CryptoError::Malformed)?;
        let reader = MediaReader {
            layout,
            salt: *salt,
        };
        Ok((reader, in_chunk))
    })
}

fn open_into(
    fk: &[u8; KEY_LEN],
    salt: &[u8; MEDIA_SALT_LEN],
    i: u32,
    last: bool,
    sealed: &[u8],
    work: &mut [u8; SEALED_CHUNK_LEN],
) -> Result<(), CryptoError> {
    let plain_len = sealed
        .len()
        .checked_sub(TAG_LEN)
        .ok_or(CryptoError::WrongLength)?;
    let (ciphertext, tag) = sealed
        .split_at_checked(plain_len)
        .ok_or(CryptoError::WrongLength)?;
    let tag = <[u8; TAG_LEN]>::try_from(tag).map_err(|_| CryptoError::WrongLength)?;
    let plain = work.get_mut(..plain_len).ok_or(CryptoError::WrongLength)?;
    plain.copy_from_slice(ciphertext);
    with_cipher(fk, salt, |cipher| {
        cipher
            .decrypt_inout_detached(&chunk_nonce(i, last), &[], plain.into(), &Tag::from(tag))
            .map_err(|_| CryptoError::Unauthentic)
    })
}

/// Будь-яка помилка стирає `work` цілком: ранні виходи інакше лишали б у ньому відкритий текст
/// попереднього чанка, а викликач, що вірить документації, його не стирає (інваріант 3).
fn wiped_on_error<T>(
    work: &mut [u8; SEALED_CHUNK_LEN],
    f: impl FnOnce(&mut [u8; SEALED_CHUNK_LEN]) -> Result<T, CryptoError>,
) -> Result<T, CryptoError> {
    let result = f(work);
    if result.is_err() {
        work.zeroize();
    }
    result
}

fn chunk_nonce(i: u32, last: bool) -> Nonce {
    let [a, b, c, d] = i.to_be_bytes();
    Nonce::from([0, 0, 0, 0, 0, 0, 0, a, b, c, d, u8::from(last)])
}

#[cfg(test)]
#[allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation
)]
mod tests {
    use sha2::{Digest, Sha256};

    use super::*;
    use crate::testutil::{FixedEntropy, hex};

    const FK: [u8; 32] = {
        let mut fk = [0u8; 32];
        let mut i = 0;
        while i < 32 {
            fk[i] = i as u8;
            i += 1;
        }
        fk
    };

    fn data(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i % 251) as u8).collect()
    }

    fn key_for(salt: &[u8; MEDIA_SALT_LEN]) -> [u8; KEY_LEN] {
        let mut key = [0u8; KEY_LEN];
        media_key(&FK, salt, &mut key).unwrap();
        key
    }

    /// Запечатує чанк ключем файла напряму, оминаючи `MediaWriter`: для підробок у тестах.
    fn forge(salt: &[u8; MEDIA_SALT_LEN], i: u32, last: bool, plain: &mut [u8]) -> Vec<u8> {
        let tag = with_cipher(&FK, salt, |cipher| {
            cipher
                .encrypt_inout_detached(&chunk_nonce(i, last), &[], plain.into())
                .map_err(|_| CryptoError::TooLarge)
        })
        .unwrap();
        [&*plain, tag.as_slice()].concat()
    }

    fn salt_of(file: &[u8]) -> [u8; MEDIA_SALT_LEN] {
        file[..MEDIA_SALT_LEN].try_into().unwrap()
    }

    /// Файл із солі `20..2f`, як у векторах.
    fn seal(plain: &[u8]) -> Vec<u8> {
        let salt: Vec<u8> = (0x20..0x30).collect();
        seal_with_salt(plain, &salt)
    }

    fn seal_with_salt(plain: &[u8], salt: &[u8]) -> Vec<u8> {
        let mut writer =
            MediaWriter::new(plain.len() as u64, &mut FixedEntropy::new(salt)).unwrap();
        let mut file = writer.salt().to_vec();
        let mut work = Box::new([0u8; SEALED_CHUNK_LEN]);
        let mut rest = plain;
        while let Some(take) = writer.next_data_len() {
            let (now, later) = rest.split_at(take);
            let n = writer.seal_next(&FK, now, &mut work).unwrap();
            file.extend_from_slice(&work[..n]);
            rest = later;
        }
        assert!(rest.is_empty() && writer.is_finished());
        assert_eq!(file.len() as u64, writer.layout().file_len());
        file
    }

    /// Відкриває файл цілком і заодно перевіряє, що доповнення — нулі.
    fn open(file: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let salt: [u8; MEDIA_SALT_LEN] = file
            .get(..MEDIA_SALT_LEN)
            .ok_or(CryptoError::Malformed)?
            .try_into()
            .unwrap();
        let file_len = file.len() as u64;
        let mut work = Box::new([0u8; SEALED_CHUNK_LEN]);
        let first = first_sealed_len(file_len)?;
        let first = file
            .get(MEDIA_SALT_LEN..MEDIA_SALT_LEN + first)
            .ok_or(CryptoError::Malformed)?;
        let (reader, range) = open_media(&FK, &salt, file_len, first, &mut work)?;
        let layout = *reader.layout();
        let mut out = work[range.clone()].to_vec();
        for i in 1..layout.chunk_count() {
            let at = layout.chunk_file_range(i).unwrap();
            let sealed = &file[at.start as usize..at.end as usize];
            let range = reader.open_chunk(&FK, i, sealed, &mut work)?;
            let plain_len = sealed.len() - TAG_LEN;
            assert!(
                work[range.end..plain_len].iter().all(|b| *b == 0),
                "padding"
            );
            out.extend_from_slice(&work[range]);
        }
        assert_eq!(out.len() as u64, layout.len());
        Ok(out)
    }

    // Пораховано незалежно: Python `cryptography` (HKDF, ChaCha20Poly1305) за описом формату.
    #[test]
    fn matches_the_independent_vectors() {
        let salt: [u8; 16] = hex("202122232425262728292a2b2c2d2e2f").try_into().unwrap();
        assert_eq!(
            key_for(&salt).as_slice(),
            hex("f9effd37eaa23431d20bef53b05b9a164c2b96163cff304420e7b4cc031d6c88")
        );
        assert_eq!(
            seal(&[]),
            hex(concat!(
                "202122232425262728292a2b2c2d2e2f",
                "3d8e1b6fb5f9edf55a57ed61825b93d2c557f8c0fbd17aaf"
            ))
        );
        assert_eq!(
            seal(b"hello"),
            hex(concat!(
                "202122232425262728292a2b2c2d2e2f",
                "388e1b6fb5f9edf535160c6d3e4a1520c4c40053825408faee53a6abdd5a"
            ))
        );
        for (len, digest) in [
            (
                65_528,
                "b25bee719270d119f8f416b6c15aa562b0f01cdb033a8294d068dcc05c86e69c",
            ),
            (
                65_529,
                "b7ae44506e32815b69d0678fabb609191a93e4584635d8a38248b134c87c663d",
            ),
            (
                200_000,
                "57b19e64d4aea9e20bfb24283be81760598aabf3aa6df6892b8bc0ef9a91f75e",
            ),
        ] {
            assert_eq!(
                Sha256::digest(seal(&data(len))).as_slice(),
                hex(digest),
                "L = {len}"
            );
        }
    }

    // RFC 8439 §2.8.2: шифр із залежності дає ті самі байти, що й стандарт.
    #[test]
    fn aead_matches_rfc8439() {
        let key: Vec<u8> = (0x80..=0x9f).collect();
        let nonce = Nonce::from(<[u8; 12]>::try_from(hex("070000004041424344454647")).unwrap());
        let mut buf = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.".to_vec();
        let tag = ChaCha20Poly1305::new_from_slice(&key)
            .unwrap()
            .encrypt_inout_detached(
                &nonce,
                &hex("50515253c0c1c2c3c4c5c6c7"),
                buf.as_mut_slice().into(),
            )
            .unwrap();
        assert_eq!(
            buf,
            hex(concat!(
                "d31a8d34648e60db7b86afbc53ef7ec2a4aded51296e08fea9e2b5a736ee62d6",
                "3dbea45e8ca9671282fafb69da92728b1a71de0a9e060b2905d6a5b67ecd3b36",
                "92ddbd7f2d778b8c9803aee328091b58fab324e4fad675945585808b4831d7bc",
                "3ff4def08e4b7a9de576d26586cec64b6116"
            ))
        );
        assert_eq!(tag.as_slice(), hex("1ae10b594f09e26a7e902ecbd0600691"));
    }

    #[test]
    fn layout_follows_the_format_table() {
        for (len, padded, chunks, file_len) in [
            (0, 8, 1, 40),
            (1, 10, 1, 42),
            (5, 14, 1, 46),
            (65_527, 65_536, 1, 65_568),
            (65_528, 65_536, 1, 65_568),
            (65_529, 67_584, 2, 67_632),
            (200_000, 200_704, 4, 200_784),
            (MAX_MEDIA_LEN, 69_793_218_560, 1_064_960, 69_810_257_936),
        ] {
            let layout = MediaLayout::for_len(len).unwrap();
            assert_eq!(
                (layout.padded, layout.chunk_count(), layout.file_len()),
                (padded, chunks, file_len)
            );
            assert_eq!(
                MediaLayout::shape_of(file_len),
                Ok((padded, chunks)),
                "L = {len}"
            );
        }
        assert_eq!(
            MediaLayout::for_len(MAX_MEDIA_LEN + 1),
            Err(CryptoError::TooLarge)
        );
        assert_eq!(MediaLayout::for_len(u64::MAX), Err(CryptoError::TooLarge));
    }

    #[test]
    fn ranges_cover_the_data_exactly_once() {
        for len in [
            0,
            1,
            65_527,
            65_528,
            65_529,
            131_064,
            131_065,
            200_000,
            MAX_MEDIA_LEN,
        ] {
            let layout = MediaLayout::for_len(len).unwrap();
            let mut next_data = 0;
            let mut next_file = SALT;
            for i in 0..layout.chunk_count() {
                let data = layout.chunk_data_range(i).unwrap();
                assert_eq!(data.start, next_data, "L = {len}, chunk {i}");
                next_data = data.end;
                let file = layout.chunk_file_range(i).unwrap();
                assert_eq!(file.start, next_file);
                next_file = file.end;
                if !data.is_empty() {
                    let (c, at) = layout.locate(data.start).unwrap();
                    let (_, in_chunk) = layout.data_in_chunk(i).unwrap();
                    assert_eq!((c, at), (i, in_chunk.start));
                }
            }
            assert_eq!(next_data, len);
            assert_eq!(next_file, layout.file_len());
            assert_eq!(layout.locate(len), None);
            assert_eq!(layout.chunk_data_range(layout.chunk_count()), None);
        }
    }

    #[test]
    fn roundtrip_with_zero_padding() {
        for len in [0, 1, 5, 65_527, 65_528, 65_529, 131_072, 200_000] {
            let plain = data(len);
            assert_eq!(open(&seal(&plain)), Ok(plain), "L = {len}");
        }
    }

    #[test]
    fn any_flipped_bit_is_caught() {
        let file = seal(&data(70_000));
        for at in [0, 15, 16, 17, 100, 65_551 + 16, 65_552 + 16, file.len() - 1] {
            let mut bad = file.clone();
            bad[at] ^= 1;
            assert_eq!(open(&bad), Err(CryptoError::Unauthentic), "byte {at}");
        }
    }

    #[test]
    fn truncation_and_extension_are_caught() {
        let file = seal(&data(200_000));
        let cut = |n: usize| file[..file.len() - n].to_vec();
        let grown = |extra: &[u8]| [file.as_slice(), extra].concat();
        for bad in [
            cut(1),
            cut(16),
            cut(17),
            cut(SEALED_CHUNK_LEN),
            cut(file.len() - 16),
        ] {
            assert!(open(&bad).is_err());
        }
        let last_chunk = &file[file.len() - (file.len() - 16) % SEALED_CHUNK_LEN..];
        for bad in [
            grown(&[0]),
            grown(&[0; 17]),
            grown(&file[16..16 + SEALED_CHUNK_LEN]),
            grown(last_chunk),
        ] {
            assert!(open(&bad).is_err());
        }
    }

    #[test]
    fn swapped_and_misflagged_chunks_are_caught() {
        let file = seal(&data(200_000));
        let chunk = |i: usize| 16 + i * SEALED_CHUNK_LEN..16 + (i + 1) * SEALED_CHUNK_LEN;
        let mut swapped = file.clone();
        swapped[chunk(1)].copy_from_slice(&file[chunk(2)]);
        swapped[chunk(2)].copy_from_slice(&file[chunk(1)]);
        assert_eq!(open(&swapped), Err(CryptoError::Unauthentic));

        // Чанк 0, запечатаний як останній: файл обрізано до одного чанка з чесним тегом.
        let mut plain = [0u8; CHUNK_LEN];
        plain[..8].copy_from_slice(&200_000u64.to_le_bytes());
        let mut forged = file.clone();
        forged[chunk(0)].copy_from_slice(&forge(&salt_of(&file), 0, true, &mut plain));
        assert_eq!(open(&forged), Err(CryptoError::Unauthentic));

        // Чанк іншого файла з тим самим FK: ключ чанків залежить від солі.
        let other = seal_with_salt(&data(200_000), &[0x55; 16]);
        let mut mixed = file.clone();
        mixed[chunk(1)].copy_from_slice(&other[chunk(1)]);
        assert_eq!(open(&mixed), Err(CryptoError::Unauthentic));
    }

    #[test]
    fn foreign_length_inside_is_caught() {
        // Справжній ключ, справжній тег, але L не відповідає довжині файла.
        let file = seal(&data(1_000));
        let mut plain = vec![0u8; file.len() - 16 - TAG_LEN];
        plain[..8].copy_from_slice(&5_000u64.to_le_bytes());
        let forged = [&file[..16], &forge(&salt_of(&file), 0, true, &mut plain)].concat();
        assert_eq!(open(&forged), Err(CryptoError::Malformed));
    }

    #[test]
    fn impossible_file_lengths_are_malformed() {
        for file_len in [
            0,
            15,
            16,
            17,
            16 + 16,
            16 + 23,
            16 + SEALED + 1,
            16 + SEALED + 16,
        ] {
            assert_eq!(
                MediaLayout::shape_of(file_len),
                Err(CryptoError::Malformed),
                "{file_len}"
            );
        }
        // Довжина потоку, якої Padmé не дає: 11 байтів.
        assert_eq!(
            MediaLayout::shape_of(16 + 11 + 16),
            Err(CryptoError::Malformed)
        );
        assert!(MediaLayout::shape_of(u64::MAX).is_err());
    }

    #[test]
    fn writer_refuses_misuse_before_encrypting() {
        let mut writer = MediaWriter::new(70_000, &mut FixedEntropy::new(&[7; 16])).unwrap();
        let key = FK;
        let mut work = Box::new([0u8; SEALED_CHUNK_LEN]);
        assert_eq!(writer.next_data_len(), Some(CHUNK_LEN - 8));
        assert_eq!(
            writer.seal_next(&key, &[0; 10], &mut work),
            Err(CryptoError::WrongLength)
        );
        assert_eq!(writer.next_data_len(), Some(CHUNK_LEN - 8));
        writer
            .seal_next(&key, &[0; CHUNK_LEN - 8], &mut work)
            .unwrap();
        let tail = writer.next_data_len().unwrap();
        writer.seal_next(&key, &vec![0; tail], &mut work).unwrap();
        assert!(writer.is_finished());
        assert_eq!(
            writer.seal_next(&key, &[], &mut work),
            Err(CryptoError::OutOfOrder)
        );
        assert!(MediaWriter::new(MAX_MEDIA_LEN + 1, &mut FixedEntropy::new(&[0; 16])).is_err());
    }

    #[test]
    fn open_rejects_foreign_buffers_and_chunks() {
        let file = seal(&data(200_000));
        let salt = salt_of(&file);
        let mut work = Box::new([0u8; SEALED_CHUNK_LEN]);
        let file_len = file.len() as u64;
        let chunk0 = &file[16..16 + SEALED_CHUNK_LEN];
        assert_eq!(
            open_media(&FK, &salt, file_len, &file[16..100], &mut work),
            Err(CryptoError::WrongLength)
        );
        assert_eq!(
            open_media(&FK, &[0; 16], file_len, chunk0, &mut work),
            Err(CryptoError::Unauthentic)
        );
        let (reader, _) = open_media(&FK, &salt, file_len, chunk0, &mut work).unwrap();
        let chunk1 = &file[16 + SEALED_CHUNK_LEN..16 + 2 * SEALED_CHUNK_LEN];
        assert_eq!(
            reader.open_chunk(&FK, 9, chunk1, &mut work),
            Err(CryptoError::OutOfOrder)
        );
        assert_eq!(
            reader.open_chunk(&FK, 1, &chunk1[1..], &mut work),
            Err(CryptoError::WrongLength)
        );
        assert_eq!(
            reader.open_chunk(&[9; KEY_LEN], 1, chunk1, &mut work),
            Err(CryptoError::Unauthentic)
        );
        // Будь-яка помилка — і пізня (тег), і рання (довжини, номер чанка) — стирає `work`,
        // у якому перед тим лежав відкритий текст.
        type Fails<'a> = &'a dyn Fn(&mut [u8; SEALED_CHUNK_LEN]) -> bool;
        let failures: [(&str, Fails<'_>); 6] = [
            ("wrong key", &|w| {
                reader.open_chunk(&[9; KEY_LEN], 1, chunk1, w).is_err()
            }),
            ("no such chunk", &|w| {
                reader.open_chunk(&FK, 9, chunk1, w).is_err()
            }),
            ("short chunk", &|w| {
                reader.open_chunk(&FK, 1, &chunk1[1..], w).is_err()
            }),
            ("short chunk 0", &|w| {
                open_media(&FK, &salt, file_len, &file[16..100], w).is_err()
            }),
            ("impossible length", &|w| {
                open_media(&FK, &salt, 17, &file[16..17], w).is_err()
            }),
            ("foreign salt", &|w| {
                open_media(&FK, &[0; 16], file_len, chunk0, w).is_err()
            }),
        ];
        for (name, fails) in failures {
            work.fill(0xAA);
            assert!(fails(&mut work), "{name}");
            assert!(work.iter().all(|b| *b == 0), "work is wiped after: {name}");
        }
        let mut writer = MediaWriter::new(10, &mut FixedEntropy::new(&[1])).unwrap();
        work.fill(0xAA);
        assert!(writer.seal_next(&FK, &[0; 3], &mut work).is_err());
        assert!(
            work.iter().all(|b| *b == 0),
            "work is wiped after a refused seal"
        );
    }

    #[test]
    fn debug_hides_the_exact_length() {
        let layout = MediaLayout::for_len(1_234_567).unwrap();
        let shown = format!("{layout:?}");
        assert!(!shown.contains("1234567"), "{shown}");
        let writer = MediaWriter::new(1_234_567, &mut FixedEntropy::new(&[3])).unwrap();
        assert!(!format!("{writer:?}").contains("1234567"));
    }

    #[test]
    fn label_is_frozen() {
        assert_eq!(label::MEDIA, b"kg/media/v1");
    }
}
