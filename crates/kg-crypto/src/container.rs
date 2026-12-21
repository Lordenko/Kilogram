//! Контейнер v1 (`ARCHITECTURE.md` §5, `AUDIT.md` D18): один файл фіксованого розміру на все
//! встановлення, у ньому — бази й медіа всіх профілів. Формат заморожений.
//!
//! - **Блок** — 4136 Б: nonce 24 ‖ шифротекст 4096 ‖ тег 16, XChaCha20-Poly1305 під
//!   K_c = HKDF-Expand(MK профілю, `kg/cont-block/v1` ‖ клас), AAD — номер блока u64 LE: блок не
//!   переноситься на інше місце, а дані на місці суперблока не відкриються як суперблок. Вільний
//!   блок — випадкові байти й від чужого не відрізняється: він просто не відкривається.
//! - **Група** — 256 блоків. Ранги групи поділені між смугами: 0–127 — регіон основного
//!   профілю (слоти 0–7), далі прихований глибини k — 64, 32, … 1, 1 (`Lane`). Яке місце в групі
//!   має ранг, каже перестановка групи з `cont_seed` — одного на встановлення. Вона ховає лише,
//!   котрий блок групи чий; два образи диска видають смуги й так — щільністю змін на групу й
//!   копіями суперблока, що переписуються щокоміту: гарантія формату — один знімок.
//! - **Якорі** — суперблок і `keyring.bin` профілю, по дві копії, на місцях у його смузі з MK.
//!   Вони лежать у перших [`MIN_GROUPS`] групах: ріст дописує групи в кінець і їх не зсуває.
//! - **Подвійний запис** — маніфест ([`DwManifest`]) і копії сторінок бази, які переписуються на
//!   місці: обірваний запис відновлюється з копії.
//! - **Суперблок** — таблиця об'єктів профілю (база, WAL, подвійний запис) з екстентами в
//!   індексах смуги, канонічна: розібране кодується в ті самі байти.

use core::fmt;

use chacha20poly1305::aead::AeadInOut;
use chacha20poly1305::{Tag, XNonce};
use zeroize::{Zeroize, Zeroizing};

use crate::aead::with_xchacha;
use crate::header::{Reader, Writer, zeros};
use crate::hkdf::{hkdf_expand_sha256, hmac_call};
use crate::stack::{CALL_WIPE, wipe_stack};
use crate::{CryptoError, Entropy, KEY_LEN, SlotIndex, label};

/// Блок на диску.
pub const BLOCK_LEN: usize = 4136;
/// Корисні байти блока — рівно сторінка SQLite і `keyring.bin`.
pub const BLOCK_PAYLOAD_LEN: usize = 4096;
/// Де в блоці починаються корисні байти: до них — nonce.
pub const PAYLOAD_START: usize = NONCE_LEN;
/// Блоків у групі.
pub const GROUP_BLOCKS: usize = 256;
/// Група на диску, байтів.
pub const GROUP_LEN: u64 = 1_058_816;
/// Груп на ГіБ корисного обсягу: розмір контейнера — ціле число ГіБ корисного, а не файла.
pub const GROUPS_PER_GIB: u32 = 1024;
/// Найменший контейнер — 1 ГіБ корисного (Android). У ньому лежать усі якорі.
pub const MIN_GROUPS: u32 = GROUPS_PER_GIB;
/// Найбільший контейнер — 1 ТіБ корисного.
pub const MAX_GROUPS: u32 = 1 << 20;
/// Найбільше об'єктів у суперблоці.
pub const SB_MAX_OBJECTS: usize = 32;
/// Найбільше екстентів у суперблоці, на всі об'єкти разом.
pub const SB_MAX_EXTENTS: usize = 408;

const NONCE_LEN: usize = 24;
const TAG_LEN: usize = 16;
const SB_VERSION: u8 = 1;
const SB_HEAD_LEN: usize = 64;
const SB_OBJECT_LEN: usize = 24;
const SB_EXTENT_LEN: usize = 8;
const _: () = assert!(NONCE_LEN + BLOCK_PAYLOAD_LEN + TAG_LEN == BLOCK_LEN);
const _: () = assert!(GROUP_LEN == 1_058_816 && BLOCK_LEN * GROUP_BLOCKS == 1_058_816);
const _: () = assert!(
    SB_HEAD_LEN + SB_MAX_OBJECTS * SB_OBJECT_LEN + SB_MAX_EXTENTS * SB_EXTENT_LEN
        == BLOCK_PAYLOAD_LEN
);

/// Види об'єктів суперблока. Невідомий вид зберігається як є, і його екстенти лишаються
/// зайнятими: старий клієнт не звільнить місця, яке записав новіший.
pub mod object_kind {
    /// База SQLite.
    pub const DATABASE: u16 = 1;
    /// WAL бази.
    pub const WAL: u16 = 2;
    /// Ділянка подвійного запису.
    pub const DOUBLEWRITE: u16 = 3;
}

/// Смуга контейнера: 0 — регіон основного профілю (слоти 0–7: основний і резервні), k = 1..=8 —
/// прихований профіль глибини k (слот 7 + k).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Lane(u8);

// Номер смуги — це глибина прихованого профілю (`AUDIT.md` S20).
impl fmt::Debug for Lane {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Lane(..)")
    }
}

impl Lane {
    /// Регіон основного профілю.
    pub const MAIN: Self = Self(0);
    /// Смуг усього.
    pub const COUNT: u8 = 9;

    /// Смуга `k`, якщо вона є.
    #[must_use]
    pub const fn new(k: u8) -> Option<Self> {
        if k < Self::COUNT { Some(Self(k)) } else { None }
    }

    /// Смуга профілю в слоті `slot`.
    #[must_use]
    pub const fn of_slot(slot: SlotIndex) -> Self {
        match slot.hidden_depth() {
            Some(depth) => Self(depth),
            None => Self::MAIN,
        }
    }

