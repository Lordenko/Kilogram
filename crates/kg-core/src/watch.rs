//! Стеження за ОС: блокування сесії й екрана, сон (інваріант 4).
//!
//! Два джерела: logind — `loginctl lock-session` і сон; композитор — будь-який екран блокування,
//! зокрема `hyprlock`, запущений напряму (`AUDIT.md` D32). Підключення чекає на чужий процес, тож
//! воно в допоміжному потоці, а готовий монітор слухає головний. Обірвалось — профіль
//! блокується, а нова спроба — за [`RETRY`] (рішення власника 10/12/2026).
//!
//! Третє — розбіжність годинників ([`SleepWatch`]): сон, про який logind не сказав чи сказав
//! запізно (`AUDIT.md` D33).

use std::os::fd::{AsFd, BorrowedFd};
use std::time::{Duration, Instant};

use kg_platform::LockTrigger;
use kg_platform_linux::{
    LogindError, LogindMonitor, ScreenLockError, ScreenLockMonitor, SleepWatch,
};

use crate::mailbox::{Inbox, Outbox, mailbox};
use crate::process::Fatal;

/// Паузи між спробами підключитись, секунди; остання повторюється.
const RETRY: [u64; 5] = [1, 2, 5, 15, 60];

/// Чим закінчилась спроба.
enum Found {
    Logind(Result<LogindMonitor, LogindError>),
    Screen(Result<ScreenLockMonitor, ScreenLockError>),
}

/// Джерело: монітор або час наступної спроби. Ні того, ні того — спроба триває чи більше не
/// потрібна.
struct Source<M> {
    monitor: Option<M>,
    failures: usize,
    retry_at: Option<Instant>,
}

impl<M> Source<M> {
    const NEW: Self = Self {
        monitor: None,
        failures: 0,
        retry_at: None,
    };

    fn ready(&mut self, monitor: M) {
        *self = Self {
            monitor: Some(monitor),
            ..Self::NEW
        };
    }

    fn later(&mut self) {
        let pause = RETRY.get(self.failures).or(RETRY.last());
        let pause = Duration::from_secs(pause.copied().unwrap_or_default());
        self.monitor = None;
        self.failures = self.failures.saturating_add(1);
        self.retry_at = Instant::now().checked_add(pause);
    }

    /// Чи час пробувати знову; каже раз на спробу.
    fn due(&mut self) -> bool {
        let due = self.retry_at.is_some_and(|at| at <= Instant::now());
        if due {
            self.retry_at = None;
        }
        due
    }
}

pub(crate) struct Watch {
    logind: Source<LogindMonitor>,
    screen: Source<ScreenLockMonitor>,
    sleep: SleepWatch,
    found: Inbox<Found>,
    outbox: Outbox<Found>,
    /// logind сказав «засинаємо» і чекає, доки ядро заблокується.
    falling_asleep: bool,
}

impl Watch {
    pub(crate) fn start() -> Result<Self, Fatal> {
        let (outbox, found) = mailbox()?;
        let mut watch = Self {
            logind: Source::NEW,
            screen: Source::NEW,
            sleep: SleepWatch::new()?,
            found,
            outbox,
            falling_asleep: false,
        };
        watch.connect_logind();
        watch.connect_screen();
        Ok(watch)
    }

    fn connect_logind(&mut self) {
        if !self.connect(|| Found::Logind(logind())) {
            self.logind.later();
        }
    }

    fn connect_screen(&mut self) {
        if !self.connect(|| Found::Screen(ScreenLockMonitor::connect())) {
            self.screen.later();
        }
    }

    fn connect(&self, attempt: fn() -> Found) -> bool {
        let outbox = self.outbox.clone();
        let thread = std::thread::Builder::new().name("kg-watch".into());
        thread.spawn(move || outbox.send(attempt())).is_ok()
    }

