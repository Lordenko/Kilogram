//! Значення просторів імен v1 (`ARCHITECTURE.md` §5): налаштування, дизайни, дані плагінів
//! й акаунти — по рядку `ns_kv` основної бази на кожне ім'я.
//!
//! - Ключ простору `K_ns` — запис keyring (вид, id). З нього на час виклику:
//!   K_seal = HKDF-Expand(K_ns, `kg/ns-seal/v1` ‖ вид u16 LE ‖ id u32 LE) і
//!   K_tag = HKDF-Expand(K_ns, `kg/ns-tag/v1` ‖ вид ‖ id). (вид, id) в `info`: ті самі байти
//!   ключа у двох просторах (баг, відновлення) не дають однакових ключів.
//! - `name_tag` = HMAC-SHA256(K_tag, ім'я): рядок шукається без імені, однакові імена в різних
//!   просторах не збігаються, а після стирання `K_ns` імен не перевірити й словником. Ключем HMAC
//!   ніколи не є сам `K_ns`: T(1) HKDF — це HMAC(`K_ns`, info ‖ 0x01), і ім'я такого вигляду
//!   поклало б K_seal у колонку бази.
//! - Блоб: версія `0x01` ‖ nonce 24 ‖ шифротекст P ‖ тег 16, XChaCha20-Poly1305 під K_seal,
//!   AAD = `0x01` ‖ вид ‖ id ‖ `name_tag`: блоб не переноситься ні між іменами, ні між просторами.
//! - Відкритий текст: довжина імені u16 LE ‖ довжина значення u32 LE ‖ ім'я ‖ значення ‖ нулі до
//!   P = Padmé(max(6 + ім'я + значення, 64)) (інваріант 18). Ім'я — всередині, бо перелік імен
//!   простору (`keys(prefix)` плагіна) відновлюється лише розшифруванням.

use core::fmt;
use core::ops::Range;

use chacha20poly1305::aead::AeadInOut;
use chacha20poly1305::{Tag, XNonce};
use zeroize::Zeroizing;

use crate::aead::{wiped_on_error, with_xchacha};
use crate::hkdf::{hkdf_expand_sha256, hmac_sha256};
use crate::{CryptoError, Entropy, KEY_LEN, KeyKind, label, padme};

/// `name_tag` рядка.
pub const NS_NAME_TAG_LEN: usize = 32;
/// Найдовше ім'я.
pub const NS_MAX_NAME_LEN: usize = 256;
/// Найдовше значення: більше — у файл медіа, а в значенні — посилання (`ARCHITECTURE.md` §5).
pub const NS_MAX_VALUE_LEN: usize = 65_536;
/// Найдовший блоб: Padmé(6 + 256 + 65 536) = 67 584 плюс 41 Б.
pub const NS_MAX_SEALED_LEN: usize = 67_625;

const VERSION: u8 = 1;
const NONCE_LEN: usize = 24;
const TAG_LEN: usize = 16;
const HEAD_LEN: usize = 6;
const MIN_PLAIN: usize = 64;
const MAX_PLAIN: usize = 67_584;
const OVERHEAD: usize = 1 + NONCE_LEN + TAG_LEN;
const AAD_LEN: usize = 1 + 6 + NS_NAME_TAG_LEN;
const _: () = assert!(MAX_PLAIN + OVERHEAD == NS_MAX_SEALED_LEN);

/// Простір імен: вид ключа keyring і id. Лише акаунти, налаштування, плагіни й дизайни — ключі
/// бази, скриньки й резерву простором не стають.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Namespace {
    kind: KeyKind,
    id: u32,
}

impl Namespace {
    /// Загорнуті ключі файлів медіа під `K_media`: ім'я — id медіа, значення — FK. Це не
    /// простір `ns_kv`, тож [`new`](Self::new) його не дає.
    pub const MEDIA_KEYS: Self = Self {
        kind: KeyKind::MEDIA,
        id: 0,
    };

