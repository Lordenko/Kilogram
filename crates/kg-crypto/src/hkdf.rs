//! HMAC-SHA256 (RFC 2104) і HKDF-SHA256 (RFC 5869) поверх `sha2`.
//!
//! Свої, а не з крейтів `hmac` і `hkdf`: ті лишають на стеку без стирання блок ключа, змішаний з
//! ipad і opad, PRK після Extract і кожен T(i) — тобто сам виведений ключ (`AUDIT.md` S8). Тут
//! ці значення лежать у буферах, що стираються в `Drop`, стан SHA-256 стирає фіча `zeroize`, а
//! кадри після виклику накриває [`crate::stack::wipe_stack`]. Збіг зі стандартом — вектори
//! RFC 4231 і RFC 5869 у тестах.

use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::CryptoError;
use crate::stack::{CALL_WIPE, wipe_stack};

/// Блок SHA-256.
const BLOCK: usize = 64;
/// Вихід SHA-256.
const HASH: usize = 32;
/// Найдовший вихід HKDF: 255 блоків по 32 Б (RFC 5869 §2.3).
const MAX_OKM: usize = 8_160;
const IPAD: u8 = 0x36;
const OPAD: u8 = 0x5c;

/// HMAC-SHA256 з ключем, уже змішаним в обидва стани. Стани SHA-256 стираються в `Drop`
/// (фіча `zeroize` у `sha2`).
struct HmacSha256 {
    inner: Sha256,
    outer: Sha256,
}

impl HmacSha256 {
    fn new(key: &[u8]) -> Self {
        // K0 (RFC 2104): ключ, доповнений нулями до блока, а довший за блок — спершу хешований.
        let mut pad = Zeroizing::new([0u8; BLOCK]);
        match pad.get_mut(..key.len()) {
            Some(head) => head.copy_from_slice(key),
            None => {
                if let Some(head) = pad.first_chunk_mut::<HASH>() {
                    Sha256::new_with_prefix(key).finalize_into(head.into());
                }
            }
        }
        pad.iter_mut().for_each(|b| *b ^= IPAD);
        let inner = Sha256::new_with_prefix(pad.as_slice());
        pad.iter_mut().for_each(|b| *b ^= IPAD ^ OPAD);
        let outer = Sha256::new_with_prefix(pad.as_slice());
        Self { inner, outer }
    }

    fn update(&mut self, data: &[u8]) {
        self.inner.update(data);
    }

    fn finalize_into(self, out: &mut [u8; HASH]) {
        let Self { inner, mut outer } = self;
        let mut inner_hash = Zeroizing::new([0u8; HASH]);
        inner.finalize_into((&mut *inner_hash).into());
        outer.update(inner_hash.as_slice());
        outer.finalize_into(out.into());
    }
}

/// HKDF-SHA256 (RFC 5869): Extract із сіллю, потім Expand у `out`. Порожня сіль — те саме, що
/// 32 нульові байти (§2.2). `ikm` і `info` — частини, що йдуть підряд: `P ‖ H_hw` не треба
/// склеювати в ще один буфер із секретом.
///
/// # Errors
/// [`CryptoError::TooLarge`] — `out` довший за 255 блоків.
pub(crate) fn hkdf_sha256(
    salt: &[u8],
    ikm: &[&[u8]],
    info: &[&[u8]],
    out: &mut [u8],
) -> Result<(), CryptoError> {
    let result = extract_expand(salt, ikm, info, out);
    wipe_stack::<CALL_WIPE>();
    result
}

/// HKDF-Expand (RFC 5869 §2.3) з готового PRK — ключа, уже рівномірного: KEK для ключів слотів,
/// MK для ключа `keyring.bin` (§3.3: Extract тут нічого не додає).
///
/// # Errors
/// [`CryptoError::TooLarge`] — `out` довший за 255 блоків.
pub(crate) fn hkdf_expand_sha256(
    prk: &[u8; HASH],
    info: &[&[u8]],
    out: &mut [u8],
) -> Result<(), CryptoError> {
    let result = expand(prk, info, out);
    wipe_stack::<CALL_WIPE>();
    result
}

