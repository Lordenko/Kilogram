//! HPKE (RFC 9180) в одному виді: base mode, DHKEM(X25519, HKDF-SHA256), HKDF-SHA256,
//! ChaCha20-Poly1305, один запис на ключ. Так заблоковане ядро запечатує те, що саме прочитати вже
//! не може (`ARCHITECTURE.md` §5, вхідна скринька).
//!
//! Base mode не каже, **хто** запечатав: відкритий ключ може знати й інший. Відкрите звідси —
//! недовірені байти.
//!
//! Свій, а не з крейта `hpke`: той лишає PRK і ключі на стеку, як і `hkdf` (`AUDIT.md` S14). Збіг зі
//! стандартом — вектори RFC 9180 A.2.1 у тестах.

use chacha20poly1305::aead::AeadInOut;
use chacha20poly1305::{Nonce, Tag};
use curve25519_dalek::MontgomeryPoint;
use curve25519_dalek::constants::X25519_BASEPOINT;
use zeroize::{Zeroize, Zeroizing};

use crate::aead::{wiped_on_error, with_chacha};
use crate::hkdf::{hkdf_expand_sha256, hmac_call};
use crate::stack::{CALL_WIPE, wipe_stack};
use crate::{CryptoError, Entropy, KEY_LEN};

/// Одноразовий відкритий ключ при записі.
pub const ENC_LEN: usize = 32;
/// Тег AEAD.
pub const HPKE_TAG_LEN: usize = 16;

const NONCE_LEN: usize = 12;
const VERSION: &[u8] = b"HPKE-v1";
/// `"KEM" ‖ 0x0020`: DHKEM(X25519, HKDF-SHA256).
const KEM: &[u8] = b"KEM\x00\x20";
/// `"HPKE" ‖ 0x0020 ‖ 0x0001 ‖ 0x0003`.
const SUITE: &[u8] = b"HPKE\x00\x20\x00\x01\x00\x03";
const MODE_BASE: u8 = 0;
/// Extract без солі: у RFC 5869 це 32 нулі.
const NO_SALT: [u8; KEY_LEN] = [0; KEY_LEN];

/// Що лежить поруч із шифротекстом.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Sealed {
    /// Одноразовий відкритий ключ.
    pub enc: [u8; ENC_LEN],
    /// Тег.
    pub tag: [u8; HPKE_TAG_LEN],
}

/// Відкритий ключ до секретного.
pub fn hpke_public(secret: &[u8; KEY_LEN]) -> [u8; ENC_LEN] {
    let public = public_call(secret);
    wipe_stack::<CALL_WIPE>();
    public
}

#[inline(never)]
fn public_call(secret: &[u8; KEY_LEN]) -> [u8; ENC_LEN] {
    X25519_BASEPOINT.mul_clamped(*secret).to_bytes()
}

/// Шифрує `buffer` на місці для власника `public`.
///
/// # Errors
/// [`CryptoError::Entropy`]; [`CryptoError::Malformed`] — `public` не з кривої, і секрет із ним був
/// би відомий усім.
pub fn hpke_seal(
    public: &[u8; ENC_LEN],
    info: &[u8],
    aad: &[u8],
    buffer: &mut [u8],
    entropy: &mut impl Entropy,
) -> Result<Sealed, CryptoError> {
    let mut ephemeral = Zeroizing::new([0; KEY_LEN]);
    entropy.fill(&mut *ephemeral)?;
    seal_with(&ephemeral, public, info, aad, buffer)
}

fn seal_with(
    ephemeral: &[u8; KEY_LEN],
    public: &[u8; ENC_LEN],
    info: &[u8],
    aad: &[u8],
    buffer: &mut [u8],
) -> Result<Sealed, CryptoError> {
    let enc = hpke_public(ephemeral);
    let mut dh = Zeroizing::new([0; KEY_LEN]);
    exchange(ephemeral, public, &mut dh)?;
    let mut nonce = Zeroizing::new([0; NONCE_LEN]);
    let mut key = Zeroizing::new([0; KEY_LEN]);
    schedule(&dh, [&enc, public], info, &mut key, &mut nonce)?;
    let tag = with_chacha(copy(&key), |cipher| {
        cipher
            .encrypt_inout_detached(&Nonce::from(*nonce), aad, buffer.into())
            .map_err(|_| CryptoError::TooLarge)
    })?;
    Ok(Sealed {
        enc,
        tag: tag.into(),
    })
}

