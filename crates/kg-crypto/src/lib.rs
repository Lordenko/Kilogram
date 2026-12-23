//! Криптографія Kilogram (ARCHITECTURE.md §4–5): Argon2id, HKDF-SHA256, ChaCha20-Poly1305 і
//! XChaCha20-Poly1305, доповнення Padmé, формат медіафайла v1, заголовок сховища v1 зі слотами,
//! `keyring.bin`, лічильник спроб v1, значення просторів імен v1 і контейнер v1 (блоки, смуги,
//! суперблок).
//!
//! Крейт не зберігає секретів. Ключі приходять і йдуть буферами викликача (`&[u8; 32]`,
//! `&mut [u8; 32]`), а той тримає їх в арені `kg-secmem` (інваріант 3). Тимчасові копії тут
//! стираються: робоча пам'ять Argon2id — у `Drop`; стан шифрів і хешів — фічею `zeroize`
//! залежностей; PRK, T(i) і блоки ключа HMAC — власним HKDF (`hkdf.rs`), бо крейти `hmac` і
//! `hkdf` їх не стирають. Кадри бібліотек на стеку накриває стирання стека після кожного
//! виклику — оцінка, а не гарантія (`AUDIT.md` S8).
//!
//! Крейт розбирає недовірені байти: медіафайли, заголовок сховища, `keyring.bin`, блоби просторів
//! імен і суперблоки контейнера. Тому індексація, арифметика без перевірки й звужувальні `as` тут
//! заборонені лінтом (`AUDIT.md` D21, інваріант 10): розбір іде через `get`, `split_*_checked` і
//! `checked_*`.
#![forbid(unsafe_code)]
#![deny(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

mod aead;
mod attempts;
mod cell;
mod container;
mod entropy;
mod error;
mod header;
mod hkdf;
mod hpke;
mod inbox;
mod kdf;
mod keyring;
mod media;
mod ns;
mod padme;
mod stack;
#[cfg(test)]
mod testutil;

pub use attempts::{ATTEMPTS_LEN, Attempts};
pub use cell::{CELL_EXTRA, chip_auth, open_cell, ring_kek, seal_cell};
pub use container::{
    AnchorCopy, Anchors, BLOCK_LEN, BLOCK_PAYLOAD_LEN, BlockClass, DW_MAX_ENTRIES, DW_NONCE_LEN,
    DwEntry, DwManifest, Extent, GROUP_BLOCKS, GROUP_LEN, GROUPS_PER_GIB, Lane, MAX_GROUPS,
    MIN_GROUPS, PAYLOAD_START, SB_MAX_EXTENTS, SB_MAX_OBJECTS, SbObject, Superblock, anchors,
    block_number, choose_superblock, container_groups, container_groups_floor, container_len,
    lane_locate, lane_of_block, lane_permutations, noise_blocks, object_kind, open_blocks,
    open_blocks_each, seal_blocks,
};
pub use entropy::{Entropy, OsEntropy};
pub use error::CryptoError;
pub use header::{
    DuressRecord, HEADER_LEN, HeaderPrefix, PREFIX_LEN, ProfileRecord, RECORD_LEN, ReserveProfile,
    SLOT_COUNT, SLOT_LEN, SlotIndex, SlotMask, SlotMatch, SlotRecord, TAIL_LEN, derive_kek,
    new_header, open_slots, parse_record, pepper_input, randomize_slot, read_prefix, seal_slot,
    switch_half, write_duress_record, write_profile_record,
};
pub use hpke::{ENC_LEN, HPKE_TAG_LEN, Sealed, hpke_open, hpke_public, hpke_seal};
pub use inbox::{INBOX_PLAIN_LEN, InboxSeal, inbox_keys, inbox_plain, open_inbox, seal_inbox};
pub use kdf::{
    ANDROID_TARGET, Argon2Params, CalibrationTarget, DESKTOP_TARGET, MAX_M_KIB, MAX_P,
    MAX_PASSWORD_LEN, MAX_T, MAX_WORK, MIN_M_KIB, MIN_M_KIB_ONE_PASS, SALT_LEN, calibrate,
    calibrate_with, derive_password_hash,
};
pub use keyring::{
    KEYRING_BODY_LEN, KEYRING_CAPACITY, KEYRING_LEN, KeyKind, KeyringBody, open_keyring,
    seal_keyring,
};
pub use media::{
    CHUNK_LEN, MAX_MEDIA_LEN, MEDIA_SALT_LEN, MediaLayout, MediaReader, MediaWriter,
    SEALED_CHUNK_LEN, TAG_LEN, first_sealed_len, open_media,
};
pub use ns::{
    NS_MAX_NAME_LEN, NS_MAX_SEALED_LEN, NS_MAX_VALUE_LEN, NS_NAME_TAG_LEN, Namespace, NsEntry,
    ns_name_tag, ns_plain_len, ns_sealed_len, open_ns_value, parse_ns_plain, seal_ns_value,
};
pub use padme::padme;
pub use stack::wipe_call_stack;

/// Довжина симетричних ключів і хешу пароля.
pub const KEY_LEN: usize = 32;

/// Мітки `info` HKDF. Мітка — частина формату: її зміна робить нечитними всі дані, тому значення
/// заморожені тестом, а нова версія формату — нова мітка, а не правка старої.
pub mod label {
    /// Ключ чанків медіафайла v1 (ARCHITECTURE.md §5).
    pub const MEDIA: &[u8] = b"kg/media/v1";
    /// KEK із хешу пароля й перцю (ARCHITECTURE.md §4.1).
    pub const KEK: &[u8] = b"kg/kek/v1";
    /// Те, з чого залізо рахує перець.
    pub const PEPPER: &[u8] = b"kg/pepper/v1";
    /// Ключ слота заголовка; за міткою — номер слота, один байт.
    pub const SLOT: &[u8] = b"kg/slot/v1";
    /// Ключ `keyring.bin` з MK.
    pub const KEYRING: &[u8] = b"kg/keyring/v1";
    /// Ключ запечатування значень простору імен з ключа простору; за міткою — вид u16 LE і id
    /// u32 LE.
    pub const NS_SEAL: &[u8] = b"kg/ns-seal/v1";
    /// Ключ `name_tag` простору імен; за міткою — вид і id, як у [`NS_SEAL`].
    pub const NS_TAG: &[u8] = b"kg/ns-tag/v1";
    /// Ключ потоку перестановок смуг контейнера з `cont_seed`.
    pub const CONT_LANES: &[u8] = b"kg/cont-lanes/v1";
    /// Якорі профілю в контейнері з MK; за міткою — смуга, один байт.
    pub const CONT_ANCHOR: &[u8] = b"kg/cont-anchor/v1";
    /// Ключ блоків контейнера з MK; за міткою — клас блока, один байт.
    pub const CONT_BLOCK: &[u8] = b"kg/cont-block/v1";
    /// `info` HPKE записів вхідної скриньки.
    pub const INBOX: &[u8] = b"kg/inbox/v1";
    /// Ключ зовнішнього шару блока скриньки з її секрету.
    pub const INBOX_OUTER: &[u8] = b"kg/inbox-outer/v1";
    /// KEK кільця ключів секретних чатів; за міткою — частина з чипа, 32 Б.
    pub const RING: &[u8] = b"kg/ring/v1";
    /// Пароль до комірок чипа з `cont_seed`.
    pub const CHIP_AUTH: &[u8] = b"kg/chip-auth/v1";
}
