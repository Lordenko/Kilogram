//! Коли сповіщати і про що: `AUDIT.md` D88, інваріант 7.
//!
//! - Тексту повідомлення в сповіщенні немає ніколи; назва чату — лише коли людина це ввімкнула й
//!   профіль відкрито.
//! - Блокування прибирає все. Заблоковане ядро пам'ятає один біт — чи казати загальне — і каже
//!   лише його.
//! - Акаунт, на який людина зараз дивиться, мовчить: усе видно у вікні. Решта — ні.

use std::time::{Duration, Instant};

use kg_calls::machine::Stage as CallStage;
use kg_ipc::{Notify, SystemNews, ToUi};

use super::{Daemon, Screen};
use crate::bell::{Bell, Tag, Text};
use crate::chats::Ring;
use crate::dialog;
use crate::mailbox::Closed;
use crate::process::Fatal;
use crate::seat::Seat;
use crate::tongue::Tongue;

/// Стільки сповіщень про чати на екрані разом; далі зникають найстаріші.
const CHATS_MAX: usize = 8;
/// Стільки чатів пам'ятаємо для загального сповіщення: натиснуть — відкриється останній.
const CAUSES_MAX: usize = 100;
/// Те саме сповіщення не оновлюється частіше: жвавий чат блимав би ним щосекунди.
const AGAIN: Duration = Duration::from_secs(3);

/// Чат, про який сказано.
struct Cause {
    seat: Seat,
    chat: i64,
    /// Коли сповіщення показано востаннє і чи зі звуком.
    at: Instant,
    loud: bool,
}

/// Чи не зарано для ще одного: показане `at` мовчало, а нове гучне, — не зарано.
fn is_fresh(at: Instant, was_loud: bool, loud: bool) -> bool {
    at.elapsed() < AGAIN && (was_loud || !loud)
}

pub(super) struct Notes {
    /// Потік сповіщень: лише відколи є що сказати.
    bell: Option<Bell>,
    /// Від найдавнішого.
    causes: Vec<Cause>,
    /// Коли востаннє показано загальне і чи зі звуком.
    told: Option<(Instant, bool)>,
    /// Чи казати загальне, поки заблоковано: єдине, що ядро про сповіщення тоді пам'ятає
    /// (інваріант 3).
    hint: bool,
    /// Про чий дзвінок сповіщення: мітка дзвінка й людина.
    rings: Option<(u32, i64)>,
    /// Чат, на сповіщення про який натиснули, а вікно до нього ще не готове.
    noted: Option<(Seat, i64)>,
}

impl Notes {
    pub(super) const fn new() -> Self {
        Self {
            bell: None,
            causes: Vec::new(),
            told: None,
            hint: false,
            rings: None,
            noted: None,
        }
    }

    pub(super) const fn bell(&self) -> Option<&Bell> {
        self.bell.as_ref()
    }

    pub(super) const fn take_bell(&mut self) -> Option<Bell> {
        self.bell.take()
    }

    fn show(&mut self, tag: Tag, text: Text) {
        if self.bell.is_none() {
            // Немає потоку — немає сповіщень, а решта працює.
            self.bell = Bell::start(dialog::bus()).ok();
        }
        if let Some(bell) = &self.bell {
            bell.show(tag, text);
        }
    }

    fn close(&self, tag: Tag) {
        if let Some(bell) = &self.bell {
            bell.close(tag);
        }
    }

    /// Показує загальне, якщо його не щойно показано.
    fn general(&mut self, loud: bool) {
        let fresh = |(at, was_loud)| is_fresh(at, was_loud, loud);
        if self.told.is_some_and(fresh) {
            return;
        }
        self.told = Some((Instant::now(), loud));
        let title = Words::ours().message.to_owned();
        let body = "";
        self.show(Tag::Message, Text { title, body, loud });
    }

    /// Прибирає все.
    pub(super) fn clear(&mut self) {
        if let Some(bell) = &self.bell {
            bell.clear();
        }
        self.causes = Vec::new();
        self.told = None;
        self.rings = None;
        self.noted = None;
    }

