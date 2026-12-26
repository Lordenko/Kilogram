//! Реакції, голоси, відкладене, реклама, картка чату, боти й посилання.

use grammers_tl_types::{Deserializable, Serializable, enums, types};
use kg_ipc::{
    AboutAsk, AdAct, AdPlace, AdStep, CardInfo, DutyAsk, DutyNews, Guard, LaterAsk, LinkAsk,
    LinkStep, NewPoll, Numbers, PollAsk, ReactAct, Reacting, Trust, bot_chats, bot_rights,
    poll_bits,
};
use kg_store::chats::{Mark, Poll, Reaction, Votes, answer_flags, poll_flags};

use super::*;
use crate::net::{Ad, Allowed, Connected, Connection, DutyTold, DutyWork, Full, Manager};

const SAVED: i64 = 7;
const BOT: i64 = 8;

fn duty(base: &mut Base, ask: DutyAsk<'_>) -> Answer {
    base.ask(Ask::Duty(Box::new(ask.into())))
}

fn news(answer: &Answer) -> Vec<&DutyNews> {
    let told = answer.tell.iter().filter_map(|told| match told {
        ToUi::Duty(news) => Some(news),
        _ => None,
    });
    told.collect()
}

fn works(answer: &Answer) -> Vec<&DutyWork> {
    let works = answer.works.iter().filter_map(|work| match work {
        Work::Duty(work) => Some(work),
        _ => None,
    });
    works.collect()
}

fn only(answer: &Answer) -> &DutyWork {
    let [work] = works(answer)[..] else {
        panic!("{}", works(answer).len());
    };
    work
}

fn card(answer: &Answer) -> &CardInfo {
    let found = news(answer).into_iter().find_map(|news| match news {
        DutyNews::Card(card) => Some(&**card),
        _ => None,
    });
    found.unwrap()
}

fn link(answer: &Answer) -> &LinkInfo {
    let found = news(answer).into_iter().find_map(|news| match news {
        DutyNews::Link(link) => Some(link),
        _ => None,
    });
    found.unwrap()
}

/// Номер нового відкладеного чи опитування і чому його не взято.
fn posted(answer: &Answer) -> Option<(u32, Option<ChatRefusal>)> {
    news(answer).into_iter().find_map(|news| match news {
        DutyNews::Posted(posted) => Some((posted.number, posted.why)),
        _ => None,
    })
}

fn told(base: &mut Base, told: DutyTold) -> Answer {
    base.told(vec![Told::Duty(Box::new(told))])
}

pub(super) fn full() -> Full {
    Full {
        about: "Про себе".into(),
        members: 0,
        dc: 4,
        risk: false,
        guards: (false, false),
        later: false,
        manager: None,
        allowed: Allowed::All(true),
        unique: 0,
        online: 0,
        dress: crate::net::Dress::default(),
        helpers: Vec::new(),
    }
}

fn know(base: &mut Base, chat: i64, full: Full) -> Answer {
    let full = Some(Box::new(full));
    told(base, DutyTold::Full { chat, full })
}

pub(super) fn user(id: i64, change: impl FnOnce(&mut types::User)) -> Peer {
    let raw = [&[0; 8][..], &id.to_le_bytes()].concat();
    let mut user = types::User::from_bytes(&raw).unwrap();
    user.access_hash = Some(1);
    change(&mut user);
    user.bot_info_version = user.bot.then_some(1);
    let kind = if id == SAVED {
        ChatKind::Saved
    } else if user.bot {
        ChatKind::Bot
    } else {
        ChatKind::Person
    };
    Peer {
        id,
        hash: Some(1),
        face: None,
        kind: kind.code(),
        title: format!("Людина {id}"),
        flags: peer_flags::WRITE,
        tl: enums::User::User(user).to_bytes(),
    }
}

fn emoji(emoji: &str) -> Mark {
    Mark::Emoji(emoji.into())
}

fn react<'a>(chat: i64, id: i64, on: bool, emoji: &'a str) -> DutyAsk<'a> {
    let act = ReactAct::Set(on, Reacting::Emoji(emoji));
    DutyAsk::React { chat, id, act }
}

/// Сервер відповів на прохання про ці реакції.
fn settle(base: &mut Base, id: i32, marks: &[&str]) {
    let (chat, marks) = (GROUP, marks.iter().map(|one| emoji(one)).collect());
    told(base, DutyTold::Reacted { chat, id, marks });
}

fn reacted(base: &mut Base, id: i32, all: &[(&str, Option<i32>)]) -> Answer {
    let one = |(mark, mine): &(&str, _)| Reaction {
        mark: emoji(mark),
        count: 2,
        mine: *mine,
    };
    base.apply(vec![Change::Reactions {
        fresh: None,
        chat: GROUP,
        id,
        min: false,
        all: all.iter().map(one).collect(),
    }])
}

