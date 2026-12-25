//! Де людина спинилась у чатах акаунта (F446, F447).
//!
//! Живе в пам'яті головного потоку: прокрутка завдань сховищу не дає (`AUDIT.md` S45), а в базу йде
//! раз — перед її закриттям. Секретний чат своє місце має лише тут, до блокування (інваріант 16).

use kg_ipc::Spot;
use kg_store::chats::{PLACES_MAX, Place, Places as Stored, Room};

use crate::secret::is_secret;

/// Місця акаунта.
#[derive(Default)]
pub(super) struct Places {
    /// Прогорнуті розмови, від найсвіжішої. Решта — на кінці.
    all: Vec<Place>,
    /// Що вже лежить у базі.
    stored: Stored,
    /// Розмова, яку треба відкрити свіжому вікну.
    resume: Option<Room>,
    /// Не записувати нічого.
    muted: bool,
}

pub(super) const fn room_of(spot: Spot) -> Room {
    Room {
        chat: spot.chat,
        topic: spot.topic,
    }
}

impl Places {
    pub(super) fn new(stored: Stored) -> Self {
        Self {
            all: stored.all.clone(),
            stored,
            ..Self::default()
        }
    }

    /// Цей акаунт — на екрані першим: його останню розмову й відкрити.
    pub(super) const fn plan_resume(&mut self) {
        self.resume = self.stored.open;
    }

    /// Що відкрити — раз.
    pub(super) const fn take_resume(&mut self) -> Option<Room> {
        self.resume.take()
    }

    pub(super) fn of(&self, room: Room) -> Option<Spot> {
        let place = self.all.iter().find(|place| place.room.is_same(room))?;
        Some(Spot {
            chat: room.chat,
            topic: room.topic,
            id: place.id,
            shift: place.shift,
        })
    }

    /// Розмова тепер стоїть тут; номер 0 — на кінці.
    pub(super) fn stand(&mut self, spot: Spot) {
        let room = room_of(spot);
        self.all.retain(|place| !place.room.is_same(room));
        if spot.id > 0 {
            let Spot { id, shift, .. } = spot;
            self.all.insert(0, Place { room, id, shift });
            self.all.truncate(PLACES_MAX);
        }
    }

    /// Розмову відкривають заради нового в ній, а не там, де спинились.
    pub(super) fn drop_at(&mut self, room: Room) {
        self.all.retain(|place| !place.room.is_same(room));
    }

    /// Паніка: на диск — нічого, навіть того, що людина щось читала.
    pub(super) const fn mute(&mut self) {
        self.muted = true;
    }

    /// Що записати перед блокуванням; `None` — нічого нового. `open` — розмова на екрані. Про
    /// секретний чат не лишається й того, що він був останнім: далі відкриється список.
    pub(super) fn leave(&mut self, open: Option<Room>) -> Option<Stored> {
        let own = std::mem::take(self);
        // Вікно ще не встигло й запитати: останньою лишається та сама.
        let open = open.or(own.resume).filter(|room| !is_secret(room.chat));
        let all = own.all.into_iter();
        let all = all.filter(|place| !is_secret(place.room.chat)).collect();
        let new = Stored { all, open };
        (!own.muted && new != own.stored).then_some(new)
    }
}

#[cfg(test)]
mod tests {
    use kg_store::chats::secret_number;

    use super::*;

    const fn spot(chat: i64, id: i32) -> Spot {
        Spot {
            chat,
            topic: 0,
            id,
            shift: 4,
        }
    }

    fn at(chat: i64, id: i32) -> Place {
        let room = chat.into();
        Place { room, id, shift: 4 }
    }

    #[test]
    fn the_latest_place_is_first_and_the_end_is_none() {
        let mut places = Places::default();
        for place in [spot(1, 10), spot(2, 20), spot(1, 11)] {
            places.stand(place);
        }
        assert!(places.of(1.into()) == Some(spot(1, 11)));
        places.stand(spot(2, 0));
        assert!(places.of(2.into()).is_none());
        for chat in 100..500 {
            places.stand(spot(chat, 5));
        }
        assert!(places.of(499.into()).is_some() && places.of(1.into()).is_none());
        let left = places.leave(None).unwrap();
        assert!(left.all.len() == PLACES_MAX && left.all.first() == Some(&at(499, 5)));
    }

    /// Групу з темами можна відкрити й без теми: це «General», і місце в ній одне.
    #[test]
    fn the_general_topic_is_the_group_itself() {
        let topic = |topic, id| Spot {
            topic,
            ..spot(1, id)
        };
        let mut places = Places::default();
        places.stand(topic(0, 10));
        places.stand(topic(7, 70));
        assert!(places.of(room_of(topic(1, 0))) == Some(topic(1, 10)));
        places.stand(topic(1, 0));
        assert!(places.of(1.into()).is_none());
        assert!(places.of(room_of(topic(7, 0))) == Some(topic(7, 70)));
        places.drop_at(room_of(topic(7, 0)));
        assert!(places.leave(None).is_none());
    }

    #[test]
    fn only_news_is_written() {
        let stored = Stored {
            all: vec![at(1, 10)],
            open: Some(1.into()),
        };
        let fresh = || Places::new(stored.clone());
        assert!(fresh().leave(Some(1.into())).is_none());
        // Прогорнули й вернулись туди ж.
        let mut places = fresh();
        places.stand(spot(1, 12));
        places.stand(spot(1, 10));
        assert!(places.leave(Some(1.into())).is_none());
        // Чат закрито: наступного разу — список.
        assert!(fresh().leave(None).unwrap().open.is_none());
        let mut places = fresh();
        places.stand(spot(1, 12));
        places.mute();
        assert!(places.leave(None).is_none());
    }

    #[test]
    fn a_secret_chat_is_remembered_only_in_memory() {
        let secret = secret_number(3);
        let mut places = Places::default();
        places.stand(spot(secret, 7));
        assert!(places.of(secret.into()).is_some());
        // Записати нічого: про сам секретний чат на диску не видно й того, що він був на екрані.
        assert!(places.leave(Some(secret.into())).is_none());
        let mut places = Places::new(Stored {
            all: Vec::new(),
            open: Some(1.into()),
        });
        assert!(places.leave(Some(secret.into())).unwrap() == Stored::default());
    }

    #[test]
    fn the_last_chat_opens_once() {
        let mut places = Places::new(Stored {
            all: Vec::new(),
            open: Some(1.into()),
        });
        assert!(places.take_resume().is_none());
        places.plan_resume();
        assert_eq!(places.take_resume(), Some(1.into()));
        assert!(places.take_resume().is_none());
        // Заблокували раніше, ніж вікно ожило.
        places.plan_resume();
        assert!(places.leave(None).is_none());
    }
}