    /// Простір виду `kind` з id `id`; `None` — вид не простору.
    #[must_use]
    pub const fn new(kind: KeyKind, id: u32) -> Option<Self> {
        let code = kind.code();
        if code == KeyKind::AUTH.code()
            || code == KeyKind::PREFS.code()
            || code == KeyKind::PLUGIN.code()
            || code == KeyKind::DESIGNS.code()
        {
            Some(Self { kind, id })
        } else {
            None
        }
    }

    /// Вид ключа.
    #[must_use]
    pub const fn kind(self) -> KeyKind {
        self.kind
    }

    /// Id.
    #[must_use]
    pub const fn id(self) -> u32 {
        self.id
    }

    /// Вид u16 LE ‖ id u32 LE — частина `info` і AAD.
    fn bytes(self) -> [u8; 6] {
        let [k0, k1] = self.kind.code().to_le_bytes();
        let [i0, i1, i2, i3] = self.id.to_le_bytes();
        [k0, k1, i0, i1, i2, i3]
    }
}

// Id простору — це плагін; у лозі він не потрібен (правило 7).
impl fmt::Debug for Namespace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Namespace(..)")
    }
}

/// Де в розшифрованому тексті ім'я й значення.
#[derive(Clone, PartialEq, Eq)]
pub struct NsEntry {
    /// Ім'я.
    pub name: Range<usize>,
    /// Значення.
    pub value: Range<usize>,
}

// Довжини імені й значення — теж метадані.
impl fmt::Debug for NsEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("NsEntry(..)")
    }
}

/// Довжина блоба для імені й значення таких довжин.
///
/// # Errors
/// [`CryptoError::TooLarge`] — ім'я довше за [`NS_MAX_NAME_LEN`] чи значення за
/// [`NS_MAX_VALUE_LEN`].
pub fn ns_sealed_len(name_len: usize, value_len: usize) -> Result<usize, CryptoError> {
    plain_len(name_len, value_len)?
        .checked_add(OVERHEAD)
        .ok_or(CryptoError::TooLarge)
}

/// Довжина розшифрованого тексту блоба довжини `sealed_len` — розмір `work` для
/// [`open_ns_value`].
///
/// # Errors
/// [`CryptoError::Malformed`] — такого блоба формат не дає.
pub fn ns_plain_len(sealed_len: usize) -> Result<usize, CryptoError> {
    let plain = sealed_len
        .checked_sub(OVERHEAD)
        .ok_or(CryptoError::Malformed)?;
    let padded = u64::try_from(plain)
        .ok()
        .and_then(padme)
        .and_then(|p| usize::try_from(p).ok());
    if (MIN_PLAIN..=MAX_PLAIN).contains(&plain) && padded == Some(plain) {
        Ok(plain)
    } else {
        Err(CryptoError::Malformed)
    }
}

/// `name_tag` імені в просторі: ним рядок шукається в базі.
///
/// # Errors
/// [`CryptoError::TooLarge`] — ім'я довше за [`NS_MAX_NAME_LEN`].
pub fn ns_name_tag(
    key: &[u8; KEY_LEN],
    ns: Namespace,
    name: &[u8],
    out: &mut [u8; NS_NAME_TAG_LEN],
) -> Result<(), CryptoError> {
    if name.len() > NS_MAX_NAME_LEN {
        return Err(CryptoError::TooLarge);
    }
    let mut tag_key = Zeroizing::new([0u8; KEY_LEN]);
    hkdf_expand_sha256(key, &[label::NS_TAG, &ns.bytes()], tag_key.as_mut_slice())?;
    hmac_sha256(&tag_key, &[name], out);
    Ok(())
}

