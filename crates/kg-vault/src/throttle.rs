//! Затримка спроб (`SECURITY.md`, «Ліміт спроб»; рішення власника 15/12/2026).
//!
//! Затримка діє на будь-який пароль, і на пароль-примус теж: виняток видав би його. Спроба
//! рахується **до** Argon2id, тож убитий посередині процес — теж невдача. Файл відкритий, і
//! процес того самого користувача може його переписати: це захист від людини за клавіатурою, а
//! перебір поза пристроєм спиняють лише Argon2id і залізо.

use std::time::{Duration, Instant};

use kg_crypto::{ATTEMPTS_LEN, Attempts};
use kg_platform::BootTime;

/// Найменше допустиме «стерти після N невдач»: менше — стирання від звичайних помилок набору.
pub const ERASE_AFTER_MIN: u32 = 5;
/// Найбільше.
pub const ERASE_AFTER_MAX: u32 = 100;

/// Невдач без затримки.
const FREE: u32 = 4;

/// Скільки чекати після стількох невдач поспіль.
const fn delay(failures: u32) -> Duration {
    Duration::from_secs(match failures {
        0..FREE => 0,
        FREE => 30,
        5 => 60,
        6 => 120,
        7 => 300,
        _ => 900,
    })
}

/// Лічильник у пам'яті; на диск його кладе [`crate::Vault`].
pub(crate) struct Throttle {
    now: Attempts,
    /// Стан до спроби, що триває.
    before: Attempts,
    /// Файла поруч із заголовком не було чи він не розібрався: N стирання, якщо його вмикали,
    /// втрачено.
    lost: bool,
    /// Лічильник почався з чотирьох умовних невдач.
    synthetic: bool,
    /// Запасний годинник, коли системного немає.
    origin: Instant,
}

impl Throttle {
    /// `file` — вміст файла; `None` — його немає чи він не читається. Поруч із живим заголовком
    /// таке буває лише від чужої руки, тож лічильник починає з першої затримки: видаляти файл
    /// марно.
    pub(crate) fn new(
        file: Option<&[u8; ATTEMPTS_LEN]>,
        vault_exists: bool,
        time: Option<BootTime>,
    ) -> Self {
        let decoded = file.and_then(|bytes| Attempts::decode(bytes).ok());
        let valid = decoded.filter(|a| erase_after_fits(a.erase_after));
        let now = valid.unwrap_or(Attempts {
            failures: if vault_exists { FREE } else { 0 },
            ..Attempts::default()
        });
        let mut throttle = Self {
            now,
            before: now,
            lost: vault_exists && valid.is_none(),
            synthetic: vault_exists && valid.is_none(),
            origin: Instant::now(),
        };
        throttle.rebase(throttle.clock(time));
        throttle.before = throttle.now;
        throttle
    }

    /// Лічильник нового сховища: і без «стерти після N» від попереднього.
    pub(crate) fn reset(&mut self) {
        self.now = Attempts::default();
        self.before = self.now;
        self.lost = false;
        self.synthetic = false;
    }

    /// Файл нарешті прочитався: додає невдачі, пораховані без нього в `blind`. Чотири умовні, з
    /// яких той починав, не рахуються: вони наблизили б стирання, якого ніхто не заслужив.
    pub(crate) fn add_failures_of(&mut self, blind: &Self) {
        let real = blind.now.failures.saturating_sub(FREE);
        if real != 0 {
            self.now.failures = self.now.failures.saturating_add(real);
            self.now.boot = blind.now.boot;
            self.now.millis = blind.now.millis;
            self.before = self.now;
        }
    }

    /// Невдач перед спробою, що щойно вдалась: власник бачить їх після входу (`AUDIT.md` D41).
    /// Чотири умовні від зниклого файла — не невдачі.
    pub(crate) const fn failures_before(&self) -> u32 {
        let failures = self.before.failures;
        if self.synthetic {
            failures.saturating_sub(FREE)
        } else {
            failures
        }
    }

    pub(crate) const fn has_failures(&self) -> bool {
        self.now.failures != 0
    }

    pub(crate) const fn lost(&self) -> bool {
        self.lost
    }

    pub(crate) fn encode(&self) -> [u8; ATTEMPTS_LEN] {
        self.now.encode()
    }

    fn clock(&self, time: Option<BootTime>) -> BootTime {
        time.unwrap_or_else(|| BootTime {
            boot: [0; 16],
            millis: u64::try_from(self.origin.elapsed().as_millis()).unwrap_or(u64::MAX),
        })
    }

    /// Після перезавантаження минулого часу не порівняти: затримка починається заново.
    fn rebase(&mut self, time: BootTime) {
        if self.now.failures != 0 && (self.now.boot != time.boot || self.now.millis > time.millis) {
            self.now.boot = time.boot;
            self.now.millis = time.millis;
        }
    }

    /// Скільки ще чекати.
    pub(crate) fn wait(&mut self, time: Option<BootTime>) -> Duration {
        let time = self.clock(time);
        self.rebase(time);
        let passed = Duration::from_millis(time.millis.saturating_sub(self.now.millis));
        delay(self.now.failures).saturating_sub(passed)
    }

