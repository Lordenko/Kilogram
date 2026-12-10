use crate::CryptoError;

/// Джерело випадкових байтів для солей, nonce і ключів. Трейт, а не прямий виклик ОС: тести
/// формату підставляють детерміноване джерело, щоб вектори не залежали від випадку.
pub trait Entropy {
    /// Заповнює `out` випадковими байтами.
    ///
    /// # Errors
    /// [`CryptoError::Entropy`], якщо джерело не дало байтів: тоді `out` не можна використовувати.
    fn fill(&mut self, out: &mut [u8]) -> Result<(), CryptoError>;
}

/// Ентропія ОС: `getrandom(2)` на Linux і Android, `ProcessPrng` на Windows.
#[derive(Clone, Copy, Debug, Default)]
pub struct OsEntropy;

impl Entropy for OsEntropy {
    fn fill(&mut self, out: &mut [u8]) -> Result<(), CryptoError> {
        getrandom::fill(out).map_err(|_| CryptoError::Entropy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn os_entropy_fills_the_buffer() {
        let mut a = [0u8; 32];
        let mut b = [0u8; 32];
        OsEntropy.fill(&mut a).unwrap();
        OsEntropy.fill(&mut b).unwrap();
        assert_ne!(a, [0u8; 32]);
        assert_ne!(a, b);
    }
}
