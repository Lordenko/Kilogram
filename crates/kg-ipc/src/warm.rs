//! Повернення в чат: де людина спинилась, який чат був на екрані до блокування і що сталось із
//! чатами, які UI тримає в пам'яті закритими (`ARCHITECTURE.md` §1.16).

use crate::wire::{Reader, WireError};

const PLACE: u16 = 0xe0;

const RESUME: u16 = 0x1e0;
const STOOD: u16 = 0x1e1;
const FORGET: u16 = 0x1e2;

/// Місце в розмові.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Spot {
    /// Чат.
    pub chat: i64,
    /// Тема; 0 — чат увесь.
    pub topic: i32,
    /// Перше видиме повідомлення; 0 — розмова стоїть на кінці.
    pub id: i32,
    /// Наскільки верх екрана нижчий за верх цього повідомлення, логічні пікселі. На кінці — 0.
    pub shift: i32,
}

/// Що UI каже про повернення.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum WarmAsk {
    /// Відкрита розмова тепер стоїть тут. Лише коли прокрутка спинилась і перед тим, як її закрити.
    Place(Spot),
}

/// Що ядро каже про нього.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum WarmNews {
    /// Ця розмова була на екрані до блокування: відкрити її.
    Resume {
        /// Чат.
        chat: i64,
        /// Тема; 0 — чат увесь.
        topic: i32,
    },
    /// Розмова, яку саме відкривають, стояла тут: історія прийде довкола цього повідомлення.
    Stood(Spot),
    /// Закрита розмова вже не та, її немає, або ядро за нею більше не стежить: викинути залишене в
    /// пам'яті. Видалене з неї названо окремо ([`crate::ToUi::Gone`]).
    Forget {
        /// Чат.
        chat: i64,
        /// Тема; 0 — чат увесь.
        topic: i32,
    },
}

impl Spot {
    const LEN: usize = 20;

    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        let spot = Self {
            chat: r.i64()?,
            topic: r.i32()?,
            id: r.i32()?,
            shift: r.i32()?,
        };
        spot.checked()
    }

    /// Ненадіслане місцем не буває: його номер ще зміниться.
    const fn checked(self) -> Result<Self, WireError> {
        if self.id < 0 || (self.id == 0 && self.shift != 0) {
            return Err(WireError::Value);
        }
        Ok(self)
    }

    fn write(self, body: &mut Vec<u8>) -> Result<(), WireError> {
        self.checked()?;
        put_room(body, self.chat, self.topic);
        body.extend(self.id.to_le_bytes());
        body.extend(self.shift.to_le_bytes());
        Ok(())
    }
}

const ROOM_LEN: usize = 12;

fn put_room(body: &mut Vec<u8>, chat: i64, topic: i32) {
    body.extend(chat.to_le_bytes());
    body.extend(topic.to_le_bytes());
}

impl WarmAsk {
    pub(crate) const fn kind(self) -> u16 {
        match self {
            Self::Place(_) => PLACE,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            PLACE => Some(Spot::LEN),
            _ => None,
        }
    }

    pub(crate) fn read(kind: u16, r: &mut Reader<'_>) -> Result<Self, WireError> {
        match kind {
            PLACE => Ok(Self::Place(Spot::read(r)?)),
            _ => Err(WireError::Kind),
        }
    }

    pub(crate) fn write(self, head: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::Place(spot) => spot.write(head),
        }
    }
}

impl WarmNews {
    pub(crate) const fn kind(self) -> u16 {
        match self {
            Self::Resume { .. } => RESUME,
            Self::Stood(_) => STOOD,
            Self::Forget { .. } => FORGET,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            RESUME | FORGET => Some(ROOM_LEN),
            STOOD => Some(Spot::LEN),
            _ => None,
        }
    }

    pub(crate) fn read(kind: u16, r: &mut Reader<'_>) -> Result<Self, WireError> {
        if kind == STOOD {
            return Ok(Self::Stood(Spot::read(r)?));
        }
        let (chat, topic) = (r.i64()?, r.i32()?);
        match kind {
            RESUME => Ok(Self::Resume { chat, topic }),
            FORGET => Ok(Self::Forget { chat, topic }),
            _ => Err(WireError::Kind),
        }
    }

    pub(crate) fn write(self, body: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::Stood(spot) => return spot.write(body),
            Self::Resume { chat, topic } | Self::Forget { chat, topic } => {
                put_room(body, chat, topic);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod samples {
    use super::*;

    const SPOTS: [Spot; 2] = [
        Spot {
            chat: -1_000_000_000_009,
            topic: 7,
            id: 0x0102_0304,
            shift: -5,
        },
        Spot {
            chat: 42,
            topic: 0,
            id: 0,
            shift: 0,
        },
    ];

    pub(crate) fn asks() -> Vec<WarmAsk> {
        SPOTS.map(WarmAsk::Place).into()
    }

    pub(crate) fn news() -> Vec<WarmNews> {
        let mut all: Vec<_> = SPOTS.map(WarmNews::Stood).into();
        for Spot { chat, topic, .. } in SPOTS {
            all.push(WarmNews::Resume { chat, topic });
            all.push(WarmNews::Forget { chat, topic });
        }
        all
    }

    #[test]
    fn a_place_is_a_sent_message_or_the_end() {
        for (id, shift) in [(-1, 0), (0, 1)] {
            let spot = Spot {
                id,
                shift,
                ..SPOTS[0]
            };
            assert!(WarmAsk::Place(spot).write(&mut Vec::new()).is_err());
            let mut body = Vec::new();
            put_room(&mut body, spot.chat, spot.topic);
            body.extend(id.to_le_bytes());
            body.extend(shift.to_le_bytes());
            assert!(Spot::read(&mut Reader::new(&body)).is_err());
        }
    }
}
