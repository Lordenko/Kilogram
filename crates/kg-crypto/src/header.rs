//! Заголовок сховища v1 (`ARCHITECTURE.md` §4.1): 4096 Б — відкритий префікс 64 Б, 16 слотів по
//! 176 Б і 1216 випадкових байтів. Формат назавжди: зміна — лише новою версією з міграцією.
//!
//! - Префікс: версія `0x01`, код виду перцю (`PepperKind::code`), котрий із двох апаратних ключів
//!   діє (`Half::code`; без перцю — 0), нуль, m, t, p Argon2id (u32 LE), `hdr_salt` 32 Б, 16 Б нулів. Магії немає (`AUDIT.md` S7). Декодер канонічний і
//!   перевіряє межі Argon2id до будь-якого Argon2id: підроблений заголовок не дасть OOM.
//! - KEK = HKDF-SHA256(salt = `hdr_salt`, ikm = P ‖ H_hw, info = `kg/kek/v1`); без перцю H_hw
//!   порожній. Вид перцю лежить у префіксі, а префікс — в AAD кожного слота. Залізо рахує H_hw не з
//!   P, а з похідного (`pepper_input`): хто слухає шину чипа, не збере KEK із почутого.
//! - Слот i: nonce 24 Б ‖ запис 136 Б ‖ тег 16 Б, XChaCha20-Poly1305 під
//!   K_slot_i = HKDF-Expand(KEK, `kg/slot/v1` ‖ i), AAD = префікс ‖ i. Номер слота автентифікований:
//!   шифротекст, перенесений в інший слот, не відкриється.
//! - Перевірка пароля — завжди 16 спроб, без раннього виходу (інваріант 6): AEAD — мікросекунди
//!   проти секунд Argon2id, тож час не видає ні номера слота, ні кількості паролів.

use core::fmt;
use core::ops::Range;

use chacha20poly1305::aead::AeadInOut;
use chacha20poly1305::{Tag, XNonce};
use kg_platform::{Half, PepperKind};
use zeroize::{Zeroize, Zeroizing};

use crate::aead::{wiped_on_error, with_xchacha};
use crate::hkdf::{hkdf_expand_sha256, hkdf_sha256};
use crate::{Argon2Params, CryptoError, Entropy, KEY_LEN, SALT_LEN, label};

/// Весь заголовок.
pub const HEADER_LEN: usize = 4096;
/// Відкритий префікс.
pub const PREFIX_LEN: usize = 64;
/// Слотів завжди однаково (інваріант 6).
pub const SLOT_COUNT: usize = 16;
/// Слот: nonce, запис і тег.
pub const SLOT_LEN: usize = 176;
/// Запис у слоті — однакової довжини для всіх видів, тож вид за довжиною не видно.
pub const RECORD_LEN: usize = 136;
/// Випадкові байти після слотів.
pub const TAIL_LEN: usize = 1216;

const FORMAT_VERSION: u8 = 1;
const SLOT_COUNT_U8: u8 = 16;
const _: () = assert!(SLOT_COUNT_U8 as usize == SLOT_COUNT);
const NONCE_LEN: usize = 24;
const TAG_LEN: usize = 16;
const SLOTS: Range<usize> = PREFIX_LEN..PREFIX_LEN + SLOT_COUNT * SLOT_LEN;
const _: () = assert!(SLOTS.end + TAIL_LEN == HEADER_LEN);
const _: () = assert!(NONCE_LEN + RECORD_LEN + TAG_LEN == SLOT_LEN);

/// Відкритий префікс заголовка: вид перцю, параметри Argon2id і `hdr_salt`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct HeaderPrefix {
    pepper: PepperKind,
    half: Half,
    params: Argon2Params,
    salt: [u8; SALT_LEN],
}

/// Без солі: вона на диску й не секрет, але в логах однозначно вказувала б на сховище.
impl fmt::Debug for HeaderPrefix {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HeaderPrefix")
            .field("pepper", &self.pepper)
            .field("params", &self.params)
            .finish_non_exhaustive()
    }
}

impl HeaderPrefix {
    /// Префікс нового сховища з випадковою `hdr_salt`.
    ///
    /// # Errors
    /// [`CryptoError::Entropy`].
    pub fn generate(
        pepper: PepperKind,
        params: Argon2Params,
        rng: &mut dyn Entropy,
    ) -> Result<Self, CryptoError> {
        let mut salt = [0u8; SALT_LEN];
        rng.fill(&mut salt)?;
        // Котрий ключ перший — випадок: інакше з другого було б видно, що примус уже спрацював.
        let mut coin = [0u8; 1];
        if pepper != PepperKind::None {
            rng.fill(&mut coin)?;
        }
        let [coin] = coin;
        Ok(Self {
            pepper,
            half: if coin & 1 == 0 {
                Half::First
            } else {
                Half::Second
            },
            params,
            salt,
        })
    }

    /// Розбирає префікс. Канонічний: успішний `decode(x)` дає `encode() == x`.
    ///
    /// # Errors
    /// [`CryptoError::UnsupportedVersion`] — новіша версія формату; [`CryptoError::Malformed`] —
    /// затертий заголовок, невідомий вид перцю чи ненульовий резерв; [`CryptoError::ParamsOutOfBounds`] — параметри
    /// Argon2id поза межами формату.
    pub fn decode(bytes: &[u8; PREFIX_LEN]) -> Result<Self, CryptoError> {
        let mut r = Reader(bytes);
        let [version, pepper, half, reserved @ ..] = *r.take::<4>()?;
        match version {
            FORMAT_VERSION => {}
            // Такої версії не було й не буде: це затертий заголовок (`AUDIT.md` D43).
            0 => return Err(CryptoError::Malformed),
            _ => return Err(CryptoError::UnsupportedVersion),
        }
        let pepper = PepperKind::from_code(pepper).ok_or(CryptoError::Malformed)?;
        let half = Half::from_code(half).ok_or(CryptoError::Malformed)?;
        if pepper == PepperKind::None && half != Half::First {
            return Err(CryptoError::Malformed);
        }
        zeros(&reserved)?;
        let m_kib = r.u32()?;
        let t = r.u32()?;
        let p = r.u32()?;
        let salt = *r.take::<SALT_LEN>()?;
        zeros(r.take::<16>()?)?;
        r.end()?;
        Ok(Self {
            pepper,
            half,
            params: Argon2Params::new(m_kib, t, p)?,
            salt,
        })
    }

