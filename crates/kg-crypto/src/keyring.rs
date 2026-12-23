//! `keyring.bin` профілю v1 (`ARCHITECTURE.md` §5): підключі під MK, рівно 4096 Б у кожного
//! профілю — розмір не видає, скільки в нього акаунтів і плагінів (інваріант 18, `AUDIT.md` D18).
//!
//! - Файл: nonce 24 Б ‖ тіло 4056 Б ‖ тег 16 Б, XChaCha20-Poly1305 під
//!   K_keyring = HKDF-Expand(MK, `kg/keyring/v1`), AAD порожній: призначення й профіль уже
//!   прив'язані ключем. Відкритого маркера версії немає (`AUDIT.md` S7).
//! - Тіло: версія `0x01`, 7 Б нулів, 100 записів по 40 Б, 48 Б нулів.
//! - Запис: вид u16 LE (0 — порожній), 2 Б нулів, id u32 LE, ключ 32 Б. Непорожні йдуть підряд
//!   від початку за зростанням (вид, id), без повторів; порожні — суцільні нулі. Невідомий вид
//!   зберігається як є: новий тип ключа не міняє формату, а старий клієнт не губить чужих ключів.

use core::ops::Range;

use chacha20poly1305::aead::AeadInOut;
use chacha20poly1305::{Tag, XNonce};
use zeroize::Zeroize;

use crate::aead::{wiped_on_error, with_xchacha};
use crate::header::{Reader, Writer, zeros};
use crate::hkdf::hkdf_expand_sha256;
use crate::{CryptoError, Entropy, KEY_LEN, label};

/// Файл `keyring.bin`.
pub const KEYRING_LEN: usize = 4096;
/// Відкрите тіло.
pub const KEYRING_BODY_LEN: usize = 4056;
/// Скільки ключів уміщує тіло.
pub const KEYRING_CAPACITY: usize = 100;

const BODY_VERSION: u8 = 1;
const NONCE_LEN: usize = 24;
const TAG_LEN: usize = 16;
const ENTRY_LEN: usize = 40;
const ENTRIES: Range<usize> = 8..8 + KEYRING_CAPACITY * ENTRY_LEN;
const _: () = assert!(NONCE_LEN + KEYRING_BODY_LEN + TAG_LEN == KEYRING_LEN);
const _: () = assert!(ENTRIES.end + 48 == KEYRING_BODY_LEN);

type Entry = [u8; ENTRY_LEN];

/// Вид ключа. Коди заморожені: новий вид — новий код, старий не перевикористовується.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KeyKind(u16);

impl KeyKind {
    /// `K_db` — ключ бази SQLCipher.
    pub const DB: Self = Self(1);
    /// `K_media` — ключ, яким загорнуто FK медіа.
    pub const MEDIA: Self = Self(2);
    /// `K_auth` акаунта; id — локальний номер акаунта, який дає `kg-vault`, і ніколи не ID
    /// Telegram: той не влазить в u32 і відкрито пов'язав би файл з акаунтом.
    pub const AUTH: Self = Self(3);
    /// Не вживається: `sk_inbox` лежить під кільцем, щоб його стирав чип. Код лишається зайнятим.
    pub const INBOX: Self = Self(4);
    /// `K_prefs` — налаштування.
    pub const PREFS: Self = Self(5);
    /// `K_plugin`; id — простір плагіна.
    pub const PLUGIN: Self = Self(6);
    /// MK резервного профілю.
    pub const RESERVE_MK: Self = Self(7);
    /// `cont_seed` резервного профілю (до PR 6a — `name_seed`; код той самий).
    pub const RESERVE_CONT_SEED: Self = Self(8);
    /// Простір дизайнів.
    pub const DESIGNS: Self = Self(9);
    /// Якорі основного профілю ([`crate::Anchors::encode`]) у keyring резервного: що затерти,
    /// коли спрацює примус. Він же — позначка, що стирання не довершено (`AUDIT.md` D38).
    pub const MAIN_ANCHORS: Self = Self(10);
    /// Корінь кільця ключів секретних чатів ([`crate::ring_kek`]).
    pub const RING: Self = Self(11);
    /// Не ключ, а позначка: чип відмовився забути апаратний ключ, на який заголовок уже не
    /// спирається, і це треба повторити (`AUDIT.md` S170).
    pub const SPARE_KEY: Self = Self(12);