/// Відкриває `buffer` на місці. За помилки буфер стерто.
///
/// # Errors
/// [`CryptoError::Unauthentic`] — запечатано не для цього ключа або змінено.
pub fn hpke_open(
    secret: &[u8; KEY_LEN],
    sealed: &Sealed,
    info: &[u8],
    aad: &[u8],
    buffer: &mut [u8],
) -> Result<(), CryptoError> {
    wiped_on_error(buffer, |buffer| {
        let public = hpke_public(secret);
        let mut dh = Zeroizing::new([0; KEY_LEN]);
        exchange(secret, &sealed.enc, &mut dh).map_err(|_| CryptoError::Unauthentic)?;
        let mut nonce = Zeroizing::new([0; NONCE_LEN]);
        let mut key = Zeroizing::new([0; KEY_LEN]);
        schedule(&dh, [&sealed.enc, &public], info, &mut key, &mut nonce)?;
        with_chacha(copy(&key), |cipher| {
            let tag = Tag::from(sealed.tag);
            cipher
                .decrypt_inout_detached(&Nonce::from(*nonce), aad, buffer.into(), &tag)
                .map_err(|_| CryptoError::Unauthentic)
        })
    })
}

/// Ключ і nonce виводяться разом, тож шифр бере готовий ключ.
fn copy(key: &[u8; KEY_LEN]) -> impl FnOnce(&mut [u8; KEY_LEN]) -> Result<(), CryptoError> {
    |to| {
        to.copy_from_slice(key);
        Ok(())
    }
}

/// X25519 (RFC 7748). Нуль у відповіді — точка малого порядку: такий секрет не секрет (RFC 9180
/// §7.1.4).
fn exchange(
    secret: &[u8; KEY_LEN],
    public: &[u8; ENC_LEN],
    out: &mut [u8; KEY_LEN],
) -> Result<(), CryptoError> {
    exchange_call(secret, public, out);
    wipe_stack::<CALL_WIPE>();
    let any = out.iter().fold(0, |any, byte| any | byte);
    if any == 0 {
        return Err(CryptoError::Malformed);
    }
    Ok(())
}

#[inline(never)]
fn exchange_call(secret: &[u8; KEY_LEN], public: &[u8; ENC_LEN], out: &mut [u8; KEY_LEN]) {
    let mut shared = MontgomeryPoint(*public).mul_clamped(*secret);
    out.copy_from_slice(shared.as_bytes());
    shared.zeroize();
}

/// Ключ і nonce єдиного запису: `ExtractAndExpand` з §4.1 і `KeySchedule` з §5.1.
fn schedule(
    dh: &[u8; KEY_LEN],
    [enc, public]: [&[u8; ENC_LEN]; 2],
    info: &[u8],
    key: &mut [u8; KEY_LEN],
    nonce: &mut [u8; NONCE_LEN],
) -> Result<(), CryptoError> {
    let mut prk = Zeroizing::new([0; KEY_LEN]);
    extract(&NO_SALT, KEM, b"eae_prk", dh, &mut prk);
    let mut shared = Zeroizing::new([0; KEY_LEN]);
    expand(&prk, KEM, b"shared_secret", &[enc, public], &mut *shared)?;

    // Наперед домовленого ключа (psk) немає, але його порожні поля входять у контекст.
    let mut psk = [0; KEY_LEN];
    extract(&NO_SALT, SUITE, b"psk_id_hash", &[], &mut psk);
    let mut purpose = [0; KEY_LEN];
    extract(&NO_SALT, SUITE, b"info_hash", info, &mut purpose);
    let context: [&[u8]; 3] = [&[MODE_BASE], &psk, &purpose];
    extract(&shared, SUITE, b"secret", &[], &mut prk);
    expand(&prk, SUITE, b"key", &context, key)?;
    expand(&prk, SUITE, b"base_nonce", &context, nonce)
}

/// `LabeledExtract` (§4). Extract — це HMAC із сіллю замість ключа.
fn extract(
    salt: &[u8; KEY_LEN],
    suite: &[u8],
    label: &[u8],
    input: &[u8],
    out: &mut [u8; KEY_LEN],
) {
    hmac_call(salt, &[VERSION, suite, label, input], out);
    wipe_stack::<CALL_WIPE>();
}

