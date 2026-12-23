//! Дзвінок: чого хоче людина і що їй показати.
//!
//! Звук і кадри сюди не потрапляють, ключ дзвінка — тим паче (інваріант 17). Екран блокування
//! дізнається лише, що дзвінок є ([`Covered`]), а не з ким.

use crate::chats::LINE_MAX;
use crate::wire::{Reader, WireError, by_code, code, put_text};

/// Скільки емодзі звіряють співрозмовники.
pub const EMOJI: usize = 4;
/// Найдовший емодзі, байтів: із запасом на прапори й сполучення.
const EMOJI_MAX: usize = 32;

const DIAL: u16 = 0x40;
const ANSWER: u16 = 0x41;
const HANG_UP: u16 = 0x42;
const MICROPHONE: u16 = 0x43;
const CAMERA: u16 = 0x44;
const DIRECT: u16 = 0x45;

const SHOWN: u16 = 0x140;
const COVERED: u16 = 0x141;
const CALL_SETTINGS: u16 = 0x142;
const PICTURES: u16 = 0x143;

/// Чого UI хоче від дзвінка.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CallAsk {
    /// Подзвонити.
    Dial {
        /// Чат із людиною.
        chat: i64,
        /// Одразу з камерою.
        video: bool,
    },
    /// Відповісти. Лише за відкритого профілю.
    Answer {
        /// Одразу з камерою.
        video: bool,
    },
    /// Покласти слухавку чи відхилити. Можна й з екрана блокування.
    HangUp,
    /// Увімкнути чи вимкнути свій мікрофон.
    Microphone(bool),
    /// Увімкнути чи вимкнути свою камеру.
    Camera(bool),
    /// Чи можна з'єднуватись із контактами напряму. Відповідь — [`CallNews::Settings`].
    Direct(bool),
}

/// Чим закінчився дзвінок.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallEnd {
    /// Хтось поклав слухавку.
    HungUp,
    /// Співрозмовник відхилив чи говорить з іншим.
    Busy,
    /// Ніхто не відповів.
    Missed,
    /// Відповіли з іншого пристрою.
    Elsewhere,
    /// Співрозмовник не дозволяє собі дзвонити.
    Forbidden,
    /// Спільної версії протоколу немає: застарів хтось із двох.
    Version,
    /// Ключі не збіглись: між співрозмовниками хтось став.
    Unsafe,
    /// Зв'язок утрачено чи не встановлено.
    Lost,
    /// Інше.
    Failed,
}

/// Де дзвінок зараз.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallStage {
    /// Шукаємо співрозмовника.
    Dialing,
    /// У нього дзвонить.
    Ringing,
    /// Дзвонять нам.
    Incoming,
    /// Домовляємось про ключ і з'єднуємось.
    Connecting,
    /// Розмова.
    Talking,
    /// Зв'язок зник, відновлюємо.
    Reconnecting,
    /// Кінець. Далі про цей дзвінок ядро не скаже нічого.
    Ended(CallEnd),
}

const STAGES: [CallStage; 15] = [
    CallStage::Dialing,
    CallStage::Ringing,
    CallStage::Incoming,
    CallStage::Connecting,
    CallStage::Talking,
    CallStage::Reconnecting,
    CallStage::Ended(CallEnd::HungUp),
    CallStage::Ended(CallEnd::Busy),
    CallStage::Ended(CallEnd::Missed),
    CallStage::Ended(CallEnd::Elsewhere),
    CallStage::Ended(CallEnd::Forbidden),
    CallStage::Ended(CallEnd::Version),
    CallStage::Ended(CallEnd::Unsafe),
    CallStage::Ended(CallEnd::Lost),
    CallStage::Ended(CallEnd::Failed),
];

/// Пристрій, якого хоче людина.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gear {
    /// Вимкнено.
    Off,
    /// Увімкнено.
    On,
    /// Увімкнули б, але пристрою немає чи він зламався.
    Broken,
}

const GEARS: [Gear; 3] = [Gear::Off, Gear::On, Gear::Broken];

