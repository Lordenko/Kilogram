//! Реакції, опитування й звання автора.

use super::*;

fn emoji(emoji: &str, count: u32, mine: Option<i32>) -> Reaction {
    Reaction {
        mark: Mark::Emoji(emoji.into()),
        count,
        mine,
    }
}

fn answer(text: &str, option: u8) -> Answer {
    Answer {
        text: text.into(),
        option: vec![option],
        voters: None,
        flags: 0,
    }
}

fn poll(id: i64) -> Poll {
    Poll {
        id,
        question: "Коли?".into(),
        flags: poll_flags::QUIZ,
        closes: 0,
        answers: vec![answer("Сьогодні", 1), answer("Завтра", 2)],
        votes: Votes::default(),
    }
}

fn with_extra(chat: i64, id: i32, extra: Extra) -> Message {
    Message {
        extra,
        ..message(chat, id)
    }
}

fn extra(chats: &Chats<'_>, chat: i64, id: i32) -> Extra {
    chats.message(chat, id.into()).unwrap().unwrap().extra
}

fn rows(chats: &Chats<'_>, table: &str) -> u32 {
    let sql = format!("SELECT count(*) FROM {table}");
    chats.conn.query_row(&sql, [], |r| r.get(0)).unwrap()
}

#[test]
fn reactions_change_without_the_message() {
    with("reactions", |chats| {
        fresh(chats, PERSON, 10, 10, 0);
        let first = Extra {
            rank: "адмін".into(),
            reactions: vec![emoji("👍", 2, Some(1)), emoji("🔥", 1, None)],
            ..Extra::default()
        };
        apply(chats, &[Change::New(with_extra(PERSON, 11, first.clone()))]);
        assert!(extra(chats, PERSON, 11) == first);
        let told = |min, all| Change::Reactions {
            chat: PERSON,
            id: 11,
            min,
            all,
        };
        let paid = Reaction {
            mark: Mark::Paid,
            count: 9,
            mine: None,
        };
        let custom = Reaction {
            mark: Mark::Custom(77),
            count: 1,
            mine: Some(3),
        };
        // Неповні: котра наша, пам'ятаємо самі.
        let touched = apply(
            chats,
            &[told(true, vec![paid.clone(), emoji("👍", 5, None)])],
        );
        assert!(touched.messages.contains_key(&(PERSON, 11)));
        let now = extra(chats, PERSON, 11);
        assert!(now.reactions == [paid, emoji("👍", 5, Some(1))]);
        assert_eq!(now.rank, "адмін");
        apply(
            chats,
            &[told(false, vec![custom.clone(), emoji("👍", 4, None)])],
        );
        assert!(extra(chats, PERSON, 11).reactions == [custom, emoji("👍", 4, None)]);
        // Правка з каналу теж буває неповною.
        let edit = Extra {
            reactions: vec![emoji("👍", 6, None)],
            min: true,
            ..Extra::default()
        };
        apply(chats, &[told(false, vec![emoji("👍", 5, Some(4))])]);
        apply(chats, &[Change::Edited(with_extra(PERSON, 11, edit))]);
        assert!(extra(chats, PERSON, 11).reactions == [emoji("👍", 6, Some(4))]);
        // Правка несе повідомлення цілим: чого в ній немає, того вже немає.
        apply(chats, &[Change::Edited(message(PERSON, 11))]);
        assert!(extra(chats, PERSON, 11) == Extra::default());
        // Про невідоме повідомлення нічого не лишається.
        let unknown = Change::Reactions {
            chat: PERSON,
            id: 500,
            min: false,
            all: vec![emoji("👍", 1, None)],
        };
        assert!(apply(chats, &[unknown]).messages.is_empty());
        assert_eq!(rows(chats, "tg_reaction"), 0);
    });
}

#[test]
fn one_poll_lives_in_many_chats() {
    with("polls", |chats| {
        fresh(chats, PERSON, 10, 10, 0);
        fresh(chats, CHANNEL, 20, 20, 0);
        let carries = || Extra {
            poll: Some(poll(7)),
            ..Extra::default()
        };
        let new = [
            Change::New(with_extra(PERSON, 11, carries())),
            Change::New(with_extra(CHANNEL, 21, carries())),
        ];
        apply(chats, &new);
        let shown = |chats: &Chats<'_>, chat, id| extra(chats, chat, id).poll.unwrap();
        assert!(!shown(chats, PERSON, 11).is_voted());
        let votes = |min, answers| Votes {
            min,
            total: Some(3),
            solution: Some("Бо так".into()),
            answers,
        };
        let told = |poll, votes| Change::Poll { id: 7, poll, votes };
        let (chosen, correct) = (answer_flags::CHOSEN, answer_flags::CORRECT);
        let whole = vec![(vec![1], Some(2), chosen), (vec![2], Some(1), correct)];
        let touched = apply(chats, &[told(None, votes(false, whole))]);
        // Проголосували в одному чаті — видно в обох.
        assert_eq!(touched.messages.len(), 2);
        for (chat, id) in [(PERSON, 11), (CHANNEL, 21)] {
            let poll = shown(chats, chat, id);
            assert!(poll.is_voted());
            let counts: Vec<_> = poll.answers.iter().map(|a| (a.voters, a.flags)).collect();
            assert_eq!(counts, [(Some(2), chosen), (Some(1), correct)]);
            assert_eq!(poll.votes.total, Some(3));
            assert_eq!(poll.votes.solution.as_deref(), Some("Бо так"));
        }
        // Неповні голоси не кажуть, котрий наш.
        let part = vec![(vec![1], Some(5), 0), (vec![2], Some(4), 0)];
        apply(chats, &[told(None, votes(true, part))]);
        assert_eq!(
            shown(chats, PERSON, 11).answers[0].flags,
            answer_flags::CHOSEN
        );
        assert_eq!(shown(chats, PERSON, 11).answers[1].voters, Some(4));
        // Голос забрали: сервер більше не каже чисел.
        apply(chats, &[told(None, Votes::default())]);
        assert!(!shown(chats, PERSON, 11).is_voted());
        // Закрили, і відповідь додали.
        let mut closed = poll(7);
        closed.flags |= poll_flags::CLOSED;
        closed.answers.push(answer("Ніколи", 3));
        apply(chats, &[told(Some(closed), Votes::default())]);
        let now = shown(chats, CHANNEL, 21);
        assert!(now.flags & poll_flags::CLOSED != 0 && now.answers.len() == 3);
        // Видалене з одного чату ще живе в іншому, а з останнім зникає й саме.
        let gone = |channel, id| Change::Deleted {
            channel,
            ids: vec![id],
        };
        apply(chats, &[gone(None, 11)]);
        assert_eq!((rows(chats, "tg_poll"), rows(chats, "tg_answer")), (1, 3));
        apply(chats, &[gone(Some(CHANNEL), 21)]);
        for table in ["tg_poll", "tg_answer", "tg_extra"] {
            assert_eq!(rows(chats, table), 0, "{table}");
        }
        // Новина про опитування, якого вже ніхто не показує, нічого не лишає.
        apply(chats, &[told(Some(poll(7)), Votes::default())]);
        assert_eq!(rows(chats, "tg_poll"), 0);
    });
}
