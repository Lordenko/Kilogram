//! Ключі, які забуваються: вміст секретного чату й кільце, у якому лежать його ключі
//! (`ARCHITECTURE.md` §5, інваріант 16).
//!
//! - Запис v1: nonce 24 ‖ шифротекст ‖ тег 16, XChaCha20-Poly1305 просто під ключем комірки — він
//!   випадковий. AAD каже, що це за запис і де він лежить.
//! - Кільце з ключами комірок — такий самий запис під KEK = HKDF-Expand(корінь, `kg/ring/v1` ‖
//!   частина з чипа). Корінь — у keyring; частини з чипа немає — 32 нулі.
//!
//! Довжина запису видає довжину вмісту: доповнює його той, хто його складає.

use chacha20poly1305::aead::AeadInOut;
use chacha20poly1305::aead::inout::InOutBuf;
use chacha20poly1305::{Tag, XNonce};
use zeroize::Zeroize;

use crate::aead::with_xchacha;
use crate::hkdf::hkdf_expand_sha256;
use crate::{CryptoError, Entropy, KEY_LEN, label};

const NONCE_LEN: usize = 24;
const TAG_LEN: usize = 16;

/// На стільки запис довший за вміст.
pub const CELL_EXTRA: usize = NONCE_LEN + TAG_LEN;

/// KEK кільця. `chip` — частина з чипа, який уміє забути.
///
/// # Errors
/// Не буває: довжини сталі.
pub fn ring_kek(
    root: &[u8; KEY_LEN],
    chip: Option<&[u8; KEY_LEN]>,
    out: &mut [u8; KEY_LEN],
) -> Result<(), CryptoError> {
    hkdf_expand_sha256(root, &[label::RING, chip.unwrap_or(&[0; KEY_LEN])], out)
}

/// Пароль до комірок чипа — один на встановлення, з `cont_seed`.
///
/// # Errors
/// Не буває: довжини сталі.
pub fn chip_auth(cont_seed: &[u8; KEY_LEN], out: &mut [u8; KEY_LEN]) -> Result<(), CryptoError> {
    hkdf_expand_sha256(cont_seed, &[label::CHIP_AUTH], out)
}

/// Запечатує `plain` у `out`: відкритого в `out` не буває й на мить.
///
/// # Errors
/// [`CryptoError::WrongLength`] — `out` не на [`CELL_EXTRA`] довший; [`CryptoError::Entropy`].
pub fn seal_cell(
    key: &[u8; KEY_LEN],
    aad: &[u8],
    plain: &[u8],
    out: &mut [u8],
    rng: &mut dyn Entropy,
) -> Result<(), CryptoError> {
    let (nonce, body, tag_slot) = split(out)?;
    rng.fill(nonce)?;
    let tag = with_xchacha(copy(key), |cipher| {
        let text = InOutBuf::new(plain, body).map_err(|_| CryptoError::WrongLength)?;
        cipher
            .encrypt_inout_detached(&XNonce::from(*nonce), aad, text)
            .map_err(|_| CryptoError::TooLarge)
    })?;
    tag_slot.copy_from_slice(&tag);
    Ok(())
}

/// Відкриває запис на місці й повертає вміст. Після помилки буфер обнулено.
///
/// # Errors
/// [`CryptoError::Unauthentic`] — ключ уже інший, запис не звідси чи змінений.
pub fn open_cell<'a>(
    key: &[u8; KEY_LEN],
    aad: &[u8],
    sealed: &'a mut [u8],
) -> Result<&'a [u8], CryptoError> {
    let opened = split(sealed).and_then(|(nonce, body, tag)| {
        with_xchacha(copy(key), |cipher| {
            let (nonce, tag) = (XNonce::from(*nonce), Tag::from(*tag));
            cipher
                .decrypt_inout_detached(&nonce, aad, body.into(), &tag)
                .map_err(|_| CryptoError::Unauthentic)
        })
    });
    if let Err(error) = opened {
        sealed.zeroize();
        return Err(error);
    }
    let (_, body, _) = split(sealed)?;
    Ok(body)
}

type Parts<'a> = (&'a mut [u8; NONCE_LEN], &'a mut [u8], &'a mut [u8; TAG_LEN]);

fn split(sealed: &mut [u8]) -> Result<Parts<'_>, CryptoError> {
    let (nonce, rest) = sealed
        .split_first_chunk_mut()
        .ok_or(CryptoError::WrongLength)?;
    let (body, tag) = rest
        .split_last_chunk_mut()
        .ok_or(CryptoError::WrongLength)?;
    Ok((nonce, body, tag))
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

    const KEY: [u8; 32] = [7; 32];

    #[test]
    fn opens_only_with_its_key_and_place() {
        let mut sealed = vec![0; 5 + CELL_EXTRA];
        seal_cell(&KEY, b"here", b"hello", &mut sealed, &mut OsEntropy).unwrap();
        let mut good = sealed.clone();
        assert_eq!(open_cell(&KEY, b"here", &mut good).unwrap(), b"hello");
        for (key, aad) in [([8; 32], &b"here"[..]), (KEY, b"there")] {
            let mut bad = sealed.clone();
            assert_eq!(
                open_cell(&key, aad, &mut bad),
                Err(CryptoError::Unauthentic)
            );
            assert!(bad.iter().all(|b| *b == 0));
        }
        for at in 0..sealed.len() {
            let mut bad = sealed.clone();
            bad[at] ^= 1;
            assert!(open_cell(&KEY, b"here", &mut bad).is_err(), "{at}");
        }
        for len in 0..CELL_EXTRA {
            let short = open_cell(&KEY, b"here", &mut sealed[..len]);
            assert_eq!(short, Err(CryptoError::WrongLength));
        }
    }

    #[test]
    fn a_buffer_of_another_length_is_refused() {
        for len in [0, CELL_EXTRA, CELL_EXTRA + 4, CELL_EXTRA + 6] {
            let mut out = vec![0; len];
            let refused = seal_cell(&KEY, b"", b"hello", &mut out, &mut OsEntropy);
            assert_eq!(refused, Err(CryptoError::WrongLength), "{len}");
        }
    }

    // Ключі пораховано окремо: HMAC-SHA256(корінь, мітка ‖ частина ‖ 1).
    #[test]
    fn derived_keys_are_frozen() {
        let mut out = [0; 32];
        ring_kek(&KEY, None, &mut out).unwrap();
        assert_eq!(out[..], hex(SOFT));
        ring_kek(&KEY, Some(&[9; 32]), &mut out).unwrap();
        assert_eq!(out[..], hex(HARD));
        chip_auth(&KEY, &mut out).unwrap();
        assert_eq!(out[..], hex(AUTH));
    }

    const SOFT: &str = "c80f7fe473af35803ec2100a3cd433133ac3e408f5b023de9470dceca41dead9";
    const HARD: &str = "45fd4dc6ef907346c214a9fccd69cd2cfe4fe8b2259163d1ef8c8a5f8c839e10";
    const AUTH: &str = "31a4dbd051598e516c754002d08c29ac40d8b7610cf3b23cfe6a13a601c5587b";
}