    /// Байти префікса.
    #[must_use]
    pub fn encode(&self) -> [u8; PREFIX_LEN] {
        let mut out = [0u8; PREFIX_LEN];
        let mut w = Writer(&mut out);
        w.put(&[FORMAT_VERSION, self.pepper.code(), self.half.code(), 0]);
        w.put(&self.params.m_kib().to_le_bytes());
        w.put(&self.params.t().to_le_bytes());
        w.put(&self.params.p().to_le_bytes());
        w.put(&self.salt);
        out
    }

    /// Вид апаратного перцю.
    #[must_use]
    pub const fn pepper(&self) -> PepperKind {
        self.pepper
    }

    /// Котрий із двох апаратних ключів діє; без перцю нічого не означає.
    #[must_use]
    pub const fn half(&self) -> Half {
        self.half
    }

    /// Параметри Argon2id — уже в межах формату.
    #[must_use]
    pub const fn params(&self) -> &Argon2Params {
        &self.params
    }

    /// Сіль Argon2id і HKDF.
    #[must_use]
    pub const fn salt(&self) -> &[u8; SALT_LEN] {
        &self.salt
    }
}

/// Префікс заголовка — перший крок перевірки будь-якого пароля, до Argon2id.
///
/// # Errors
/// Як [`HeaderPrefix::decode`].
pub fn read_prefix(header: &[u8; HEADER_LEN]) -> Result<HeaderPrefix, CryptoError> {
    HeaderPrefix::decode(header.first_chunk().ok_or(CryptoError::Malformed)?)
}

/// KEK заголовка `header` із хешу пароля P (Argon2id) і перцю H_hw. Сіль і вид перцю береться з
/// префікса самого заголовка — того, що піде в AAD слотів: KEK, виведений з іншого префікса, тут
/// не вийде. Перець є тоді й лише тоді, коли префікс каже, що він є: реалізація, що сприйняла б
/// збій заліза за «перцю немає», мовчки послабила б інваріант 2 (`AUDIT.md` S10).
///
/// # Errors
/// Як [`read_prefix`]; [`CryptoError::PepperMismatch`] — перець не відповідає виду з префікса.
/// Після помилки `kek` обнулено.
pub fn derive_kek(
    header: &[u8; HEADER_LEN],
    password_hash: &[u8; KEY_LEN],
    pepper: Option<&[u8; KEY_LEN]>,
    kek: &mut [u8; KEY_LEN],
) -> Result<(), CryptoError> {
    wiped_on_error(kek, |kek| {
        let prefix = read_prefix(header)?;
        let ikm: [&[u8]; 2] = match (prefix.pepper, pepper) {
            (PepperKind::None, None) => [password_hash, &[]],
            (PepperKind::None, Some(_)) | (_, None) => return Err(CryptoError::PepperMismatch),
            (_, Some(pepper)) => [password_hash, pepper],
        };
        hkdf_sha256(&prefix.salt, &ikm, &[label::KEK], kek)
    })
}

/// Що отримує залізо замість P: із P і почутого на шині чипа H_hw вийшов би KEK, а з похідного —
/// ні, лишається перебір паролів через Argon2id.
///
/// # Errors
/// [`CryptoError`]; після помилки `out` обнулено.
pub fn pepper_input(
    password_hash: &[u8; KEY_LEN],
    out: &mut [u8; KEY_LEN],
) -> Result<(), CryptoError> {
    wiped_on_error(out, |out| {
        hkdf_expand_sha256(password_hash, &[label::PEPPER], out)
    })
}

/// Переводить заголовок на інший апаратний ключ. Префікс — в AAD кожного слота, тож усі старі
/// слоти після цього мертві: викликають, лише коли їх уже замінено випадковими байтами.
///
/// # Errors
/// Як [`read_prefix`].
pub fn switch_half(header: &mut [u8; HEADER_LEN]) -> Result<(), CryptoError> {
    let mut prefix = read_prefix(header)?;
    prefix.half = prefix.half.other();
    let place = header.first_chunk_mut::<PREFIX_LEN>();
    *place.ok_or(CryptoError::Malformed)? = prefix.encode();
    Ok(())
}

/// Номер слота, 0..16. Слоти 0–7 — основний профіль і його примуси, 8–15 — ланцюжок прихованих.
/// `Debug` номера не показує: у лозі він видав би, що відкрито примус чи прихований профіль
/// (інваріанти 6 і 8).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SlotIndex(u8);

impl fmt::Debug for SlotIndex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SlotIndex(..)")
    }
}

impl SlotIndex {
    /// Слот `i`, якщо він є.
    #[must_use]
    pub const fn new(i: u8) -> Option<Self> {
        if i < SLOT_COUNT_U8 {
            Some(Self(i))
        } else {
            None
        }
    }

    /// Усі слоти за зростанням.
    pub fn all() -> impl Iterator<Item = Self> {
        (0..=u8::MAX).map_while(Self::new)
    }

    /// Номер.
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }

    /// Чи в регіоні основного профілю (0–7).
    #[must_use]
    pub const fn is_main_region(self) -> bool {
        self.0 < 8
    }

    /// Глибина прихованого профілю в цьому слоті: слот 8 — 1, слот 15 — 8.
    #[must_use]
    pub const fn hidden_depth(self) -> Option<u8> {
        if self.0 >= 8 {
            self.0.checked_sub(7)
        } else {
            None
        }
    }

    const fn bit(self) -> u16 {
        match 1u16.checked_shl(self.0 as u32) {
            Some(bit) => bit,
            None => 0,
        }
    }

    fn range(self) -> Range<usize> {
        let start = SLOTS
            .start
            .saturating_add(usize::from(self.0).saturating_mul(SLOT_LEN));
        start..start.saturating_add(SLOT_LEN)
    }
}

/// Множина слотів: біт i — слот i. `Debug` бітів не показує — з тієї ж причини, що й у
/// [`SlotIndex`].
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct SlotMask(u16);

impl fmt::Debug for SlotMask {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SlotMask(..)")
    }
}

impl SlotMask {
    /// Порожня.
    pub const EMPTY: Self = Self(0);

    /// З бітів.
    #[must_use]
    pub const fn from_bits(bits: u16) -> Self {
        Self(bits)
    }

    /// Біти.
    #[must_use]
    pub const fn bits(self) -> u16 {
        self.0
    }

    /// Чи є слот.
    #[must_use]
    pub const fn contains(self, i: SlotIndex) -> bool {
        self.0 & i.bit() != 0
    }

