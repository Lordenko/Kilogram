//! Діффі — Геллман у групі Telegram: ключ авторизації, пароль 2FA, секретні чати й дзвінки.
//!
//! Замість `num-bigint` і `glass_pumpkin` з upstream — `crypto-bigint` і `crypto-primes`: показники
//! тут секретні (один похідний від пароля 2FA), тож степінь рахується за сталий час, а числа
//! стираються.

use crypto_bigint::modular::{BoxedMontyForm, BoxedMontyParams};
use crypto_bigint::{BoxedUint, Odd};
use crypto_primes::{Flavor, is_prime};
use zeroize::{Zeroize, Zeroizing};

/// Довжина простого числа, елемента групи й показника, у байтах.
pub const DH_LEN: usize = 256;
const BITS: u32 = 2048;

/// Елемент групи чи показник, від старшого байта.
pub type DhNumber = [u8; DH_LEN];

/// Просте число, яке Telegram дає всім (<https://core.telegram.org/mtproto/auth_key>). Перевірене
/// наперед: на незнайомому перевірка простоти триває десяті частки секунди.
pub const TELEGRAM_PRIME: DhNumber = [
    0xC7, 0x1C, 0xAE, 0xB9, 0xC6, 0xB1, 0xC9, 0x04, 0x8E, 0x6C, 0x52, 0x2F, 0x70, 0xF1, 0x3F, 0x73,
    0x98, 0x0D, 0x40, 0x23, 0x8E, 0x3E, 0x21, 0xC1, 0x49, 0x34, 0xD0, 0x37, 0x56, 0x3D, 0x93, 0x0F,
    0x48, 0x19, 0x8A, 0x0A, 0xA7, 0xC1, 0x40, 0x58, 0x22, 0x94, 0x93, 0xD2, 0x25, 0x30, 0xF4, 0xDB,
    0xFA, 0x33, 0x6F, 0x6E, 0x0A, 0xC9, 0x25, 0x13, 0x95, 0x43, 0xAE, 0xD4, 0x4C, 0xCE, 0x7C, 0x37,
    0x20, 0xFD, 0x51, 0xF6, 0x94, 0x58, 0x70, 0x5A, 0xC6, 0x8C, 0xD4, 0xFE, 0x6B, 0x6B, 0x13, 0xAB,
    0xDC, 0x97, 0x46, 0x51, 0x29, 0x69, 0x32, 0x84, 0x54, 0xF1, 0x8F, 0xAF, 0x8C, 0x59, 0x5F, 0x64,
    0x24, 0x77, 0xFE, 0x96, 0xBB, 0x2A, 0x94, 0x1D, 0x5B, 0xCD, 0x1D, 0x4A, 0xC8, 0xCC, 0x49, 0x88,
    0x07, 0x08, 0xFA, 0x9B, 0x37, 0x8E, 0x3C, 0x4F, 0x3A, 0x90, 0x60, 0xBE, 0xE6, 0x7C, 0xF9, 0xA4,
    0xA4, 0xA6, 0x95, 0x81, 0x10, 0x51, 0x90, 0x7E, 0x16, 0x27, 0x53, 0xB5, 0x6B, 0x0F, 0x6B, 0x41,
    0x0D, 0xBA, 0x74, 0xD8, 0xA8, 0x4B, 0x2A, 0x14, 0xB3, 0x14, 0x4E, 0x0E, 0xF1, 0x28, 0x47, 0x54,
    0xFD, 0x17, 0xED, 0x95, 0x0D, 0x59, 0x65, 0xB4, 0xB9, 0xDD, 0x46, 0x58, 0x2D, 0xB1, 0x17, 0x8D,
    0x16, 0x9C, 0x6B, 0xC4, 0x65, 0xB0, 0xD6, 0xFF, 0x9C, 0xA3, 0x92, 0x8F, 0xEF, 0x5B, 0x9A, 0xE4,
    0xE4, 0x18, 0xFC, 0x15, 0xE8, 0x3E, 0xBE, 0xA0, 0xF8, 0x7F, 0xA9, 0xFF, 0x5E, 0xED, 0x70, 0x05,
    0x0D, 0xED, 0x28, 0x49, 0xF4, 0x7B, 0xF9, 0x59, 0xD9, 0x56, 0x85, 0x0C, 0xE9, 0x29, 0x85, 0x1F,
    0x0D, 0x81, 0x15, 0xF6, 0x35, 0xB1, 0x05, 0xEE, 0x2E, 0x4E, 0x15, 0xD0, 0x4B, 0x24, 0x54, 0xBF,
    0x6F, 0x4F, 0xAD, 0xF0, 0x34, 0xB1, 0x04, 0x03, 0x11, 0x9C, 0xD8, 0xE3, 0xB9, 0x2F, 0xCC, 0x5B,
];