    /// Вид за кодом; 0 — порожній запис, а не вид.
    #[must_use]
    pub const fn new(code: u16) -> Option<Self> {
        if code == 0 { None } else { Some(Self(code)) }
    }

    /// Код.
    #[must_use]
    pub const fn code(self) -> u16 {
        self.0
    }
}

/// Шифрує канонічне тіло під MK у `out`.
///
/// # Errors
/// Як [`KeyringBody::parse`] — неканонічне тіло не записується; [`CryptoError::Entropy`]. Після
/// помилки `out` обнулено.
pub fn seal_keyring(
    mk: &[u8; KEY_LEN],
    body: &[u8; KEYRING_BODY_LEN],
    rng: &mut dyn Entropy,
    out: &mut [u8; KEYRING_LEN],
) -> Result<(), CryptoError> {
    // Шифрування на місці, в `out` (арена викликача): копія відкритого тіла на незаблокованому
    // стеку могла б піти в swap. На помилці `out` стирає `wiped_on_error`.
    wiped_on_error(out, |out| {
        check_body(body)?;
        let (nonce, rest) = out
            .split_first_chunk_mut::<NONCE_LEN>()
            .ok_or(CryptoError::Malformed)?;
        let (sealed, tag_out) = rest
            .split_first_chunk_mut::<KEYRING_BODY_LEN>()
            .ok_or(CryptoError::Malformed)?;
        let tag_out: &mut [u8; TAG_LEN] = tag_out.try_into().map_err(|_| CryptoError::Malformed)?;
        rng.fill(nonce)?;
        sealed.copy_from_slice(body);
        let tag = with_xchacha(
            |key| keyring_key(mk, key),
            |cipher| {
                cipher
                    .encrypt_inout_detached(
                        &XNonce::from(*nonce),
                        &[],
                        sealed.as_mut_slice().into(),
                    )
                    .map_err(|_| CryptoError::TooLarge)
            },
        )?;
        tag_out.copy_from_slice(&tag);
        Ok(())
    })
}

/// Розшифровує `keyring.bin` під MK у `body` і перевіряє, що тіло канонічне.
///
/// # Errors
/// [`CryptoError::Unauthentic`] — інший MK чи файл змінено; як [`KeyringBody::parse`]. Після
/// помилки `body` обнулено.
pub fn open_keyring(
    mk: &[u8; KEY_LEN],
    file: &[u8; KEYRING_LEN],
    body: &mut [u8; KEYRING_BODY_LEN],
) -> Result<(), CryptoError> {
    wiped_on_error(body, |body| {
        let mut r = Reader(file);
        let nonce = XNonce::from(*r.take::<NONCE_LEN>()?);
        body.copy_from_slice(r.take::<KEYRING_BODY_LEN>()?);
        let tag = Tag::from(*r.take::<TAG_LEN>()?);
        with_xchacha(
            |key| keyring_key(mk, key),
            |cipher| {
                cipher
                    .decrypt_inout_detached(&nonce, &[], body.as_mut_slice().into(), &tag)
                    .map_err(|_| CryptoError::Unauthentic)
            },
        )?;
        check_body(body).map(|_| ())
    })
}

/// K_keyring = HKDF-Expand(MK, `kg/keyring/v1`).
fn keyring_key(mk: &[u8; KEY_LEN], out: &mut [u8; KEY_LEN]) -> Result<(), CryptoError> {
    hkdf_expand_sha256(mk, &[label::KEYRING], out)
}

/// Відкрите тіло в буфері викликача (в арені `kg-secmem`). Зміни лишають його канонічним.
pub struct KeyringBody<'a>(&'a mut [u8; KEYRING_BODY_LEN]);

