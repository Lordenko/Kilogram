//! Час від завантаження системи — для затримки спроб пароля. Не залежить від переведення годинника
//! й рахує сон; `boot_id` відрізняє одне завантаження від іншого. Тут же — [`SleepWatch`]: сон,
//! про який logind не сказав.

use std::fs;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::time::Duration;

use kg_platform::BootTime;
use rustix::io::Errno;
use rustix::time::{
    ClockId, Itimerspec, TimerfdClockId, TimerfdFlags, TimerfdTimerFlags, Timespec, clock_gettime,
    timerfd_create, timerfd_settime,
};

/// Стільки годинники розходяться лише уві сні.
const SLEPT: Duration = Duration::from_millis(500);

/// Помічає сон після пробудження: `BOOTTIME` його рахує, а `MONOTONIC` — ні. Запасний шлях для
/// системи без logind і для сигналу, що загубився в черзі (`AUDIT.md` D33).
///
/// Дескриптор — таймер, який ОС скасовує, коли годинник стрибає, зокрема після сну: він будить
/// цикл ядра одразу, а не з наступною подією.
#[derive(Debug)]
pub struct SleepWatch {
    timer: OwnedFd,
    asleep: Duration,
}

impl SleepWatch {
    /// Починає стежити.
    pub fn new() -> std::io::Result<Self> {
        let flags = TimerfdFlags::CLOEXEC | TimerfdFlags::NONBLOCK;
        let watch = Self {
            timer: timerfd_create(TimerfdClockId::Realtime, flags)?,
            asleep: asleep(),
        };
        watch.arm()?;
        Ok(watch)
    }

    /// Чи спала система від попереднього виклику.
    pub fn slept(&mut self) -> std::io::Result<bool> {
        match rustix::io::read(&self.timer, &mut [0; 8]) {
            Err(Errno::AGAIN) => {}
            // Годинник стрибнув чи (за сотні років) вийшов строк.
            Ok(_) | Err(Errno::CANCELED) => self.arm()?,
            Err(e) => return Err(e.into()),
        }
        let now = asleep();
        let before = std::mem::replace(&mut self.asleep, now);
        Ok(now.saturating_sub(before) > SLEPT)
    }

    fn arm(&self) -> std::io::Result<()> {
        let never = Itimerspec {
            it_interval: Timespec::default(),
            it_value: Timespec {
                tv_sec: i64::from(u32::MAX) * 4,
                tv_nsec: 0,
            },
        };
        let flags = TimerfdTimerFlags::ABSTIME | TimerfdTimerFlags::CANCEL_ON_SET;
        match timerfd_settime(&self.timer, flags, &never) {
            // Годинник стрибнув ще раз, поки ми тут. Таймер уже поставлено, а сам стрибок побачить
            // `asleep` після нас.
            Ok(_) | Err(Errno::CANCELED) => Ok(()),
            Err(e) => Err(e.into()),
        }
    }
}

impl AsFd for SleepWatch {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.timer.as_fd()
    }
}

/// Скільки система проспала від завантаження. Годинники читаються не водночас, тож число
/// тремтить на мікросекунди.
fn asleep() -> Duration {
    let read = |id| Duration::try_from(clock_gettime(id)).unwrap_or_default();
    let awake = read(ClockId::Monotonic);
    read(ClockId::Boottime).saturating_sub(awake)
}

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
    fn staying_awake_is_not_sleep() {
        let mut watch = SleepWatch::new().unwrap();
        assert!(!watch.slept().unwrap());
        std::thread::sleep(Duration::from_millis(30));
        assert!(!watch.slept().unwrap());
        // Наче система проспала годину між двома викликами.
        watch.asleep = watch.asleep.saturating_sub(Duration::from_hours(1));
        if watch.asleep.is_zero() {
            // Машина ще не спала від завантаження: віднімати нема від чого.
            return;
        }
        assert!(watch.slept().unwrap());
        assert!(!watch.slept().unwrap());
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