#[test]
fn a_reaction_joins_the_ones_the_server_named() {
    let mut base = base();
    base.filled(GROUP, 1..4, 3);
    let answer = base.ask(open(GROUP, 0));
    assert!(works(&answer).contains(&&DutyWork::Full(GROUP)));
    assert!(card(&answer).loading);
    // Чого чат дозволяє, ще не відомо: вибір прийде, коли сервер скаже.
    let act = ReactAct::Choice;
    let (chat, id) = (GROUP, 3);
    let answer = duty(&mut base, DutyAsk::React { chat, id, act });
    assert!(news(&answer).is_empty() && works(&answer).len() == 2);
    let all = vec![
        (emoji("👍"), false),
        (emoji("🔥"), false),
        (emoji("🐳"), true),
    ];
    assert!(news(&told(&mut base, DutyTold::Marks(all))).is_empty());
    let answer = know(&mut base, GROUP, full());
    let choice = news(&answer).into_iter().find_map(|news| match news {
        DutyNews::Choice(choice) => Some(choice),
        _ => None,
    });
    let choice = choice.unwrap();
    // Преміальної без Premium не пропонуємо.
    assert_eq!((choice.id, choice.limit, choice.marks.len()), (3, 1, 2));

    let answer = duty(&mut base, react(GROUP, 3, true, "👍"));
    let marks = vec![emoji("👍")];
    let (chat, id) = (GROUP, 3);
    assert!(only(&answer) == &DutyWork::React { chat, id, marks });
    // Нічого не показуємо, доки сервер не погодився.
    assert!(answer.tell.is_empty());
    settle(&mut base, id, &["👍"]);
    let answer = reacted(&mut base, 3, &[("👍", Some(0)), ("❤", None)]);
    let shown = &messages(&answer)[0].extra.reactions;
    assert!(shown.len() == 2 && shown[0].mine && !shown[1].mine);
    assert!(works(&duty(&mut base, react(GROUP, 3, true, "👍"))).is_empty());
    // Другу без Premium ставимо замість першої; чужу повторити можна завжди.
    let answer = duty(&mut base, react(GROUP, 3, true, "❤"));
    let marks = vec![emoji("❤")];
    assert!(only(&answer) == &DutyWork::React { chat, id, marks });
    settle(&mut base, id, &["❤"]);
    let answer = duty(&mut base, react(GROUP, 3, false, "👍"));
    let marks = Vec::new();
    assert!(only(&answer) == &DutyWork::React { chat, id, marks });
    for (id, emoji, why) in [
        (3, "🐳", ChatRefusal::Forbidden),
        (99, "👍", ChatRefusal::Gone),
        (-1, "👍", ChatRefusal::Gone),
    ] {
        let answer = duty(&mut base, react(GROUP, id, true, emoji));
        assert_eq!(refusal(&answer), Some(why));
    }
}

#[test]
fn premium_reacts_with_three() {
    let mut base = base();
    base.apply(vec![Change::Peer(user(SAVED, |me| me.premium = true))]);
    base.filled(GROUP, 1..4, 3);
    base.ask(open(GROUP, 0));
    know(&mut base, GROUP, full());
    let all = ["1", "2", "3", "4"].map(|mark| (emoji(mark), true));
    told(&mut base, DutyTold::Marks(all.to_vec()));
    // Порядок — у якому ставили, а не в якому прийшли.
    reacted(
        &mut base,
        3,
        &[("3", Some(2)), ("1", Some(0)), ("2", Some(1))],
    );
    let answer = duty(&mut base, react(GROUP, 3, true, "4"));
    let DutyWork::React { marks, .. } = only(&answer) else {
        panic!();
    };
    assert!(*marks == ["2", "3", "4"].map(emoji));
}

#[test]
fn a_reaction_in_flight_is_not_lost_to_the_next_one() {
    let mut base = base();
    base.apply(vec![Change::Peer(user(SAVED, |me| me.premium = true))]);
    base.filled(GROUP, 1..4, 3);
    base.ask(open(GROUP, 0));
    know(&mut base, GROUP, full());
    let all = ["1", "2", "3"].map(|mark| (emoji(mark), false));
    told(&mut base, DutyTold::Marks(all.to_vec()));
    let (chat, id) = (GROUP, 3);
    let marks = |all: &[&str]| all.iter().map(|one| emoji(one)).collect::<Vec<_>>();
    let sent = |answer: &Answer| match only(answer) {
        DutyWork::React { marks, .. } => marks.clone(),
        _ => panic!(),
    };
    let answer = duty(&mut base, react(chat, 3, true, "1"));
    assert!(sent(&answer) == marks(&["1"]));
    // Сервер ще мовчить, а людина вже ставить другу.
    let answer = duty(&mut base, react(chat, 3, true, "2"));
    assert!(sent(&answer) == marks(&["1", "2"]));
    // Відповідь на перше прохання другого не скасовує.
    settle(&mut base, id, &["1"]);
    reacted(&mut base, id, &[("1", Some(0))]);
    let answer = duty(&mut base, react(chat, 3, true, "3"));
    assert!(sent(&answer) == marks(&["1", "2", "3"]));
    // Не взяв — і рахуємо знову від того, що в нього є.
    settle(&mut base, id, &["1", "2", "3"]);
    let answer = duty(&mut base, react(chat, 3, true, "2"));
    assert!(sent(&answer) == marks(&["1", "2"]));
}

#[test]
fn a_choice_without_the_list_ends_empty() {
    let mut base = base();
    base.filled(GROUP, 1..4, 3);
    base.ask(open(GROUP, 0));
    let act = ReactAct::Choice;
    let (chat, id) = (GROUP, 3);
    let ask = || DutyAsk::React { chat, id, act };
    let empty = |answer: &Answer| {
        let choice = |news: &DutyNews| matches!(news, DutyNews::Choice(c) if c.marks.is_empty());
        news(answer).into_iter().any(choice)
    };
    duty(&mut base, ask());
    // Списку немає, а відомості про чат ще в дорозі: чекати більше нема чого.
    assert!(empty(&told(&mut base, DutyTold::Marks(Vec::new()))));
    know(&mut base, GROUP, full());
    // Наступного разу питаємо знову.
    let answer = duty(&mut base, ask());
    assert!(only(&answer) == &DutyWork::Marks);
}

#[test]
fn a_card_the_server_did_not_send_stops_loading() {
    let mut base = base();
    base.filled(PERSON, 1..4, 3);
    let chat = PERSON;
    let failed = || DutyTold::Full { chat, full: None };
    base.ask(open(PERSON, 0));
    // Ядро питало саме: людина нічого не просила.
    let answer = told(&mut base, failed());
    assert!(!card(&answer).loading && refusal(&answer).is_none());
    let answer = duty(&mut base, DutyAsk::About(AboutAsk::Card(chat)));
    assert!(card(&answer).loading);
    let answer = told(&mut base, failed());
    assert!(!card(&answer).loading && refusal(&answer) == Some(ChatRefusal::Failed));
}