    /// Номер.
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }

    /// Блоків смуги в кожній групі.
    #[must_use]
    pub const fn per_group(self) -> u32 {
        layout(self.0).0
    }

    /// Перший ранг смуги в групі.
    const fn first_rank(self) -> u8 {
        layout(self.0).1
    }

    /// Блоків смуги в контейнері з `groups` груп.
    #[must_use]
    pub const fn blocks(self, groups: u32) -> u64 {
        // u32 × u32 у u64 не переповнюється; saturating — лише щоб це бачив лінт.
        (self.per_group() as u64).saturating_mul(groups as u64)
    }
}

/// (блоків у групі, перший ранг) смуги. Частки — 1/2, 1/4, … 1/256, 1/256: разом рівно 256.
const fn layout(k: u8) -> (u32, u8) {
    match k {
        0 => (128, 0),
        1 => (64, 128),
        2 => (32, 192),
        3 => (16, 224),
        4 => (8, 240),
        5 => (4, 248),
        6 => (2, 252),
        7 => (1, 254),
        _ => (1, 255),
    }
}

/// Смуга рангу `r`.
const fn lane_of_rank(r: u8) -> Lane {
    Lane(match r {
        0..=127 => 0,
        128..=191 => 1,
        192..=223 => 2,
        224..=239 => 3,
        240..=247 => 4,
        248..=251 => 5,
        252..=253 => 6,
        254 => 7,
        255 => 8,
    })
}

fn check_groups(groups: u32) -> Result<(), CryptoError> {
    if (MIN_GROUPS..=MAX_GROUPS).contains(&groups) && groups.is_multiple_of(GROUPS_PER_GIB) {
        Ok(())
    } else {
        Err(CryptoError::Malformed)
    }
}

/// Довжина файла контейнера з `groups` груп.
///
/// # Errors
/// [`CryptoError::Malformed`] — `groups` не ціле число ГіБ у межах [`MIN_GROUPS`]..=[`MAX_GROUPS`].
pub fn container_len(groups: u32) -> Result<u64, CryptoError> {
    check_groups(groups)?;
    u64::from(groups)
        .checked_mul(GROUP_LEN)
        .ok_or(CryptoError::Malformed)
}

/// Скільки груп у файлі довжини `file_len`.
///
/// # Errors
/// [`CryptoError::Malformed`] — такої довжини формат не дає: хвіст, обрізання чи не той розмір.
pub fn container_groups(file_len: u64) -> Result<u32, CryptoError> {
    if !file_len.is_multiple_of(GROUP_LEN) {
        return Err(CryptoError::Malformed);
    }
    let groups = file_len
        .checked_div(GROUP_LEN)
        .and_then(|g| u32::try_from(g).ok())
        .ok_or(CryptoError::Malformed)?;
    check_groups(groups)?;
    Ok(groups)
}

/// Скільки груп контейнера вже готові у файлі довжини `file_len`: ціле число ГіБ донизу. Ріст
/// дописує по ГіБ, і обірваний лишає хвіст, який не рахується (`ARCHITECTURE.md` §5).
///
/// # Errors
/// [`CryptoError::Malformed`] — менше за [`MIN_GROUPS`] чи більше за [`MAX_GROUPS`].
pub fn container_groups_floor(file_len: u64) -> Result<u32, CryptoError> {
    let gib = u64::from(GROUPS_PER_GIB)
        .checked_mul(GROUP_LEN)
        .ok_or(CryptoError::Malformed)?;
    let groups = file_len
        .checked_div(gib)
        .and_then(|n| n.checked_mul(u64::from(GROUPS_PER_GIB)))
        .and_then(|g| u32::try_from(g).ok())
        .ok_or(CryptoError::Malformed)?;
    check_groups(groups)?;
    Ok(groups)
}

/// Перестановки груп `first_group`, `first_group + 1`, … у `out`: `out[n][r]` — місце рангу `r`
/// у групі `first_group + n`. Вихід — секрет рівня `cont_seed`: він каже, чий кожен блок, тож
/// викликач тримає його під стиранням і не кешує там, звідки він піде у swap.
///
/// K_perm = HKDF-Expand(`cont_seed`, `kg/cont-lanes/v1`); потік групи g —
/// HMAC-SHA256(K_perm, g u64 LE ‖ t u32 LE) для t = 0, 1, …; перестановка — Дюрстенфельд від
/// i = 255 донизу до 1, j = b mod (i + 1) з першого байта потоку b < 256 − 256 mod (i + 1):
/// відкидання робить j рівномірним (NIST SP 800-90A A.5.1).
///
/// # Errors
/// [`CryptoError::TooLarge`] — група за [`MAX_GROUPS`]. Після помилки `out` обнулено.
pub fn lane_permutations(
    cont_seed: &[u8; KEY_LEN],
    first_group: u32,
    out: &mut [[u8; GROUP_BLOCKS]],
) -> Result<(), CryptoError> {
    let result = permutations_call(cont_seed, first_group, out);
    wipe_stack::<CALL_WIPE>();
    if result.is_err() {
        out.as_flattened_mut().zeroize();
    }
    result
}

#[inline(never)]
fn permutations_call(
    cont_seed: &[u8; KEY_LEN],
    first_group: u32,
    out: &mut [[u8; GROUP_BLOCKS]],
) -> Result<(), CryptoError> {
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    hkdf_expand_sha256(cont_seed, &[label::CONT_LANES], key.as_mut_slice())?;
    let mut group = first_group;
    for perm in out.iter_mut() {
        if group >= MAX_GROUPS {
            return Err(CryptoError::TooLarge);
        }
        shuffle(&key, group, perm)?;
        group = group.checked_add(1).ok_or(CryptoError::TooLarge)?;
    }
    Ok(())
}