    /// Ці чати вже побачили.
    fn forget(&mut self, seen: impl Fn(&Cause) -> bool) {
        let gone: Vec<_> = self.causes.extract_if(.., |cause| seen(cause)).collect();
        if gone.is_empty() {
            return;
        }
        for cause in &gone {
            self.close(Tag::Chat(cause.seat, cause.chat));
        }
        if self.causes.is_empty() {
            self.told = None;
            self.close(Tag::Message);
        }
    }
}

/// Слова сповіщень: їх показує не вікно, тож у файлах локалей їм не місце.
struct Words {
    message: &'static str,
    call: &'static str,
}

impl Words {
    fn ours() -> Self {
        let (message, call) = match Tongue::ours() {
            Tongue::Uk => ("Нове повідомлення", "Вхідний дзвінок"),
            Tongue::Ru => ("Новое сообщение", "Входящий звонок"),
            Tongue::En => ("New message", "Incoming call"),
        };
        Self { message, call }
    }
}

impl Daemon {
    /// Чи дивиться людина на вікно.
    pub(super) const fn is_watched(&self) -> bool {
        self.ui.is_some() && !self.blurred
    }

    /// Нове в чатах акаунта, для якого ядро зараз працює; `calm` — де непрочитаного вже немає.
    pub(super) fn ring(&mut self, rings: Vec<Ring>, calm: &[i64]) {
        let seat = self.me.seat;
        if !calm.is_empty() {
            self.notes
                .forget(|cause| cause.seat == seat && calm.contains(&cause.chat));
        }
        let mode = self.system.now.notify;
        if mode == Notify::Off || (seat == self.shown && self.is_watched()) {
            return;
        }
        for Ring { chat, title, loud } in rings {
            let causes = &mut self.notes.causes;
            let known = causes
                .iter()
                .position(|cause| cause.seat == seat && cause.chat == chat);
            // Не показали — час лишається старим: інакше жвавий чат мовчав би, доки не стихне.
            let known = known
                .map(|place| causes.remove(place))
                .filter(|cause| is_fresh(cause.at, cause.loud, loud));
            let fresh = known.is_some();
            let at = Instant::now();
            causes.push(known.unwrap_or(Cause {
                seat,
                chat,
                at,
                loud,
            }));
            if mode == Notify::Plain {
                if causes.len() > CAUSES_MAX {
                    causes.remove(0);
                }
                self.notes.general(loud);
                continue;
            }
            if causes.len() > CHATS_MAX {
                let Cause { seat, chat, .. } = causes.remove(0);
                self.notes.close(Tag::Chat(seat, chat));
            }
            if !fresh {
                let message = Words::ours().message;
                let (title, body) =
                    title.map_or_else(|| (message.to_owned(), ""), |title| (title, message));
                let tag = Tag::Chat(seat, chat);
                self.notes.show(tag, Text { title, body, loud });
            }
        }
    }

    /// Людина дивиться на показаний акаунт.
    pub(super) fn noticed(&mut self) {
        let shown = self.shown;
        self.notes.forget(|cause| cause.seat == shown);
    }

    /// Акаунта в профілі більше немає.
    pub(super) fn unring(&mut self, seat: Seat) {
        self.notes.forget(|cause| cause.seat == seat);
    }

    /// Хтось написав заблокованому.
    pub(super) fn stirred(&mut self, loud: bool) {
        if self.in_force.is_none() && self.notes.hint {
            self.notes.general(loud);
        }
    }

    /// Дзвонять чи вже ні. Хто саме, скаже [`Self::calls`], коли це можна.
    pub(super) fn call_is(&mut self, stage: CallStage, whose: (u32, i64)) {
        let rings = (stage == CallStage::Incoming).then_some(whose);
        if rings == self.notes.rings {
            return;
        }
        if rings.is_none() {
            self.notes.rings = None;
            self.notes.close(Tag::Call);
            return;
        }
        let off = match self.in_force {
            Some(_) => self.system.now.notify == Notify::Off,
            None => !self.notes.hint,
        };
        if !off && !(self.in_force.is_some() && self.is_watched()) {
            self.notes.rings = rings;
            let title = Words::ours().call.to_owned();
            // Дзвінок лунає сам.
            let (body, loud) = ("", false);
            self.notes.show(Tag::Call, Text { title, body, loud });
        }
    }