impl<'a> KeyringBody<'a> {
    /// Порожнє тіло.
    pub fn init_empty(buffer: &'a mut [u8; KEYRING_BODY_LEN]) -> Self {
        buffer.zeroize();
        if let Some(version) = buffer.first_mut() {
            *version = BODY_VERSION;
        }
        Self(buffer)
    }

    /// Тіло з буфера, якщо воно канонічне.
    ///
    /// # Errors
    /// [`CryptoError::UnsupportedVersion`] — інша версія тіла; [`CryptoError::Malformed`] —
    /// ненульовий резерв, запис після порожнього, порядок не за зростанням чи повтор, ненульові
    /// байти в порожньому записі.
    pub fn parse(buffer: &'a mut [u8; KEYRING_BODY_LEN]) -> Result<Self, CryptoError> {
        check_body(buffer)?;
        Ok(Self(buffer))
    }

    /// Скільки ключів.
    #[must_use]
    pub fn len(&self) -> usize {
        filled(entries(self.0))
    }

    /// Чи порожнє.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Ключ виду `kind` з id `id`.
    #[must_use]
    pub fn get(&self, kind: KeyKind, id: u32) -> Option<&[u8; KEY_LEN]> {
        let entries = entries(self.0);
        let used = entries.get(..filled(entries))?;
        let at = used.binary_search_by_key(&(kind.0, id), entry_key).ok()?;
        used.get(at).and_then(|entry| entry.last_chunk())
    }

    /// Кладе ключ; той самий (вид, id) замінює.
    ///
    /// # Errors
    /// [`CryptoError::KeyringFull`] — уже [`KEYRING_CAPACITY`] ключів.
    pub fn insert(
        &mut self,
        kind: KeyKind,
        id: u32,
        key: &[u8; KEY_LEN],
    ) -> Result<(), CryptoError> {
        let entries = entries_mut(self.0);
        let len = filled(entries);
        let at = match entries
            .get(..len)
            .ok_or(CryptoError::Malformed)?
            .binary_search_by_key(&(kind.0, id), entry_key)
        {
            Ok(at) => at,
            Err(at) => {
                // Записи [at, len) зсуваються на один праворуч, у вільний запис len.
                let end = len.checked_add(1).filter(|end| *end <= KEYRING_CAPACITY);
                let end = end.ok_or(CryptoError::KeyringFull)?;
                entries
                    .get_mut(at..end)
                    .ok_or(CryptoError::Malformed)?
                    .copy_within(..len.saturating_sub(at), 1);
                at
            }
        };
        let entry = entries.get_mut(at).ok_or(CryptoError::Malformed)?;
        let mut w = Writer(entry);
        w.put(&kind.0.to_le_bytes());
        w.put(&[0; 2]);
        w.put(&id.to_le_bytes());
        w.put(key);
        Ok(())
    }

    /// Прибирає ключ і стирає звільнений запис. Повертає, чи ключ був.
    pub fn remove(&mut self, kind: KeyKind, id: u32) -> bool {
        let entries = entries_mut(self.0);
        let len = filled(entries);
        let Some(used) = entries.get_mut(..len) else {
            return false;
        };
        let Ok(at) = used.binary_search_by_key(&(kind.0, id), entry_key) else {
            return false;
        };
        if let Some(tail) = used.get_mut(at..) {
            tail.copy_within(1.., 0);
            if let Some(last) = tail.last_mut() {
                last.zeroize();
            }
        }
        true
    }

    /// Id усіх ключів виду `kind` за зростанням.
    pub fn ids(&self, kind: KeyKind) -> impl Iterator<Item = u32> + '_ {
        let entries = entries(self.0);
        entries
            .iter()
            .take(filled(entries))
            .map(entry_key)
            .filter(move |(code, _)| *code == kind.0)
            .map(|(_, id)| id)
    }
}

