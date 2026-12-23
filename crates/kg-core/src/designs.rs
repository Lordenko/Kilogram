//! Дизайн відкритого профілю: вибраний, проба нового й повернення попереднього.
//!
//! Файла ядро не розбирає (інваріанти 10 і 17): чи годиться він, каже UI-процес, а чи подобається —
//! людина. Час на пробу лічить ядро, бо з невдалим дизайном вікно може вже ні на що не
//! відповідати. На диск іде лише те, що людина лишила: проба, яку обірвало блокування чи падіння,
//! зникає сама.

use std::sync::Arc;
use std::time::{Duration, Instant};

use kg_ipc::{DesignState, LookNews};

/// Скільки людина має, щоб лишити новий дизайн.
pub(crate) const TRIAL: Duration = Duration::from_secs(15);

/// Порожній файл — стандартний дизайн. Копія до мегабайта, тож не рядком, а спільним.
type File = Arc<str>;

#[derive(Default)]
pub(crate) struct Designs {
    /// Лежить у сховищі.
    stored: File,
    /// Сховище саме пише.
    sent: Option<File>,
    /// Чекає, доки сховище звільниться.
    wanted: Option<File>,
    trial: Option<(File, Instant)>,
    /// Зі `stored` упало вікно: доки людина не лишить іншого, діє стандартний. Живе у сховищі
    /// профілю: пам'ять ядра не переживає суворого блокування, а після онлайн-блокування слід
    /// побачив би інший профіль (`AUDIT.md` S102).
    paused: bool,
    /// Паузи ще не записано.
    fell: bool,
}

impl Designs {
    /// `paused` — попереднє вікно впало, коли діяв вибраний дизайн.
    pub(crate) fn opened(stored: &str, paused: bool) -> Self {
        Self {
            paused: paused && !stored.is_empty(),
            stored: stored.into(),
            ..Self::default()
        }
    }

    fn kept(&self) -> &File {
        let newest = self.wanted.as_ref().or(self.sent.as_ref());
        newest.unwrap_or(&self.stored)
    }

    /// Нове ще не записане рішення паузу вже скасувало, але лише для показу: не запишеться —
    /// вона діє далі.
    fn is_paused(&self) -> bool {
        self.paused && self.wanted.is_none() && self.sent.is_none()
    }

    /// Вікно впало. Винен міг бути й вибраний дизайн, а проба однаково зникне сама.
    pub(crate) fn window_fell(&mut self) {
        self.fell = self.trial.is_none() && !self.is_paused() && !self.kept().is_empty();
    }

    /// Чи записати паузу: профіль саме закривається.
    pub(crate) const fn has_fallen(&self) -> bool {
        self.fell
    }

    pub(crate) fn start(&mut self, text: &str, now: Instant) {
        self.trial = now.checked_add(TRIAL).map(|until| (text.into(), until));
    }

    /// Лишити те, що на пробі. `false` — її вже немає: рішення спізнилось.
    pub(crate) fn keep(&mut self) -> bool {
        let Some((file, _)) = self.trial.take() else {
            return false;
        };
        self.choose(file);
        true
    }

    /// Лишити без проби: вбудований дизайн перевірено ще до збірки.
    pub(crate) fn choose(&mut self, file: File) {
        self.trial = None;
        self.wanted = Some(file);
    }

    pub(crate) fn reset(&mut self) {
        self.choose(File::default());
    }

    /// Попередній — на місце. `false` — проби й не було.
    pub(crate) fn back(&mut self) -> bool {
        self.trial.take().is_some()
    }

    /// Коли закінчиться проба.
    pub(crate) fn until(&self) -> Option<Instant> {
        self.trial.as_ref().map(|(_, until)| *until)
    }

    /// `true` — час вийшов, і діє попередній.
    pub(crate) fn expire(&mut self, now: Instant) -> bool {
        self.trial.take_if(|(_, until)| *until <= now).is_some()
    }

    /// Що сховище мусить записати, коли звільниться.
    pub(crate) fn take_wanted(&mut self) -> Option<File> {
        let wanted = self.wanted.take()?;
        self.sent = Some(wanted.clone());
        Some(wanted)
    }

    /// Сховище відповіло. `true` — не записалось, і UI треба сказати, що діє попередній.
    pub(crate) fn saved(&mut self, saved: bool) -> bool {
        let Some(sent) = self.sent.take() else {
            return false;
        };
        if saved {
            self.stored = sent;
            self.paused = false;
        }
        !saved && self.wanted.is_none()
    }