/// Дзвінок, як його показати.
#[derive(Clone, PartialEq, Eq)]
pub struct CallInfo {
    /// Чат із співрозмовником.
    pub chat: i64,
    /// Його ім'я; порожнє — ще невідоме.
    pub name: String,
    /// Дзвонимо ми.
    pub outgoing: bool,
    /// Дзвінок почато з камерою.
    pub video: bool,
    /// Де він зараз.
    pub stage: CallStage,
    /// Скільки секунд триває розмова.
    pub seconds: u32,
    /// Емодзі, які співрозмовники звіряють голосом; ключа ще немає — порожньо.
    pub emoji: Vec<String>,
    /// З'єднання напряму: співрозмовник бачить нашу IP-адресу.
    pub direct: bool,
    /// Свій мікрофон.
    pub microphone: Gear,
    /// Своя камера.
    pub camera: Gear,
    /// Чи є чим слухати.
    pub speaker: bool,
    /// Чи ввімкнено мікрофон співрозмовника.
    pub their_microphone: bool,
    /// Чи ввімкнено його камеру.
    pub their_camera: bool,
}

/// Дзвінок очима екрана блокування: ні імені, ні тривалості.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Covered {
    /// Дзвінка немає.
    Nothing,
    /// Дзвонять; відповісти можна, лише розблокувавши.
    Incoming,
    /// Розмова чи дзвінок від нас.
    Going,
}

const COVERS: [Covered; 3] = [Covered::Nothing, Covered::Incoming, Covered::Going];

/// Що ядро каже про дзвінок.
#[derive(Clone, PartialEq, Eq)]
pub enum CallNews {
    /// Дзвінок змінився. Лише екрану відкритого профілю.
    Shown(CallInfo),
    /// Лише екрану блокування.
    Covered(Covered),
    /// Налаштування, що діють.
    Settings {
        /// Чи можна з'єднуватись із контактами напряму.
        direct: bool,
    },
    /// Звідки брати кадри цього дзвінка. Разом із першим байтом кадру йдуть два дескриптори
    /// кілець: співрозмовник і своя камера. Лише екрану відкритого профілю.
    Pictures,
}

impl CallAsk {
    pub(crate) const fn kind(self) -> u16 {
        match self {
            Self::Dial { .. } => DIAL,
            Self::Answer { .. } => ANSWER,
            Self::HangUp => HANG_UP,
            Self::Microphone(_) => MICROPHONE,
            Self::Camera(_) => CAMERA,
            Self::Direct(_) => DIRECT,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            DIAL => Some(9),
            HANG_UP => Some(0),
            ANSWER | MICROPHONE | CAMERA | DIRECT => Some(1),
            _ => None,
        }
    }

    pub(crate) fn read(kind: u16, r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(match kind {
            DIAL => Self::Dial {
                chat: r.i64()?,
                video: r.bool()?,
            },
            ANSWER => Self::Answer { video: r.bool()? },
            HANG_UP => Self::HangUp,
            MICROPHONE => Self::Microphone(r.bool()?),
            CAMERA => Self::Camera(r.bool()?),
            DIRECT => Self::Direct(r.bool()?),
            _ => return Err(WireError::Kind),
        })
    }

    pub(crate) fn write(self, body: &mut Vec<u8>) {
        match self {
            Self::Dial { chat, video } => {
                body.extend(chat.to_le_bytes());
                body.push(video.into());
            }
            Self::HangUp => {}
            Self::Answer { video: on }
            | Self::Microphone(on)
            | Self::Camera(on)
            | Self::Direct(on) => body.push(on.into()),
        }
    }
}

