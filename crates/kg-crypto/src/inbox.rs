//! Блок вхідної скриньки v1 (`ARCHITECTURE.md` §5): те, що заблоковане ядро кладе в контейнер, коли
//! MK уже стерто, а прочитати зможе лише розблоковане.
//!
//! Блок — 4136 Б, як і решта контейнера: nonce 24 ‖ шифротекст 4096 ‖ тег 16, XChaCha20-Poly1305 під
//! `K_outer`, AAD — номер блока u64 LE. Усередині — запис HPKE для `pk_inbox`: enc 32 ‖ шифротекст
//! 4048 ‖ тег 16, той самий AAD. Зовнішній шар нічого не береже від того, хто взяв пам'ять
//! заблокованого ядра, — він лише ховає enc: точка кривої відрізняється від шуму вільного блока.
//!
//! Обидва ключі — з одного секрету `sk_inbox`, який під час блокування стирається разом із рештою.

use zeroize::Zeroize;

use crate::aead::{wiped_on_error, with_xchacha};
use crate::container::split_block;
use crate::hkdf::hkdf_expand_sha256;
use crate::hpke::{ENC_LEN, HPKE_TAG_LEN, Sealed, hpke_open, hpke_public, hpke_seal};
use crate::{BLOCK_LEN, BLOCK_PAYLOAD_LEN, CryptoError, Entropy, KEY_LEN, PAYLOAD_START, label};
use chacha20poly1305::aead::AeadInOut;
use chacha20poly1305::{Tag, XNonce};

/// Відкритих байтів у блоці скриньки.
pub const INBOX_PLAIN_LEN: usize = BLOCK_PAYLOAD_LEN - ENC_LEN - HPKE_TAG_LEN;

const PLAIN_START: usize = PAYLOAD_START + ENC_LEN;
const _: () = assert!(INBOX_PLAIN_LEN == 4048 && PLAIN_START == 56);

/// Що лишається заблокованому ядру: ним можна запечатати, але не прочитати.
pub struct InboxSeal<'a> {
    /// Відкритий ключ скриньки.
    pub public: &'a [u8; ENC_LEN],
    /// Ключ зовнішнього шару.
    pub outer: &'a [u8; KEY_LEN],
}

/// Виводить із секрету скриньки те, чим у неї пишуть.
///
/// # Errors
/// Не буває: довжини сталі.
pub fn inbox_keys(
    secret: &[u8; KEY_LEN],
    public: &mut [u8; ENC_LEN],
    outer: &mut [u8; KEY_LEN],
) -> Result<(), CryptoError> {
    *public = hpke_public(secret);
    hkdf_expand_sha256(secret, &[label::INBOX_OUTER], outer)
}

/// Місце відкритих байтів у блоці.
///
/// # Errors
/// Не буває: довжини сталі.
pub fn inbox_plain(block: &mut [u8; BLOCK_LEN]) -> Result<&mut [u8; INBOX_PLAIN_LEN], CryptoError> {
    let plain = block.get_mut(PLAIN_START..);
    plain
        .and_then(|rest| rest.first_chunk_mut())
        .ok_or(CryptoError::Malformed)
}

/// Запечатує блок на місці; відкрите — в [`inbox_plain`]. Після помилки блок обнулено.
///
/// # Errors
/// [`CryptoError::Entropy`]; [`CryptoError::Malformed`] — `public` не з кривої.
pub fn seal_inbox(
    keys: &InboxSeal<'_>,
    number: u64,
    block: &mut [u8; BLOCK_LEN],
    rng: &mut dyn Entropy,
) -> Result<(), CryptoError> {
    let aad = number.to_le_bytes();
    let mut seal = || {
        let sealed = hpke_seal(keys.public, label::INBOX, &aad, inbox_plain(block)?, rng)?;
        let (nonce, payload, tag_slot) = split_block(block)?;
        let (enc, _, tag) = split_payload(payload)?;
        *enc = sealed.enc;
        *tag = sealed.tag;
        rng.fill(nonce)?;
        let tag = with_xchacha(copy(keys.outer), |cipher| {
            cipher
                .encrypt_inout_detached(&XNonce::from(*nonce), &aad, payload.into())
                .map_err(|_| CryptoError::TooLarge)
        })?;
        tag_slot.copy_from_slice(&tag);
        Ok(())
    };
    let result = seal();
    if result.is_err() {
        block.zeroize();
    }
    result
}