#[test]
fn a_chat_that_forbids_reactions_offers_none() {
    let mut base = base();
    base.filled(GROUP, 1..4, 3);
    base.ask(open(GROUP, 0));
    told(&mut base, DutyTold::Marks(vec![(emoji("👍"), false)]));
    let allowed = Allowed::None;
    know(&mut base, GROUP, Full { allowed, ..full() });
    let answer = duty(&mut base, react(GROUP, 3, true, "👍"));
    assert_eq!(refusal(&answer), Some(ChatRefusal::Forbidden));
    // Свій перелік чату діє й для емодзі, яких у загальному немає.
    let allowed = Allowed::Some(vec![emoji("🎃")]);
    let unique = 1;
    let limited = Full {
        allowed,
        unique,
        ..full()
    };
    know(&mut base, GROUP, limited);
    assert!(works(&duty(&mut base, react(GROUP, 3, true, "🎃"))).len() == 1);
    settle(&mut base, 3, &["🎃"]);
    // Різних уже стільки, скільки чат дозволяє.
    reacted(&mut base, 3, &[("❤", None)]);
    let answer = duty(&mut base, react(GROUP, 3, true, "🎃"));
    assert_eq!(refusal(&answer), Some(ChatRefusal::Forbidden));
}

#[test]
fn only_shown_reactions_are_asked_about_again() {
    let mut base = base();
    base.filled(GROUP, 1..8, 7);
    base.ask(open(GROUP, 0));
    let all = &[("👍", None)][..];
    reacted(&mut base, 3, all);
    reacted(&mut base, 5, all);
    let answer = told(&mut base, DutyTold::Stale(GROUP));
    let (chat, ids) = (GROUP, vec![5, 3]);
    assert!(only(&answer) == &DutyWork::Reacted { chat, ids });
    assert!(works(&told(&mut base, DutyTold::Stale(PERSON))).is_empty());
    let answer = base.ask(Ask::Close);
    assert!(only(&answer) == &DutyWork::Watch(None));
    assert!(works(&told(&mut base, DutyTold::Stale(GROUP))).is_empty());
}

fn poll(flags: u32) -> Poll {
    let answer = |text: &str, option| kg_store::chats::Answer {
        text: text.into(),
        option: vec![option],
        voters: None,
        flags: 0,
    };
    Poll {
        id: 11,
        question: "Коли?".into(),
        flags,
        closes: 0,
        answers: vec![answer("Зараз", 40), answer("Потім", 41)],
        votes: Votes::default(),
    }
}

fn with_poll(base: &mut Base, id: i32, out: bool, flags: u32) {
    let extra = Extra {
        poll: Some(poll(flags)),
        ..Extra::default()
    };
    base.apply(vec![Change::New(Row {
        out,
        content: Content::Poll.code(),
        extra,
        ..row(GROUP, id)
    })]);
}

#[test]
fn a_vote_names_the_answers_as_the_server_does() {
    let mut base = base();
    base.filled(GROUP, 1..4, 3);
    base.ask(open(GROUP, 0));
    with_poll(&mut base, 4, false, 0);
    let vote = |base: &mut Base, answers: &[u8]| {
        let (chat, id) = (GROUP, 4);
        duty(base, DutyAsk::Poll(PollAsk::Vote { chat, id, answers }))
    };
    let answer = vote(&mut base, &[1]);
    let (chat, id, options) = (GROUP, 4, vec![vec![41]]);
    assert!(only(&answer) == &DutyWork::Vote { chat, id, options });
    // Кількох варіантів тут не беруть, такого немає, а забирати ще нічого.
    for answers in [&[0, 1][..], &[2], &[]] {
        assert!(refusal(&vote(&mut base, answers)).is_some());
    }
    let votes = |flags| Votes {
        min: false,
        total: Some(1),
        solution: None,
        answers: vec![(vec![41], Some(1), flags)],
    };
    let (id, chosen) = (11, votes(answer_flags::CHOSEN));
    let answer = base.apply(vec![Change::Poll {
        id,
        poll: None,
        votes: chosen,
    }]);
    let shown = messages(&answer)[0].extra.poll.clone().unwrap();
    assert!(shown.flags & poll_bits::VOTED != 0 && shown.flags & poll_bits::CAN_RETRACT != 0);
    assert!(refusal(&vote(&mut base, &[0])).is_some());
    let answer = vote(&mut base, &[]);
    assert!(matches!(only(&answer), DutyWork::Vote { options, .. } if options.is_empty()));
}

#[test]
fn a_new_poll_is_checked_before_it_leaves() {
    let mut base = base();
    base.filled(PERSON, 1..4, 3);
    base.filled(GROUP, 1..4, 3);
    let ask = |base: &mut Base, chat, text: &str| {
        let new = NewPoll {
            number: 3,
            chat,
            topic: 0,
            flags: poll_bits::QUIZ,
            correct: 1,
            solution: " бо так ",
            text,
        };
        duty(base, DutyAsk::Poll(PollAsk::New(new)))
    };
    let answer = ask(&mut base, GROUP, "Коли?\nЗараз\n Потім ");
    let DutyWork::NewPoll(new) = only(&answer) else {
        panic!();
    };
    assert_eq!(new.question, "Коли?");
    assert_eq!(new.answers, ["Зараз", "Потім"]);
    assert_eq!((new.solution.as_str(), new.correct), ("бо так", 1));
    assert!(new.random != 0 && posted(&answer).is_none());
    let long = format!("{}\nа\nб", "а".repeat(256));
    for (chat, text, why) in [
        (GROUP, "Коли?\nЗараз\n ", ChatRefusal::Failed),
        (GROUP, long.as_str(), ChatRefusal::TooLong),
        (PERSON, "Коли?\nа\nб", ChatRefusal::Forbidden),
        (CHANNEL, "Коли?\nа\nб", ChatRefusal::Gone),
    ] {
        let answer = ask(&mut base, chat, text);
        assert_eq!(refusal(&answer), Some(why));
        // Написане лишилось у UI: він мусить знати, що воно не пішло.
        assert!(posted(&answer) == Some((3, Some(why))));
    }
}