/// Перевіряє тіло й повертає кількість ключів.
fn check_body(body: &[u8; KEYRING_BODY_LEN]) -> Result<usize, CryptoError> {
    let mut r = Reader(body);
    let [version, reserved @ ..] = *r.take::<8>()?;
    if version != BODY_VERSION {
        return Err(CryptoError::UnsupportedVersion);
    }
    zeros(&reserved)?;
    let entries = r.take::<{ KEYRING_CAPACITY * ENTRY_LEN }>()?;
    zeros(r.take::<48>()?)?;
    r.end()?;
    let (entries, rest) = entries.as_chunks::<ENTRY_LEN>();
    zeros(rest)?;
    let len = filled(entries);
    let (used, empty) = entries
        .split_at_checked(len)
        .ok_or(CryptoError::Malformed)?;
    for entry in empty {
        zeros(entry)?;
    }
    let mut previous = None;
    for entry in used {
        let [_, _, r0, r1, ..] = *entry;
        zeros(&[r0, r1])?;
        let key = entry_key(entry);
        if previous.is_some_and(|previous| previous >= key) {
            return Err(CryptoError::Malformed);
        }
        previous = Some(key);
    }
    Ok(len)
}

fn entries(body: &[u8; KEYRING_BODY_LEN]) -> &[Entry] {
    body.get(ENTRIES).map_or(&[], |bytes| bytes.as_chunks().0)
}

fn entries_mut(body: &mut [u8; KEYRING_BODY_LEN]) -> &mut [Entry] {
    body.get_mut(ENTRIES)
        .map_or(&mut [], |bytes| bytes.as_chunks_mut().0)
}

/// Скільки записів до першого порожнього (вид 0).
fn filled(entries: &[Entry]) -> usize {
    entries
        .iter()
        .position(|entry| entry_key(entry).0 == 0)
        .unwrap_or(entries.len())
}

/// (вид, id) запису — ключ порядку.
fn entry_key(entry: &Entry) -> (u16, u32) {
    let [k0, k1, _, _, i0, i1, i2, i3, ..] = *entry;
    (
        u16::from_le_bytes([k0, k1]),
        u32::from_le_bytes([i0, i1, i2, i3]),
    )
}

#[cfg(test)]
#[allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation
)]
mod tests {
    use sha2::{Digest, Sha256};
    use zeroize::Zeroizing;

    use super::*;
    use crate::testutil::{BrokenEntropy, FixedEntropy, hex};

    fn seq<const N: usize>(from: u8) -> [u8; N] {
        core::array::from_fn(|i| from.wrapping_add(i as u8))
    }

    fn empty() -> Box<[u8; KEYRING_BODY_LEN]> {
        let mut body = Box::new([0u8; KEYRING_BODY_LEN]);
        KeyringBody::init_empty(&mut body);
        body
    }

    // Пораховано незалежно: Python `hmac` (HKDF-Expand), libsodium XChaCha20-Poly1305.
    #[test]
    fn matches_the_independent_vectors() {
        let mk = seq::<32>(0x40);
        let mut key = [0u8; 32];
        keyring_key(&mk, &mut key).unwrap();
        assert_eq!(
            key.as_slice(),
            hex("7309b3153c92e80bf1dcf792cee739466bcc16176007d6bdd37d6ddf00bb897c")
        );
        let mut body = empty();
        KeyringBody::parse(&mut body)
            .unwrap()
            .insert(KeyKind::DB, 0, &[0x11; 32])
            .unwrap();
        let mut file = Box::new([0u8; KEYRING_LEN]);
        seal_keyring(
            &mk,
            &body,
            &mut FixedEntropy::new(&seq::<24>(0x80)),
            &mut file,
        )
        .unwrap();
        assert_eq!(
            Sha256::digest(file.as_slice()).as_slice(),
            hex("be3cc9e166e614b9fc07873d1223fe59d45e42ac0bd44dd40f47ac23e137cc73")
        );
    }

