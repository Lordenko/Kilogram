//! Шифри AEAD на час одного виклику (правило 7 `.claude/rules/crypto/kg-crypto.md`).
//!
//! Ключ виводить замикання `derive` у буфер, що стирається; шифр стирає свою копію в `Drop`
//! (фіча `zeroize`); кадри шифру з ключовим потоком після виклику накриває стирання стека
//! (`AUDIT.md` S14). Ключ передається в шифр посиланням, без тимчасової копії `new_from_slice`.

use chacha20poly1305::aead::KeyInit;
use chacha20poly1305::{ChaCha20Poly1305, Key, XChaCha20Poly1305};
use zeroize::{Zeroize, Zeroizing};

use crate::stack::{CALL_WIPE, wipe_stack};
use crate::{CryptoError, KEY_LEN};

/// ChaCha20-Poly1305 (RFC 8439) — чанки медіа.
pub(crate) fn with_chacha<T>(
    derive: impl FnOnce(&mut [u8; KEY_LEN]) -> Result<(), CryptoError>,
    f: impl FnOnce(&ChaCha20Poly1305) -> Result<T, CryptoError>,
) -> Result<T, CryptoError> {
    with_aead(derive, |key| ChaCha20Poly1305::new(<&Key>::from(key)), f)
}

/// XChaCha20-Poly1305 (draft-irtf-cfrg-xchacha-03) — слоти заголовка й `keyring.bin`: nonce
/// 24 Б випадковий на кожен запис, і повтор не страшний на жодній кількості переписів.
pub(crate) fn with_xchacha<T>(
    derive: impl FnOnce(&mut [u8; KEY_LEN]) -> Result<(), CryptoError>,
    f: impl FnOnce(&XChaCha20Poly1305) -> Result<T, CryptoError>,
) -> Result<T, CryptoError> {
    with_aead(derive, |key| XChaCha20Poly1305::new(<&Key>::from(key)), f)
}

fn with_aead<C, T>(
    derive: impl FnOnce(&mut [u8; KEY_LEN]) -> Result<(), CryptoError>,
    make: impl FnOnce(&[u8; KEY_LEN]) -> C,
    f: impl FnOnce(&C) -> Result<T, CryptoError>,
) -> Result<T, CryptoError> {
    let result = aead_call(derive, make, f);
    wipe_stack::<CALL_WIPE>();
    result
}

#[inline(never)]
fn aead_call<C, T>(
    derive: impl FnOnce(&mut [u8; KEY_LEN]) -> Result<(), CryptoError>,
    make: impl FnOnce(&[u8; KEY_LEN]) -> C,
    f: impl FnOnce(&C) -> Result<T, CryptoError>,
) -> Result<T, CryptoError> {
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    derive(&mut key)?;
    let cipher = make(&key);
    f(&cipher)
}

/// Будь-яка помилка стирає буфер викликача цілком: ранні виходи інакше лишали б у ньому
/// відкритий текст, а викликач, що вірить документації, його не стирає (`AUDIT.md` S15).
pub(crate) fn wiped_on_error<B: Zeroize + ?Sized, T>(
    buffer: &mut B,
    f: impl FnOnce(&mut B) -> Result<T, CryptoError>,
) -> Result<T, CryptoError> {
    let result = f(buffer);
    if result.is_err() {
        buffer.zeroize();
    }
    result
}

#[cfg(test)]
#[allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation
)]
mod tests {
    use chacha20poly1305::XNonce;
    use chacha20poly1305::aead::AeadInOut;

    use super::*;
    use crate::testutil::hex;

    // draft-irtf-cfrg-xchacha-03 A.3.1; шифротекст і тег звірено з libsodium
    // `crypto_aead_xchacha20poly1305_ietf_encrypt`.
    #[test]
    fn xchacha_matches_the_draft() {
        let plaintext = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";
        let aad = hex("50515253c0c1c2c3c4c5c6c7");
        let nonce: [u8; 24] = core::array::from_fn(|i| 0x40 + i as u8);
        let derive = |key: &mut [u8; KEY_LEN]| {
            *key = core::array::from_fn(|i| 0x80 + i as u8);
            Ok(())
        };
        let mut buffer = plaintext.to_vec();
        let tag = with_xchacha(derive, |cipher| {
            cipher
                .encrypt_inout_detached(&XNonce::from(nonce), &aad, buffer.as_mut_slice().into())
                .map_err(|_| CryptoError::TooLarge)
        })
        .unwrap();
        assert_eq!(
            buffer,
            hex(concat!(
                "bd6d179d3e83d43b9576579493c0e939572a1700252bfaccbed2902c21396cbb731c7f1b0b4aa6440bf3a82f4eda7e39ae",
                "64c6708c54c216cb96b72e1213b4522f8c9ba40db5d945b11b69b982c1bb9e3f3fac2bc369488f76b2383565d3fff921f9",
                "664c97637da9768812f615c68b13b52e"
            ))
        );
        assert_eq!(tag.as_slice(), hex("c0875924c1c7987947deafd8780acf49"));
        with_xchacha(derive, |cipher| {
            cipher
                .decrypt_inout_detached(
                    &XNonce::from(nonce),
                    &aad,
                    buffer.as_mut_slice().into(),
                    &tag,
                )
                .map_err(|_| CryptoError::Unauthentic)
        })
        .unwrap();
        assert_eq!(buffer, plaintext);
    }

    #[test]
    fn wiped_on_error_wipes_only_on_error() {
        let mut buffer = [0xaau8; 8];
        assert_eq!(wiped_on_error(&mut buffer, |_| Ok(1)), Ok(1));
        assert_eq!(buffer, [0xaa; 8]);
        let failed: Result<(), _> = wiped_on_error(&mut buffer, |_| Err(CryptoError::Malformed));
        assert_eq!(failed, Err(CryptoError::Malformed));
        assert_eq!(buffer, [0; 8]);
    }
}