    /// На чому чекати головному циклу.
    pub(crate) fn fds(&self) -> impl Iterator<Item = BorrowedFd<'_>> {
        let logind = self.logind.monitor.as_ref().map(AsFd::as_fd);
        let screen = self.screen.monitor.as_ref().map(AsFd::as_fd);
        [self.found.as_fd(), self.sleep.as_fd()]
            .into_iter()
            .chain(logind)
            .chain(screen)
    }

    /// Коли кликати [`Self::next`], навіть якщо дескриптори мовчать.
    pub(crate) fn deadline(&self) -> Option<Instant> {
        let logind = self.logind.monitor.as_ref();
        if logind.is_some_and(LogindMonitor::has_buffered) {
            return Some(Instant::now());
        }
        let retries = [self.logind.retry_at, self.screen.retry_at];
        retries.into_iter().flatten().min()
    }

    /// Наступна причина заблокуватись; `None` — поки немає.
    pub(crate) fn next(&mut self) -> Result<Option<LockTrigger>, Fatal> {
        // Свій кінець черги живе разом із нами, тож закритою вона не буває.
        while let Ok(Some(found)) = self.found.next() {
            match found {
                Found::Logind(Ok(monitor)) => self.logind.ready(monitor),
                Found::Logind(Err(_)) => self.logind.later(),
                Found::Screen(Ok(monitor)) => self.screen.ready(monitor),
                // Композитор протоколу не вивчить, поки ми працюємо.
                Found::Screen(Err(ScreenLockError::Unavailable)) => {}
                Found::Screen(Err(_)) => self.screen.later(),
            }
        }
        if self.logind.due() {
            self.connect_logind();
        }
        if self.screen.due() {
            self.connect_screen();
        }
        if self.sleep.slept()? {
            return Ok(Some(LockTrigger::Sleep));
        }
        if let Some(monitor) = &mut self.logind.monitor {
            match monitor.poll() {
                Ok(Some(trigger)) => {
                    self.falling_asleep |= trigger == LockTrigger::Sleep;
                    return Ok(Some(trigger));
                }
                Ok(None) => {}
                Err(_) => {
                    // Гальмо сну зникло разом зі з'єднанням, а новому монітору воно ще знадобиться.
                    self.falling_asleep = false;
                    self.logind.later();
                    return Ok(Some(LockTrigger::MonitorLost));
                }
            }
        }
        if let Some(monitor) = &mut self.screen.monitor {
            match monitor.poll() {
                Ok(true) => return Ok(Some(LockTrigger::SessionLocked)),
                Ok(false) => {}
                Err(_) => {
                    self.screen.later();
                    return Ok(Some(LockTrigger::MonitorLost));
                }
            }
        }
        Ok(None)
    }

    /// Нічого не відкрито: системі можна засинати.
    pub(crate) fn settled(&mut self) {
        if std::mem::take(&mut self.falling_asleep)
            && let Some(monitor) = &mut self.logind.monitor
        {
            monitor.sleep_ready();
        }
    }

    /// Чи скаже хтось про блокування екрана.
    pub(crate) const fn sees_lock(&self) -> bool {
        self.logind.monitor.is_some() || self.screen.monitor.is_some()
    }

    /// Чи зачекає система з засинанням, доки ядро заблокується.
    pub(crate) fn holds_sleep(&self) -> bool {
        let logind = self.logind.monitor.as_ref();
        logind.is_some_and(LogindMonitor::has_sleep_delay)
    }
}

fn logind() -> Result<LogindMonitor, LogindError> {
    #[cfg(feature = "dev")]
    if let Some(bus) = std::env::var_os(crate::process::dev::BUS) {
        return LogindMonitor::connect_at(bus.as_ref());
    }
    LogindMonitor::connect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retries_slow_down_and_start_over_after_success() {
        let mut source = Source::<()>::NEW;
        let mut pauses = Vec::new();
        for _ in 0..7 {
            let now = Instant::now();
            source.later();
            let pause = source.retry_at.unwrap().duration_since(now);
            pauses.push(pause.as_secs_f64().round());
            assert!(!source.due());
        }
        assert_eq!(pauses, [1.0, 2.0, 5.0, 15.0, 60.0, 60.0, 60.0]);
        source.retry_at = Some(Instant::now());
        assert!(source.due());
        assert!(!source.due(), "one attempt at a time");
        source.ready(());
        source.later();
        assert!(source.retry_at.unwrap() < Instant::now() + Duration::from_secs(2));
    }
}