/// Доповнює нулями зліва до [`DH_LEN`]. `None` — число довше.
pub fn pad(data: &[u8]) -> Option<DhNumber> {
    let mut out = [0; DH_LEN];
    out[DH_LEN.checked_sub(data.len())?..].copy_from_slice(data);
    Some(out)
}

/// Чи годиться пара (p, g) від сервера: p — безпечне просте рівно на 2048 біт, а g породжує
/// підгрупу простого порядку (p − 1) / 2.
pub fn check_dh_prime(p: &[u8], g: i32) -> bool {
    p.len() == DH_LEN
        && p[0] >= 0x80
        && generates_subgroup(p, g)
        && (p == TELEGRAM_PRIME || is_safe_prime(p))
}

/// Умови на g з <https://core.telegram.org/mtproto/auth_key#presenting-proof-of-work-server-authentication>.
pub(crate) fn generates_subgroup(p: &[u8], g: i32) -> bool {
    let rem = |m: u32| p.iter().fold(0, |r, b| (r * 256 + u32::from(*b)) % m);
    match g {
        2 => rem(8) == 7,
        3 => rem(3) == 2,
        4 => true,
        5 => matches!(rem(5), 1 | 4),
        6 => matches!(rem(24), 19 | 23),
        7 => matches!(rem(7), 3 | 5 | 6),
        _ => false,
    }
}

pub(crate) fn is_safe_prime(p: &[u8]) -> bool {
    is_prime(Flavor::Safe, &BoxedUint::from_be_slice_vartime(p))
}

/// Чи лежить g_a або g_b строго між 2^(2048−64) і p − 2^(2048−64). Цього вимагають Security
/// Guidelines, і воно ж відсіває 0, 1 і p − 1, з якими спільний ключ знав би будь-хто.
pub fn check_dh_range(value: &DhNumber, p: &DhNumber) -> bool {
    let (high, low) = value.split_at(8);
    let high = u64::from_be_bytes(high.try_into().unwrap_or_default());
    let above = high > 1 || (high == 1 && low.iter().any(|b| *b != 0));
    // value + 2^1984 < p, без переповнення.
    let shifted = high.checked_add(1).map(u64::to_be_bytes);
    above && shifted.is_some_and(|high| high.iter().chain(low).lt(p.iter()))
}

/// Арифметика за модулем p.
pub struct Modulus(BoxedMontyParams);

/// Число за модулем p; стирається в `Drop`.
pub(crate) type Residue = Zeroizing<BoxedMontyForm>;

impl Modulus {
    /// `None` — p парне. Простоту перевіряє [`check_dh_prime`].
    pub fn new(p: &DhNumber) -> Option<Self> {
        let p = Odd::new(BoxedUint::from_be_slice_truncated(p, BITS)).into_option()?;
        Some(Self(BoxedMontyParams::new_vartime(p)))
    }

    /// base^exponent mod p. Час не залежить від показника.
    pub fn pow(&self, base: &DhNumber, exponent: &DhNumber) -> Zeroizing<DhNumber> {
        let exponent = Zeroizing::new(BoxedUint::from_be_slice_truncated(exponent, BITS));
        self.bytes(&self.residue(base).pow(&exponent))
    }

