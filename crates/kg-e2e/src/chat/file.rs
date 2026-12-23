//! Файл секретного чату: сервер тримає лише шифротекст, а ключ їде в самому повідомленні
//! (<https://core.telegram.org/api/end-to-end#sending-encrypted-files>).
//!
//! AES-IGE зчіплює блоки, тож файл іде шматками лише підряд: стан — два останні блоки. Цілості режим
//! не доводить, а протокол її не обіцяє: сервер міг би зіпсувати байти, але не підібрати їх.

use grammers_crypto::aes::{ige_decrypt, ige_encrypt};
use kg_crypto::{CryptoError, Entropy, wipe_call_stack};
use md5::{Digest, Md5};

/// Довжина блока: шматок файла, крім останнього, ділиться на неї.
pub const FILE_BLOCK: usize = 16;

/// Ключ файла. У повідомленні його бачить лише співрозмовник, а сервер — лише шифротекст.
#[derive(Clone, PartialEq, Eq)]
pub struct FileKey {
    /// Ключ AES-256-IGE.
    pub key: [u8; 32],
    /// Початковий вектор; посеред файла — стан.
    pub iv: [u8; 32],
}

impl FileKey {
    /// Новий ключ: на кожне повідомлення свій. Обірване вивантаження того самого повідомлення
    /// починається спочатку з ним же: сервер бачить ті самі байти.
    ///
    /// # Errors
    /// [`CryptoError`] — немає випадковості.
    pub fn new(entropy: &mut dyn Entropy) -> Result<Self, CryptoError> {
        let (mut key, mut iv) = ([0; 32], [0; 32]);
        entropy.fill(&mut key)?;
        entropy.fill(&mut iv)?;
        Ok(Self { key, iv })
    }

    /// Відбиток, за яким обидві сторони бачать, що ключ — від цього файла. Лише від початкового
    /// вектора.
    #[must_use]
    pub fn fingerprint(&self) -> i32 {
        let digest = Md5::new().chain_update(self.key).chain_update(self.iv);
        let digest: [u8; 16] = digest.finalize().into();
        let [a, b, c, d, e, f, g, h, ..] = digest;
        i32::from_le_bytes([a ^ e, b ^ f, c ^ g, d ^ h])
    }

    /// Шифрує наступний шматок. `false` — довжина не ділиться на блок; тоді нічого не змінено.
    #[must_use]
    pub fn seal(&mut self, part: &mut [u8]) -> bool {
        let Some(plain) = last(part) else {
            return false;
        };
        ige_encrypt(part, &self.key, &self.iv);
        wipe_call_stack();
        self.chain(last(part).unwrap_or(plain), plain);
        true
    }

    /// Розшифровує наступний шматок; як [`seal`](Self::seal).
    #[must_use]
    pub fn open(&mut self, part: &mut [u8]) -> bool {
        let Some(sealed) = last(part) else {
            return false;
        };
        ige_decrypt(part, &self.key, &self.iv);
        wipe_call_stack();
        self.chain(sealed, last(part).unwrap_or(sealed));
        true
    }

    /// Далі зчіплюється з цими двома блоками.
    fn chain(&mut self, sealed: [u8; FILE_BLOCK], plain: [u8; FILE_BLOCK]) {
        let (first, second) = self.iv.split_at_mut(FILE_BLOCK);
        first.copy_from_slice(&sealed);
        second.copy_from_slice(&plain);
    }
}

fn last(part: &[u8]) -> Option<[u8; FILE_BLOCK]> {
    let whole = part.len().is_multiple_of(FILE_BLOCK);
    part.last_chunk().copied().filter(|_| whole)
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn key() -> FileKey {
        FileKey {
            key: std::array::from_fn(|i| u8::try_from(i).unwrap()),
            iv: std::array::from_fn(|i| u8::try_from(i).unwrap() | 0x80),
        }
    }

    #[test]
    fn parts_are_one_file() {
        let plain: Vec<u8> = (0..80_u8).collect();
        let mut whole = plain.clone();
        assert!(key().seal(&mut whole));
        let (mut parts, mut sealing) = (plain.clone(), key());
        for part in parts.chunks_mut(32) {
            assert!(sealing.seal(part));
        }
        assert_eq!(parts, whole);
        let mut opening = key();
        for part in parts.chunks_mut(48) {
            assert!(opening.open(part));
        }
        assert_eq!(parts, plain);
    }

    #[test]
    fn a_broken_length_changes_nothing() {
        let mut key = key();
        let (mut part, before) = ([7; 17], key.clone());
        assert!(!key.seal(&mut part) && !key.open(&mut part) && !key.open(&mut []));
        assert!(part == [7; 17] && key == before);
    }

    /// Числа — з `hashlib` Python: `md5(key + iv)`, перші чотири байти XOR наступні.
    #[test]
    fn the_fingerprint_is_the_one_others_count() {
        assert_eq!(key().fingerprint(), FINGERPRINT);
    }

    const FINGERPRINT: i32 = -101_431_311;
}