/// `LabeledExpand` (§4).
fn expand(
    prk: &[u8; KEY_LEN],
    suite: &[u8],
    label: &[u8],
    info: &[&[u8]],
    out: &mut [u8],
) -> Result<(), CryptoError> {
    let len = u16::try_from(out.len()).map_err(|_| CryptoError::TooLarge)?;
    let len = len.to_be_bytes();
    let head: [&[u8]; 4] = [&len, VERSION, suite, label];
    let parts: Vec<&[u8]> = head.iter().chain(info).copied().collect();
    hkdf_expand_sha256(prk, &parts, out)
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests {
    use super::*;
    use crate::OsEntropy;
    use crate::testutil::hex;

    fn key(text: &str) -> [u8; KEY_LEN] {
        hex(text).try_into().unwrap()
    }

    const TEXT: &str = "4265617574792069732074727574682c20747275746820626561757479";
    const INFO: &str = "4f6465206f6e2061204772656369616e2055726e";
    const AAD: &[u8] = b"Count-0";

    // RFC 7748 §6.1: ключі Аліси й Боба та їхній спільний секрет.
    #[test]
    fn x25519_matches_rfc7748() {
        let a = key("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a");
        let b = key("5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb");
        let (pk_a, pk_b) = (hpke_public(&a), hpke_public(&b));
        assert_eq!(
            pk_a,
            key("8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a")
        );
        assert_eq!(
            pk_b,
            key("de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f")
        );
        let shared = key("4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742");
        for (secret, public) in [(&a, &pk_b), (&b, &pk_a)] {
            let mut out = [0; KEY_LEN];
            exchange(secret, public, &mut out).unwrap();
            assert_eq!(out, shared);
        }
    }

    // RFC 9180 A.2.1 і A.2.1.1, номер 0.
    #[test]
    fn matches_rfc9180() {
        let ephemeral = key("f4ec9b33b792c372c1d2c2063507b684ef925b8c75a42dbcbf57d63ccd381600");
        let secret = key("8057991eef8f1f1af18f4a9491d16a1ce333f695d4db8e38da75975c4478e0fb");
        let public = key("4310ee97d88cc1f088a5576c77ab0cf5c3ac797f3d95139c6c84b5429c59662a");
        assert_eq!(hpke_public(&secret), public);
        let mut buffer = hex(TEXT);
        let sealed = seal_with(&ephemeral, &public, &hex(INFO), AAD, &mut buffer).unwrap();
        assert_eq!(
            sealed.enc,
            key("1afa08d3dec047a643885163f1180476fa7ddb54c6a8029ea33f95796bf2ac4a")
        );
        let expected = hex(concat!(
            "1c5250d8034ec2b784ba2cfd69dbdb8af406cfe3ff938e131f0def8c8b60b4db",
            "21993c62ce81883d2dd1b51a28"
        ));
        assert_eq!([&buffer[..], &sealed.tag].concat(), expected);
        hpke_open(&secret, &sealed, &hex(INFO), AAD, &mut buffer).unwrap();
        assert_eq!(buffer, hex(TEXT));
    }

    #[test]
    fn only_the_owner_opens_what_was_sealed() {
        let secret = [7; KEY_LEN];
        let public = hpke_public(&secret);
        let mut buffer = *b"text";
        let sealed = hpke_seal(&public, b"info", b"aad", &mut buffer, &mut OsEntropy).unwrap();
        let mut bad_enc = sealed;
        bad_enc.enc[0] ^= 1;
        let mut bad_tag = sealed;
        bad_tag.tag[0] ^= 1;
        let mut low = sealed;
        low.enc = [0; ENC_LEN];
        for (secret, sealed, info, aad) in [
            ([8; KEY_LEN], sealed, &b"info"[..], &b"aad"[..]),
            (secret, bad_enc, b"info", b"aad"),
            (secret, bad_tag, b"info", b"aad"),
            (secret, low, b"info", b"aad"),
            (secret, sealed, b"other", b"aad"),
            (secret, sealed, b"info", b"other"),
        ] {
            let mut buffer = buffer;
            let opened = hpke_open(&secret, &sealed, info, aad, &mut buffer);
            assert_eq!(opened, Err(CryptoError::Unauthentic));
            assert_eq!(buffer, [0; 4]);
        }
        hpke_open(&secret, &sealed, b"info", b"aad", &mut buffer).unwrap();
        assert_eq!(&buffer, b"text");
    }

    #[test]
    fn a_key_everybody_knows_the_answer_to_is_refused() {
        // Точки малого порядку: 0, 1 і p − 1 (RFC 7748 §7).
        let mut one = [0; ENC_LEN];
        one[0] = 1;
        let mut minus = [0xff; ENC_LEN];
        minus[0] = 0xec;
        minus[31] = 0x7f;
        for public in [[0; ENC_LEN], one, minus] {
            let sealed = hpke_seal(&public, b"", b"", &mut [1; 4], &mut OsEntropy);
            assert_eq!(sealed.err(), Some(CryptoError::Malformed));
        }
    }
}
