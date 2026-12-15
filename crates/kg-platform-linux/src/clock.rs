//! Час від завантаження системи — для затримки спроб пароля. Не залежить від переведення годинника
//! й рахує сон; `boot_id` відрізняє одне завантаження від іншого.

use std::fs;

use kg_platform::BootTime;

/// Поточний час від завантаження. `None` — `/proc` недоступний чи не того вигляду.
#[must_use]
pub fn boot_time() -> Option<BootTime> {
    let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
    let uptime = fs::read_to_string("/proc/uptime").ok()?;
    Some(BootTime {
        boot: parse_boot_id(&boot)?,
        millis: parse_uptime(&uptime)?,
    })
}

/// UUID у звичайному записі — 16 байтів.
fn parse_boot_id(text: &str) -> Option<[u8; 16]> {
    let digits: Vec<u8> = text.trim().bytes().filter(|b| *b != b'-').collect();
    let (pairs, rest) = digits.as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    let bytes: Option<Vec<u8>> = pairs
        .iter()
        .map(|[hi, lo]| {
            let digit = |b: u8| {
                char::from(b)
                    .to_digit(16)
                    .and_then(|d| u8::try_from(d).ok())
            };
            Some(digit(*hi)? << 4 | digit(*lo)?)
        })
        .collect();
    bytes?.try_into().ok()
}

/// Перше поле — секунди від завантаження з двома знаками після крапки.
fn parse_uptime(text: &str) -> Option<u64> {
    let (seconds, hundredths) = text.split_whitespace().next()?.split_once('.')?;
    if hundredths.len() != 2 {
        return None;
    }
    let seconds: u64 = seconds.parse().ok()?;
    let hundredths: u64 = hundredths.parse().ok()?;
    seconds.checked_mul(1000)?.checked_add(hundredths * 10)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_clock_moves_forward_within_one_boot() {
        let a = boot_time().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        let b = boot_time().unwrap();
        assert_eq!(a.boot, b.boot);
        assert_ne!(a.boot, [0; 16]);
        assert!(b.millis > a.millis);
    }

    #[test]
    fn foreign_shapes_are_rejected() {
        let id = "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0\n";
        assert_eq!(parse_boot_id(id).unwrap()[..3], [0x0f, 0x1e, 0x2d]);
        for bad in [
            "",
            "0f",
            "zz1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0",
            "0f1e2d3c4",
        ] {
            assert_eq!(parse_boot_id(bad), None);
        }
        assert_eq!(parse_uptime("35.07 120.00\n"), Some(35_070));
        for bad in [
            "",
            "35",
            "35.1 2",
            "x.00",
            "-1.00",
            "99999999999999999999.00",
        ] {
            assert_eq!(parse_uptime(bad), None);
        }
    }
}