#[test]
fn only_an_own_open_poll_is_closed() {
    let mut base = base();
    base.filled(GROUP, 1..4, 3);
    base.ask(open(GROUP, 0));
    with_poll(&mut base, 4, false, 0);
    with_poll(&mut base, 5, true, poll_flags::CLOSED);
    let (chat, why) = (GROUP, Some(ChatRefusal::Forbidden));
    for id in [4, 5] {
        let answer = duty(&mut base, DutyAsk::Poll(PollAsk::Close { chat, id }));
        assert_eq!(refusal(&answer), why);
    }
}

#[test]
fn postponed_messages_live_only_while_they_are_shown() {
    let mut base = base();
    base.filled(PERSON, 1..4, 3);
    base.ask(open(PERSON, 0));
    know(&mut base, PERSON, full());
    let later = |ask| DutyAsk::Later(ask);
    let shown = |answer: &Answer| {
        news(answer).into_iter().find_map(|news| match news {
            DutyNews::Later(list) => Some((list.loading, ids(&list.messages))),
            _ => None,
        })
    };
    let answer = duty(&mut base, later(LaterAsk::Watch(PERSON)));
    assert_eq!(shown(&answer), Some((true, vec![])));
    assert!(only(&answer) == &DutyWork::Later(PERSON));
    // Синхронізація почалась наново — питаємо ще раз.
    let again = base.all_unanswered();
    assert!(again.contains(&Work::Duty(DutyWork::Later(PERSON))));
    let post = |id, date| Row {
        date,
        ..row(PERSON, id)
    };
    // Порядку сервер не обіцяє.
    let (chat, messages) = (PERSON, Some(vec![post(2, NOW + 30), post(1, NOW + 10)]));
    let answer = told(&mut base, DutyTold::Later { chat, messages });
    assert_eq!(shown(&answer), Some((false, vec![1, 2])));
    // Нове стає за часом надсилання.
    let new = DutyTold::LaterNew(Box::new(post(3, NOW + 20)));
    let answer = told(&mut base, new);
    assert_eq!(shown(&answer), Some((false, vec![1, 3, 2])));
    assert!(card(&answer).later);
    let (id, date) = (3, NOW + 60);
    let answer = duty(&mut base, later(LaterAsk::Move { chat, id, date }));
    assert!(only(&answer) == &DutyWork::MoveLater { chat, id, date });
    for ask in [
        LaterAsk::Now { chat, id: 9 },
        LaterAsk::Move {
            chat,
            id,
            date: NOW,
        },
    ] {
        assert!(refusal(&duty(&mut base, later(ask))).is_some());
    }
    let ids = vec![1, 2, 3];
    let answer = told(&mut base, DutyTold::LaterGone { chat, ids });
    assert_eq!(shown(&answer), Some((false, vec![])));
    assert!(!card(&answer).later);
    duty(&mut base, later(LaterAsk::Watch(0)));
    let new = DutyTold::LaterNew(Box::new(post(3, NOW + 20)));
    assert_eq!(shown(&told(&mut base, new)), None);
}

/// Файл, який пошлють згодом, у розмові не з'являється: він у своєму переліку, ще до того, як
/// сервер його взяв, і звідти ж його скасовують.
#[test]
fn a_file_for_later_is_listed_and_not_in_the_chat() {
    let mut base = base();
    base.filled(PERSON, 1..4, 3);
    base.filled(GROUP, 1..4, 3);
    base.ask(open(PERSON, 0));
    know(&mut base, PERSON, full());
    let send = |base: &mut Base, chat, content, later| {
        let Ask::Post {
            mut envelope,
            parcels,
        } = super::post(chat, content, "підпис")
        else {
            panic!("not a post");
        };
        envelope.later = later;
        base.ask(Ask::Post { envelope, parcels })
    };
    let shown = |answer: &Answer| {
        news(answer).into_iter().find_map(|news| match news {
            DutyNews::Later(list) => {
                let messages = list.messages.iter();
                Some(messages.map(|m| (m.id, m.date)).collect::<Vec<_>>())
            }
            _ => None,
        })
    };
    let answer = send(&mut base, PERSON, Content::Photo, NOW + 60);
    assert!(messages(&answer).is_empty(), "it is in the chat");
    assert!(card(&answer).later, "nothing leads to the list");
    let [Work::Send(out)] = answer.works.as_slice() else {
        panic!("not sent");
    };
    assert_eq!(out.later, NOW + 60);
    let random = out.random;
    // Сервер про нього ще не чув і каже, що відкладеного немає: дорога до переліку лишається.
    let answer = know(&mut base, PERSON, full());
    assert!(!answer.tell.iter().any(|told| matches!(told,
        ToUi::Duty(DutyNews::Card(card)) if !card.later)));
    let answer = duty(&mut base, DutyAsk::Later(LaterAsk::Watch(PERSON)));
    let waiting = shown(&answer).unwrap();
    assert!(waiting.len() == 1 && waiting[0].0 < 0 && waiting[0].1 == NOW + 60);
    // Сервер узяв: далі воно — його, під його номером.
    let answer = base.apply(vec![Change::Sent { random, id: 2 }]);
    assert!(messages(&answer).is_empty());
    assert_eq!(shown(&answer), Some(vec![]));

    // Скасувати ще не взяте — справа ядра: сервер про нього не знає.
    let answer = send(&mut base, PERSON, Content::File, kg_ipc::WHEN_ONLINE);
    let id = shown(&answer).unwrap()[0].0;
    let (chat, id) = (PERSON, i32::try_from(id).unwrap());
    let answer = duty(&mut base, DutyAsk::Later(LaterAsk::Delete { chat, id }));
    assert!(matches!(answer.works.as_slice(), [Work::Cancel(_)]));
    assert_eq!(shown(&answer), Some(vec![]));

    // Минуле — це «зараз»: великий файл міг лягати в сховище довше, ніж лишалось чекати.
    let answer = send(&mut base, PERSON, Content::File, NOW);
    assert!(matches!(answer.works.as_slice(), [Work::Send(out)] if out.later == 0));
    assert_eq!(messages(&answer).len(), 1);
    // Одноразового сервер не відкладає, а «в мережі» буває лише людина.
    for (chat, content, later) in [
        (PERSON, Content::OneTime, NOW + 60),
        (GROUP, Content::File, kg_ipc::WHEN_ONLINE),
    ] {
        let answer = send(&mut base, chat, content, later);
        assert!(answer.works.is_empty() && refusal(&answer).is_some());
    }
}