/// Потік байтів групи: блоки HMAC по одному.
struct Stream<'k> {
    key: &'k [u8; KEY_LEN],
    group: [u8; 8],
    counter: u32,
    block: Zeroizing<[u8; 32]>,
    at: usize,
}

impl Stream<'_> {
    fn next(&mut self) -> Result<u8, CryptoError> {
        if self.at >= self.block.len() {
            hmac_call(
                self.key,
                &[&self.group, &self.counter.to_le_bytes()],
                &mut self.block,
            );
            self.counter = self.counter.checked_add(1).ok_or(CryptoError::TooLarge)?;
            self.at = 0;
        }
        let byte = *self.block.get(self.at).ok_or(CryptoError::Malformed)?;
        self.at = self.at.saturating_add(1);
        Ok(byte)
    }
}

fn shuffle(
    key: &[u8; KEY_LEN],
    group: u32,
    perm: &mut [u8; GROUP_BLOCKS],
) -> Result<(), CryptoError> {
    let mut stream = Stream {
        key,
        group: u64::from(group).to_le_bytes(),
        counter: 0,
        block: Zeroizing::new([0u8; 32]),
        at: 32,
    };
    for (slot, value) in perm.iter_mut().zip(0..=u8::MAX) {
        *slot = value;
    }
    for i in (1..=u8::MAX).rev() {
        let n = u16::from(i).saturating_add(1);
        let limit = 256u16
            .checked_rem(n)
            .and_then(|rem| 256u16.checked_sub(rem))
            .ok_or(CryptoError::Malformed)?;
        let b = loop {
            let b = u16::from(stream.next()?);
            if b < limit {
                break b;
            }
        };
        let j = b.checked_rem(n).ok_or(CryptoError::Malformed)?;
        perm.swap(usize::from(i), usize::from(j));
    }
    Ok(())
}

/// Де блок `i` смуги: (група, ранг). Місце в групі — `перестановка[ранг]`, номер блока —
/// [`block_number`]. Ранг однозначно називає смугу, тобто глибину прихованого профілю: у лог
/// його не писати (`AUDIT.md` S20).
///
/// # Errors
/// [`CryptoError::TooLarge`] — група за [`MAX_GROUPS`].
pub fn lane_locate(lane: Lane, i: u32) -> Result<(u32, u8), CryptoError> {
    let per = lane.per_group();
    let group = i.checked_div(per).ok_or(CryptoError::Malformed)?;
    let rank = i
        .checked_rem(per)
        .and_then(|r| u8::try_from(r).ok())
        .and_then(|r| r.checked_add(lane.first_rank()))
        .ok_or(CryptoError::Malformed)?;
    if group >= MAX_GROUPS {
        return Err(CryptoError::TooLarge);
    }
    Ok((group, rank))
}

/// Номер блока на місці `position` групи `group`: блок лежить за зміщенням номер × [`BLOCK_LEN`].
#[must_use]
pub const fn block_number(group: u32, position: u8) -> u64 {
    // u32 × 256 + u8 не переповнює u64; saturating — лише для лінта.
    (group as u64)
        .saturating_mul(GROUP_BLOCKS as u64)
        .saturating_add(position as u64)
}

/// Чий блок на місці `position` групи `group` з перестановкою `perm` цієї групи: (смуга, індекс
/// у смузі) — обернене до [`lane_locate`].
///
/// # Errors
/// [`CryptoError::Malformed`] — `perm` не перестановка; [`CryptoError::TooLarge`] — група за
/// [`MAX_GROUPS`].
pub fn lane_of_block(
    perm: &[u8; GROUP_BLOCKS],
    group: u32,
    position: u8,
) -> Result<(Lane, u32), CryptoError> {
    if group >= MAX_GROUPS {
        return Err(CryptoError::TooLarge);
    }
    let rank = perm
        .iter()
        .position(|p| *p == position)
        .and_then(|r| u8::try_from(r).ok())
        .ok_or(CryptoError::Malformed)?;
    let lane = lane_of_rank(rank);
    let index = lane
        .per_group()
        .checked_mul(group)
        .and_then(|base| {
            rank.checked_sub(lane.first_rank())
                .and_then(|r| base.checked_add(u32::from(r)))
        })
        .ok_or(CryptoError::Malformed)?;
    Ok((lane, index))
}

/// Яка з двох копій: суперблока чи `keyring.bin`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnchorCopy {
    /// Перша.
    A,
    /// Друга.
    B,
}

/// Якорі профілю — індекси в його смузі: дві копії суперблока й дві `keyring.bin`. Пам'ятають
/// смугу: суперблок іншої смуги з ними не розбереться.
#[derive(Clone, PartialEq, Eq)]
pub struct Anchors {
    lane: Lane,
    superblocks: [u32; 2],
    keyrings: [u32; 2],
}

// Якорі виводяться з MK: у лозі вони — відбиток профілю (інваріант 8).
impl fmt::Debug for Anchors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Anchors(..)")
    }
}

impl Anchors {
    /// Смуга, для якої їх виведено.
    #[must_use]
    pub const fn lane(&self) -> Lane {
        self.lane
    }

    /// Копія суперблока.
    #[must_use]
    pub const fn superblock(&self, copy: AnchorCopy) -> u32 {
        match copy {
            AnchorCopy::A => self.superblocks[0],
            AnchorCopy::B => self.superblocks[1],
        }
    }

    /// Копія `keyring.bin`.
    #[must_use]
    pub const fn keyring(&self, copy: AnchorCopy) -> u32 {
        match copy {
            AnchorCopy::A => self.keyrings[0],
            AnchorCopy::B => self.keyrings[1],
        }
    }

    /// Усі чотири: суперблок A, B, keyring A, B.
    #[must_use]
    pub const fn all(&self) -> [u32; 4] {
        let [sa, sb] = self.superblocks;
        let [ka, kb] = self.keyrings;
        [sa, sb, ka, kb]
    }