    /// Хто дзвонить. Ім'я шукають не одразу, і воно могло спізнитись до наступного дзвінка.
    pub(super) fn calls(&mut self, whose: (u32, i64), name: &str) {
        let named = self.in_force.is_some() && self.system.now.notify == Notify::Names;
        if self.notes.rings == Some(whose) && named {
            let title = name.to_owned();
            let (body, loud) = (Words::ours().call, false);
            self.notes.show(Tag::Call, Text { title, body, loud });
        }
    }

    /// Профіль закривають: на екрані не мусить лишитись нічого, що в ньому прочитали.
    pub(super) fn hush_notes(&mut self) {
        self.notes.hint = self.system.notify_wanted() != Notify::Off;
        self.notes.clear();
    }

    /// На що натиснули.
    pub(super) fn serve_notes(&mut self) -> Result<(), Fatal> {
        loop {
            match self.notes.bell().map(Bell::next) {
                Some(Ok(Some(tag))) => self.note_opened(tag)?,
                Some(Err(Closed)) => {
                    self.notes.bell = None;
                    return Ok(());
                }
                Some(Ok(None)) | None => return Ok(()),
            }
        }
    }

    fn note_opened(&mut self, tag: Tag) -> Result<(), Fatal> {
        let causes = &self.notes.causes;
        let cause = match tag {
            Tag::Chat(seat, chat) => causes
                .iter()
                .find(|cause| (cause.seat, cause.chat) == (seat, chat)),
            Tag::Message => causes.last(),
            Tag::Call => None,
        };
        let place = cause.map(|cause| (cause.seat, cause.chat));
        self.come_back()?;
        if let Some(window) = &self.window {
            self.raiser.raise(window.pid());
        }
        // Заблоковано — людина побачить екран блокування, і більше нічого.
        if self.screen != Screen::Session || self.in_force.is_none() {
            return Ok(());
        }
        let Some((seat, chat)) = place else {
            return Ok(());
        };
        if seat != self.shown {
            // Посеред входу нового акаунта натискання його не скасовує.
            if !self.me.saved {
                return Ok(());
            }
            self.turn_to(seat)?;
        }
        self.notes.noted = Some((seat, chat));
        self.open_noted()
    }

    /// Чи чекає натиснуте сповіщення цього акаунта.
    pub(super) fn is_noted(&self, seat: Seat) -> bool {
        self.notes.noted.is_some_and(|(at, _)| at == seat)
    }

    /// Відкриває чат, на сповіщення про який натиснули, щойно вікно готове: прохання, що
    /// випередило зміну акаунта чи свіжий процес, UI забув би разом зі старим списком.
    pub(super) fn open_noted(&mut self) -> Result<(), Fatal> {
        if self.arriving > 0 || !self.ui.as_ref().is_some_and(|ui| ui.greeted) {
            return Ok(());
        }
        match self.notes.noted.take() {
            Some((seat, chat)) if seat == self.shown && self.screen == Screen::Session => {
                // Кличе нове повідомлення, а не те, на якому колись спинились.
                if self
                    .me
                    .desk
                    .room
                    .is_none_or(|open| !open.is_same(chat.into()))
                {
                    self.me.desk.places.drop_at(chat.into());
                }
                self.tell_all(&ToUi::System(SystemNews::Open(chat)))
            }
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_loud_note_does_not_wait_behind_a_silent_one() {
        let now = Instant::now();
        assert!(is_fresh(now, true, true) && is_fresh(now, true, false));
        assert!(is_fresh(now, false, false) && !is_fresh(now, false, true));
        let before = now.checked_sub(AGAIN).unwrap();
        assert!(!is_fresh(before, true, false));
    }
}