    #[test]
    fn round_trip_and_tampering() {
        let mk = seq::<32>(1);
        let mut body = empty();
        {
            let mut keys = KeyringBody::parse(&mut body).unwrap();
            keys.insert(KeyKind::AUTH, 7, &[7; 32]).unwrap();
            keys.insert(KeyKind::DB, 0, &[1; 32]).unwrap();
        }
        let mut file = Box::new([0u8; KEYRING_LEN]);
        seal_keyring(&mk, &body, &mut FixedEntropy::new(&[3]), &mut file).unwrap();
        let mut opened = Box::new([0u8; KEYRING_BODY_LEN]);
        open_keyring(&mk, &file, &mut opened).unwrap();
        assert_eq!(opened, body);
        for at in [0, 23, 24, 2000, 4079, 4080, 4095] {
            let mut bad = file.clone();
            bad[at] ^= 1;
            opened.fill(0xaa);
            assert_eq!(
                open_keyring(&mk, &bad, &mut opened),
                Err(CryptoError::Unauthentic)
            );
            assert!(opened.iter().all(|b| *b == 0), "body is wiped, byte {at}");
        }
        assert_eq!(
            open_keyring(&seq(2), &file, &mut opened),
            Err(CryptoError::Unauthentic)
        );
    }

    #[test]
    fn authentic_but_non_canonical_body_is_refused_and_wiped() {
        // Справжній MK, справжній тег, але порядок записів порушено: такого тіла не пише ніхто.
        let mk = seq::<32>(1);
        let mut body = empty();
        body[8..10].copy_from_slice(&2u16.to_le_bytes());
        body[48..50].copy_from_slice(&1u16.to_le_bytes());
        let mut sealed = Zeroizing::new(*body);
        let nonce = [5u8; NONCE_LEN];
        let tag = with_xchacha(
            |key| keyring_key(&mk, key),
            |cipher| {
                cipher
                    .encrypt_inout_detached(&XNonce::from(nonce), &[], sealed.as_mut_slice().into())
                    .map_err(|_| CryptoError::TooLarge)
            },
        )
        .unwrap();
        let file: Box<[u8; KEYRING_LEN]> = [nonce.as_slice(), sealed.as_slice(), tag.as_slice()]
            .concat()
            .try_into()
            .unwrap();
        let mut opened = Box::new([0xaau8; KEYRING_BODY_LEN]);
        assert_eq!(
            open_keyring(&mk, &file, &mut opened),
            Err(CryptoError::Malformed)
        );
        assert!(opened.iter().all(|b| *b == 0));
        // І записати його не дасть.
        let mut out = Box::new([0xaau8; KEYRING_LEN]);
        assert_eq!(
            seal_keyring(&mk, &body, &mut FixedEntropy::new(&[1]), &mut out),
            Err(CryptoError::Malformed)
        );
        assert!(out.iter().all(|b| *b == 0));
        assert_eq!(
            seal_keyring(&mk, &empty(), &mut BrokenEntropy, &mut out),
            Err(CryptoError::Entropy)
        );
    }

    #[test]
    fn body_refuses_anything_else() {
        let mut good = empty();
        KeyringBody::parse(&mut good)
            .unwrap()
            .insert(KeyKind::DB, 0, &[1; 32])
            .unwrap();
        let check = |edit: &dyn Fn(&mut [u8; KEYRING_BODY_LEN])| {
            let mut body = good.clone();
            edit(&mut body);
            KeyringBody::parse(&mut body).err()
        };
        assert_eq!(check(&|b| b[0] = 2), Some(CryptoError::UnsupportedVersion));
        assert_eq!(check(&|b| b[0] = 0), Some(CryptoError::UnsupportedVersion));
        for at in (1..8).chain([10, 11]).chain(4008..4056) {
            assert_eq!(
                check(&|b| b[at] = 1),
                Some(CryptoError::Malformed),
                "byte {at}"
            );
        }
        // Порожній запис із ненульовими байтами, запис після порожнього, повтор, спадання.
        assert_eq!(check(&|b| b[60] = 1), Some(CryptoError::Malformed));
        assert_eq!(check(&|b| b[88] = 1), Some(CryptoError::Malformed));
        assert_eq!(
            check(&|b| b.copy_within(8..48, 48)),
            Some(CryptoError::Malformed),
            "duplicate"
        );
        assert_eq!(
            check(&|b| {
                b.copy_within(8..48, 48);
                b[8] = 2;
            }),
            Some(CryptoError::Malformed),
            "descending"
        );
        // Невідомий вид — не помилка: його зберігають для новіших версій.
        assert_eq!(check(&|b| b[8] = 0xff), None);
    }