    /// Чи лежить якийсь якір у [`start`, `start + len`).
    #[must_use]
    pub fn within(&self, start: u32, len: u32) -> bool {
        let end = u64::from(start).saturating_add(u64::from(len));
        self.all()
            .iter()
            .any(|a| (u64::from(start)..end).contains(&u64::from(*a)))
    }

    /// Запис для keyring резервного профілю ([`crate::KeyKind::MAIN_ANCHORS`]): чотири індекси
    /// u32 LE (суперблок A, B, keyring A, B) і 16 нулів. Смуги в ньому немає: резервний живе лише
    /// в смузі основного.
    #[must_use]
    pub fn encode(&self) -> [u8; KEY_LEN] {
        let mut out = [0; KEY_LEN];
        for (to, index) in out.as_chunks_mut::<4>().0.iter_mut().zip(self.all()) {
            *to = index.to_le_bytes();
        }
        out
    }

    /// Розбирає [`encode`](Self::encode).
    ///
    /// # Errors
    /// [`CryptoError::Malformed`] — індекс поза смугою, повтор чи ненульовий резерв.
    pub fn decode(bytes: &[u8; KEY_LEN], lane: Lane) -> Result<Self, CryptoError> {
        let n = anchor_range(lane)?;
        let mut found = [0u32; 4];
        let (spots, rest) = bytes.as_chunks::<4>().0.split_at(found.len());
        if rest.as_flattened().iter().any(|b| *b != 0) {
            return Err(CryptoError::Malformed);
        }
        for (at, spot) in spots.iter().enumerate() {
            let x = u32::from_le_bytes(*spot);
            let seen = found.get(..at).ok_or(CryptoError::Malformed)?;
            if x >= n || seen.contains(&x) {
                return Err(CryptoError::Malformed);
            }
            *found.get_mut(at).ok_or(CryptoError::Malformed)? = x;
        }
        let [sa, sb, ka, kb] = found;
        Ok(Self {
            lane,
            superblocks: [sa, sb],
            keyrings: [ka, kb],
        })
    }
}

/// Якорі лежать у перших [`MIN_GROUPS`] групах: ріст контейнера їх не зсуває.
fn anchor_range(lane: Lane) -> Result<u32, CryptoError> {
    lane.per_group()
        .checked_mul(MIN_GROUPS)
        .ok_or(CryptoError::Malformed)
}

/// Якорі профілю з майстер-ключем `mk` у смузі `lane`.
///
/// A = HKDF-Expand(MK, `kg/cont-anchor/v1` ‖ смуга, 64) — 16 витягів u32 LE; кожен mod N, де
/// N = блоків смуги в [`MIN_GROUPS`] групах (степінь двійки, тож без зміщення); якорі — перші
/// чотири різні по порядку.
///
/// # Errors
/// [`CryptoError::Malformed`] — серед 16 витягів менше чотирьох різних (~10⁻³²): такий MK
/// контейнерові не годиться, творець профілю бере інший.
pub fn anchors(mk: &[u8; KEY_LEN], lane: Lane) -> Result<Anchors, CryptoError> {
    let mut draws = Zeroizing::new([0u8; 64]);
    hkdf_expand_sha256(
        mk,
        &[label::CONT_ANCHOR, &[lane.get()]],
        draws.as_mut_slice(),
    )?;
    let n = anchor_range(lane)?;
    let mut found = [0u32; 4];
    let mut count = 0usize;
    for chunk in draws.as_chunks::<4>().0 {
        let x = u32::from_le_bytes(*chunk)
            .checked_rem(n)
            .ok_or(CryptoError::Malformed)?;
        let seen = found.get(..count).ok_or(CryptoError::Malformed)?;
        if !seen.contains(&x) {
            *found.get_mut(count).ok_or(CryptoError::Malformed)? = x;
            count = count.saturating_add(1);
            if count == found.len() {
                let [sa, sb, ka, kb] = found;
                return Ok(Anchors {
                    lane,
                    superblocks: [sa, sb],
                    keyrings: [ka, kb],
                });
            }
        }
    }
    Err(CryptoError::Malformed)
}

/// Клас блока: свій ключ на клас, тож блок одного класу не відкривається як інший.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum BlockClass {
    /// Дані об'єктів: база, WAL, подвійний запис, медіа.
    Data,
    /// Суперблок.
    Superblock,
    /// `keyring.bin`.
    Keyring,
}

impl BlockClass {
    /// Код у `info`. 4 зарезервовано під inbox (фаза 2): його пишуть, коли MK уже стерто, тож
    /// ключ класу 4 буде не з MK, а місця — пораховані до блокування; що з цього лишиться в
    /// пам'яті при блокуванні, вирішить фаза 2 разом із переліком онлайн-режиму `SECURITY.md`.
    const fn code(self) -> u8 {
        match self {
            Self::Data => 1,
            Self::Superblock => 2,
            Self::Keyring => 3,
        }
    }
}

fn block_key(
    mk: &[u8; KEY_LEN],
    class: BlockClass,
    out: &mut [u8; KEY_LEN],
) -> Result<(), CryptoError> {
    hkdf_expand_sha256(mk, &[label::CONT_BLOCK, &[class.code()]], out)
}

/// Блок, розбитий на nonce, корисні байти й тег.
type BlockParts<'a> = (&'a mut [u8; NONCE_LEN], &'a mut [u8], &'a mut [u8; TAG_LEN]);

/// Розбиває блок на nonce, корисні байти й тег.
fn split_block(block: &mut [u8; BLOCK_LEN]) -> Result<BlockParts<'_>, CryptoError> {
    let (nonce, rest) = block
        .split_first_chunk_mut::<NONCE_LEN>()
        .ok_or(CryptoError::Malformed)?;
    let (payload, tag) = rest
        .split_last_chunk_mut::<TAG_LEN>()
        .ok_or(CryptoError::Malformed)?;
    Ok((nonce, payload, tag))
}