    /// Починає спробу — вже як невдалу.
    ///
    /// # Errors
    /// Скільки ще чекати.
    pub(crate) fn begin(&mut self, time: Option<BootTime>) -> Result<(), Duration> {
        let wait = self.wait(time);
        if !wait.is_zero() {
            return Err(wait);
        }
        let time = self.clock(time);
        self.before = self.now;
        self.now.failures = self.now.failures.saturating_add(1);
        self.now.boot = time.boot;
        self.now.millis = time.millis;
        Ok(())
    }

    /// Спроба не дала відповіді (пам'ять, залізо, диск) — її ніби не було.
    pub(crate) const fn undo(&mut self) {
        self.now = self.before;
    }

    /// Пароль щось відкрив.
    pub(crate) fn succeeded(&mut self) {
        self.synthetic = false;
        self.now = Attempts {
            erase_after: self.now.erase_after,
            ..Attempts::default()
        };
        self.before = self.now;
    }

    /// Чи час стирати все.
    pub(crate) const fn erase_due(&self) -> bool {
        self.now.erase_after != 0 && self.now.failures >= self.now.erase_after
    }

    /// `false` — число поза межами.
    pub(crate) fn set_erase_after(&mut self, after: Option<u32>) -> bool {
        let after = match after {
            Some(0) => return false,
            after => after.unwrap_or(0),
        };
        let fits = erase_after_fits(after);
        if fits {
            self.now.erase_after = after;
            self.before.erase_after = after;
            self.lost = false;
        }
        fits
    }

    pub(crate) const fn erase_after(&self) -> u32 {
        self.now.erase_after
    }
}

const fn erase_after_fits(after: u32) -> bool {
    matches!(after, 0 | ERASE_AFTER_MIN..=ERASE_AFTER_MAX)
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, clippy::arithmetic_side_effects)]
mod tests {
    use super::*;

    fn at(boot: u8, seconds: u64) -> Option<BootTime> {
        Some(BootTime {
            boot: [boot; 16],
            millis: seconds * 1000,
        })
    }

    fn fresh() -> Throttle {
        Throttle::new(None, false, at(1, 0))
    }

    #[test]
    fn four_attempts_are_free_then_the_delay_grows() {
        let mut t = fresh();
        for _ in 0..4 {
            assert_eq!(t.begin(at(1, 10)), Ok(()));
        }
        let mut now = 10;
        for secs in [30, 60, 120, 300, 900, 900] {
            assert_eq!(t.begin(at(1, now)), Err(Duration::from_secs(secs)));
            assert_eq!(
                t.begin(at(1, now + secs - 1)),
                Err(Duration::from_secs(1)),
                "{secs}"
            );
            now += secs;
            assert_eq!(t.begin(at(1, now)), Ok(()));
        }
        t.succeeded();
        assert_eq!(t.begin(at(1, now)), Ok(()));
    }

    #[test]
    fn reboot_starts_the_delay_again_but_not_the_count() {
        let mut t = fresh();
        for _ in 0..5 {
            t.now.failures += 1;
        }
        t.now.boot = [1; 16];
        t.now.millis = 500_000;
        let file = t.encode();
        // Той самий файл після перезавантаження, на другій секунді.
        let mut t = Throttle::new(Some(&file), true, at(2, 2));
        assert_eq!(t.begin(at(2, 2)), Err(Duration::from_secs(60)));
        assert_eq!(t.begin(at(2, 62)), Ok(()));
        // Час того самого завантаження назад не йде: підроблений файл «з майбутнього».
        let mut t = Throttle::new(Some(&file), true, at(1, 3));
        assert_eq!(t.begin(at(1, 3)), Err(Duration::from_secs(60)));
    }

    #[test]
    fn missing_or_foreign_file_next_to_a_vault_is_a_delay() {
        let mut broken = fresh().encode();
        broken[0] = 9;
        let mut tiny_erase = fresh().encode();
        tiny_erase[8] = 1;
        for file in [None, Some(&broken), Some(&tiny_erase)] {
            let mut t = Throttle::new(file, true, at(1, 0));
            assert_eq!(t.begin(at(1, 0)), Err(Duration::from_secs(30)));
            assert!(!t.erase_due());
        }
        assert_eq!(fresh().begin(at(1, 0)), Ok(()));
    }

    #[test]
    fn attempt_without_an_answer_is_not_counted() {
        let mut t = fresh();
        for _ in 0..20 {
            assert_eq!(t.begin(at(1, 0)), Ok(()));
            t.undo();
        }
        assert_eq!(t.encode(), fresh().encode());
    }

    #[test]
    fn erase_is_due_only_after_enough_failures() {
        let mut t = fresh();
        for bad in [Some(0), Some(4), Some(101)] {
            assert!(!t.set_erase_after(bad));
        }
        assert!(t.set_erase_after(Some(5)));
        for n in 1..=5u64 {
            assert_eq!(t.begin(at(1, n * 1000)), Ok(()));
            assert_eq!(t.erase_due(), n == 5);
        }
        t.succeeded();
        assert!(!t.erase_due());
        assert_eq!(t.erase_after(), 5);
        assert!(t.set_erase_after(None));
        assert_eq!(t.erase_after(), 0);
    }

    #[test]
    fn without_a_system_clock_the_delay_still_works() {
        let mut t = Throttle::new(None, true, None);
        let wait = t.begin(None).unwrap_err();
        assert!(wait > Duration::from_secs(29) && wait <= Duration::from_secs(30));
    }
}
