//! Реакції й опитування зі слів сервера. Межі ставимо тут: далі їх лише показують.

use grammers_tl_types::enums;
use kg_ipc::{ANSWERS_MAX, POLL_TEXT_MAX, REACTIONS_MAX, SOLUTION_MAX};
use kg_store::chats::{Answer, Mark, Poll, Reaction, Votes, answer_flags, poll_flags};

use super::parse::{cut, flag, one_line};

/// Найдовше емодзі реакції, байтів: родина з відтінками шкіри влазить.
const EMOJI_MAX: usize = 64;
/// Чим сервер називає відповідь; довшого він і сам не бере.
const OPTION_MAX: usize = 100;

pub(super) fn mark(reaction: &enums::Reaction) -> Option<Mark> {
    match reaction {
        enums::Reaction::Emoji(e) if e.emoticon.len() <= EMOJI_MAX => {
            // Порожнім емодзі стає й після чистки: протокол до UI такого не везе (`AUDIT.md` C135).
            let emoji = one_line(&e.emoticon, EMOJI_MAX);
            (!emoji.trim().is_empty()).then_some(Mark::Emoji(emoji))
        }
        enums::Reaction::CustomEmoji(e) if e.document_id != 0 => Some(Mark::Custom(e.document_id)),
        enums::Reaction::Paid => Some(Mark::Paid),
        _ => None,
    }
}

pub(super) fn marks<'a>(all: impl IntoIterator<Item = &'a enums::Reaction>) -> Vec<Mark> {
    all.into_iter().filter_map(mark).collect()
}

pub(super) fn reaction(mark: &Mark) -> enums::Reaction {
    use grammers_tl_types::types;
    match mark {
        Mark::Emoji(emoji) => types::ReactionEmoji {
            emoticon: emoji.clone(),
        }
        .into(),
        Mark::Custom(id) => types::ReactionCustomEmoji { document_id: *id }.into(),
        Mark::Paid => enums::Reaction::Paid,
    }
}

/// Реакції повідомлення й чи сервер промовчав, котрі з них наші.
pub(super) fn reactions(raw: &enums::MessageReactions) -> (bool, Vec<Reaction>) {
    let enums::MessageReactions::Reactions(raw) = raw;
    let all = raw.results.iter().filter_map(|one| {
        let enums::ReactionCount::Count(one) = one;
        let count = u32::try_from(one.count).ok().filter(|count| *count > 0)?;
        Some(Reaction {
            mark: mark(&one.reaction)?,
            count,
            mine: one.chosen_order,
        })
    });
    (raw.min, all.take(REACTIONS_MAX).collect())
}

/// Чи є серед реакцій такі, яких автор повідомлення ще не бачив.
pub(super) fn stirred(raw: &enums::MessageReactions) -> bool {
    let enums::MessageReactions::Reactions(raw) = raw;
    let fresh = |one: &enums::MessagePeerReaction| {
        let enums::MessagePeerReaction::Reaction(one) = one;
        one.unread
    };
    raw.recent_reactions.iter().flatten().any(fresh)
}

pub(super) fn poll(raw: &enums::Poll, results: &enums::PollResults) -> Poll {
    let enums::Poll::Poll(raw) = raw;
    let text = |text: &enums::TextWithEntities| {
        let enums::TextWithEntities::Entities(text) = text;
        one_line(&text.text, POLL_TEXT_MAX)
    };
    let answers = raw.answers.iter().filter_map(|answer| match answer {
        enums::PollAnswer::Answer(a) if a.option.len() <= OPTION_MAX => Some(Answer {
            text: text(&a.text),
            option: a.option.clone(),
            voters: None,
            flags: 0,
        }),
        _ => None,
    });
    let limited = raw
        .countries_iso2
        .as_ref()
        .is_some_and(|all| !all.is_empty());
    Poll {
        id: raw.id,
        question: text(&raw.question),
        flags: flag(raw.closed, poll_flags::CLOSED)
            | flag(raw.public_voters, poll_flags::PUBLIC)
            | flag(raw.multiple_choice, poll_flags::MULTIPLE)
            | flag(raw.quiz, poll_flags::QUIZ)
            | flag(raw.revoting_disabled, poll_flags::FINAL)
            | flag(raw.hide_results_until_close, poll_flags::HIDDEN)
            | flag(raw.creator, poll_flags::MINE)
            | flag(raw.subscribers_only, poll_flags::SUBSCRIBERS)
            | flag(limited, poll_flags::COUNTRIES),
        closes: raw.close_date.unwrap_or(0).max(0),
        answers: answers.take(ANSWERS_MAX).collect(),
        votes: votes(results),
    }
}

pub(super) fn votes(raw: &enums::PollResults) -> Votes {
    let enums::PollResults::Results(raw) = raw;
    let count = |count: i32| u32::try_from(count).unwrap_or(0);
    let answers = raw.results.iter().flatten().filter_map(|one| {
        let enums::PollAnswerVoters::Voters(one) = one;
        let flags =
            flag(one.chosen, answer_flags::CHOSEN) | flag(one.correct, answer_flags::CORRECT);
        let known = one.option.len() <= OPTION_MAX;
        known.then(|| (one.option.clone(), one.voters.map(count), flags))
    });
    Votes {
        min: raw.min,
        total: raw.total_voters.map(count),
        solution: raw
            .solution
            .as_ref()
            .map(|text| cut(text.clone(), SOLUTION_MAX)),
        answers: answers.take(ANSWERS_MAX).collect(),
    }
}

#[cfg(test)]
mod tests {
    use grammers_tl_types::types;

    use super::*;

    #[test]
    fn a_reaction_of_nothing_visible_is_dropped() {
        let one = |emoticon: &str| types::ReactionEmoji {
            emoticon: emoticon.into(),
        };
        let all = [one("👍"), one(""), one(" \n"), one("\u{0}")].map(enums::Reaction::from);
        assert!(marks(&all) == [Mark::Emoji("👍".into())]);
    }
}