/// Запечатує блоки на місці: корисні байти кожного — у
/// `[PAYLOAD_START..PAYLOAD_START + BLOCK_PAYLOAD_LEN]`, номер блока `numbers[n]` — в AAD. Один
/// ключ і одне стирання стека на весь пакет.
///
/// # Errors
/// [`CryptoError::WrongLength`] — номерів не стільки, скільки блоків; [`CryptoError::Entropy`].
/// Після помилки всі блоки обнулено.
pub fn seal_blocks(
    mk: &[u8; KEY_LEN],
    class: BlockClass,
    numbers: &[u64],
    blocks: &mut [[u8; BLOCK_LEN]],
    rng: &mut dyn Entropy,
) -> Result<(), CryptoError> {
    let result = if numbers.len() == blocks.len() {
        with_xchacha(
            |key| block_key(mk, class, key),
            |cipher| {
                for (block, number) in blocks.iter_mut().zip(numbers) {
                    let (nonce, payload, tag_slot) = split_block(block)?;
                    rng.fill(nonce)?;
                    let tag = cipher
                        .encrypt_inout_detached(
                            &XNonce::from(*nonce),
                            &number.to_le_bytes(),
                            payload.into(),
                        )
                        .map_err(|_| CryptoError::TooLarge)?;
                    tag_slot.copy_from_slice(&tag);
                }
                Ok(())
            },
        )
    } else {
        Err(CryptoError::WrongLength)
    };
    if result.is_err() {
        blocks.as_flattened_mut().zeroize();
    }
    result
}

/// Відкриває блоки на місці: корисні байти — у `[PAYLOAD_START..PAYLOAD_START + BLOCK_PAYLOAD_LEN]`.
///
/// # Errors
/// [`CryptoError::WrongLength`] — номерів не стільки, скільки блоків; [`CryptoError::Unauthentic`]
/// — чужий, вільний чи змінений блок, інший клас чи номер. Після помилки всі блоки обнулено:
/// уже відкриті теж.
pub fn open_blocks(
    mk: &[u8; KEY_LEN],
    class: BlockClass,
    numbers: &[u64],
    blocks: &mut [[u8; BLOCK_LEN]],
) -> Result<(), CryptoError> {
    let result = if numbers.len() == blocks.len() {
        with_xchacha(
            |key| block_key(mk, class, key),
            |cipher| {
                for (block, number) in blocks.iter_mut().zip(numbers) {
                    let (nonce, payload, tag) = split_block(block)?;
                    cipher
                        .decrypt_inout_detached(
                            &XNonce::from(*nonce),
                            &number.to_le_bytes(),
                            payload.into(),
                            &Tag::from(*tag),
                        )
                        .map_err(|_| CryptoError::Unauthentic)?;
                }
                Ok(())
            },
        )
    } else {
        Err(CryptoError::WrongLength)
    };
    if result.is_err() {
        blocks.as_flattened_mut().zeroize();
    }
    result
}

/// Як [`open_blocks`], але невідкритий блок не валить пакета: його корисні байти стають нулями,
/// а `opened[n]` — `false`. Для журналу й подвійного запису, де обірваний блок — норма.
///
/// # Errors
/// [`CryptoError::WrongLength`] — довжини трьох зрізів різні. Після помилки всі блоки обнулено.
pub fn open_blocks_each(
    mk: &[u8; KEY_LEN],
    class: BlockClass,
    numbers: &[u64],
    blocks: &mut [[u8; BLOCK_LEN]],
    opened: &mut [bool],
) -> Result<(), CryptoError> {
    opened.fill(false);
    let result = if numbers.len() == blocks.len() && opened.len() == blocks.len() {
        with_xchacha(
            |key| block_key(mk, class, key),
            |cipher| {
                for ((block, number), ok) in blocks.iter_mut().zip(numbers).zip(opened.iter_mut()) {
                    let (nonce, payload, tag) = split_block(block)?;
                    *ok = cipher
                        .decrypt_inout_detached(
                            &XNonce::from(*nonce),
                            &number.to_le_bytes(),
                            (&mut *payload).into(),
                            &Tag::from(*tag),
                        )
                        .is_ok();
                    if !*ok {
                        payload.zeroize();
                    }
                }
                Ok(())
            },
        )
    } else {
        Err(CryptoError::WrongLength)
    };
    if result.is_err() {
        blocks.as_flattened_mut().zeroize();
        opened.fill(false);
    }
    result
}

/// Шум для вільних блоків: нулі, запечатані випадковим ключем, який тут же стирається. Від
/// справжнього блока не відрізняється нічим, навіть походженням байтів.
///
/// # Errors
/// [`CryptoError::Entropy`]. Після помилки блоки обнулено: писати їх не можна.
pub fn noise_blocks(
    blocks: &mut [[u8; BLOCK_LEN]],
    rng: &mut dyn Entropy,
) -> Result<(), CryptoError> {
    blocks.as_flattened_mut().zeroize();
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    rng.fill(key.as_mut_slice())?;
    let result = with_xchacha(
        |out| {
            out.copy_from_slice(key.as_slice());
            Ok(())
        },
        |cipher| {
            for block in blocks.iter_mut() {
                let (nonce, payload, tag_slot) = split_block(block)?;
                rng.fill(nonce)?;
                let tag = cipher
                    .encrypt_inout_detached(&XNonce::from(*nonce), &[], payload.into())
                    .map_err(|_| CryptoError::TooLarge)?;
                tag_slot.copy_from_slice(&tag);
            }
            Ok(())
        },
    );
    if result.is_err() {
        blocks.as_flattened_mut().zeroize();
    }
    result
}