/// Запечатує ім'я й значення в `out` довжини рівно [`ns_sealed_len`] і пише `name_tag` рядка в
/// `tag_out` — той самий, що в AAD: тег рядка й тег блоба не розійдуться.
///
/// # Errors
/// [`CryptoError::TooLarge`] — як [`ns_sealed_len`]; [`CryptoError::WrongLength`] — `out` не тієї
/// довжини; [`CryptoError::Entropy`]. Після помилки `out` обнулено.
pub fn seal_ns_value(
    key: &[u8; KEY_LEN],
    ns: Namespace,
    name: &[u8],
    value: &[u8],
    rng: &mut dyn Entropy,
    tag_out: &mut [u8; NS_NAME_TAG_LEN],
    out: &mut [u8],
) -> Result<(), CryptoError> {
    // Шифрування на місці, в `out`: відкритий текст не лягає ще й на стек.
    wiped_on_error(out, |out| {
        if out.len() != ns_sealed_len(name.len(), value.len())? {
            return Err(CryptoError::WrongLength);
        }
        ns_name_tag(key, ns, name, tag_out)?;
        let (version, rest) = out.split_first_mut().ok_or(CryptoError::Malformed)?;
        *version = VERSION;
        let (nonce, rest) = rest
            .split_first_chunk_mut::<NONCE_LEN>()
            .ok_or(CryptoError::Malformed)?;
        let (plain, tag_slot) = rest
            .split_last_chunk_mut::<TAG_LEN>()
            .ok_or(CryptoError::Malformed)?;
        rng.fill(nonce)?;
        write_plain(plain, name, value)?;
        let aad = aad(ns, tag_out);
        let tag = with_xchacha(
            |k| seal_key(key, ns, k),
            |cipher| {
                cipher
                    .encrypt_inout_detached(&XNonce::from(*nonce), &aad, plain.into())
                    .map_err(|_| CryptoError::TooLarge)
            },
        )?;
        tag_slot.copy_from_slice(&tag);
        Ok(())
    })
}

/// Розшифровує блоб рядка з тегом `tag` у `work` довжини рівно [`ns_plain_len`] і звіряє
/// форму: доповнення — нулі, довжина — рівно Padmé, ім'я всередині дає той самий тег.
///
/// # Errors
/// [`CryptoError::UnsupportedVersion`] — інша версія блоба; [`CryptoError::Malformed`] — форма
/// не з формату чи ім'я не відповідає тегу; [`CryptoError::WrongLength`] — `work` не тієї
/// довжини; [`CryptoError::Unauthentic`] — інший ключ, простір чи тег, або блоб змінено. Після
/// помилки `work` обнулено.
pub fn open_ns_value(
    key: &[u8; KEY_LEN],
    ns: Namespace,
    tag: &[u8; NS_NAME_TAG_LEN],
    sealed: &[u8],
    work: &mut [u8],
) -> Result<NsEntry, CryptoError> {
    wiped_on_error(work, |work| {
        let (&version, rest) = sealed.split_first().ok_or(CryptoError::Malformed)?;
        if version != VERSION {
            return Err(CryptoError::UnsupportedVersion);
        }
        if work.len() != ns_plain_len(sealed.len())? {
            return Err(CryptoError::WrongLength);
        }
        let (nonce, rest) = rest
            .split_first_chunk::<NONCE_LEN>()
            .ok_or(CryptoError::Malformed)?;
        let (ciphertext, tag_in) = rest
            .split_last_chunk::<TAG_LEN>()
            .ok_or(CryptoError::Malformed)?;
        if ciphertext.len() != work.len() {
            return Err(CryptoError::Malformed);
        }
        work.copy_from_slice(ciphertext);
        let aad = aad(ns, tag);
        with_xchacha(
            |k| seal_key(key, ns, k),
            |cipher| {
                cipher
                    .decrypt_inout_detached(
                        &XNonce::from(*nonce),
                        &aad,
                        (&mut *work).into(),
                        &Tag::from(*tag_in),
                    )
                    .map_err(|_| CryptoError::Unauthentic)
            },
        )?;
        let entry = parse_ns_plain(work)?;
        let mut expected = [0u8; NS_NAME_TAG_LEN];
        let name = work.get(entry.name.clone()).ok_or(CryptoError::Malformed)?;
        ns_name_tag(key, ns, name, &mut expected)?;
        if &expected != tag {
            return Err(CryptoError::Malformed);
        }
        Ok(entry)
    })
}