/// HMAC-SHA256 (RFC 2104) над частинами `data`, що йдуть підряд. Ключ — лише окремо виведений
/// для HMAC: ключ, що слугує PRK для HKDF, ніколи не буває ключем HMAC над даними викликача —
/// T(1) = HMAC(PRK, info ‖ 0x01), і дані виду `info ‖ 0x01` дали б виведений ключ.
pub(crate) fn hmac_sha256(key: &[u8; HASH], data: &[&[u8]], out: &mut [u8; HASH]) {
    hmac_call(key, data, out);
    wipe_stack::<CALL_WIPE>();
}

/// HMAC без стирання стека — для циклу з багатьох викликів під одним ключем (потік перестановок
/// контейнера). Викликач стирає стек сам, один раз після циклу.
#[inline(never)]
pub(crate) fn hmac_call(key: &[u8; HASH], data: &[&[u8]], out: &mut [u8; HASH]) {
    let mut mac = HmacSha256::new(key);
    data.iter().for_each(|part| mac.update(part));
    mac.finalize_into(out);
}

#[inline(never)]
fn extract_expand(
    salt: &[u8],
    ikm: &[&[u8]],
    info: &[&[u8]],
    out: &mut [u8],
) -> Result<(), CryptoError> {
    if out.len() > MAX_OKM {
        return Err(CryptoError::TooLarge);
    }
    let mut prk = Zeroizing::new([0u8; HASH]);
    let mut extract = HmacSha256::new(salt);
    ikm.iter().for_each(|part| extract.update(part));
    extract.finalize_into(&mut prk);
    expand(&prk, info, out)
}

