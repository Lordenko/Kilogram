//! Подробиці, які є не в кожного повідомлення: реакції, опитування, звання автора, кнопки й картки.

use crate::chats::{LINE_MAX, many, put_count};
use crate::reach::MessageReach;
use crate::wire::{Reader, WireError, put_text};

/// Реакцій під одним повідомленням.
pub const REACTIONS_MAX: usize = 100;
/// Відповідей в опитуванні.
pub const ANSWERS_MAX: usize = 32;
/// Найдовше питання чи відповідь, байтів.
pub const POLL_TEXT_MAX: usize = 1024;
/// Найдовше пояснення вікторини, байтів.
pub const SOLUTION_MAX: usize = 1024;

/// Властивості опитування: [`PollInfo::flags`].
pub mod poll_bits {
    /// Закрите.
    pub const CLOSED: u32 = 1;
    /// Видно, хто як проголосував.
    pub const PUBLIC: u32 = 1 << 1;
    /// Кілька відповідей.
    pub const MULTIPLE: u32 = 1 << 2;
    /// Вікторина.
    pub const QUIZ: u32 = 1 << 3;
    /// Передумати не можна.
    pub const FINAL: u32 = 1 << 4;
    /// Результати — лише після закриття.
    pub const HIDDEN: u32 = 1 << 5;
    /// Створили ми: можна закрити.
    pub const MINE: u32 = 1 << 6;
    /// Голосують лише давні підписники.
    pub const SUBSCRIBERS: u32 = 1 << 7;
    /// Голосують лише з названих країн.
    pub const COUNTRIES: u32 = 1 << 8;
    /// Ми вже проголосували.
    pub const VOTED: u32 = 1 << 9;
    /// Голосувати зараз можна.
    pub const CAN_VOTE: u32 = 1 << 10;
    /// Голос можна забрати.
    pub const CAN_RETRACT: u32 = 1 << 11;

    pub(crate) const ALL: u32 = (1 << 12) - 1;
}

/// Чим відреагували.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReactionMark {
    /// Звичайним емодзі.
    Emoji(String),
    /// Своїм емодзі: номер документа.
    Custom(i64),
    /// Зіркою.
    Paid,
}

/// Реакція на повідомлення.
#[derive(Clone, PartialEq, Eq)]
pub struct ReactionInfo {
    /// Чим.
    pub mark: ReactionMark,
    /// Скільки таких.
    pub count: u32,
    /// Є і наша.
    pub mine: bool,
}

/// Відповідь опитування.
#[derive(Clone, PartialEq, Eq)]
pub struct AnswerInfo {
    /// Текст.
    pub text: String,
    /// Скільки голосів; `None` — ще не видно.
    pub voters: Option<u32>,
    /// Наш голос.
    pub chosen: bool,
    /// Правильна.
    pub correct: bool,
}

/// Опитування.
#[derive(Clone, PartialEq, Eq)]
pub struct PollInfo {
    /// Питання.
    pub question: String,
    /// [`poll_bits`].
    pub flags: u32,
    /// Коли закриється, Unix; 0 — само не закриється.
    pub closes: i32,
    /// Скільки людей проголосувало.
    pub total: u32,
    /// Пояснення вікторини; порожнє — немає чи ще не видно.
    pub solution: String,
    /// Відповіді.
    pub answers: Vec<AnswerInfo>,
}

/// Подробиці повідомлення.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct MessageExtra {
    /// Звання автора в групі (F73).
    pub rank: String,
    /// Реакції.
    pub reactions: Vec<ReactionInfo>,
    /// Опитування.
    pub poll: Option<PollInfo>,
    /// Кнопки, картка, місце, контакт, коментарі; `None` — нічого з цього.
    pub reach: Option<Box<MessageReach>>,
}

impl ReactionMark {
    pub(crate) fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(match r.u8()? {
            0 => {
                let emoji = r.string(LINE_MAX)?;
                if emoji.is_empty() {
                    return Err(WireError::Value);
                }
                Self::Emoji(emoji)
            }
            1 => Self::Custom(r.i64()?),
            2 => Self::Paid,
            _ => return Err(WireError::Value),
        })
    }

    pub(crate) fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        match self {
            Self::Emoji(emoji) if emoji.is_empty() => return Err(WireError::Value),
            Self::Emoji(emoji) => {
                body.push(0);
                put_text(body, emoji, LINE_MAX)?;
            }
            Self::Custom(id) => {
                body.push(1);
                body.extend(id.to_le_bytes());
            }
            Self::Paid => body.push(2),
        }
        Ok(())
    }

    fn len(&self) -> usize {
        match self {
            Self::Emoji(emoji) => emoji.len().saturating_add(3),
            Self::Custom(_) => 9,
            Self::Paid => 1,
        }
    }
}

impl ReactionInfo {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            mark: ReactionMark::read(r)?,
            count: r.u32()?,
            mine: r.bool()?,
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        self.mark.write(body)?;
        body.extend(self.count.to_le_bytes());
        body.push(self.mine.into());
        Ok(())
    }
}