/// Розбір розшифрованого тексту: де ім'я й значення. Публічний для фазингу.
///
/// # Errors
/// [`CryptoError::Malformed`] — довжини поза межами, довжина тексту не рівно Padmé чи
/// доповнення не нулі.
pub fn parse_ns_plain(plain: &[u8]) -> Result<NsEntry, CryptoError> {
    let (head, _) = plain
        .split_first_chunk::<HEAD_LEN>()
        .ok_or(CryptoError::Malformed)?;
    let [n0, n1, v0, v1, v2, v3] = *head;
    let name_len = usize::from(u16::from_le_bytes([n0, n1]));
    let value_len = usize::try_from(u32::from_le_bytes([v0, v1, v2, v3]))
        .map_err(|_| CryptoError::Malformed)?;
    if plain_len(name_len, value_len).ok() != Some(plain.len()) {
        return Err(CryptoError::Malformed);
    }
    let name_end = HEAD_LEN
        .checked_add(name_len)
        .ok_or(CryptoError::Malformed)?;
    let value_end = name_end
        .checked_add(value_len)
        .ok_or(CryptoError::Malformed)?;
    let padding = plain.get(value_end..).ok_or(CryptoError::Malformed)?;
    if padding.iter().any(|b| *b != 0) {
        return Err(CryptoError::Malformed);
    }
    Ok(NsEntry {
        name: HEAD_LEN..name_end,
        value: name_end..value_end,
    })
}

fn plain_len(name_len: usize, value_len: usize) -> Result<usize, CryptoError> {
    if name_len > NS_MAX_NAME_LEN || value_len > NS_MAX_VALUE_LEN {
        return Err(CryptoError::TooLarge);
    }
    let used = HEAD_LEN
        .checked_add(name_len)
        .and_then(|n| n.checked_add(value_len))
        .ok_or(CryptoError::TooLarge)?;
    u64::try_from(used.max(MIN_PLAIN))
        .ok()
        .and_then(padme)
        .and_then(|p| usize::try_from(p).ok())
        .ok_or(CryptoError::TooLarge)
}

fn write_plain(plain: &mut [u8], name: &[u8], value: &[u8]) -> Result<(), CryptoError> {
    plain.fill(0);
    let name_len = u16::try_from(name.len()).map_err(|_| CryptoError::TooLarge)?;
    let value_len = u32::try_from(value.len()).map_err(|_| CryptoError::TooLarge)?;
    let (head, rest) = plain
        .split_first_chunk_mut::<HEAD_LEN>()
        .ok_or(CryptoError::WrongLength)?;
    let [n0, n1] = name_len.to_le_bytes();
    let [v0, v1, v2, v3] = value_len.to_le_bytes();
    *head = [n0, n1, v0, v1, v2, v3];
    let (name_out, rest) = rest
        .split_at_mut_checked(name.len())
        .ok_or(CryptoError::WrongLength)?;
    name_out.copy_from_slice(name);
    rest.get_mut(..value.len())
        .ok_or(CryptoError::WrongLength)?
        .copy_from_slice(value);
    Ok(())
}

fn aad(ns: Namespace, tag: &[u8; NS_NAME_TAG_LEN]) -> [u8; AAD_LEN] {
    let bytes = ns.bytes();
    let mut parts = core::iter::once(&VERSION).chain(&bytes).chain(tag);
    core::array::from_fn(|_| parts.next().copied().unwrap_or(0))
}

/// K_seal = HKDF-Expand(K_ns, `kg/ns-seal/v1` ‖ вид ‖ id).
fn seal_key(
    key: &[u8; KEY_LEN],
    ns: Namespace,
    out: &mut [u8; KEY_LEN],
) -> Result<(), CryptoError> {
    hkdf_expand_sha256(key, &[label::NS_SEAL, &ns.bytes()], out)
}

#[cfg(test)]
#[allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation
)]
mod tests;