    /// З доданим слотом.
    #[must_use]
    pub const fn with(self, i: SlotIndex) -> Self {
        Self(self.0 | i.bit())
    }

    /// Чи порожня.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Чи є спільний слот.
    #[must_use]
    pub const fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }
}

/// Результат перевірки пароля: перший слот, що відкрився, і всі такі слоти — щоб новий пароль не
/// збігся з паролем зайнятого слота.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotMatch {
    /// Найменший слот, що відкрився; його запис — у `record_out`.
    pub first: SlotIndex,
    /// Усі слоти, що відкрились: лише для перевірки нового пароля в ядрі. Слоти поза
    /// `known_slots` відкритого профілю з ядра не виходять — ні в UI, ні через міст.
    pub all: SlotMask,
}

/// Новий заголовок: префікс і випадкові байти в усіх слотах і хвості.
///
/// # Errors
/// [`CryptoError::Entropy`]. Після помилки `out` обнулено.
pub fn new_header(
    prefix: &HeaderPrefix,
    rng: &mut dyn Entropy,
    out: &mut [u8; HEADER_LEN],
) -> Result<(), CryptoError> {
    wiped_on_error(out, |out| {
        let (head, rest) = out
            .split_first_chunk_mut::<PREFIX_LEN>()
            .ok_or(CryptoError::Malformed)?;
        *head = prefix.encode();
        rng.fill(rest)
    })
}

/// Запечатує запис у слот `i` під KEK. Префікс береться із самого заголовка й перевіряється:
/// AAD — рівно ті байти, що на диску. Відкритий запис у заголовок не потрапляє навіть на мить:
/// шифрування — в окремому буфері, що стирається.
///
/// # Errors
/// Як [`read_prefix`]; [`CryptoError::Malformed`] — запис не канонічний (див. [`parse_record`]);
/// [`CryptoError::Entropy`]. Після помилки заголовок не змінено.
pub fn seal_slot(
    header: &mut [u8; HEADER_LEN],
    i: SlotIndex,
    kek: &[u8; KEY_LEN],
    record: &[u8; RECORD_LEN],
    rng: &mut dyn Entropy,
) -> Result<(), CryptoError> {
    read_prefix(header)?;
    parse_record(record)?;
    let aad = slot_aad(header, i)?;
    let mut nonce = [0u8; NONCE_LEN];
    rng.fill(&mut nonce)?;
    // Нулі, потім копія: `Zeroizing::new(*record)` міг би лишити тимчасову копію запису на стеку.
    let mut sealed = Zeroizing::new([0u8; RECORD_LEN]);
    sealed.copy_from_slice(record);
    let tag = with_xchacha(
        |key| slot_key(kek, i, key),
        |cipher| {
            cipher
                .encrypt_inout_detached(&XNonce::from(nonce), &aad, sealed.as_mut_slice().into())
                .map_err(|_| CryptoError::TooLarge)
        },
    )?;
    let mut w = Writer(header.get_mut(i.range()).ok_or(CryptoError::Malformed)?);
    let tag: [u8; TAG_LEN] = tag.into();
    w.put(&nonce);
    w.put(&sealed);
    w.put(&tag);
    Ok(())
}

/// Заповнює слот `i` випадковими байтами — так виглядає вільний слот.
///
/// # Errors
/// [`CryptoError::Entropy`]. Після помилки слот не змінено — ні частково, ні повністю: старий
/// запис ще відкривається, тож такий заголовок не записують на диск.
pub fn randomize_slot(
    header: &mut [u8; HEADER_LEN],
    i: SlotIndex,
    rng: &mut dyn Entropy,
) -> Result<(), CryptoError> {
    let mut fresh = [0u8; SLOT_LEN];
    rng.fill(&mut fresh)?;
    header
        .get_mut(i.range())
        .ok_or(CryptoError::Malformed)?
        .copy_from_slice(&fresh);
    Ok(())
}

/// Пробує KEK на всіх 16 слотах — завжди на всіх, без раннього виходу. Запис першого слота, що
/// відкрився, — у `record_out`.
///
/// # Errors
/// Як [`read_prefix`]; [`CryptoError::NoMatchingSlot`] — жоден слот не відкрився. Після помилки
/// `record_out` обнулено.
pub fn open_slots(
    header: &[u8; HEADER_LEN],
    kek: &[u8; KEY_LEN],
    record_out: &mut [u8; RECORD_LEN],
) -> Result<SlotMatch, CryptoError> {
    wiped_on_error(record_out, |record_out| {
        read_prefix(header)?;
        let mut first = None;
        let mut all = SlotMask::EMPTY;
        let mut failure = None;
        // До першого збігу спроби йдуть прямо в `record_out` (арена викликача): після невдалої там
        // лише шифротекст, а на помилці його стирає `wiped_on_error`. Стек не заблокований і може
        // піти в swap, тож копія запису лягає сюди лише тоді, коли один KEK відкрив два слоти. І
        // ніколи не за значенням: `Zeroizing` стирає лише місце, де його знищено (`AUDIT.md` S18).
        let mut scratch = Zeroizing::new([0u8; RECORD_LEN]);
        for i in SlotIndex::all() {
            let target = if first.is_none() {
                &mut *record_out
            } else {
                &mut *scratch
            };
            match open_slot(header, i, kek, target) {
                Ok(()) => {
                    all = all.with(i);
                    first = first.or(Some(i));
                }
                Err(CryptoError::Unauthentic) => {}
                Err(other) => failure = failure.or(Some(other)),
            }
        }
        if let Some(failure) = failure {
            return Err(failure);
        }
        let first = first.ok_or(CryptoError::NoMatchingSlot)?;
        Ok(SlotMatch { first, all })
    })
}

