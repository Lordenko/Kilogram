//! Межа темпу: скільки разів за проміжок зламаний процес може попросити дорогого.
//!
//! Лічильник, а не пауза: людина межі не помітить, а зламаний UI чи рушій не засипле ні сервер від її
//! імені, ні систему новими процесами (`AUDIT.md` S76, S91).

use std::time::{Duration, Instant};

pub(crate) struct Pace {
    most: u32,
    span: Duration,
    since: Option<Instant>,
    count: u32,
}

impl Pace {
    pub(crate) const fn new(most: u32, span: Duration) -> Self {
        Self {
            most,
            span,
            since: None,
            count: 0,
        }
    }

    /// `false` — за цей проміжок уже досить.
    pub(crate) fn allows(&mut self, now: Instant) -> bool {
        let over = |since: Instant| now.saturating_duration_since(since) >= self.span;
        if self.since.is_none_or(over) {
            self.since = Some(now);
            self.count = 0;
        }
        self.count = self.count.saturating_add(1);
        self.count <= self.most
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pace_has_a_limit_and_a_new_span() {
        let mut pace = Pace::new(2, Duration::from_secs(10));
        let start = Instant::now();
        let at = |secs| start + Duration::from_secs(secs);
        assert!(pace.allows(at(0)) && pace.allows(at(1)));
        assert!(!pace.allows(at(2)) && !pace.allows(at(9)));
        assert!(pace.allows(at(10)) && pace.allows(at(11)));
        assert!(!pace.allows(at(12)));
    }
}