    #[test]
    fn insert_keeps_order_replaces_and_fills_up() {
        let mut body = empty();
        let mut keys = KeyringBody::parse(&mut body).unwrap();
        assert!(keys.is_empty());
        keys.insert(KeyKind::AUTH, 2, &[2; 32]).unwrap();
        keys.insert(KeyKind::AUTH, 1, &[1; 32]).unwrap();
        keys.insert(KeyKind::new(500).unwrap(), 0, &[5; 32])
            .unwrap();
        keys.insert(KeyKind::DB, 0, &[9; 32]).unwrap();
        keys.insert(KeyKind::AUTH, 2, &[3; 32]).unwrap();
        assert_eq!(keys.len(), 4);
        assert_eq!(keys.ids(KeyKind::AUTH).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(keys.get(KeyKind::AUTH, 2), Some(&[3; 32]));
        assert_eq!(keys.get(KeyKind::DB, 0), Some(&[9; 32]));
        assert_eq!(keys.get(KeyKind::DB, 1), None);
        KeyringBody::parse(&mut body).unwrap();

        let mut keys = KeyringBody::parse(&mut body).unwrap();
        let mut id = 0;
        while keys.len() < KEYRING_CAPACITY {
            keys.insert(KeyKind::PLUGIN, id, &[id as u8; 32]).unwrap();
            id += 1;
        }
        assert_eq!(
            keys.insert(KeyKind::PLUGIN, 1000, &[0; 32]),
            Err(CryptoError::KeyringFull)
        );
        // Заміна наявного в повному тілі — можна.
        keys.insert(KeyKind::PLUGIN, 0, &[0xee; 32]).unwrap();
        KeyringBody::parse(&mut body).unwrap();
    }

    #[test]
    fn remove_shifts_and_wipes_the_freed_entry() {
        let mut body = empty();
        let mut keys = KeyringBody::parse(&mut body).unwrap();
        for id in 0..5 {
            keys.insert(KeyKind::INBOX, id, &[0xa0 + id as u8; 32])
                .unwrap();
        }
        assert!(keys.remove(KeyKind::INBOX, 1));
        assert!(!keys.remove(KeyKind::INBOX, 1));
        assert!(!keys.remove(KeyKind::DB, 0));
        assert_eq!(keys.ids(KeyKind::INBOX).collect::<Vec<_>>(), [0, 2, 3, 4]);
        assert_eq!(keys.get(KeyKind::INBOX, 4), Some(&[0xa4; 32]));
        // Звільнений п'ятий запис — суцільні нулі, а не копія ключа.
        assert!(
            body[8 + 4 * ENTRY_LEN..8 + 5 * ENTRY_LEN]
                .iter()
                .all(|b| *b == 0)
        );
        assert!(
            !body.windows(32).any(|w| w == [0xa1; 32]),
            "removed key is gone"
        );
        KeyringBody::parse(&mut body).unwrap();
    }

    #[test]
    fn kinds_and_layout_are_frozen() {
        let codes = [
            KeyKind::DB,
            KeyKind::MEDIA,
            KeyKind::AUTH,
            KeyKind::INBOX,
            KeyKind::PREFS,
            KeyKind::PLUGIN,
            KeyKind::RESERVE_MK,
            KeyKind::RESERVE_CONT_SEED,
            KeyKind::DESIGNS,
            KeyKind::MAIN_ANCHORS,
            KeyKind::RING,
            KeyKind::SPARE_KEY,
        ]
        .map(KeyKind::code);
        assert_eq!(codes, [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
        assert_eq!(KeyKind::new(0), None);
        assert_eq!(
            (KEYRING_LEN, KEYRING_BODY_LEN, KEYRING_CAPACITY, ENTRY_LEN),
            (4096, 4056, 100, 40)
        );
        assert_eq!(label::KEYRING, b"kg/keyring/v1");
    }
}