#[inline(never)]
fn expand(prk: &[u8; HASH], info: &[&[u8]], out: &mut [u8]) -> Result<(), CryptoError> {
    if out.len() > MAX_OKM {
        return Err(CryptoError::TooLarge);
    }
    // T(0) порожній; T(i) = HMAC(PRK, T(i−1) ‖ info ‖ i).
    let mut block = Zeroizing::new([0u8; HASH]);
    let mut previous: &[u8] = &[];
    for (chunk, counter) in out.chunks_mut(HASH).zip(1..=u8::MAX) {
        let mut mac = HmacSha256::new(prk);
        mac.update(previous);
        info.iter().for_each(|part| mac.update(part));
        mac.update(&[counter]);
        mac.finalize_into(&mut block);
        chunk.copy_from_slice(block.get(..chunk.len()).ok_or(CryptoError::TooLarge)?);
        previous = &*block;
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use crate::testutil::hex;

    fn hmac(key: &[u8], data: &[u8]) -> [u8; HASH] {
        let mut out = [0u8; HASH];
        let mut mac = HmacSha256::new(key);
        mac.update(data);
        mac.finalize_into(&mut out);
        out
    }

    // RFC 4231 §4, випадки 1–3 і 6: ключ, доповнений нулями до блока, і ключ, довший за блок
    // (131 Б, спершу хешується). Ключ рівно в блок (64 Б) — звірено з Python `hmac`.
    #[test]
    fn hmac_matches_rfc4231() {
        for (key, data, expected) in [
            (
                hex("0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b"),
                b"Hi There".to_vec(),
                "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7",
            ),
            (
                b"Jefe".to_vec(),
                b"what do ya want for nothing?".to_vec(),
                "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843",
            ),
            (
                vec![0xaa; 20],
                vec![0xdd; 50],
                "773ea91e36800e46854db8ebd09181a72959098b3ef8c122d9635514ced565fe",
            ),
            (
                (0..64).collect(),
                b"block-sized key".to_vec(),
                "c778b31e07b7ed445b7518ca555e0479e655ab70c89afbd255a28579056fbd0c",
            ),
            (
                (0..65).collect(),
                b"block-sized key".to_vec(),
                "c7b1d196e9b4fdd7736591757ace44623dc454b6949d21b8bbc26edb8f5389cf",
            ),
            (
                vec![0xaa; 131],
                b"Test Using Larger Than Block-Size Key - Hash Key First".to_vec(),
                "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54",
            ),
        ] {
            assert_eq!(hmac(&key, &data).as_slice(), hex(expected));
        }
    }

    // RFC 5869, додаток A: A.1 — звичайний, A.2 — довгі входи, A.3 — порожні сіль і info.
    #[test]
    fn hkdf_matches_rfc5869() {
        let ikm22 = [0x0b; 22];
        let salt: Vec<u8> = (0x00..=0x0c).collect();
        let info: Vec<u8> = (0xf0..=0xf9).collect();
        let mut okm = [0u8; 42];
        hkdf_sha256(&salt, &[&ikm22], &[&info], &mut okm).unwrap();
        assert_eq!(
            okm.as_slice(),
            hex(
                "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865"
            )
        );

        let ikm: Vec<u8> = (0x00..=0x4f).collect();
        let salt: Vec<u8> = (0x60..=0xaf).collect();
        let info: Vec<u8> = (0xb0..=0xff).collect();
        let mut okm = [0u8; 82];
        hkdf_sha256(&salt, &[&ikm], &[&info], &mut okm).unwrap();
        assert_eq!(
            okm.as_slice(),
            hex(concat!(
                "b11e398dc80327a1c8e7f78c596a49344f012eda2d4efad8a050cc4c19afa97c",
                "59045a99cac7827271cb41c65e590e09da3275600c2f09b8367793a9aca3db71",
                "cc30c58179ec3e87c14c01d5c1f3434f1d87"
            ))
        );

        let mut okm = [0u8; 42];
        hkdf_sha256(&[], &[&ikm22], &[], &mut okm).unwrap();
        assert_eq!(
            okm.as_slice(),
            hex(
                "8da4e775a563c18f715f802a063c5a31b8a11f5c5ee1879ec3454e5f3c738d2d9d201395faa4b61a96c8"
            )
        );
    }

    // RFC 5869 A.1, лише Expand: PRK зі стандарту дає той самий OKM. Частини ikm і info — те саме,
    // що склеєні.
    #[test]
    fn expand_and_parts_match_rfc5869() {
        let prk: [u8; HASH] =
            hex("077709362c2e32df0ddc3f0dc47bba6390b6c73bb50f9c3122ec844ad7c2b3e5")
                .try_into()
                .unwrap();
        let info: Vec<u8> = (0xf0..=0xf9).collect();
        let mut okm = [0u8; 42];
        hkdf_expand_sha256(&prk, &[&info[..3], &info[3..]], &mut okm).unwrap();
        assert_eq!(
            okm.as_slice(),
            hex(
                "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865"
            )
        );
        let salt: Vec<u8> = (0x00..=0x0c).collect();
        let mut split = [0u8; 42];
        hkdf_sha256(
            &salt,
            &[&[0x0b; 10], &[], &[0x0b; 12]],
            &[&info],
            &mut split,
        )
        .unwrap();
        assert_eq!(split, okm);
        let mut too_long = vec![0u8; MAX_OKM + 1];
        assert_eq!(
            hkdf_expand_sha256(&prk, &[], &mut too_long),
            Err(CryptoError::TooLarge)
        );
    }

    #[test]
    fn hkdf_length_limit() {
        let mut most = vec![0u8; MAX_OKM];
        assert_eq!(hkdf_sha256(&[1], &[&[2]], &[&[3]], &mut most), Ok(()));
        // Останній блок — T(255): лічильник не переповнюється.
        assert!(most[MAX_OKM - HASH..].iter().any(|b| *b != 0));
        let mut too_long = vec![0u8; MAX_OKM + 1];
        assert_eq!(
            hkdf_sha256(&[1], &[&[2]], &[&[3]], &mut too_long),
            Err(CryptoError::TooLarge)
        );
        let mut empty = [0u8; 0];
        assert_eq!(hkdf_sha256(&[1], &[&[2]], &[&[3]], &mut empty), Ok(()));
    }
}
