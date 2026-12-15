//! Файл `attempts` v1 — лічильник спроб пароля (ARCHITECTURE.md §4.1). Не зашифрований: його
//! читають до пароля, тож прочитає й підмінить його будь-хто з доступом до диска. Тут — лише
//! кодек; коли чекати й коли стирати, вирішує `kg-vault`.

use crate::CryptoError;
use crate::header::{Reader, Writer, zeros};

/// Довжина файла.
pub const ATTEMPTS_LEN: usize = 64;

const VERSION: u8 = 1;

/// Лічильник невдалих спроб.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Attempts {
    /// Невдачі поспіль, разом зі спробою, що триває.
    pub failures: u32,
    /// Після скількох невдач стерти все; 0 — вимкнено.
    pub erase_after: u32,
    /// Завантаження системи, в якому була остання спроба. Без невдач — нулі.
    pub boot: [u8; 16],
    /// Мілісекунди від того завантаження. Без невдач — нуль.
    pub millis: u64,
}

impl Attempts {
    /// Розбирає файл. Канонічний: успішний `decode(x)` дає `encode() == x`.
    ///
    /// # Errors
    /// [`CryptoError::UnsupportedVersion`]; [`CryptoError::Malformed`] — ненульовий резерв чи час
    /// без невдач.
    pub fn decode(bytes: &[u8; ATTEMPTS_LEN]) -> Result<Self, CryptoError> {
        let mut r = Reader(bytes);
        let [version, reserved @ ..] = *r.take::<4>()?;
        if version != VERSION {
            return Err(CryptoError::UnsupportedVersion);
        }
        zeros(&reserved)?;
        let failures = r.u32()?;
        let erase_after = r.u32()?;
        zeros(r.take::<4>()?)?;
        let boot = *r.take::<16>()?;
        let millis = u64::from_le_bytes(*r.take::<8>()?);
        zeros(r.take::<24>()?)?;
        r.end()?;
        if failures == 0 && (boot, millis) != ([0; 16], 0) {
            return Err(CryptoError::Malformed);
        }
        Ok(Self {
            failures,
            erase_after,
            boot,
            millis,
        })
    }

    /// Байти файла. Час без невдач не пишеться: інакше файл називав би останнє вдале
    /// розблокування.
    #[must_use]
    pub fn encode(&self) -> [u8; ATTEMPTS_LEN] {
        let mut out = [0; ATTEMPTS_LEN];
        let mut w = Writer(&mut out);
        w.put(&[VERSION, 0, 0, 0]);
        w.put(&self.failures.to_le_bytes());
        w.put(&self.erase_after.to_le_bytes());
        if self.failures != 0 {
            w.put(&[0; 4]);
            w.put(&self.boot);
            w.put(&self.millis.to_le_bytes());
        }
        out
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests {
    use super::*;
    use crate::testutil::hex;

    const SAMPLE: Attempts = Attempts {
        failures: 5,
        erase_after: 10,
        boot: [0xab; 16],
        millis: 0x0102_0304,
    };

    #[test]
    fn layout_is_frozen() {
        let expected = [
            "01000000",
            "05000000",
            "0a000000",
            "00000000",
            "abababababababababababababababab",
            "0403020100000000",
            "000000000000000000000000000000000000000000000000",
        ]
        .concat();
        assert_eq!(SAMPLE.encode().to_vec(), hex(&expected));
        assert_eq!(Attempts::decode(&SAMPLE.encode()), Ok(SAMPLE));
    }

    #[test]
    fn time_without_failures_is_neither_written_nor_read() {
        let quiet = Attempts {
            failures: 0,
            ..SAMPLE
        };
        let decoded = Attempts::decode(&quiet.encode()).unwrap();
        assert_eq!((decoded.boot, decoded.millis), ([0; 16], 0));
        assert_eq!(decoded.erase_after, 10);
        let mut bytes = SAMPLE.encode();
        bytes[4] = 0;
        assert_eq!(Attempts::decode(&bytes), Err(CryptoError::Malformed));
    }

    #[test]
    fn every_reserved_byte_is_checked() {
        let bytes = SAMPLE.encode();
        for at in (1..4).chain(12..16).chain(40..64) {
            let mut bad = bytes;
            bad[at] = 1;
            assert_eq!(Attempts::decode(&bad), Err(CryptoError::Malformed));
        }
        let mut newer = bytes;
        newer[0] = 2;
        assert_eq!(
            Attempts::decode(&newer),
            Err(CryptoError::UnsupportedVersion)
        );
    }
}