impl CallInfo {
    /// Чат, ім'я, стадія, секунди, емодзі, пристрої й прапорці.
    const MAX: usize = 8 + 2 + LINE_MAX + 1 + 4 + 1 + EMOJI * (2 + EMOJI_MAX) + 2 + 6;

    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            chat: r.i64()?,
            name: r.string(LINE_MAX)?,
            stage: by_code(&STAGES, r.u8()?)?,
            seconds: r.u32()?,
            emoji: if r.bool()? {
                (0..EMOJI)
                    .map(|_| r.string(EMOJI_MAX))
                    .collect::<Result<_, _>>()?
            } else {
                Vec::new()
            },
            microphone: by_code(&GEARS, r.u8()?)?,
            camera: by_code(&GEARS, r.u8()?)?,
            outgoing: r.bool()?,
            video: r.bool()?,
            direct: r.bool()?,
            speaker: r.bool()?,
            their_microphone: r.bool()?,
            their_camera: r.bool()?,
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        body.extend(self.chat.to_le_bytes());
        put_text(body, &self.name, LINE_MAX)?;
        body.push(code(&STAGES, &self.stage)?);
        body.extend(self.seconds.to_le_bytes());
        body.push((!self.emoji.is_empty()).into());
        if ![0, EMOJI].contains(&self.emoji.len()) {
            return Err(WireError::Value);
        }
        for emoji in &self.emoji {
            put_text(body, emoji, EMOJI_MAX)?;
        }
        body.push(code(&GEARS, &self.microphone)?);
        body.push(code(&GEARS, &self.camera)?);
        body.extend(
            [
                self.outgoing,
                self.video,
                self.direct,
                self.speaker,
                self.their_microphone,
                self.their_camera,
            ]
            .map(u8::from),
        );
        Ok(())
    }
}

impl CallNews {
    pub(crate) const fn kind(&self) -> u16 {
        match self {
            Self::Shown(_) => SHOWN,
            Self::Covered(_) => COVERED,
            Self::Settings { .. } => CALL_SETTINGS,
            Self::Pictures => PICTURES,
        }
    }

    pub(crate) const fn limit(kind: u16) -> Option<usize> {
        match kind {
            SHOWN => Some(CallInfo::MAX),
            COVERED | CALL_SETTINGS => Some(1),
            PICTURES => Some(0),
            _ => None,
        }
    }

    pub(crate) fn read(kind: u16, r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(match kind {
            SHOWN => Self::Shown(CallInfo::read(r)?),
            COVERED => Self::Covered(by_code(&COVERS, r.u8()?)?),
            CALL_SETTINGS => Self::Settings { direct: r.bool()? },
            PICTURES => Self::Pictures,
            _ => return Err(WireError::Kind),
        })
    }

    pub(crate) fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::Shown(info) => info.write(body)?,
            Self::Covered(covered) => body.push(code(&COVERS, covered)?),
            Self::Settings { direct } => body.push((*direct).into()),
            Self::Pictures => {}
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod samples {
    use super::*;

    pub(crate) fn asks() -> Vec<CallAsk> {
        vec![
            CallAsk::Dial {
                chat: 5,
                video: true,
            },
            CallAsk::Answer { video: false },
            CallAsk::HangUp,
            CallAsk::Microphone(true),
            CallAsk::Camera(false),
            CallAsk::Direct(true),
        ]
    }

    /// Найдовший: `limit` мусить його пропустити.
    pub(crate) fn info(stage: CallStage) -> CallInfo {
        CallInfo {
            chat: 5,
            name: "x".repeat(LINE_MAX),
            outgoing: true,
            video: false,
            stage,
            seconds: 61,
            emoji: vec!["y".repeat(EMOJI_MAX); EMOJI],
            direct: true,
            microphone: Gear::On,
            camera: Gear::Broken,
            speaker: false,
            their_microphone: true,
            their_camera: false,
        }
    }

    pub(crate) fn news() -> Vec<CallNews> {
        let mut all: Vec<_> = STAGES.map(|stage| CallNews::Shown(info(stage))).into();
        all.push(CallNews::Shown(CallInfo {
            emoji: Vec::new(),
            ..info(CallStage::Incoming)
        }));
        all.extend(COVERS.map(CallNews::Covered));
        all.push(CallNews::Settings { direct: true });
        all.push(CallNews::Pictures);
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_carries_all_its_emoji_or_none() {
        let mut info = samples::info(CallStage::Talking);
        info.emoji.pop();
        assert_eq!(info.write(&mut Vec::new()), Err(WireError::Value));
    }
}
