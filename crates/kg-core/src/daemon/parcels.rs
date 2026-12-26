//! Перетягнуте у вікно й скопійоване: частина [`Daemon`].
//!
//! Файли тримач вікна віддає ядру повз UI (`AUDIT.md` S240). UI лише чує, що над ним щось несуть, і
//! що кинули; попросити перетягнуте він не може, а скопійовану картинку — може, бо буфер обміну він
//! читає й сам.

use kg_ipc::{DragStep, FileNews, FileTrouble, PanelAsk, PanelNews, ToUi};

use super::{Daemon, Screen};
use crate::chats::{Ask, StockAsk};
use crate::files::Label;
use crate::parcel::{Parcel, What};
use crate::process::Fatal;
use crate::ui::Lost;

impl Daemon {
    /// Чого UI хоче від панелі. Про базу й сервер скаже [`Book`](crate::chats::Book), решта — тут.
    pub(super) fn panel(&mut self, ask: PanelAsk<'_>) -> Result<(), Fatal> {
        match ask {
            PanelAsk::Paste => self.paste(),
            PanelAsk::Label {
                place,
                spoiler,
                marks,
                text,
            } => {
                let label = Label {
                    spoiler,
                    text: text.to_owned(),
                    marks: marks.to_vec(),
                };
                self.me.files.label(place, label);
                Ok(())
            }
            ask => match StockAsk::of(ask, self.me.is_premium()) {
                Some(ask) => self.ask(Ask::Stock(Box::new(ask))),
                None => Ok(()),
            },
        }
    }

    /// Чи є кому брати файли: профіль відкрито, чат на екрані, і саме той, чий UI відповідає.
    fn takes_parcels(&self) -> bool {
        self.screen == Screen::Session
            && self.in_force.is_some()
            && self.arriving == 0
            && self.me.desk.epoch.is_some()
            && self.me.desk.room.is_some()
    }

    /// Над вікном тримають файли, уже не тримають, або їх кинули.
    pub(super) fn dragged(&mut self, over: Option<bool>, dropped: bool) -> Result<(), Fatal> {
        if let Some(over) = over {
            let step = if over { DragStep::Over } else { DragStep::Away };
            if !over || self.takes_parcels() {
                self.tell(&ToUi::Panel(PanelNews::Drag(step)))?;
            }
        }
        if !dropped {
            return Ok(());
        }
        if self.parcel.is_none() && self.takes_parcels() && self.me.files.expect() {
            if self.order_parcel(What::Files) {
                return self.tell(&ToUi::Panel(PanelNews::Drag(DragStep::Dropped)));
            }
            // Інакше кожен наступний вибір чекав би на цей.
            self.me.files.given(Err(FileTrouble::Failed));
        }
        // Інакше програма, з якої тягли, чекала б на нас вічно.
        self.let_go();
        self.tell(&ToUi::Panel(PanelNews::Drag(DragStep::Away)))
    }

    /// Людина просить узяти скопійовану картинку.
    pub(super) fn paste(&mut self) -> Result<(), Fatal> {
        let free = self.parcel.is_none() && self.takes_parcels() && self.me.files.expect();
        if !free {
            let news = FileNews::NotPicked(FileTrouble::Busy);
            return self.tell(&ToUi::File(news));
        }
        if !self.order_parcel(What::Picture) {
            self.me.files.given(Err(FileTrouble::Failed));
        }
        Ok(())
    }

    fn order_parcel(&mut self, what: What) -> bool {
        let Some(window) = &self.window else {
            return false;
        };
        let ordered = Parcel::new(self.me.seat, what).and_then(|(parcel, theirs)| {
            match what {
                What::Files => window.take_drop(&theirs)?,
                What::Picture => window.paste(&theirs)?,
            }
            Ok(parcel)
        });
        match ordered {
            Ok(parcel) => {
                self.parcel = Some(parcel);
                true
            }
            // Тримач завис чи зник: про це скаже `Window::listen`.
            Err(Lost) => false,
        }
    }

    /// Перетягнуте більше не потрібне.
    fn let_go(&self) {
        if let Some(window) = &self.window {
            // Помилку покаже `Window::listen`.
            let _ = window.end_drop();
        }
    }

    /// Людина передумала: канал, у який чужа програма ще пише, інакше не пустив би наступного.
    pub(super) fn forget_parcel(&mut self) {
        if self.parcel.take().is_some_and(|parcel| parcel.is_drop()) {
            self.let_go();
        }
    }

    /// Читає те, що пише чужа програма.
    pub(super) fn serve_parcel(&mut self) {
        let Some(parcel) = &mut self.parcel else {
            return;
        };
        let seat = parcel.seat;
        let given = parcel.read();
        // Акаунт на екрані вже інший: файли людина тягла не в нього.
        let foreign = seat != self.shown;
        if given.is_none() && !foreign {
            return;
        }
        self.forget_parcel();
        if let Some(given) = given.filter(|_| !foreign) {
            self.me.files.given(given);
        }
    }
}