    /// Що показувати.
    pub(crate) fn news(&self, now: Instant) -> LookNews {
        let (state, left, file) = match &self.trial {
            Some((file, until)) => (DesignState::Trial, until.duration_since(now), file),
            None if self.is_paused() => (DesignState::Paused, Duration::ZERO, self.kept()),
            None => (DesignState::Kept, Duration::ZERO, self.kept()),
        };
        LookNews::Design {
            state,
            left_ms: u32::try_from(left.as_millis()).unwrap_or(u32::MAX),
            text: file.to_string(),
        }
    }
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects)]
mod tests {
    use super::*;

    fn shown(designs: &Designs, now: Instant) -> (DesignState, String) {
        match designs.news(now) {
            LookNews::Design { state, text, .. } => (state, text),
            _ => panic!("not a design"),
        }
    }

    #[test]
    fn a_trial_ends_by_itself_and_only_the_kept_one_is_written() {
        let now = Instant::now();
        let mut designs = Designs::opened("old", false);
        designs.start("new", now);
        assert_eq!(shown(&designs, now), (DesignState::Trial, "new".into()));
        assert_eq!(designs.until(), Some(now + TRIAL));
        assert!(!designs.expire(now + TRIAL - Duration::from_millis(1)));
        assert!(designs.expire(now + TRIAL));
        assert_eq!(shown(&designs, now), (DesignState::Kept, "old".into()));
        // Кнопку натиснули, коли час уже вийшов.
        assert!(!designs.keep() && designs.take_wanted().is_none());

        designs.start("new", now);
        assert!(designs.keep());
        assert_eq!(designs.take_wanted().as_deref(), Some("new"));
        assert_eq!(shown(&designs, now), (DesignState::Kept, "new".into()));
        assert!(!designs.saved(true));
        assert_eq!(shown(&designs, now), (DesignState::Kept, "new".into()));
    }

    #[test]
    fn what_was_not_written_goes_back_to_what_is_on_the_disk() {
        let now = Instant::now();
        let mut designs = Designs::opened("old", false);
        designs.start("one", now);
        assert!(designs.keep() && designs.take_wanted().is_some());
        // Поки перший пишеться, людина лишає другий: про невдачу першого казати вже нема чого.
        designs.reset();
        assert!(!designs.saved(false));
        assert_eq!(shown(&designs, now).1, "");
        assert!(designs.take_wanted().is_some());
        assert!(designs.saved(false));
        assert_eq!(shown(&designs, now).1, "old");
        // Відповідь на запис із попереднього профілю.
        assert!(!Designs::default().saved(false));
    }

    #[test]
    fn a_design_the_window_fell_with_waits_for_a_decision() {
        let now = Instant::now();
        let mut designs = Designs::opened("bad", true);
        assert_eq!(shown(&designs, now), (DesignState::Paused, "bad".into()));
        designs.window_fell();
        assert!(!designs.has_fallen(), "it is written already");
        // Спробувати ще раз — і повернутись до паузи, якщо не лишили.
        designs.start("bad", now);
        assert_eq!(shown(&designs, now).0, DesignState::Trial);
        assert!(designs.back());
        assert_eq!(shown(&designs, now).0, DesignState::Paused);
        designs.reset();
        assert_eq!(shown(&designs, now), (DesignState::Kept, String::new()));
        // Не записалось — той, з яким упало вікно, сам не вертається.
        assert!(designs.take_wanted().is_some() && designs.saved(false));
        assert_eq!(shown(&designs, now), (DesignState::Paused, "bad".into()));
        designs.choose("good".into());
        assert!(designs.take_wanted().is_some() && !designs.saved(true));
        assert_eq!(shown(&designs, now), (DesignState::Kept, "good".into()));

        let mut designs = Designs::opened("kept", false);
        designs.window_fell();
        assert!(designs.has_fallen());
        // Стандартний ні до чого, а проба й так зникла.
        let mut designs = Designs::opened("", true);
        designs.window_fell();
        assert!(!designs.has_fallen());
        let mut designs = Designs::opened("kept", false);
        designs.start("new", now);
        designs.window_fell();
        assert!(!designs.has_fallen());
    }
}