#[cfg(test)]
std::thread_local! {
    /// Скільки слотів спробувано в цьому потоці: `open_slots` іде в потоці викликача.
    static SLOT_ATTEMPTS: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

/// Відкриває слот `i` у `record`. Тег перевіряється до розшифрування: після невдачі в `record` —
/// шифротекст.
fn open_slot(
    header: &[u8; HEADER_LEN],
    i: SlotIndex,
    kek: &[u8; KEY_LEN],
    record: &mut [u8; RECORD_LEN],
) -> Result<(), CryptoError> {
    #[cfg(test)]
    SLOT_ATTEMPTS.with(|n| n.set(n.get().saturating_add(1)));
    let aad = slot_aad(header, i)?;
    let mut r = Reader(header.get(i.range()).ok_or(CryptoError::Malformed)?);
    let nonce = XNonce::from(*r.take::<NONCE_LEN>()?);
    record.copy_from_slice(r.take::<RECORD_LEN>()?);
    let tag = Tag::from(*r.take::<TAG_LEN>()?);
    with_xchacha(
        |key| slot_key(kek, i, key),
        |cipher| {
            cipher
                .decrypt_inout_detached(&nonce, &aad, record.as_mut_slice().into(), &tag)
                .map_err(|_| CryptoError::Unauthentic)
        },
    )
}

/// AAD слота: 64 Б префікса як на диску й номер слота.
fn slot_aad(header: &[u8; HEADER_LEN], i: SlotIndex) -> Result<[u8; PREFIX_LEN + 1], CryptoError> {
    let mut aad = [0u8; PREFIX_LEN + 1];
    let mut w = Writer(&mut aad);
    w.put(
        header
            .first_chunk::<PREFIX_LEN>()
            .ok_or(CryptoError::Malformed)?,
    );
    w.put(&[i.0]);
    Ok(aad)
}

/// K_slot_i = HKDF-Expand(KEK, `kg/slot/v1` ‖ i).
fn slot_key(kek: &[u8; KEY_LEN], i: SlotIndex, out: &mut [u8; KEY_LEN]) -> Result<(), CryptoError> {
    hkdf_expand_sha256(kek, &[label::SLOT, &[i.0]], out)
}

const RECORD_VERSION: u8 = 1;
const KIND_PROFILE: u8 = 1;
const KIND_DURESS: u8 = 2;

/// Запис слота. Без `Debug` і `Clone`: позичає ключі з буфера викликача.
pub enum SlotRecord<'a> {
    /// Основний чи прихований профіль.
    Profile(ProfileRecord<'a>),
    /// Пароль-примус.
    Duress(DuressRecord<'a>),
}

/// Профіль: його MK, насіння контейнера і які слоти він знає.
pub struct ProfileRecord<'a> {
    /// Слоти, які профіль знає: свій і своїх примусів (основний) чи предків (прихований).
    pub known_slots: SlotMask,
    /// Майстер-ключ профілю.
    pub mk: &'a [u8; KEY_LEN],
    /// Насіння контейнера (`ARCHITECTURE.md` §5): одне на встановлення, однакове в усіх
    /// профілях — з нього карта смуг. До PR 6a поле звалось `name_seed`; байти ті самі.
    pub cont_seed: &'a [u8; KEY_LEN],
}

/// Примус: що зробити й, можливо, резервний профіль. MK основного профілю тут немає ніколи
/// (`AUDIT.md` S6).
pub struct DuressRecord<'a> {
    /// Маска дій; значення бітів заморожує `kg-vault`.
    pub actions: u32,
    /// Резервний профіль, якщо він є.
    pub reserve: Option<ReserveProfile<'a>>,
}

/// Резервний профіль у записі примусу.
pub struct ReserveProfile<'a> {
    /// Майстер-ключ резервного профілю.
    pub mk: &'a [u8; KEY_LEN],
    /// Насіння контейнера — те саме, що в усіх профілях встановлення.
    pub cont_seed: &'a [u8; KEY_LEN],
}

/// Розбирає запис слота. Канонічний: усе невикористане — нулі.
///
/// # Errors
/// [`CryptoError::UnsupportedVersion`] — інша версія запису; [`CryptoError::Malformed`] — невідомий
/// вид, ненульовий резерв, прапорець резервного профілю не 0 і не 1, ключі без резервного профілю.
pub fn parse_record(record: &[u8; RECORD_LEN]) -> Result<SlotRecord<'_>, CryptoError> {
    let mut r = Reader(record);
    let [kind, version, a, b] = *r.take::<4>()?;
    if version != RECORD_VERSION {
        return Err(CryptoError::UnsupportedVersion);
    }
    let word = r.u32()?;
    let mk = r.take::<KEY_LEN>()?;
    let cont_seed = r.take::<KEY_LEN>()?;
    zeros(r.take::<64>()?)?;
    r.end()?;
    match kind {
        KIND_PROFILE => {
            if word != 0 {
                return Err(CryptoError::Malformed);
            }
            Ok(SlotRecord::Profile(ProfileRecord {
                known_slots: SlotMask(u16::from_le_bytes([a, b])),
                mk,
                cont_seed,
            }))
        }
        KIND_DURESS => {
            let reserve = match (a, b) {
                (0, 0) => {
                    zeros(mk)?;
                    zeros(cont_seed)?;
                    None
                }
                (1, 0) => Some(ReserveProfile { mk, cont_seed }),
                _ => return Err(CryptoError::Malformed),
            };
            Ok(SlotRecord::Duress(DuressRecord {
                actions: word,
                reserve,
            }))
        }
        _ => Err(CryptoError::Malformed),
    }
}

/// Записує запис профілю в `out`.
pub fn write_profile_record(
    known_slots: SlotMask,
    mk: &[u8; KEY_LEN],
    cont_seed: &[u8; KEY_LEN],
    out: &mut [u8; RECORD_LEN],
) {
    out.zeroize();
    let [a, b] = known_slots.0.to_le_bytes();
    let mut w = Writer(out);
    w.put(&[KIND_PROFILE, RECORD_VERSION, a, b]);
    w.put(&[0; 4]);
    w.put(mk);
    w.put(cont_seed);
}

/// Записує запис примусу в `out`.
pub fn write_duress_record(
    actions: u32,
    reserve: Option<ReserveProfile<'_>>,
    out: &mut [u8; RECORD_LEN],
) {
    out.zeroize();
    let mut w = Writer(out);
    w.put(&[KIND_DURESS, RECORD_VERSION, u8::from(reserve.is_some()), 0]);
    w.put(&actions.to_le_bytes());
    if let Some(reserve) = reserve {
        w.put(reserve.mk);
        w.put(reserve.cont_seed);
    }
}

/// Читач полів фіксованої довжини: без індексації, переповнень і паніки (`AUDIT.md` D21).
pub(crate) struct Reader<'a>(pub(crate) &'a [u8]);

impl<'a> Reader<'a> {
    pub(crate) fn take<const N: usize>(&mut self) -> Result<&'a [u8; N], CryptoError> {
        let (head, rest) = self
            .0
            .split_first_chunk::<N>()
            .ok_or(CryptoError::Malformed)?;
        self.0 = rest;
        Ok(head)
    }

    pub(crate) fn u32(&mut self) -> Result<u32, CryptoError> {
        self.take::<4>().map(|bytes| u32::from_le_bytes(*bytes))
    }

    pub(crate) fn end(&self) -> Result<(), CryptoError> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(CryptoError::Malformed)
        }
    }
}