#[test]
fn a_message_for_later_needs_a_time_and_a_place() {
    let mut base = base();
    base.filled(PERSON, 1..4, 3);
    base.filled(GROUP, 1..4, 3);
    let ask = |base: &mut Base, chat, date, text| {
        let (topic, reply, marks) = (0, 2, &[][..]);
        duty(
            base,
            DutyAsk::Later(LaterAsk::Send {
                number: 4,
                chat,
                topic,
                reply: reply.into(),
                date,
                marks,
                text,
            }),
        )
    };
    let online = kg_ipc::WHEN_ONLINE;
    let answer = ask(&mut base, PERSON, online, " потім ");
    let DutyWork::SendLater(new) = only(&answer) else {
        panic!();
    };
    assert_eq!(
        (new.text.as_str(), new.reply, new.date),
        ("потім", 2, online)
    );
    assert!(new.random != 0);
    // «Коли з'явиться» — лише про людину.
    for (chat, date, text) in [
        (GROUP, online, "а"),
        (PERSON, NOW, "а"),
        (PERSON, NOW + 60, "  "),
    ] {
        let answer = ask(&mut base, chat, date, text);
        assert!(posted(&answer) == Some((4, refusal(&answer))));
    }
}

fn paid(random: u8, url: &str) -> Ad {
    Ad {
        random: vec![random],
        url: url.into(),
        recommended: false,
        can_report: true,
        title: "Реклама".into(),
        text: "Купуйте".into(),
        marks: Vec::new(),
        button: "Далі".into(),
        sponsor: String::new(),
        more: String::new(),
        color: -1,
        chat: 0,
    }
}

fn ads(answer: &Answer) -> Option<&kg_ipc::AdList> {
    news(answer).into_iter().find_map(|news| match news {
        DutyNews::Ads(list) => Some(list),
        _ => None,
    })
}

fn advertised(base: &mut Base, all: Vec<Ad>) -> Answer {
    base.apply(vec![Change::Top(row(CHANNEL, 3)), dialog(CHANNEL, 3, 3, 0)]);
    base.ask(open(CHANNEL, 0));
    told(
        base,
        DutyTold::Ads {
            chat: CHANNEL,
            between: 10,
            ads: all,
            peers: Vec::new(),
        },
    )
}

fn act(ad: u32, act: AdAct) -> DutyAsk<'static> {
    DutyAsk::Ad { ad, act }
}

#[test]
fn ads_are_shown_in_channels_and_counted_once() {
    let mut base = base();
    base.filled(GROUP, 1..4, 3);
    let answer = base.ask(open(GROUP, 0));
    assert!(!works(&answer).contains(&&DutyWork::Ads(GROUP)));
    let two = vec![
        paid(1, "https://t.me/some_channel"),
        paid(2, "https://a.example"),
    ];
    let answer = advertised(&mut base, two);
    let list = ads(&answer).unwrap();
    assert!((list.place, list.between, list.ads.len()) == (AdPlace::Post, 10, 2));
    let (own, foreign) = (list.ads[0].ad, list.ads[1].ad);
    // Той самий чат за мить: реклама ще дійсна, і сервер просить не питати.
    let answer = base.ask(open(CHANNEL, 0));
    assert!(!works(&answer).contains(&&DutyWork::Ads(CHANNEL)));
    assert!(ads(&answer).unwrap().ads[0].ad == own);

    let answer = duty(&mut base, act(own, AdAct::Seen));
    assert!(only(&answer) == &DutyWork::AdSeen(vec![1]));
    assert!(works(&duty(&mut base, act(own, AdAct::Seen))).is_empty());

    let click = AdAct::Click {
        media: false,
        full: false,
    };
    let answer = duty(&mut base, act(own, click));
    let [
        DutyWork::AdClick { random, .. },
        DutyWork::Resolve(number, name),
    ] = works(&answer)[..]
    else {
        panic!();
    };
    assert_eq!(
        (random.as_slice(), name.as_str()),
        (&[1][..], "some_channel")
    );
    let (number, chat) = (*number, Some(CHANNEL));
    let peers = Vec::new();
    let found = DutyTold::Resolved {
        number,
        chat,
        peers,
    };
    let answer = told(&mut base, found);
    let there = link(&answer);
    assert!((there.step, there.ad, there.chat) == (LinkStep::Chat, own, CHANNEL));

    // Чужий сайт — лише після «так», а натискання враховано вже раз.
    let answer = duty(&mut base, act(foreign, click));
    assert_eq!(link(&answer).step, LinkStep::Confirm);
    assert!(answer.open.is_none() && works(&answer).len() == 1);
    let answer = duty(&mut base, act(foreign, AdAct::Go));
    assert!(works(&answer).is_empty());
    assert_eq!(answer.open.unwrap().url, "https://a.example");
}