/// Найбільше копій в одному пакеті подвійного запису.
pub const DW_MAX_ENTRIES: usize = 252;
/// Скільки байтів nonce копії тримає маніфест.
pub const DW_NONCE_LEN: usize = 12;

const DW_VERSION: u8 = 1;
const DW_HEAD_LEN: usize = 64;
const DW_ENTRY_LEN: usize = 16;
const _: () = assert!(DW_HEAD_LEN + DW_MAX_ENTRIES * DW_ENTRY_LEN == BLOCK_PAYLOAD_LEN);

/// Копія в пакеті подвійного запису.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct DwEntry {
    /// Індекс у смузі, куди сторінка лягає.
    pub home: u32,
    /// Початок nonce блока копії: стара копія на тому ж місці теж відкривається ключем профілю,
    /// а nonce впізнає саме цей запис.
    pub nonce: [u8; DW_NONCE_LEN],
}

/// Маніфест подвійного запису v1 — корисні 4096 Б сторінки 0 об'єкта
/// [`object_kind::DOUBLEWRITE`] (клас [`BlockClass::Data`]); копія запису i — сторінка i + 1.
///
/// | Зміщення | Поле |
/// |---|---|
/// | 0 | версія `0x01` |
/// | 1 | нуль |
/// | 2 | записів n, u16, 1…252 |
/// | 4 | 4 нулі |
/// | 8 | `seq` суперблока, чинного під час пакета, u64 ≥ 1 |
/// | 16 | 48 нулів |
/// | 64 | 252 записи по 16 Б: `home` u32 ‖ 12 Б nonce; строго за зростанням `home`; за n — нулі |
#[derive(Clone, PartialEq, Eq)]
pub struct DwManifest {
    /// `seq` чинного суперблока: пакет старішого вже завершено.
    pub seq: u64,
    /// Копії, строго за зростанням `home`.
    pub entries: Vec<DwEntry>,
}

// Які сторінки змінювались — метадані (інваріант 8).
impl fmt::Debug for DwEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DwEntry(..)")
    }
}

impl fmt::Debug for DwManifest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DwManifest(..)")
    }
}

impl DwManifest {
    /// Розбирає маніфест. Канонічний: розібране [`encode`](Self::encode) дає ті самі байти.
    ///
    /// # Errors
    /// [`CryptoError::UnsupportedVersion`]; [`CryptoError::Malformed`] — порушення таблиці вище.
    pub fn parse(payload: &[u8; BLOCK_PAYLOAD_LEN]) -> Result<Self, CryptoError> {
        let mut r = Reader(payload);
        let &[version, zero] = r.take::<2>()?;
        if version != DW_VERSION {
            return Err(CryptoError::UnsupportedVersion);
        }
        let count = usize::from(u16::from_le_bytes(*r.take::<2>()?));
        zeros(r.take::<4>()?)?;
        let seq = u64::from_le_bytes(*r.take::<8>()?);
        zeros(r.take::<48>()?)?;
        if zero != 0 || seq == 0 || !(1..=DW_MAX_ENTRIES).contains(&count) {
            return Err(CryptoError::Malformed);
        }
        let mut entries: Vec<DwEntry> = Vec::with_capacity(count);
        for n in 0..DW_MAX_ENTRIES {
            let record = r.take::<DW_ENTRY_LEN>()?;
            if n >= count {
                zeros(record)?;
                continue;
            }
            let mut f = Reader(record);
            let home = f.u32()?;
            let nonce = *f.take::<DW_NONCE_LEN>()?;
            f.end()?;
            if entries.last().is_some_and(|last| last.home >= home) {
                return Err(CryptoError::Malformed);
            }
            entries.push(DwEntry { home, nonce });
        }
        r.end()?;
        Ok(Self { seq, entries })
    }

    /// Кодує маніфест у `out` і звіряє його тим самим [`parse`](Self::parse).
    ///
    /// # Errors
    /// [`CryptoError::TooLarge`] — більше за [`DW_MAX_ENTRIES`] записів;
    /// [`CryptoError::Malformed`] — порушення форми. Після помилки `out` обнулено.
    pub fn encode(&self, out: &mut [u8; BLOCK_PAYLOAD_LEN]) -> Result<(), CryptoError> {
        out.fill(0);
        let result = self.write(out).and_then(|()| {
            if Self::parse(out)? == *self {
                Ok(())
            } else {
                Err(CryptoError::Malformed)
            }
        });
        if result.is_err() {
            out.fill(0);
        }
        result
    }

    fn write(&self, out: &mut [u8; BLOCK_PAYLOAD_LEN]) -> Result<(), CryptoError> {
        let count = u16::try_from(self.entries.len())
            .ok()
            .filter(|n| usize::from(*n) <= DW_MAX_ENTRIES)
            .ok_or(CryptoError::TooLarge)?;
        let mut w = Writer(out);
        w.put(&[DW_VERSION, 0]);
        w.put(&count.to_le_bytes());
        w.put(&[0u8; 4]);
        w.put(&self.seq.to_le_bytes());
        w.put(&[0u8; 48]);
        for entry in &self.entries {
            w.put(&entry.home.to_le_bytes());
            w.put(&entry.nonce);
        }
        Ok(())
    }
}

/// Екстент: блоки смуги [`start`, `start + len`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Extent {
    /// Перший індекс у смузі.
    pub start: u32,
    /// Блоків, не менше одного.
    pub len: u32,
}

/// Об'єкт суперблока.
#[derive(Clone, PartialEq, Eq)]
pub struct SbObject {
    /// Вид ([`object_kind`]), не нуль.
    pub kind: u16,
    /// Id серед об'єктів виду.
    pub id: u32,
    /// Розмір у байтах, не більше за місце в екстентах.
    pub size: u64,
    /// Екстенти в логічному порядку об'єкта.
    pub extents: Vec<Extent>,
}

