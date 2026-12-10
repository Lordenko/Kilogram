/// Padmé: довжина, до якої доповнюють `len` байтів (Nikitin et al., «Reducing Metadata Leakage
/// from Encrypted Files and Communication with PURBs», PoPETs 2019(4), Algorithm 1).
///
/// E = ⌊log₂ L⌋, S = ⌊log₂ E⌋ + 1; нижні E − S бітів довжини обнуляються з округленням угору.
/// Довжина видає O(log log L) бітів замість O(log L), а доповнення — не більше 2^(E−S) − 1 байтів,
/// найбільше 11,6 % при L = 129 (у статті — «at most 12%»). `None` — лише якщо результат не
/// вміщується в `u64`.
#[must_use]
pub fn padme(len: u64) -> Option<u64> {
    if len < 2 {
        return Some(len);
    }
    let e = len.ilog2();
    // e ≥ 1, бо len ≥ 2, тож ilog2 не панікує; S ≤ E для всіх E ≥ 1.
    let s = e.ilog2().checked_add(1)?;
    let mask = 1u64.checked_shl(e.checked_sub(s)?)?.checked_sub(1)?;
    len.checked_add(mask).map(|padded| padded & !mask)
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects, clippy::cast_precision_loss)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_paper_and_the_format_table() {
        for (len, padded) in [
            (0, 0),
            (1, 1),
            (2, 2),
            (8, 8),
            (9, 10),
            (13, 14),
            (129, 144),
            (65_536, 65_536),
            (65_537, 67_584),
            (200_008, 200_704),
            ((1 << 36) + 8, 69_793_218_560),
        ] {
            assert_eq!(padme(len), Some(padded), "padme({len})");
        }
    }

    #[test]
    fn overflow_is_none_not_a_wrap() {
        assert_eq!(padme(u64::MAX), None);
        assert!(padme(u64::MAX - (1 << 40)).is_none());
    }

    #[test]
    fn exhaustive_properties_up_to_a_mebibyte() {
        let mut previous = 0;
        for len in 0..=(1u64 << 20) {
            let padded = padme(len).unwrap();
            assert!(padded >= len);
            assert!(padded >= previous, "monotone at {len}");
            assert_eq!(padme(padded), Some(padded), "idempotent at {len}");
            if len >= 2 {
                let e = len.ilog2();
                let bound = (1u64 << (e - (e.ilog2() + 1))) - 1;
                assert!(padded - len <= bound, "overhead at {len}");
                assert!(
                    ((padded - len) as f64) / (len as f64) <= 0.12,
                    "12 % at {len}"
                );
            }
            previous = padded;
        }
    }
}