#[test]
fn a_report_answers_with_what_the_server_offered() {
    let mut base = base();
    let answer = advertised(&mut base, vec![paid(1, "https://t.me/some_channel")]);
    let ad = ads(&answer).unwrap().ads[0].ad;
    let answer = duty(&mut base, act(ad, AdAct::Report(None)));
    let (random, option) = (vec![1], Vec::new());
    assert!(only(&answer) == &DutyWork::AdReport { ad, random, option });
    // Варіанта, якого сервер не давав, немає.
    let answer = duty(&mut base, act(ad, AdAct::Report(Some(0))));
    assert!(works(&answer).is_empty() && !news(&answer).is_empty());
    let step = AdStep::Choose;
    let (title, options) = ("Чому?".into(), vec![("Спам".into(), vec![9])]);
    let answer = told(
        &mut base,
        DutyTold::AdReport {
            ad,
            step,
            title,
            options,
        },
    );
    assert!(matches!(news(&answer)[..], [DutyNews::Report(r)] if r.options == ["Спам"]));
    let answer = duty(&mut base, act(ad, AdAct::Report(Some(0))));
    assert!(matches!(only(&answer), DutyWork::AdReport { option, .. } if *option == [9]));
    let answer = duty(&mut base, act(999, AdAct::Report(None)));
    assert!(matches!(news(&answer)[..], [DutyNews::Report(r)] if r.step == AdStep::Expired));
}

#[test]
fn the_card_says_who_and_what_guards() {
    let mut base = base();
    let warned = Peer {
        flags: peer_flags::WRITE | peer_flags::SCAM,
        ..user(PERSON, |user| user.username = Some("someone".into()))
    };
    base.apply(vec![Change::Peer(warned)]);
    base.filled(PERSON, 1..4, 3);
    let answer = base.ask(open(PERSON, 0));
    let first = card(&answer);
    assert!(first.loading && first.name == "someone" && first.trust == Trust::Scam);
    let guards = (false, true);
    base.apply(vec![Change::Guarded {
        chat: PERSON,
        on: true,
    }]);
    let risk = true;
    let answer = know(
        &mut base,
        PERSON,
        Full {
            guards,
            risk,
            ..full()
        },
    );
    let shown = card(&answer).clone();
    assert!(shown.guard == Guard::Theirs && shown.risk && shown.dc == 4 && !shown.loading);
    // Просити зняти чужий захист можна й без Premium, а вмикати свій — ні.
    assert!(shown.can_guard);
    let (chat, on, request) = (PERSON, false, None);
    let answer = duty(&mut base, DutyAsk::About(AboutAsk::Protect { chat, on }));
    assert!(only(&answer) == &DutyWork::Protect { chat, on, request });
    // Захищене не пересилається.
    let shown = db_message(&mut base, 3);
    assert!(!shown.can_forward);
    let answer = base.apply(vec![Change::Guarded { chat, on }]);
    assert!(card(&answer).guard == Guard::Off && !card(&answer).can_guard);
    // Новий об'єкт людини захисту не знімає: про нього каже інша відповідь.
    base.apply(vec![Change::Guarded { chat, on: true }]);
    let peer = user(PERSON, |user| user.first_name = Some("Нове".into()));
    base.apply(vec![Change::Peer(peer)]);
    assert!(!db_message(&mut base, 3).can_forward);
}

fn db_message(base: &mut Base, id: i64) -> Message {
    let answer = base.ask(open(PERSON, 0));
    let history = history(&answer);
    history
        .messages
        .iter()
        .find(|m| m.id == id)
        .unwrap()
        .clone()
}

#[test]
fn a_request_to_lift_the_guard_is_answered_once() {
    let mut base = base();
    base.filled(PERSON, 1..4, 3);
    base.ask(open(PERSON, 0));
    let asked = |detail: &str| {
        Change::New(Row {
            content: Content::GuardAsked.code(),
            detail: detail.into(),
            ..row(PERSON, 4)
        })
    };
    base.apply(vec![asked("0")]);
    let ask = |yes| {
        let (chat, id) = (PERSON, 4);
        DutyAsk::About(AboutAsk::Unprotect { chat, id, yes })
    };
    let answer = duty(&mut base, ask(true));
    let (chat, on, request) = (PERSON, false, Some(4));
    assert!(only(&answer) == &DutyWork::Protect { chat, on, request });
    let (id, content) = (4, Content::GuardAsked.code());
    let detail = "1".into();
    let answer = base.apply(vec![Change::Detail {
        chat,
        id,
        content,
        detail,
    }]);
    assert_eq!(messages(&answer)[0].detail, "1");
    assert!(refusal(&duty(&mut base, ask(false))).is_some());
}