    pub(crate) fn residue(&self, value: &[u8]) -> Residue {
        let value = BoxedUint::from_be_slice_truncated(value, BITS);
        Zeroizing::new(BoxedMontyForm::new(value, &self.0))
    }

    pub(crate) fn bytes(&self, value: &BoxedMontyForm) -> Zeroizing<DhNumber> {
        let value = Zeroizing::new(value.retrieve());
        let mut bytes = value.to_be_bytes();
        let mut out = Zeroizing::new([0; DH_LEN]);
        out.copy_from_slice(&bytes);
        bytes.zeroize();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(top: u64, bottom: u8) -> DhNumber {
        let mut n = [0; DH_LEN];
        n[..8].copy_from_slice(&top.to_be_bytes());
        n[DH_LEN - 1] = bottom;
        n
    }

    #[test]
    fn telegram_prime_is_safe() {
        assert!(is_safe_prime(&TELEGRAM_PRIME));
        assert!(check_dh_prime(&TELEGRAM_PRIME, 3));
        // 3 — генератор підгрупи саме цього p, а 2 — ні.
        assert!(!check_dh_prime(&TELEGRAM_PRIME, 2));
        for g in [i32::MIN, -1, 0, 1, 8, i32::MAX] {
            assert!(!check_dh_prime(&TELEGRAM_PRIME, g));
        }
    }

    #[test]
    fn other_numbers_are_refused() {
        // Той самий розмір, але складене.
        let mut p = TELEGRAM_PRIME;
        p[100] ^= 1;
        assert!(!check_dh_prime(&p, 4));
        // Коротше за 2048 біт і довше.
        assert!(!check_dh_prime(&TELEGRAM_PRIME[1..], 4));
        assert!(!check_dh_prime(&[&[0], &TELEGRAM_PRIME[..]].concat(), 4));
        let mut p = TELEGRAM_PRIME;
        p[0] = 0x47;
        assert!(!check_dh_prime(&p, 4));
    }

    #[test]
    fn range() {
        let p = &TELEGRAM_PRIME;
        let top = u64::from_be_bytes(p[..8].try_into().unwrap());
        for bad in [
            number(0, 0),
            number(0, 1),
            number(1, 0),
            number(u64::MAX, 0),
            *p,
        ] {
            assert!(!check_dh_range(&bad, p));
        }
        assert!(check_dh_range(&number(1, 1), p));
        assert!(check_dh_range(&number(2, 0), p));
        // p − 2^1984 — уже ні, а на одиницю менше — так.
        let mut edge = *p;
        edge[..8].copy_from_slice(&(top - 1).to_be_bytes());
        assert!(!check_dh_range(&edge, p));
        edge[DH_LEN - 1] -= 1;
        assert!(check_dh_range(&edge, p));
    }

    #[test]
    fn both_sides_agree() {
        let group = Modulus::new(&TELEGRAM_PRIME).unwrap();
        let g = pad(&[3]).unwrap();
        let (mut a, mut b) = ([0; DH_LEN], [0; DH_LEN]);
        getrandom::fill(&mut a).unwrap();
        getrandom::fill(&mut b).unwrap();
        let (g_a, g_b) = (group.pow(&g, &a), group.pow(&g, &b));
        assert!(check_dh_range(&g_a, &TELEGRAM_PRIME));
        assert_eq!(group.pow(&g_a, &b), group.pow(&g_b, &a));
        assert_eq!(*group.pow(&g, &pad(&[5]).unwrap()), pad(&[243]).unwrap());
        assert_eq!(*group.pow(&g, &pad(&[]).unwrap()), pad(&[1]).unwrap());
    }

    #[test]
    fn even_modulus_is_refused() {
        assert!(Modulus::new(&pad(&[46]).unwrap()).is_none());
        assert!(pad(&[0; DH_LEN + 1]).is_none());
    }
}