/// Відкриває блок на місці. Після помилки блок обнулено.
///
/// # Errors
/// [`CryptoError::Unauthentic`] — шум, чужий блок або блок попередньої пари ключів.
pub fn open_inbox(
    secret: &[u8; KEY_LEN],
    outer: &[u8; KEY_LEN],
    number: u64,
    block: &mut [u8; BLOCK_LEN],
) -> Result<(), CryptoError> {
    let aad = number.to_le_bytes();
    wiped_on_error(block, |bytes| {
        let block = bytes.first_chunk_mut().ok_or(CryptoError::Malformed)?;
        let (nonce, payload, tag) = split_block(block)?;
        with_xchacha(copy(outer), |cipher| {
            let (nonce, tag) = (XNonce::from(*nonce), Tag::from(*tag));
            cipher
                .decrypt_inout_detached(&nonce, &aad, (&mut *payload).into(), &tag)
                .map_err(|_| CryptoError::Unauthentic)
        })?;
        let (enc, plain, tag) = split_payload(payload)?;
        let sealed = Sealed {
            enc: *enc,
            tag: *tag,
        };
        hpke_open(secret, &sealed, label::INBOX, &aad, plain)
    })
}

/// Одноразовий ключ, шифротекст і тег внутрішнього запису.
type PayloadParts<'a> = (
    &'a mut [u8; ENC_LEN],
    &'a mut [u8],
    &'a mut [u8; HPKE_TAG_LEN],
);

fn split_payload(payload: &mut [u8]) -> Result<PayloadParts<'_>, CryptoError> {
    let (enc, rest) = payload
        .split_first_chunk_mut()
        .ok_or(CryptoError::Malformed)?;
    let (plain, tag) = rest.split_last_chunk_mut().ok_or(CryptoError::Malformed)?;
    Ok((enc, plain, tag))
}

fn copy(key: &[u8; KEY_LEN]) -> impl FnOnce(&mut [u8; KEY_LEN]) -> Result<(), CryptoError> {
    |to| {
        to.copy_from_slice(key);
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests {
    use super::*;
    use crate::OsEntropy;
    use crate::testutil::hex;

    struct Keys {
        secret: [u8; 32],
        public: [u8; 32],
        outer: [u8; 32],
    }

    fn seq(first: u8) -> [u8; 32] {
        core::array::from_fn(|n| first.wrapping_add(u8::try_from(n).unwrap()))
    }

    fn keys(first: u8) -> Keys {
        let mut keys = Keys {
            secret: seq(first),
            public: [0; 32],
            outer: [0; 32],
        };
        inbox_keys(&keys.secret, &mut keys.public, &mut keys.outer).unwrap();
        keys
    }

    fn sealed(keys: &Keys, number: u64) -> [u8; BLOCK_LEN] {
        let mut block = [0; BLOCK_LEN];
        inbox_plain(&mut block).unwrap().fill(0x5a);
        let seal = InboxSeal {
            public: &keys.public,
            outer: &keys.outer,
        };
        seal_inbox(&seal, number, &mut block, &mut OsEntropy).unwrap();
        block
    }

    #[test]
    fn opens_only_in_its_place_and_with_its_secret() {
        let own = keys(1);
        let block = sealed(&own, 7);
        let mut good = block;
        open_inbox(&own.secret, &own.outer, 7, &mut good).unwrap();
        assert_eq!(inbox_plain(&mut good).unwrap(), &[0x5a; INBOX_PLAIN_LEN]);

        let other = keys(2);
        // Зовнішнього ключа мало: рівно його й має той, хто взяв пам'ять заблокованого ядра.
        for (secret, outer, number) in [
            (&own.secret, &own.outer, 8),
            (&other.secret, &own.outer, 7),
            (&own.secret, &other.outer, 7),
        ] {
            let mut bad = block;
            let refused = open_inbox(secret, outer, number, &mut bad);
            assert_eq!(refused, Err(CryptoError::Unauthentic));
            assert_eq!(bad, [0; BLOCK_LEN]);
        }
    }

    #[test]
    fn every_byte_counts() {
        let own = keys(3);
        let block = sealed(&own, 0);
        for at in [
            0,
            23,
            24,
            55,
            56,
            2000,
            4103,
            4104,
            4119,
            4120,
            BLOCK_LEN - 1,
        ] {
            let mut bad = block;
            bad[at] ^= 1;
            let refused = open_inbox(&own.secret, &own.outer, 0, &mut bad);
            assert_eq!(refused, Err(CryptoError::Unauthentic), "{at}");
        }
    }

    // Без сховища з ключем цього не відкрити, тож зміна мітки — втрата скриньки. Ключ пораховано
    // окремо: HMAC-SHA256(секрет, мітка ‖ 1).
    #[test]
    fn keys_are_frozen() {
        let own = keys(0);
        assert_eq!(own.public, hpke_public(&seq(0)));
        let outer = hex("8e6f6f5cd596336223f7b02e6dbc1f198b5be5f87660d1ee063a6abc7357a216");
        assert_eq!(own.outer[..], outer);
        assert_eq!(label::INBOX, b"kg/inbox/v1");
    }
}