impl AnswerInfo {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            text: r.string(POLL_TEXT_MAX)?,
            voters: if r.bool()? { Some(r.u32()?) } else { None },
            chosen: r.bool()?,
            correct: r.bool()?,
        })
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        put_text(body, &self.text, POLL_TEXT_MAX)?;
        body.push(self.voters.is_some().into());
        if let Some(voters) = self.voters {
            body.extend(voters.to_le_bytes());
        }
        body.extend([self.chosen, self.correct].map(u8::from));
        Ok(())
    }
}

impl PollInfo {
    fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        let poll = Self {
            question: r.string(POLL_TEXT_MAX)?,
            flags: r.u32()?,
            closes: r.i32()?,
            total: r.u32()?,
            solution: r.string(SOLUTION_MAX)?,
            answers: many(r, AnswerInfo::read)?,
        };
        if poll.flags & !poll_bits::ALL != 0 || poll.answers.len() > ANSWERS_MAX {
            return Err(WireError::Value);
        }
        Ok(poll)
    }

    fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        if self.flags & !poll_bits::ALL != 0 || self.answers.len() > ANSWERS_MAX {
            return Err(WireError::Value);
        }
        put_text(body, &self.question, POLL_TEXT_MAX)?;
        body.extend(self.flags.to_le_bytes());
        body.extend(self.closes.to_le_bytes());
        body.extend(self.total.to_le_bytes());
        put_text(body, &self.solution, SOLUTION_MAX)?;
        put_count(body, self.answers.len())?;
        self.answers
            .iter()
            .try_for_each(|answer| answer.write(body))
    }

    fn len(&self) -> usize {
        let answers = self.answers.iter().map(|a| a.text.len().saturating_add(9));
        let texts = self.question.len().saturating_add(self.solution.len());
        answers.fold(texts.saturating_add(18), usize::saturating_add)
    }
}

impl MessageExtra {
    pub(crate) fn read(r: &mut Reader<'_>) -> Result<Self, WireError> {
        let extra = Self {
            rank: r.string(LINE_MAX)?,
            reactions: many(r, ReactionInfo::read)?,
            poll: if r.bool()? {
                Some(PollInfo::read(r)?)
            } else {
                None
            },
            reach: if r.bool()? {
                Some(Box::new(MessageReach::read(r)?))
            } else {
                None
            },
        };
        if extra.reactions.len() > REACTIONS_MAX {
            return Err(WireError::Value);
        }
        Ok(extra)
    }

    pub(crate) fn write(&self, body: &mut Vec<u8>) -> Result<(), WireError> {
        if self.reactions.len() > REACTIONS_MAX {
            return Err(WireError::Value);
        }
        put_text(body, &self.rank, LINE_MAX)?;
        put_count(body, self.reactions.len())?;
        self.reactions.iter().try_for_each(|one| one.write(body))?;
        body.push(self.poll.is_some().into());
        self.poll.as_ref().map_or(Ok(()), |poll| poll.write(body))?;
        body.push(self.reach.is_some().into());
        self.reach
            .as_ref()
            .map_or(Ok(()), |reach| reach.write(body))
    }

    /// Скільки байтів займає в кадрі.
    pub(crate) fn wire_len(&self) -> usize {
        let marks = self
            .reactions
            .iter()
            .map(|one| one.mark.len().saturating_add(5));
        let poll = self.poll.as_ref().map_or(0, PollInfo::len);
        let reach = self.reach.as_ref().map_or(0, |reach| reach.wire_len());
        let rank = self.rank.len().saturating_add(6);
        let rest = poll.saturating_add(rank).saturating_add(reach);
        marks.fold(rest, usize::saturating_add)
    }
}

#[cfg(test)]
pub(crate) mod samples {
    use super::*;

    pub(crate) fn marks() -> [ReactionMark; 3] {
        let emoji = ReactionMark::Emoji("👍🏽".into());
        [emoji, ReactionMark::Custom(-5), ReactionMark::Paid]
    }

    pub(crate) fn extra() -> MessageExtra {
        let answer = |voters, chosen| AnswerInfo {
            text: "Так".into(),
            voters,
            chosen,
            correct: !chosen,
        };
        let reaction = |(mark, mine)| ReactionInfo {
            mark,
            count: 7,
            mine,
        };
        MessageExtra {
            rank: "адмін".into(),
            reactions: marks()
                .into_iter()
                .zip([true, false, true])
                .map(reaction)
                .collect(),
            poll: Some(PollInfo {
                question: "Коли?".into(),
                flags: poll_bits::QUIZ | poll_bits::CAN_VOTE,
                closes: 5,
                total: 9,
                solution: "Бо так".into(),
                answers: vec![answer(Some(4), true), answer(None, false)],
            }),
            reach: Some(Box::new(crate::reach::samples::reach())),
        }
    }
}
