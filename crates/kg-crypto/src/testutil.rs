//! Помічники тестів: hex без окремої dev-залежності й детермінована ентропія для векторів.

use crate::{CryptoError, Entropy};

/// Байти з hex-рядка.
pub(crate) fn hex(s: &str) -> Vec<u8> {
    assert!(s.len().is_multiple_of(2), "odd hex");
    s.as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

/// Ентропія, що віддає задані байти по колу: вектори формату не залежать від випадку.
pub(crate) struct FixedEntropy {
    bytes: Vec<u8>,
    at: usize,
}

impl FixedEntropy {
    pub(crate) fn new(bytes: &[u8]) -> Self {
        assert!(!bytes.is_empty());
        Self {
            bytes: bytes.to_vec(),
            at: 0,
        }
    }
}

impl Entropy for FixedEntropy {
    #[allow(clippy::arithmetic_side_effects, clippy::indexing_slicing)]
    fn fill(&mut self, out: &mut [u8]) -> Result<(), CryptoError> {
        for byte in out {
            *byte = self.bytes[self.at % self.bytes.len()];
            self.at += 1;
        }
        Ok(())
    }
}

/// Ентропія, якої ОС не дала.
pub(crate) struct BrokenEntropy;

impl Entropy for BrokenEntropy {
    fn fill(&mut self, _: &mut [u8]) -> Result<(), CryptoError> {
        Err(CryptoError::Entropy)
    }
}
