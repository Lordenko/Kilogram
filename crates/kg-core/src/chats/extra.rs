//! Реакції, опитування й позначки Telegram очима UI.

use kg_ipc::{AnswerInfo, MessageExtra, PollInfo, ReactionInfo, ReactionMark, Trust, poll_bits};
use kg_store::chats::{Extra, Mark, Poll, answer_flags, peer_flags, poll_flags};

/// Прапорці, які показуємо як є: числа ті самі, і це перевіряє тест.
const SHOWN: u32 = poll_bits::CLOSED
    | poll_bits::PUBLIC
    | poll_bits::MULTIPLE
    | poll_bits::QUIZ
    | poll_bits::FINAL
    | poll_bits::HIDDEN
    | poll_bits::MINE
    | poll_bits::SUBSCRIBERS
    | poll_bits::COUNTRIES;

/// Шахрайство важливіше за підробку, а підробка — за галочку.
pub(super) const fn trust(flags: u32) -> Trust {
    if flags & peer_flags::SCAM != 0 {
        Trust::Scam
    } else if flags & peer_flags::FAKE != 0 {
        Trust::Fake
    } else if flags & peer_flags::VERIFIED != 0 {
        Trust::Verified
    } else {
        Trust::None
    }
}

pub(super) fn mark(mark: &Mark) -> ReactionMark {
    match mark {
        Mark::Emoji(emoji) => ReactionMark::Emoji(emoji.clone()),
        Mark::Custom(id) => ReactionMark::Custom(*id),
        Mark::Paid => ReactionMark::Paid,
    }
}

pub(super) fn is_closed(poll: &Poll, now: i32) -> bool {
    poll.flags & poll_flags::CLOSED != 0 || (poll.closes != 0 && poll.closes <= now)
}

fn poll(poll: &Poll, now: i32) -> PollInfo {
    let voted = poll.is_voted();
    let closed = is_closed(poll, now);
    let bit = |on, bit| if on { bit } else { 0 };
    PollInfo {
        question: poll.question.clone(),
        flags: poll.flags & SHOWN
            | bit(closed, poll_bits::CLOSED)
            | bit(voted, poll_bits::VOTED)
            | bit(!closed && !voted, poll_bits::CAN_VOTE)
            | bit(!closed && voted && is_free(poll), poll_bits::CAN_RETRACT),
        closes: poll.closes,
        total: poll.votes.total.unwrap_or(0),
        solution: poll.votes.solution.clone().unwrap_or_default(),
        answers: poll
            .answers
            .iter()
            .map(|answer| AnswerInfo {
                text: answer.text.clone(),
                // До голосування сервер чисел не каже, а «0 голосів» було б неправдою.
                voters: answer.voters.filter(|_| voted || closed),
                chosen: answer.flags & answer_flags::CHOSEN != 0,
                correct: answer.flags & answer_flags::CORRECT != 0,
            })
            .collect(),
    }
}

/// Голос можна забрати: у вікторині й там, де передумати не можна, — ні.
pub(super) const fn is_free(poll: &Poll) -> bool {
    poll.flags & (poll_flags::QUIZ | poll_flags::FINAL) == 0
}

pub(super) fn extra(extra: &Extra, now: i32) -> MessageExtra {
    let reactions = extra.reactions.iter().map(|one| ReactionInfo {
        mark: mark(&one.mark),
        count: one.count,
        mine: one.mine.is_some(),
    });
    MessageExtra {
        rank: extra.rank.clone(),
        reactions: reactions.collect(),
        poll: extra.poll.as_ref().map(|one| poll(one, now)),
        reach: super::reach::reach(&extra.reach),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poll_flags_are_the_same_numbers() {
        let pairs = [
            (poll_flags::CLOSED, poll_bits::CLOSED),
            (poll_flags::PUBLIC, poll_bits::PUBLIC),
            (poll_flags::MULTIPLE, poll_bits::MULTIPLE),
            (poll_flags::QUIZ, poll_bits::QUIZ),
            (poll_flags::FINAL, poll_bits::FINAL),
            (poll_flags::HIDDEN, poll_bits::HIDDEN),
            (poll_flags::MINE, poll_bits::MINE),
            (poll_flags::SUBSCRIBERS, poll_bits::SUBSCRIBERS),
            (poll_flags::COUNTRIES, poll_bits::COUNTRIES),
        ];
        assert!(pairs.iter().all(|(store, ipc)| store == ipc));
    }

    #[test]
    fn a_scam_is_never_shown_as_verified() {
        let all = peer_flags::SCAM | peer_flags::FAKE | peer_flags::VERIFIED;
        assert_eq!(trust(all), Trust::Scam);
        assert_eq!(trust(all & !peer_flags::SCAM), Trust::Fake);
        assert_eq!(trust(peer_flags::VERIFIED), Trust::Verified);
        assert_eq!(trust(0), Trust::None);
    }
}