#[test]
fn a_bot_that_runs_the_chat_is_always_named() {
    let mut base = base();
    let bot = user(BOT, |bot| (bot.bot, bot.bot_business) = (true, true));
    base.apply(vec![Change::Peer(bot)]);
    base.filled(PERSON, 1..4, 3);
    base.ask(open(PERSON, 0));
    let pause = || {
        let (chat, on) = (PERSON, true);
        DutyAsk::About(AboutAsk::Pause { chat, on })
    };
    assert!(refusal(&duty(&mut base, pause())).is_some());
    let manager = |paused| {
        Some(Manager {
            bot: BOT,
            can_reply: true,
            paused,
            url: "https://t.me/some_bot?start=x".into(),
        })
    };
    let managed = Full {
        manager: manager(false),
        ..full()
    };
    let answer = know(&mut base, PERSON, managed);
    let bar = card(&answer).bot.clone().unwrap();
    assert!(bar.name == "Людина 8" && bar.can_reply && !bar.paused);
    assert!(matches!(
        only(&duty(&mut base, pause())),
        DutyWork::Pause { on: true, .. }
    ));
    let (chat, paused) = (PERSON, manager(true));
    let answer = told(
        &mut base,
        DutyTold::Managed {
            chat,
            manager: paused,
        },
    );
    assert!(card(&answer).bot.as_ref().unwrap().paused);
    let manage = |base: &mut Base, sure| {
        let chat = PERSON;
        duty(base, DutyAsk::About(AboutAsk::Manage { chat, sure }))
    };
    let answer = manage(&mut base, false);
    assert!(matches!(only(&answer), DutyWork::Resolve(_, name) if name == "some_bot"));
    // Чуже місце — лише з відома людини.
    let foreign = manager(false).map(|manager| Manager {
        url: "https://bots.example/x".into(),
        ..manager
    });
    let _ = told(
        &mut base,
        DutyTold::Managed {
            chat,
            manager: foreign,
        },
    );
    let answer = manage(&mut base, false);
    assert!(answer.open.is_none() && link(&answer).step == LinkStep::Confirm);
    let answer = manage(&mut base, true);
    assert!(
        answer
            .open
            .is_some_and(|link| link.url == "https://bots.example/x")
    );
    let manager = None;
    let answer = told(&mut base, DutyTold::Managed { chat, manager });
    assert!(card(&answer).bot.is_none());
}

#[test]
fn a_bot_is_connected_only_with_the_named_rights() {
    let mut base = base();
    base.apply(vec![
        Change::Peer(user(BOT, |bot| (bot.bot, bot.bot_business) = (true, true))),
        Change::Peer(user(PERSON, |_| ())),
    ]);
    let ask = |base: &mut Base, bot, people: &[i64]| {
        let chats = Numbers::pack(people);
        let chats = Numbers::new(&chats).unwrap();
        duty(
            base,
            DutyAsk::About(AboutAsk::Connect {
                bot,
                rights: bot_rights::REPLY,
                who: bot_chats::NEW,
                chosen: 0,
                chats,
            }),
        )
    };
    let answer = ask(&mut base, BOT, &[PERSON]);
    let how = Connection {
        bot: BOT,
        rights: bot_rights::REPLY,
        who: bot_chats::NEW,
        chosen: Vec::new(),
        except: vec![PERSON],
    };
    assert!(only(&answer) == &DutyWork::Connect(Box::new(how.clone())));
    // Не бот; виняток, якого ми не знаємо: мовчки його викинути — це пустити бота до чату.
    assert!(refusal(&ask(&mut base, PERSON, &[])).is_some());
    assert!(refusal(&ask(&mut base, BOT, &[12345])).is_some());

    let bots = Some(vec![Connected {
        how,
        whole: true,
        date: 5,
        device: "Linux".into(),
        location: "Київ".into(),
    }]);
    let answer = told(
        &mut base,
        DutyTold::Bots {
            bots,
            peers: Vec::new(),
        },
    );
    let [DutyNews::Bots(list)] = news(&answer)[..] else {
        panic!();
    };
    assert!(list.bots[0].name == "Людина 8" && list.bots[0].except[0].title == "Людина 5");
    // Перелік, у якому є не всі, не зберігаємо: кого немає, того бот побачив би.
    let part = Some(vec![Connected {
        how: Connection {
            bot: BOT,
            rights: 0,
            who: bot_chats::EXISTING,
            chosen: Vec::new(),
            except: vec![PERSON],
        },
        whole: false,
        date: 0,
        device: String::new(),
        location: String::new(),
    }]);
    // Ім'я й позначка — з самої новини: у базу людина з неї лягає згодом.
    let far = Peer {
        flags: peer_flags::SCAM,
        ..user(77, |bot| (bot.bot, bot.bot_business) = (true, true))
    };
    let part = DutyTold::Bots {
        bots: part,
        peers: vec![far],
    };
    told(&mut base, part);
    assert_eq!(
        refusal(&ask(&mut base, BOT, &[PERSON])),
        Some(ChatRefusal::TooMany)
    );
    let found = DutyTold::FoundBot {
        bot: 77,
        business: true,
        peers: Vec::new(),
    };
    let answer = told(&mut base, found);
    let [DutyNews::Bots(list)] = news(&answer)[..] else {
        panic!();
    };
    let found = list.found.as_ref().unwrap();
    assert!(found.name == "Людина 77" && found.trust == Trust::Scam);
    let off = |bot| DutyAsk::About(AboutAsk::Disconnect(bot));
    assert!(only(&duty(&mut base, off(BOT))) == &DutyWork::Disconnect(BOT));
    assert!(refusal(&duty(&mut base, off(PERSON))).is_some());
}

fn linked(base: &mut Base, text: &str, marks: &[kg_ipc::Mark]) {
    base.apply(vec![Change::New(Row {
        text: text.into(),
        marks: pack(text, marks.to_vec()).0,
        ..row(PERSON, 4)
    })]);
}