/// Письменник полів фіксованої довжини. Записує, поки є місце; довжини тут задані константами,
/// тож нестачі місця не буває, а тести звіряють байти з векторами.
pub(crate) struct Writer<'a>(pub(crate) &'a mut [u8]);

impl Writer<'_> {
    pub(crate) fn put<const N: usize>(&mut self, bytes: &[u8; N]) {
        let buffer = core::mem::take(&mut self.0);
        if let Some((head, rest)) = buffer.split_first_chunk_mut::<N>() {
            *head = *bytes;
            self.0 = rest;
        }
    }
}

/// Нулі побайтово: дані відкриті або вже автентифіковані, сталий час не потрібен.
pub(crate) fn zeros(bytes: &[u8]) -> Result<(), CryptoError> {
    if bytes.iter().all(|b| *b == 0) {
        Ok(())
    } else {
        Err(CryptoError::Malformed)
    }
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
    use crate::testutil::{BrokenEntropy, FixedEntropy, hex};

    // Вектори пораховано незалежно: `argon2` CLI 20190702 (P), Python `hmac` (HKDF), libsodium
    // `crypto_aead_xchacha20poly1305_ietf_encrypt` через ctypes (слоти). Пароль
    // `kg-test-password`, сіль — ASCII `kilogram-header-v1-test-salt-32b`, m = 19456, t = 2, p = 1.
    const SALT: &[u8; 32] = b"kilogram-header-v1-test-salt-32b";
    const PREFIX: &str = "01000000004c000002000000010000006b696c6f6772616d2d6865616465722d76312d746573742d73616c742d33326200000000000000000000000000000000";
    const P: &str = "fbb45be9c296ad759f9c35b832b7ec617a250b21612d9aeaa25fd92d82b0bdaa";
    const KEK: &str = "a2b72f5b3f9480bbee78d6401a57bf05843a6381cd03d461759ad36045ab3cb8";

    fn arr<const N: usize>(s: &str) -> [u8; N] {
        hex(s).try_into().unwrap()
    }

    fn seq<const N: usize>(from: u8) -> [u8; N] {
        core::array::from_fn(|i| from.wrapping_add(i as u8))
    }

    fn prefix(pepper: PepperKind) -> HeaderPrefix {
        HeaderPrefix {
            pepper,
            half: Half::First,
            params: Argon2Params::new(19_456, 2, 1).unwrap(),
            salt: *SALT,
        }
    }

    fn profile(known: u16, mk: &[u8; 32], seed: &[u8; 32]) -> [u8; RECORD_LEN] {
        let mut record = [0u8; RECORD_LEN];
        write_profile_record(SlotMask::from_bits(known), mk, seed, &mut record);
        record
    }

    fn slot(i: u8) -> SlotIndex {
        SlotIndex::new(i).unwrap()
    }

    fn header_with(rng: &mut FixedEntropy) -> Box<[u8; HEADER_LEN]> {
        let mut header = Box::new([0u8; HEADER_LEN]);
        new_header(&prefix(PepperKind::None), rng, &mut header).unwrap();
        header
    }

    #[test]
    fn prefix_matches_the_vector_and_is_canonical() {
        let encoded = prefix(PepperKind::None).encode();
        assert_eq!(encoded.as_slice(), hex(PREFIX));
        let decoded = HeaderPrefix::decode(&encoded).unwrap();
        assert_eq!(decoded, prefix(PepperKind::None));
        assert_eq!(decoded.encode(), encoded);
        for kind in [
            PepperKind::Tpm2,
            PepperKind::AndroidKeystore,
            PepperKind::WindowsPcp,
        ] {
            let encoded = prefix(kind).encode();
            assert_eq!(encoded[1], kind.code());
            let decoded = HeaderPrefix::decode(&encoded).unwrap();
            assert_eq!((decoded.pepper(), decoded.half()), (kind, Half::First));
            let mut second = encoded;
            second[2] = 1;
            let decoded = HeaderPrefix::decode(&second).unwrap();
            assert_eq!((decoded.half(), decoded.encode()), (Half::Second, second));
            second[2] = 2;
            assert_eq!(HeaderPrefix::decode(&second), Err(CryptoError::Malformed));
        }
    }

    #[test]
    fn the_first_key_is_chosen_by_chance() {
        let params = Argon2Params::new(19_456, 2, 1).unwrap();
        let half = |kind, coin| {
            let mut bytes = [7; SALT_LEN + 1];
            bytes[SALT_LEN] = coin;
            let prefix = HeaderPrefix::generate(kind, params, &mut FixedEntropy::new(&bytes));
            prefix.unwrap().half()
        };
        assert_eq!(half(PepperKind::Tpm2, 2), Half::First);
        assert_eq!(half(PepperKind::Tpm2, 5), Half::Second);
        assert_eq!(half(PepperKind::None, 5), Half::First);
    }

    #[test]
    fn a_header_moves_to_the_other_key_and_its_slots_die() {
        let kek: [u8; 32] = arr(KEK);
        let mut header = bare_header(PepperKind::Tpm2);
        let record = profile(0x0001, &seq(0x40), &seq(0x60));
        let mut rng = FixedEntropy::new(&seq::<24>(0));
        seal_slot(&mut header, slot(0), &kek, &record, &mut rng).unwrap();
        let mut found = [0; RECORD_LEN];
        open_slots(&header, &kek, &mut found).unwrap();
        switch_half(&mut header).unwrap();
        let prefix = read_prefix(&header).unwrap();
        assert_eq!((prefix.half(), prefix.salt()), (Half::Second, SALT));
        assert!(open_slots(&header, &kek, &mut found).is_err());
        switch_half(&mut header).unwrap();
        open_slots(&header, &kek, &mut found).unwrap();
        // Без перцю другого ключа немає, і такий префікс — уже не заголовок.
        let mut none = bare_header(PepperKind::None);
        switch_half(&mut none).unwrap();
        assert_eq!(read_prefix(&none).err(), Some(CryptoError::Malformed));
    }

    #[test]
    fn the_chip_never_sees_the_password_hash() {
        let p: [u8; 32] = arr(P);
        let mut out = [0; 32];
        pepper_input(&p, &mut out).unwrap();
        assert_ne!(out, p);
        assert_eq!(
            out.as_slice(),
            hex("93d5e825438af7f508b326e77a81de8e5550049c941d1e705b03c12941a6625e")
        );
    }

    #[test]
    fn prefix_refuses_anything_else() {
        let good = prefix(PepperKind::None).encode();
        let with = |at: usize, value: u8| {
            let mut bytes = good;
            bytes[at] = value;
            HeaderPrefix::decode(&bytes)
        };
        for version in [2, 255] {
            assert_eq!(with(0, version), Err(CryptoError::UnsupportedVersion));
        }
        assert_eq!(with(0, 0), Err(CryptoError::Malformed), "wiped");
        for code in 4..=255 {
            assert_eq!(with(1, code), Err(CryptoError::Malformed), "pepper {code}");
        }
        for at in [2, 3].into_iter().chain(48..64) {
            assert_eq!(with(at, 1), Err(CryptoError::Malformed), "byte {at}");
        }
        // Межі Argon2id — до будь-якого Argon2id: m понад 1 GiB, t = 0, p = 9.
        assert_eq!(with(6, 0x20), Err(CryptoError::ParamsOutOfBounds));
        assert_eq!(with(8, 0), Err(CryptoError::ParamsOutOfBounds));
        assert_eq!(with(12, 9), Err(CryptoError::ParamsOutOfBounds));
        // Сіль — будь-яка.
        assert!(with(16, 0xff).is_ok());
    }

    #[test]
    fn debug_hides_the_salt() {
        let shown = format!("{:?}", prefix(PepperKind::Tpm2));
        assert!(shown.contains("Tpm2"), "{shown}");
        assert!(!shown.contains("107"), "salt byte 'k' leaked: {shown}");
    }

    fn bare_header(pepper: PepperKind) -> Box<[u8; HEADER_LEN]> {
        let mut header = Box::new([0u8; HEADER_LEN]);
        new_header(
            &prefix(pepper),
            &mut FixedEntropy::new(&[0x5a]),
            &mut header,
        )
        .unwrap();
        header
    }

    #[test]
    fn kek_matches_the_vectors_and_checks_the_pepper() {
        let p: [u8; 32] = arr(P);
        let mut kek = [0u8; 32];
        derive_kek(&bare_header(PepperKind::None), &p, None, &mut kek).unwrap();
        assert_eq!(kek.as_slice(), hex(KEK));
        let pepper = seq::<32>(0xa0);
        derive_kek(&bare_header(PepperKind::Tpm2), &p, Some(&pepper), &mut kek).unwrap();
        assert_eq!(
            kek.as_slice(),
            hex("45a64e92b2e93aa11a484e63e68fc40e8ca7e5ef5988d256fd40c22aff16e5c1")
        );
        // Перець без виду в префіксі й вид без перцю — помилка, а KEK — нулі (`AUDIT.md` S10).
        for (kind, pepper) in [(PepperKind::None, Some(&pepper)), (PepperKind::Tpm2, None)] {
            kek.fill(0xaa);
            assert_eq!(
                derive_kek(&bare_header(kind), &p, pepper, &mut kek),
                Err(CryptoError::PepperMismatch)
            );
            assert_eq!(kek, [0; 32]);
        }
        // Префікс береться із самого заголовка: зіпсований — помилка, а KEK — нулі.
        let mut broken = bare_header(PepperKind::None);
        broken[0] = 9;
        kek.fill(0xaa);
        assert_eq!(
            derive_kek(&broken, &p, None, &mut kek),
            Err(CryptoError::UnsupportedVersion)
        );
        assert_eq!(kek, [0; 32]);
    }

    #[test]
    fn slot_keys_match_the_vectors_and_differ() {
        let kek: [u8; 32] = arr(KEK);
        let keys: Vec<[u8; 32]> = SlotIndex::all()
            .map(|i| {
                let mut key = [0u8; 32];
                slot_key(&kek, i, &mut key).unwrap();
                key
            })
            .collect();
        assert_eq!(keys.len(), SLOT_COUNT);
        assert_eq!(
            keys[0].as_slice(),
            hex("b0b42b7de476cb32b316e42e13cf790b33eff4b589abd4915fb1979626e5f1b2")
        );
        assert_eq!(
            keys[15].as_slice(),
            hex("9f887828aa65cdf4f3d7a92e0e9e1435849c483f44fc485992cb6332a39dcec0")
        );
        for (i, a) in keys.iter().enumerate() {
            assert!(keys[i + 1..].iter().all(|b| a != b));
        }
    }

    #[test]
    fn sealed_slot_matches_the_vector() {
        let kek: [u8; 32] = arr(KEK);
        let mut header = header_with(&mut FixedEntropy::new(&[0x5a]));
        let record = profile(0x0001, &seq(0x40), &seq(0x60));
        seal_slot(
            &mut header,
            slot(0),
            &kek,
            &record,
            &mut FixedEntropy::new(&seq::<24>(0)),
        )
        .unwrap();
        assert_eq!(
            header[64..64 + SLOT_LEN],
            hex(concat!(
                "000102030405060708090a0b0c0d0e0f1011121314151617e79e0a3156962bdc42f7328242bee051b7",
                "52daba5417deb6beb9cb9ae19e39bbf5894c1697d4192631f8fc32880a05ff6cfea687b6210af5bdf6",
                "a669a869a67f96e79a29aaae441b57fd8c25a54db32c55be154c102f1ba2031ceceb8fa9765b2dec12",
                "126060cd45b2507f592bd8dedafdcf481ec9aecb2c6dc74d4bf9e27059cea88a15bfac018d1e5fd68b",
                "8cbafeba2e6d757edbe912bf"
            ))
        );
        // Той самий запис під префіксом із перцем TPM і KEK із перцем: вид перцю — в AAD.
        let p: [u8; 32] = arr(P);
        let mut kek_hw = [0u8; 32];
        derive_kek(
            &bare_header(PepperKind::Tpm2),
            &p,
            Some(&seq(0xa0)),
            &mut kek_hw,
        )
        .unwrap();
        let mut header = Box::new([0u8; HEADER_LEN]);
        new_header(
            &prefix(PepperKind::Tpm2),
            &mut FixedEntropy::new(&[0x5a]),
            &mut header,
        )
        .unwrap();
        seal_slot(
            &mut header,
            slot(0),
            &kek_hw,
            &record,
            &mut FixedEntropy::new(&seq::<24>(0)),
        )
        .unwrap();
        assert_eq!(
            Sha256::digest(&header[64..64 + SLOT_LEN]).as_slice(),
            hex("2cc77bb49178a511970a029f44ab54163d4abe9b8800c7ab5bad2ef2d13f891e")
        );
    }

    #[test]
    fn whole_header_matches_the_vector() {
        // Ентропія 00, 01, … ff по колу: хвіст і слоти — одним викликом, далі nonce слотів 0 і 3.
        let kek: [u8; 32] = arr(KEK);
        let mut rng = FixedEntropy::new(&seq::<256>(0));
        let mut header = header_with(&mut rng);
        let mut duress = [0u8; RECORD_LEN];
        let reserve = ReserveProfile {
            mk: &seq(0xc0),
            cont_seed: &seq(0xe0),
        };
        write_duress_record(5, Some(reserve), &mut duress);
        seal_slot(
            &mut header,
            slot(0),
            &kek,
            &profile(1, &seq(0x40), &seq(0x60)),
            &mut rng,
        )
        .unwrap();
        seal_slot(&mut header, slot(3), &kek, &duress, &mut rng).unwrap();
        assert_eq!(
            Sha256::digest(header.as_slice()).as_slice(),
            hex("f07c7f5f6b26ab80db0d28b9a980662b29243873ca507c8ad17aee689e89cee2")
        );
    }

    #[test]
    fn duress_records_match_the_vectors() {
        let mut record = [0u8; RECORD_LEN];
        let reserve = ReserveProfile {
            mk: &seq(0xc0),
            cont_seed: &seq(0xe0),
        };
        write_duress_record(5, Some(reserve), &mut record);
        assert_eq!(
            record.as_slice(),
            hex(concat!(
                "0201010005000000c0c1c2c3c4c5c6c7c8c9cacbcccdcecfd0d1d2d3d4d5d6d7d8d9dadbdcdddedf",
                "e0e1e2e3e4e5e6e7e8e9eaebecedeeeff0f1f2f3f4f5f6f7f8f9fafbfcfdfeff",
                "0000000000000000000000000000000000000000000000000000000000000000",
                "0000000000000000000000000000000000000000000000000000000000000000"
            ))
        );
        record.fill(0xaa);
        write_duress_record(3, None, &mut record);
        let mut expected = [0u8; RECORD_LEN];
        expected[..8].copy_from_slice(&hex("0201000003000000"));
        assert_eq!(record, expected);
    }

    #[test]
    fn records_round_trip() {
        let (mk, seed) = (seq::<32>(0x40), seq::<32>(0x60));
        let record = profile(0x8101, &mk, &seed);
        let Ok(SlotRecord::Profile(parsed)) = parse_record(&record) else {
            panic!("profile")
        };
        assert_eq!(parsed.known_slots, SlotMask::from_bits(0x8101));
        assert_eq!((parsed.mk, parsed.cont_seed), (&mk, &seed));

        let mut record = [0u8; RECORD_LEN];
        write_duress_record(
            u32::MAX,
            Some(ReserveProfile {
                mk: &mk,
                cont_seed: &seed,
            }),
            &mut record,
        );
        let Ok(SlotRecord::Duress(parsed)) = parse_record(&record) else {
            panic!("duress")
        };
        assert_eq!(parsed.actions, u32::MAX);
        let reserve = parsed.reserve.unwrap();
        assert_eq!((reserve.mk, reserve.cont_seed), (&mk, &seed));

        write_duress_record(7, None, &mut record);
        let Ok(SlotRecord::Duress(parsed)) = parse_record(&record) else {
            panic!("duress")
        };
        assert!(parsed.reserve.is_none() && parsed.actions == 7);
    }

    #[test]
    fn records_refuse_anything_else() {
        let good = profile(1, &seq(0x40), &seq(0x60));
        let with = |at: usize, value: u8| {
            let mut record = good;
            record[at] = value;
            parse_record(&record).err()
        };
        for kind in [0].into_iter().chain(3..=255) {
            assert_eq!(with(0, kind), Some(CryptoError::Malformed), "kind {kind}");
        }
        for version in [0, 2, 255] {
            assert_eq!(with(1, version), Some(CryptoError::UnsupportedVersion));
        }
        for at in (4..8).chain(72..136) {
            assert_eq!(with(at, 1), Some(CryptoError::Malformed), "byte {at}");
        }
        let mut duress = [0u8; RECORD_LEN];
        write_duress_record(1, None, &mut duress);
        let with = |at: usize, value: u8| {
            let mut record = duress;
            record[at] = value;
            parse_record(&record).err()
        };
        assert_eq!(with(2, 2), Some(CryptoError::Malformed), "reserve flag");
        assert_eq!(with(3, 1), Some(CryptoError::Malformed));
        // Ключі без резервного профілю.
        assert_eq!(with(8, 1), Some(CryptoError::Malformed));
        assert_eq!(with(71, 1), Some(CryptoError::Malformed));
        assert_eq!(with(100, 1), Some(CryptoError::Malformed));
    }

    #[test]
    fn every_slot_seals_and_opens() {
        let kek: [u8; 32] = arr(KEK);
        let mut rng = FixedEntropy::new(&seq::<251>(3));
        let mut header = header_with(&mut rng);
        let mut out = [0u8; RECORD_LEN];
        for i in SlotIndex::all() {
            let record = profile(1 << i.get(), &seq(i.get()), &seq(i.get() + 100));
            let other = [9u8; 32];
            seal_slot(&mut header, i, &other, &record, &mut rng).unwrap();
            let found = open_slots(&header, &other, &mut out).unwrap();
            assert_eq!(
                found,
                SlotMatch {
                    first: i,
                    all: SlotMask::EMPTY.with(i)
                }
            );
            assert_eq!(out, record);
            randomize_slot(&mut header, i, &mut rng).unwrap();
        }
        assert_eq!(
            open_slots(&header, &kek, &mut out),
            Err(CryptoError::NoMatchingSlot)
        );
    }

    #[test]
    fn any_change_or_move_is_caught() {
        let kek: [u8; 32] = arr(KEK);
        let mut rng = FixedEntropy::new(&seq::<256>(0));
        let mut header = header_with(&mut rng);
        seal_slot(
            &mut header,
            slot(5),
            &kek,
            &profile(1 << 5, &seq(1), &seq(2)),
            &mut rng,
        )
        .unwrap();
        let slot5 = slot(5).range();
        let mut out = [0u8; RECORD_LEN];
        for at in (0..PREFIX_LEN).chain(slot5.clone()) {
            let mut bad = header.clone();
            bad[at] ^= 1;
            out.fill(0xaa);
            assert!(open_slots(&bad, &kek, &mut out).is_err(), "byte {at}");
            assert_eq!(out, [0; RECORD_LEN], "record_out is wiped, byte {at}");
        }
        // Шифротекст слота 5 у слоті 6: номер слота — в AAD і в ключі.
        let mut moved = header.clone();
        moved.copy_within(slot5.clone(), slot(6).range().start);
        randomize_slot(&mut moved, slot(5), &mut rng).unwrap();
        assert_eq!(
            open_slots(&moved, &kek, &mut out),
            Err(CryptoError::NoMatchingSlot)
        );
        // Хвіст поза слотами не автентифікований і нічого не значить.
        let mut tail = header.clone();
        tail[HEADER_LEN - 1] ^= 1;
        assert!(open_slots(&tail, &kek, &mut out).is_ok());
    }

    #[test]
    fn one_kek_in_two_slots_reports_both() {
        let kek: [u8; 32] = arr(KEK);
        let mut rng = FixedEntropy::new(&seq::<256>(0));
        let mut header = header_with(&mut rng);
        let first = profile(1 << 9, &seq(1), &seq(2));
        seal_slot(
            &mut header,
            slot(12),
            &kek,
            &profile(1, &seq(3), &seq(4)),
            &mut rng,
        )
        .unwrap();
        seal_slot(&mut header, slot(9), &kek, &first, &mut rng).unwrap();
        let mut out = [0u8; RECORD_LEN];
        let found = open_slots(&header, &kek, &mut out).unwrap();
        assert_eq!(found.first, slot(9));
        assert_eq!(found.all, SlotMask::EMPTY.with(slot(9)).with(slot(12)));
        assert_eq!(out, first);
    }

    #[test]
    fn always_sixteen_attempts() {
        let kek: [u8; 32] = arr(KEK);
        let mut rng = FixedEntropy::new(&seq::<256>(0));
        let mut out = [0u8; RECORD_LEN];
        for sealed_at in [Some(0), Some(15), None] {
            let mut header = header_with(&mut rng);
            if let Some(i) = sealed_at {
                seal_slot(
                    &mut header,
                    slot(i),
                    &kek,
                    &profile(1, &seq(1), &seq(2)),
                    &mut rng,
                )
                .unwrap();
            }
            SLOT_ATTEMPTS.with(|n| n.set(0));
            let _ = open_slots(&header, &kek, &mut out);
            assert_eq!(
                SLOT_ATTEMPTS.with(core::cell::Cell::get),
                SLOT_COUNT,
                "{sealed_at:?}"
            );
        }
    }

    #[test]
    fn sealing_refuses_bad_input_and_keeps_the_header() {
        let kek: [u8; 32] = arr(KEK);
        let mut header = header_with(&mut FixedEntropy::new(&seq::<256>(0)));
        let before = header.clone();
        let mut bad_record = profile(1, &seq(1), &seq(2));
        bad_record[100] = 1;
        assert_eq!(
            seal_slot(
                &mut header,
                slot(0),
                &kek,
                &bad_record,
                &mut FixedEntropy::new(&[1])
            ),
            Err(CryptoError::Malformed)
        );
        let good = profile(1, &seq(1), &seq(2));
        assert_eq!(
            seal_slot(&mut header, slot(0), &kek, &good, &mut BrokenEntropy),
            Err(CryptoError::Entropy)
        );
        assert_eq!(header, before);
        let mut bad_prefix = header.clone();
        bad_prefix[0] = 9;
        assert_eq!(
            seal_slot(
                &mut bad_prefix,
                slot(0),
                &kek,
                &good,
                &mut FixedEntropy::new(&[1])
            ),
            Err(CryptoError::UnsupportedVersion)
        );
        let mut out = Box::new([0xaau8; HEADER_LEN]);
        assert_eq!(
            new_header(&prefix(PepperKind::None), &mut BrokenEntropy, &mut out),
            Err(CryptoError::Entropy)
        );
        assert!(out.iter().all(|b| *b == 0));
    }

    /// Ентропія, що встигла записати байти й тоді відмовила.
    struct FailsMidway;

    impl Entropy for FailsMidway {
        fn fill(&mut self, out: &mut [u8]) -> Result<(), CryptoError> {
            out.fill(0x77);
            Err(CryptoError::Entropy)
        }
    }

    #[test]
    fn failed_randomize_leaves_the_slot_whole() {
        let kek: [u8; 32] = arr(KEK);
        let mut rng = FixedEntropy::new(&seq::<256>(0));
        let mut header = header_with(&mut rng);
        seal_slot(
            &mut header,
            slot(4),
            &kek,
            &profile(1 << 4, &seq(1), &seq(2)),
            &mut rng,
        )
        .unwrap();
        let before = header.clone();
        assert_eq!(
            randomize_slot(&mut header, slot(4), &mut FailsMidway),
            Err(CryptoError::Entropy)
        );
        assert_eq!(header, before);
    }

    #[test]
    fn debug_hides_slot_numbers() {
        let found = SlotMatch {
            first: slot(9),
            all: SlotMask::EMPTY.with(slot(9)),
        };
        let shown = format!("{found:?}");
        assert!(!shown.contains('9') && !shown.contains("512"), "{shown}");
    }

    #[test]
    fn slot_regions_and_masks() {
        assert_eq!(SlotIndex::new(16), None);
        assert_eq!(SlotIndex::all().count(), 16);
        assert!(slot(7).is_main_region() && !slot(8).is_main_region());
        assert_eq!(slot(7).hidden_depth(), None);
        assert_eq!(slot(8).hidden_depth(), Some(1));
        assert_eq!(slot(15).hidden_depth(), Some(8));
        assert_eq!(slot(15).range(), 2704..2880);
        let mask = SlotMask::EMPTY.with(slot(0)).with(slot(15));
        assert_eq!(mask.bits(), 0x8001);
        assert!(mask.contains(slot(15)) && !mask.contains(slot(1)));
    }

    #[test]
    fn layout_and_labels_are_frozen() {
        assert_eq!(
            (
                HEADER_LEN, PREFIX_LEN, SLOT_COUNT, SLOT_LEN, RECORD_LEN, TAIL_LEN
            ),
            (4096, 64, 16, 176, 136, 1216)
        );
        assert_eq!(label::KEK, b"kg/kek/v1");
        assert_eq!(label::SLOT, b"kg/slot/v1");
        assert_eq!(
            (FORMAT_VERSION, RECORD_VERSION, KIND_PROFILE, KIND_DURESS),
            (1, 1, 1, 2)
        );
    }
}