/// Суперблок v1 — корисні 4096 Б блока класу [`BlockClass::Superblock`].
///
/// | Зміщення | Поле |
/// |---|---|
/// | 0 | версія `0x01` |
/// | 1 | смуга |
/// | 2 | поточна копія `keyring.bin`: 0 — A, 1 — B |
/// | 3 | об'єктів E ≤ 32 |
/// | 4 | груп контейнера u32 на час запису |
/// | 8 | `seq` u64 ≥ 1 |
/// | 16 | екстентів X ≤ 408 u16 |
/// | 18 | 46 нулів |
/// | 64 | 32 записи по 24 Б: вид u16 ≠ 0 ‖ 2 нулі ‖ id u32 ‖ розмір u64 ‖ екстентів u16 ‖ 6 нулів; за E — нулі; строго за зростанням (вид, id) |
/// | 832 | 408 екстентів по 8 Б: початок u32 ‖ довжина u32 ≥ 1, підряд за записами; за X — нулі |
///
/// Екстенти в межах смуги, не перекриваються й не накривають якорів профілю.
#[derive(Clone, PartialEq, Eq)]
pub struct Superblock {
    /// Смуга профілю.
    pub lane: Lane,
    /// Поточна копія `keyring.bin`.
    pub keyring: AnchorCopy,
    /// Груп контейнера на час запису; менше за файл — контейнер відтоді виріс.
    pub groups: u32,
    /// Лічильник записів: з двох копій діє більша.
    pub seq: u64,
    /// Об'єкти, строго за зростанням (вид, id).
    pub objects: Vec<SbObject>,
}

// Розміри й розкладка об'єктів — метадані (інваріант 8).
impl fmt::Debug for Superblock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Superblock(..)")
    }
}

impl fmt::Debug for SbObject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SbObject(..)")
    }
}

impl fmt::Debug for Extent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Extent(..)")
    }
}

impl Superblock {
    /// Розбирає суперблок смуги `lane` у контейнері з `container_groups` груп. Канонічний:
    /// розібране [`encode`](Self::encode) дає ті самі байти.
    ///
    /// # Errors
    /// [`CryptoError::UnsupportedVersion`] — інша версія; [`CryptoError::Malformed`] — будь-яке
    /// порушення форми з таблиці вище.
    pub fn parse(
        payload: &[u8; BLOCK_PAYLOAD_LEN],
        lane: Lane,
        container_groups: u32,
        anchors: &Anchors,
    ) -> Result<Self, CryptoError> {
        let mut r = Reader(payload);
        let &[version, lane_byte, keyring, object_count] = r.take::<4>()?;
        if version != SB_VERSION {
            return Err(CryptoError::UnsupportedVersion);
        }
        if lane_byte != lane.get() || anchors.lane() != lane {
            return Err(CryptoError::Malformed);
        }
        let keyring = match keyring {
            0 => AnchorCopy::A,
            1 => AnchorCopy::B,
            _ => return Err(CryptoError::Malformed),
        };
        let object_count = usize::from(object_count);
        let groups = r.u32()?;
        check_groups(groups)?;
        let seq = u64::from_le_bytes(*r.take::<8>()?);
        let extent_count = usize::from(u16::from_le_bytes(*r.take::<2>()?));
        zeros(r.take::<46>()?)?;
        if object_count > SB_MAX_OBJECTS
            || groups > container_groups
            || seq == 0
            || extent_count > SB_MAX_EXTENTS
        {
            return Err(CryptoError::Malformed);
        }

        let mut heads = Vec::with_capacity(object_count);
        for n in 0..SB_MAX_OBJECTS {
            let record = r.take::<SB_OBJECT_LEN>()?;
            if n >= object_count {
                zeros(record)?;
                continue;
            }
            let mut f = Reader(record);
            let kind = u16::from_le_bytes(*f.take::<2>()?);
            zeros(f.take::<2>()?)?;
            let id = f.u32()?;
            let size = u64::from_le_bytes(*f.take::<8>()?);
            let extents = usize::from(u16::from_le_bytes(*f.take::<2>()?));
            zeros(f.take::<6>()?)?;
            f.end()?;
            if kind == 0 {
                return Err(CryptoError::Malformed);
            }
            heads.push((kind, id, size, extents));
        }
        let ordered = heads
            .windows(2)
            .all(|pair| matches!(pair, [a, b] if (a.0, a.1) < (b.0, b.1)));
        let total = heads
            .iter()
            .try_fold(0usize, |sum, head| sum.checked_add(head.3));
        if !ordered || total != Some(extent_count) {
            return Err(CryptoError::Malformed);
        }

        let mut pool = Vec::with_capacity(extent_count);
        for n in 0..SB_MAX_EXTENTS {
            let record = r.take::<SB_EXTENT_LEN>()?;
            if n >= extent_count {
                zeros(record)?;
                continue;
            }
            let mut f = Reader(record);
            let start = f.u32()?;
            let len = f.u32()?;
            if len == 0 {
                return Err(CryptoError::Malformed);
            }
            pool.push(Extent { start, len });
        }
        r.end()?;

        check_extents(&pool, lane.blocks(groups), anchors)?;
        let mut rest = pool.as_slice();
        let mut objects = Vec::with_capacity(object_count);
        for (kind, id, size, count) in heads {
            let (extents, tail) = rest.split_at_checked(count).ok_or(CryptoError::Malformed)?;
            rest = tail;
            let room = extents
                .iter()
                .try_fold(0u64, |sum, e| sum.checked_add(u64::from(e.len)))
                .and_then(|blocks| blocks.checked_mul(BLOCK_PAYLOAD_LEN as u64))
                .ok_or(CryptoError::Malformed)?;
            if size > room {
                return Err(CryptoError::Malformed);
            }
            objects.push(SbObject {
                kind,
                id,
                size,
                extents: extents.to_vec(),
            });
        }
        Ok(Self {
            lane,
            keyring,
            groups,
            seq,
            objects,
        })
    }