#[test]
fn a_hidden_address_is_shown_before_it_is_opened() {
    use kg_ipc::MarkKind;
    let mut base = base();
    base.filled(PERSON, 1..4, 3);
    base.ask(open(PERSON, 0));
    let click = |base: &mut Base, at, sure| {
        let (chat, id) = (PERSON, 4);
        duty(base, DutyAsk::Link(LinkAsk::Mark { chat, id, at, sure }))
    };
    let site = "https://evil.example/x";
    let hidden = kg_ipc::Mark {
        detail: site.into(),
        ..kg_ipc::Mark::plain(MarkKind::Link, 0, 7)
    };
    linked(&mut base, "bank.ua", &[hidden]);
    let answer = click(&mut base, 0, false);
    assert!((link(&answer).step, link(&answer).url.as_str()) == (LinkStep::Confirm, site));
    assert_eq!(click(&mut base, 0, true).open.unwrap().url, site);
    assert_eq!(link(&click(&mut base, 1, true)).step, LinkStep::Failed);

    // «Так» — лише про ту адресу, яку показали, а не про ту, що в повідомленні тепер.
    let marked = |site: &str| kg_ipc::Mark {
        detail: site.into(),
        ..kg_ipc::Mark::plain(MarkKind::Link, 0, 7)
    };
    linked(&mut base, "bank.ua", &[marked("https://good.example/")]);
    assert_eq!(link(&click(&mut base, 0, false)).step, LinkStep::Confirm);
    linked(&mut base, "bank.ua", &[marked(site)]);
    let answer = click(&mut base, 0, true);
    assert!(answer.open.is_none());
    assert!((link(&answer).step, link(&answer).url.as_str()) == (LinkStep::Confirm, site));
    assert_eq!(click(&mut base, 0, true).open.unwrap().url, site);
    // І лише раз.
    assert!(click(&mut base, 0, true).open.is_none());

    // Видиму адресу відкриваємо одразу, крім схожої на чужу.
    let url = kg_ipc::Mark::plain(MarkKind::Url, 0, 12);
    linked(&mut base, "example.org/", std::slice::from_ref(&url));
    let answer = click(&mut base, 0, false);
    assert_eq!(answer.open.unwrap().url, "https://example.org/");
    linked(&mut base, "ex\u{430}mple.org/", &[url]);
    assert_eq!(link(&click(&mut base, 0, false)).step, LinkStep::Confirm);
    let text = "https://bank.ua@evil.example/";
    let len = u16::try_from(text.len()).unwrap();
    linked(
        &mut base,
        text,
        &[kg_ipc::Mark::plain(MarkKind::Url, 0, len)],
    );
    assert_eq!(link(&click(&mut base, 0, false)).step, LinkStep::Confirm);

    let mention = kg_ipc::Mark::plain(MarkKind::Mention, 0, 9);
    linked(&mut base, "@some_bot", &[mention]);
    let answer = click(&mut base, 0, false);
    assert!(matches!(only(&answer), DutyWork::Resolve(_, name) if name == "some_bot"));
}

#[test]
fn a_bot_gets_its_parameter_only_after_start() {
    use kg_ipc::MarkKind;
    let mut base = base();
    base.filled(PERSON, 1..4, 3);
    base.ask(open(PERSON, 0));
    let text = "https://t.me/some_bot?start=secret";
    let len = u16::try_from(text.len()).unwrap();
    linked(
        &mut base,
        text,
        &[kg_ipc::Mark::plain(MarkKind::Url, 0, len)],
    );
    let (chat, id, at, sure) = (PERSON, 4, 0, false);
    let ask = DutyAsk::Link(LinkAsk::Mark { chat, id, at, sure });
    let answer = duty(&mut base, ask);
    let DutyWork::Resolve(number, _) = only(&answer) else {
        panic!();
    };
    let found = DutyTold::Resolved {
        number: *number,
        chat: Some(BOT),
        peers: vec![user(BOT, |bot| bot.bot = true)],
    };
    let answer = told(&mut base, found);
    assert!(works(&answer).is_empty());
    assert!((link(&answer).step, link(&answer).chat) == (LinkStep::Start, BOT));
    // Чат, якого в базі не було, тепер відкривається.
    assert_eq!(refusal(&base.ask(open(BOT, 0))), None);
    let start = || DutyAsk::Link(LinkAsk::Start(BOT));
    let answer = duty(&mut base, start());
    assert!(matches!(only(&answer), DutyWork::StartBot { param, .. } if param == "secret"));
    assert!(refusal(&duty(&mut base, start())).is_some());
}

#[test]
fn a_paid_result_belongs_to_its_search() {
    use crate::chats::search::Seek;
    let mut base = base();
    let start = |number| {
        Ask::Talk(Talking::Search(Seek::Start(crate::net::Search::new(
            number,
            kg_ipc::SearchFilter::All,
            "канал".into(),
        ))))
    };
    let answer = base.ask(start(5));
    assert!(only(&answer) == &DutyWork::AdPeers(5, "канал".into()));
    let far = -1_000_000_000_009;
    let peers = || match peer(far, ChatKind::Channel, 0) {
        Change::Peer(peer) => vec![peer],
        _ => panic!(),
    };
    let paid = |number| DutyTold::AdPeers {
        number,
        ads: vec![Ad {
            chat: far,
            title: String::new(),
            ..paid(1, "")
        }],
        peers: peers(),
    };
    assert!(news(&told(&mut base, paid(4))).is_empty());
    let answer = told(&mut base, paid(5));
    let list = ads(&answer).unwrap();
    assert!(list.place == AdPlace::Search && list.ads[0].chat == far);
    assert_eq!(list.ads[0].title, format!("Чат {far}"));
    let click = AdAct::Click {
        media: false,
        full: false,
    };
    let ad = list.ads[0].ad;
    let answer = duty(&mut base, act(ad, click));
    assert!((link(&answer).step, link(&answer).chat) == (LinkStep::Chat, far));
    assert_eq!(refusal(&base.ask(open(far, 0))), None);
}

#[test]
fn a_secret_chat_asks_the_server_for_nothing() {
    let mut base = base();
    let secret = kg_store::chats::secret_number(71);
    for ask in [
        DutyAsk::About(AboutAsk::Card(secret)),
        DutyAsk::Later(LaterAsk::Watch(secret)),
        react(secret, 1, true, "👍"),
    ] {
        let answer = duty(&mut base, ask);
        assert!(works(&answer).is_empty() && refusal(&answer).is_some());
    }
}