    /// Кодує суперблок у `out` і звіряє його тим самим [`parse`](Self::parse): записати можна
    /// лише те, що потім розбереться.
    ///
    /// # Errors
    /// [`CryptoError::TooLarge`] — більше за [`SB_MAX_OBJECTS`] об'єктів чи [`SB_MAX_EXTENTS`]
    /// екстентів; [`CryptoError::Malformed`] — суперблок порушує форму. Після помилки `out`
    /// обнулено.
    pub fn encode(
        &self,
        container_groups: u32,
        anchors: &Anchors,
        out: &mut [u8; BLOCK_PAYLOAD_LEN],
    ) -> Result<(), CryptoError> {
        let result = self.write(out).and_then(|()| {
            let back = Self::parse(out, self.lane, container_groups, anchors)?;
            if back == *self {
                Ok(())
            } else {
                Err(CryptoError::Malformed)
            }
        });
        if result.is_err() {
            out.fill(0);
        }
        result
    }

    fn write(&self, out: &mut [u8; BLOCK_PAYLOAD_LEN]) -> Result<(), CryptoError> {
        out.fill(0);
        let object_count = u8::try_from(self.objects.len())
            .ok()
            .filter(|n| usize::from(*n) <= SB_MAX_OBJECTS)
            .ok_or(CryptoError::TooLarge)?;
        let extent_count = self
            .objects
            .iter()
            .try_fold(0usize, |sum, o| sum.checked_add(o.extents.len()))
            .filter(|n| *n <= SB_MAX_EXTENTS)
            .and_then(|n| u16::try_from(n).ok())
            .ok_or(CryptoError::TooLarge)?;
        let (head, rest) = out
            .split_first_chunk_mut::<SB_HEAD_LEN>()
            .ok_or(CryptoError::Malformed)?;
        let (records, pool) = rest
            .split_at_mut_checked(SB_MAX_OBJECTS.saturating_mul(SB_OBJECT_LEN))
            .ok_or(CryptoError::Malformed)?;
        let mut w = Writer(head);
        w.put(&[
            SB_VERSION,
            self.lane.get(),
            match self.keyring {
                AnchorCopy::A => 0,
                AnchorCopy::B => 1,
            },
            object_count,
        ]);
        w.put(&self.groups.to_le_bytes());
        w.put(&self.seq.to_le_bytes());
        w.put(&extent_count.to_le_bytes());
        let mut w = Writer(records);
        for object in &self.objects {
            let extents = u16::try_from(object.extents.len()).map_err(|_| CryptoError::TooLarge)?;
            w.put(&object.kind.to_le_bytes());
            w.put(&[0u8; 2]);
            w.put(&object.id.to_le_bytes());
            w.put(&object.size.to_le_bytes());
            w.put(&extents.to_le_bytes());
            w.put(&[0u8; 6]);
        }
        let mut w = Writer(pool);
        for extent in self.objects.iter().flat_map(|o| &o.extents) {
            w.put(&extent.start.to_le_bytes());
            w.put(&extent.len.to_le_bytes());
        }
        Ok(())
    }
}

/// Екстенти в межах смуги, без перекриттів і без якорів.
fn check_extents(pool: &[Extent], capacity: u64, anchors: &Anchors) -> Result<(), CryptoError> {
    let mut spans = Vec::with_capacity(pool.len());
    for extent in pool {
        let end = u64::from(extent.start).saturating_add(u64::from(extent.len));
        if end > capacity || anchors.within(extent.start, extent.len) {
            return Err(CryptoError::Malformed);
        }
        spans.push((u64::from(extent.start), end));
    }
    spans.sort_unstable();
    if spans
        .windows(2)
        .all(|pair| matches!(pair, [a, b] if a.1 <= b.0))
    {
        Ok(())
    } else {
        Err(CryptoError::Malformed)
    }
}

/// Діюча з двох копій суперблока — результатів відкриття й розбору кожної. Обидві розібрались —
/// більший `seq`. На другу копію відкат лише тоді, коли перша не відкрилась
/// ([`CryptoError::Unauthentic`]: обірваний запис, ще не записана копія): копія, що відкрилась
/// під ключем профілю, але не розбирається, — від новішої версії чи від бага, і відкат на старішу
/// дав би записати поверх неї.
///
/// # Errors
/// [`CryptoError::UnsupportedVersion`] — хоч одна копія від новішої версії; інша помилка
/// відкритої копії — вона ж; [`CryptoError::Malformed`] — у обох рівний `seq`: так формат не
/// пише; [`CryptoError::Unauthentic`] — жодна не відкрилась.
pub fn choose_superblock(
    a: Result<Superblock, CryptoError>,
    b: Result<Superblock, CryptoError>,
) -> Result<(Superblock, AnchorCopy), CryptoError> {
    let unsupported =
        |r: &Result<Superblock, CryptoError>| matches!(r, Err(CryptoError::UnsupportedVersion));
    if unsupported(&a) || unsupported(&b) {
        return Err(CryptoError::UnsupportedVersion);
    }
    match (a, b) {
        (Ok(a), Ok(b)) => match a.seq.cmp(&b.seq) {
            core::cmp::Ordering::Greater => Ok((a, AnchorCopy::A)),
            core::cmp::Ordering::Less => Ok((b, AnchorCopy::B)),
            core::cmp::Ordering::Equal => Err(CryptoError::Malformed),
        },
        (Ok(a), Err(CryptoError::Unauthentic)) => Ok((a, AnchorCopy::A)),
        (Err(CryptoError::Unauthentic), Ok(b)) => Ok((b, AnchorCopy::B)),
        (Err(CryptoError::Unauthentic), Err(e)) | (Err(e), _) | (_, Err(e)) => Err(e),
    }
}

#[cfg(test)]
mod tests;
