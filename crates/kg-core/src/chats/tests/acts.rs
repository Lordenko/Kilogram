//! Дії: кілька чатів і повідомлень одразу, цитата, переходи, хто прочитав, скарга й запрошення.

use kg_ipc::{
    ActAsk, ActNews, Bare, InviteAsk, MarkKind, Numbers, Places, ReplyTo, ReportStep, RowAct, Seek,
    TagAsk, chat_acts,
};
use kg_store::chats::{Folder, folder_flags};

use super::*;
use crate::net::{ActTold, ActWork, Invitation, Invite, TalkWork};

/// Своє в `super::duty::user` — теж під цим номером.
const OWN: i64 = 7;
const MEGA: i64 = -1_000_000_000_008;

fn act(base: &mut Base, ask: ActAsk<'_>) -> Answer {
    base.ask(ask.into())
}

fn on_chats(base: &mut Base, act: RowAct, chats: &[i64]) -> Answer {
    let chats = Numbers::pack(chats);
    let chats = Numbers::new(&chats).unwrap();
    base.ask(ActAsk::Chats { act, chats }.into())
}

fn news(answer: &Answer) -> Vec<&ActNews> {
    let told = answer.tell.iter().filter_map(|told| match told {
        ToUi::Act(news) => Some(news),
        _ => None,
    });
    told.collect()
}

fn acted(answer: &Answer) -> Vec<&ActWork> {
    let works = answer.works.iter().filter_map(|work| match work {
        Work::Act(work) => Some(work),
        _ => None,
    });
    works.collect()
}

/// Людина, група, канал і «Збережене» — з повідомленнями; прочитано до `read`.
fn read_to(read: i32) -> Base {
    let mut base = base();
    base.apply(vec![peer(OWN, ChatKind::Saved, peer_flags::WRITE)]);
    for chat in [PERSON, GROUP] {
        base.filled(chat, 1..12, read);
    }
    for chat in [CHANNEL, OWN] {
        base.filled(chat, 1..12, 11);
    }
    base
}

fn full() -> Base {
    read_to(11)
}

fn said(base: &mut Base, id: i32, text: &str, marks: Vec<kg_ipc::Mark>, flags: u32) {
    let mut row = row(PERSON, id);
    row.text = text.into();
    row.marks = kg_ipc::pack(text, marks).0;
    row.flags = flags;
    base.apply(vec![Change::New(row)]);
}

fn replied(base: &mut Base, id: i64, start: u16, len: u16) -> Result<Outgoing, ChatRefusal> {
    let answer = base.ask(Ask::Send {
        room: PERSON.into(),
        reply: ReplyTo { id, start, len },
        text: "так".into(),
        marks: Vec::new(),
        quiet: false,
    });
    match (answer.works.as_slice(), refusal(&answer)) {
        ([Work::Send(out)], None) => Ok(out.clone()),
        (_, Some(why)) => Err(why),
        _ => panic!(),
    }
}

/// UI каже лише межі: сам фрагмент ядро бере з повідомлення, яке в нього є.
#[test]
fn a_quote_is_cut_from_the_message_itself() {
    let mut base = full();
    let text = "Привіт 😀 світе, як справи";
    let bold = kg_ipc::Mark::plain(MarkKind::Bold, 7, 8);
    said(&mut base, 12, text, vec![bold], 0);
    // «😀 світе» з пробілами по краях: у цитаті їх немає, а місце — вже без них.
    let out = replied(&mut base, 12, 6, 9).unwrap();
    let quote = out.quote.unwrap();
    assert_eq!(
        (out.reply, quote.text.as_str(), quote.at),
        (12, "😀 світе", 7)
    );
    assert_eq!(out.excerpt, "😀 світе");
    let marks = kg_ipc::unpack(&quote.text, &quote.marks).unwrap();
    assert_eq!((marks[0].start, marks[0].len), (0, 8));
    // Відповідь на все повідомлення — без цитати.
    let whole = replied(&mut base, 12, 0, 0).unwrap();
    assert!(whole.reply == 12 && whole.quote.is_none() && whole.excerpt.is_empty());
    // Посеред символу, за кінцем тексту, сам пробіл і чого немає.
    let gone = Err(ChatRefusal::Gone);
    for (id, start, len) in [(12, 8, 2), (12, 20, 90), (12, 6, 1), (99, 0, 3)] {
        let got = replied(&mut base, id, start, len).map(|_| ());
        assert_eq!(got, gone, "{id} {start} {len}");
    }
}

/// Виділення не обходить заборони копіювати: цитата вийшла б із повідомлення, якого копіювати не
/// можна.
#[test]
fn what_is_protected_is_not_quoted() {
    let mut base = full();
    said(
        &mut base,
        12,
        "секрет",
        Vec::new(),
        message_flags::PROTECTED,
    );
    let mut once = row(PERSON, 13);
    once.content = Content::OneTime.code();
    once.text = "підпис".into();
    base.apply(vec![Change::New(once)]);
    for id in [12, 13] {
        let forbidden = Err(ChatRefusal::Forbidden);
        assert_eq!(replied(&mut base, id, 0, 6).map(|_| ()), forbidden);
        assert!(replied(&mut base, id, 0, 0).is_ok());
    }
    let long = "я".repeat(1025);
    said(&mut base, 14, &long, Vec::new(), 0);
    let got = replied(&mut base, 14, 0, 1025).map(|_| ());
    assert_eq!(got, Err(ChatRefusal::TooLong));
    assert!(replied(&mut base, 14, 0, 1024).is_ok());
}

#[test]
fn ten_messages_go_to_two_chats() {
    let mut base = full();
    let ids: Vec<i64> = (2..12).collect();
    let (ids, to) = (
        Numbers::pack(&ids),
        Places::pack(&[(GROUP, 0), (0, 0), (GROUP, 0)]),
    );
    let spread = |bare, to, ids| ActAsk::Spread {
        from: PERSON,
        bare,
        to: Places::new(to).unwrap(),
        ids: Numbers::new(ids).unwrap(),
    };
    let answer = act(&mut base, spread(Bare::Whole, &to, &ids));
    let sent = answer.works.iter().map(|work| match work {
        Work::Send(out) => (out.chat, out.forward.unwrap().id),
        _ => panic!(),
    });
    let sent: Vec<_> = sent.collect();
    let wanted = [GROUP, OWN].map(|chat| (2..12).map(move |id| (chat, id)));
    assert_eq!(sent, wanted.into_iter().flatten().collect::<Vec<_>>());
    // Хоч в один чат писати не можна — не йде нікуди, і каже про це чат, звідки несли.
    let to = Places::pack(&[(GROUP, 0), (CHANNEL, 0)]);
    let answer = act(&mut base, spread(Bare::Whole, &to, &ids));
    assert!(answer.works.is_empty());
    assert!(matches!(
        answer.tell.as_slice(),
        [ToUi::ChatRefused { chat: PERSON, why, .. }] if *why == ChatRefusal::Forbidden
    ));
}

#[test]
fn picked_messages_go_at_once_or_not_at_all() {
    let mut base = full();
    let mut mine = row(PERSON, 12);
    mine.out = true;
    base.apply(vec![Change::New(mine)]);
    base.ask(open(PERSON, 0));
    let unsent = base.ask(send(PERSON, 0, "ще в дорозі"));
    let unsent = messages(&unsent)[0].id;
    let delete = |base: &mut Base, chat, for_all, ids: &[i64]| {
        let ids = Numbers::pack(ids);
        let ids = Numbers::new(&ids).unwrap();
        base.ask(ActAsk::Delete { chat, for_all, ids }.into())
    };
    let answer = delete(&mut base, PERSON, false, &[3, 12, unsent, 999, 3]);
    let deleted = Work::Delete {
        chat: PERSON,
        ids: vec![3, 12],
        for_all: false,
    };
    assert_eq!(answer.works.len(), 2);
    assert!(answer.works.contains(&deleted));
    // У каналі чужого не видалити, хоч решта й можна.
    let answer = delete(&mut base, CHANNEL, true, &[2, 3]);
    assert!(answer.works.is_empty() && refusal(&answer) == Some(ChatRefusal::Forbidden));
    let answer = delete(&mut base, PERSON, true, &[998, 999]);
    assert_eq!(refusal(&answer), Some(ChatRefusal::Gone));
}

#[test]
fn a_chat_says_what_can_be_done_with_it() {
    use chat_acts as can;
    let mut base = full();
    base.apply(vec![peer(
        MEGA,
        ChatKind::Group,
        peer_flags::WRITE | peer_flags::PUBLIC,
    )]);
    base.filled(MEGA, 1..2, 1);
    let mut of = |chat, kind, flags| {
        base.apply(vec![peer(chat, kind, flags)]);
        let header = base.db.chats(1, None).header(chat).unwrap().unwrap();
        crate::chats::acts::acts(&header)
    };
    let person = of(PERSON, ChatKind::Person, peer_flags::WRITE);
    let both = can::CLEAR_BOTH | can::DELETE_BOTH;
    assert!(person & both == both && person & (can::LEAVE | can::LINK) == 0);
    let saved = of(OWN, ChatKind::Saved, peer_flags::WRITE);
    assert_eq!(saved & (can::MUTE | can::REPORT | both), 0);
    // Публічну групу читають і ті, хто не в ній: стерти її «в себе» сервер не дає.
    let public = of(MEGA, ChatKind::Group, peer_flags::PUBLIC);
    assert!(public & can::CLEAR == 0 && public & can::LEAVE != 0);
    assert_ne!(of(MEGA, ChatKind::Group, 0) & can::CLEAR, 0);
    // Власник не виходить, а видаляє; у звичайній групі — і те, і те.
    let own = of(CHANNEL, ChatKind::Channel, peer_flags::OWNER);
    assert_eq!(own & (can::DELETE | can::LEAVE), 0);
    assert_ne!(own & can::DESTROY, 0);
    let own = of(GROUP, ChatKind::Group, peer_flags::OWNER);
    let all = can::DELETE | can::LEAVE | can::DESTROY;
    assert_eq!(own & all, all);
    // Лише переглядаємо — ні вийти, ні вимкнути звук.
    let looked = of(CHANNEL, ChatKind::Channel, peer_flags::HIDDEN);
    assert_eq!(looked, can::REPORT | can::LINK);
}

#[test]
fn one_wish_is_done_to_every_picked_chat() {
    let mut base = full();
    let answer = on_chats(&mut base, RowAct::Mute(i32::MAX), &[PERSON, OWN, GROUP]);
    let mute = |chat| ActWork::Mute {
        chat,
        until: i32::MAX,
    };
    // «Збережене» мовчить і так: його минаємо.
    assert_eq!(acted(&answer), [&mute(PERSON), &mute(GROUP)]);
    let answer = on_chats(&mut base, RowAct::Clear { both: true }, &[PERSON, GROUP]);
    let clear = |chat, both| ActWork::Clear {
        chat,
        both,
        upto: 11,
    };
    // У групі «і в них» не буває.
    assert_eq!(acted(&answer), [&clear(PERSON, true), &clear(GROUP, false)]);
    let answer = on_chats(
        &mut base,
        RowAct::Delete { both: false },
        &[PERSON, GROUP, CHANNEL],
    );
    let (chat, both) = (PERSON, false);
    assert_eq!(
        acted(&answer),
        [&ActWork::Drop { chat, both }, &ActWork::Quit(GROUP)]
    );
    let left = TalkWork::Join {
        chat: CHANNEL,
        on: false,
    };
    assert!(answer.works.contains(&Work::Talk(left)));
    // Архів — одним запитом на всіх.
    let answer = on_chats(&mut base, RowAct::Archive(true), &[PERSON, GROUP]);
    let chats = vec![PERSON, GROUP];
    let archive = Work::Talk(TalkWork::Archive { chats, on: true });
    assert!(answer.works == [archive]);
    // Не своє видалити в усіх не можна.
    let answer = on_chats(&mut base, RowAct::Destroy, &[GROUP]);
    assert!(answer.works.is_empty() && refusal(&answer) == Some(ChatRefusal::Forbidden));
}

#[test]
fn everything_is_read_at_once() {
    let mut base = read_to(8);
    base.ask(Ask::Read {
        chat: PERSON,
        id: 11,
    });
    let mut change = dialog(GROUP, 11, 8, 3);
    let Change::Dialog(dialog) = &mut change else {
        panic!();
    };
    (dialog.stirs.mentions, dialog.marked) = (2, true);
    base.apply(vec![change]);
    let answer = act(&mut base, ActAsk::ReadAll(ChatView::All));
    let room = Room::from(GROUP);
    let read = Work::Read { room, upto: 11 };
    let looked = ActWork::AllLooked {
        room,
        mentions: true,
    };
    assert!(answer.works.contains(&read) && answer.works.contains(&Work::Unmark(GROUP)));
    // Решту прочитано й так.
    assert_eq!(answer.works.len(), 3);
    assert_eq!(acted(&answer), [&looked]);
    let header = |base: &mut Base| base.db.chats(1, None).header(GROUP).unwrap().unwrap();
    assert_eq!(header(&mut base).unread, 0);
}

/// Тем групи ще не завантажено: прочитаними вони стають, щойно про них скаже сервер.
#[test]
fn topics_are_read_when_they_come() {
    let mut base = full();
    let topic = |id, top, unread| {
        Change::Topic(kg_store::chats::Topic {
            room: Room {
                chat: MEGA,
                topic: id,
            },
            title: "Тема".into(),
            color: 0,
            icon: 0,
            flags: 0,
            pinned: false,
            top,
            read_in: 0,
            read_out: 0,
            unread,
            stirs: Stirs::default(),
            muted: None,
        })
    };
    let forum = peer_flags::FORUM | peer_flags::WRITE;
    base.apply(vec![
        peer(MEGA, ChatKind::Group, forum),
        dialog(MEGA, 9, 0, 5),
    ]);
    let answer = on_chats(&mut base, RowAct::Read(true), &[MEGA]);
    assert!(answer.works == [Work::Talk(TalkWork::Topics(MEGA))]);
    let reads = |answer: &Answer| {
        let told = |work: &&Work| matches!(work, Work::Read { .. });
        answer
            .works
            .iter()
            .filter(told)
            .cloned()
            .collect::<Vec<_>>()
    };
    let came = || {
        let all = vec![4, 6];
        vec![
            topic(4, 9, 5),
            topic(6, 8, 0),
            Change::Topics { chat: MEGA, all },
        ]
    };
    let (chat, topic) = (MEGA, 4);
    let room = Room { chat, topic };
    assert!(reads(&base.apply(came())) == [Work::Read { room, upto: 9 }]);
    // Удруге список тем уже нічого не читає.
    assert!(reads(&base.apply(came())).is_empty());
    // «Усе побачено» — лише в темі, яку ми знаємо: решти безліч, а черга одна.
    let seen = |topic| ActAsk::Seek {
        chat: MEGA,
        topic,
        to: Seek::MentionsSeen,
    };
    let answer = act(&mut base, seen(77));
    assert!(answer.works.is_empty() && refusal(&answer) == Some(ChatRefusal::Failed));
    assert_eq!(acted(&act(&mut base, seen(4))).len(), 1);
}

/// Переглянути — не прочитати, доки людина сама чогось не напише.
#[test]
fn a_look_is_not_a_reading() {
    let mut base = read_to(8);
    let mut marked = dialog(PERSON, 11, 8, 3);
    let Change::Dialog(dialog) = &mut marked else {
        panic!();
    };
    dialog.marked = true;
    base.apply(vec![marked]);
    let peek = |topic| ActAsk::Peek {
        chat: PERSON,
        topic,
        at: 0,
    };
    let reads = |answer: &Answer| {
        let told = |work: &&Work| matches!(work, Work::Read { .. } | Work::Unmark(_));
        answer.works.iter().filter(told).count()
    };
    let read = || Ask::Read {
        chat: PERSON,
        id: 11,
    };
    let answer = act(&mut base, peek(0));
    assert!(history(&answer).messages.len() == 11 && reads(&answer) == 0);
    assert!(base.ask(read()).works.is_empty());
    base.ask(send(PERSON, 0, "пишу"));
    assert_eq!(reads(&base.ask(read())), 1);
    // Відкритий як завжди знімає й позначку, поставлену руками.
    let (chat, on) = (PERSON, true);
    base.apply(vec![Change::Marked { chat, on }]);
    assert_eq!(reads(&base.ask(open(PERSON, 0))), 1);
}

#[test]
fn only_what_was_really_seen_is_called_seen() {
    let mut base = full();
    let heard = message_flags::MENTION | message_flags::UNHEARD;
    let rows = [
        (12, message_flags::MENTION, Content::Text, false),
        (13, heard, Content::Voice, false),
        (14, 0, Content::Text, false),
        (15, message_flags::STIRRED, Content::Text, true),
    ];
    for (id, flags, content, out) in rows {
        let mut row = row(GROUP, id);
        (row.flags, row.content, row.out) = (flags, content.code(), out);
        base.apply(vec![Change::New(row)]);
    }
    let see = |base: &mut Base, id| base.ask(Ask::Scene(Dressing::Seen { chat: GROUP, id }));
    // Переглянуте без прочитання так і лишається «не баченим».
    let peek = ActAsk::Peek {
        chat: GROUP,
        topic: 0,
        at: 0,
    };
    act(&mut base, peek);
    assert!(see(&mut base, 12).works.is_empty());
    base.ask(open(GROUP, 0));
    // Голосове, якого не слухали, «побаченим» не стає: сервер зрозумів би «прослухано».
    for (id, told) in [(12, 1), (13, 0), (14, 0), (15, 1), (99, 0)] {
        assert_eq!(see(&mut base, id).works.len(), told, "{id}");
    }
}

#[test]
fn a_jump_goes_on_from_the_last_one() {
    let mut base = full();
    base.ask(open(GROUP, 0));
    let seek = |to| ActAsk::Seek {
        chat: GROUP,
        topic: 0,
        to,
    };
    let room = Room::from(GROUP);
    let after = |answer: &Answer| match acted(answer)[..] {
        [ActWork::Unseen { after, .. }] => *after,
        _ => panic!(),
    };
    let found = |base: &mut Base, id, unseen| {
        let place = ActTold::Place { room, id, unseen };
        let answer = base.told(vec![Told::Act(Box::new(place))]);
        let [
            ActNews::Place {
                chat: GROUP, id, ..
            },
        ] = news(&answer)[..]
        else {
            panic!();
        };
        *id
    };
    assert_eq!(after(&act(&mut base, seek(Seek::Mention))), 0);
    assert_eq!(found(&mut base, 5, Some(true)), 5);
    // Дата посередині місця не збиває, а реакції лічаться окремо.
    assert_eq!(found(&mut base, 2, None), 2);
    assert_eq!(after(&act(&mut base, seek(Seek::Mention))), 5);
    assert_eq!(after(&act(&mut base, seek(Seek::Reaction))), 0);
    // Далі немає — і лік починається спочатку.
    assert_eq!(found(&mut base, 0, Some(true)), 0);
    assert_eq!(after(&act(&mut base, seek(Seek::Mention))), 0);
    let answer = act(&mut base, seek(Seek::Start));
    assert!(answer.works.is_empty() && news(&answer).len() == 1);
    // Чат закрили — відповідь ні до чого.
    base.ask(Ask::Close);
    let place = ActTold::Place {
        room,
        id: 5,
        unseen: Some(true),
    };
    assert!(base.told(vec![Told::Act(Box::new(place))]).tell.is_empty());
}

#[test]
fn who_read_and_who_reacted_come_apart() {
    let mut base = full();
    let mut mine = row(GROUP, 12);
    (mine.out, mine.date) = (true, NOW - 60);
    base.apply(vec![Change::New(mine)]);
    let who = |id| ActAsk::Who { chat: GROUP, id };
    let answer = act(&mut base, who(12));
    let read = ActWork::Readers {
        chat: GROUP,
        id: 12,
    };
    assert_eq!(acted(&answer), [&read]);
    assert!(matches!(news(&answer)[..], [ActNews::Who(list)] if list.loading));
    let told = |id, read| {
        let (chat, peers) = (GROUP, Vec::new());
        let read = ActTold::Read {
            chat,
            id,
            read,
            peers,
        };
        vec![Told::Act(Box::new(read))]
    };
    // Відповідь про інше повідомлення показаного не міняє.
    assert!(base.told(told(11, None)).tell.is_empty());
    let answer = base.told(told(12, Some(vec![(PERSON, NOW)])));
    let [ActNews::Who(list)] = news(&answer)[..] else {
        panic!();
    };
    assert!(!list.loading && list.known && list.all.len() == 1);
    assert_eq!(list.all[0].name, format!("Чат {PERSON}"));
    // Про чуже без реакцій питати нема чого.
    let answer = act(&mut base, who(11));
    assert!(acted(&answer).is_empty());
    assert!(matches!(news(&answer)[..], [ActNews::Who(list)] if !list.loading && !list.known));
}

/// Варіантів скарги UI не вигадує: лише номер того, що показали, і лише поки питають саме про це.
#[test]
fn a_report_goes_step_by_step() {
    let mut base = full();
    let ids = Numbers::pack(&[2, 3]);
    let report = |chat, option, comment| ActAsk::Report {
        chat,
        option,
        comment,
        ids: Numbers::new(&ids).unwrap(),
    };
    let failed = |answer: &Answer| {
        answer.works.is_empty()
            && matches!(news(answer)[..], [ActNews::Reported(info)] if info.step == ReportStep::Failed)
    };
    assert!(failed(&act(&mut base, report(CHANNEL, Some(0), ""))));
    assert!(failed(&act(&mut base, report(OWN, None, ""))));
    let answer = act(&mut base, report(CHANNEL, None, ""));
    let asked = |option: &[u8], comment: &str| ActWork::Report {
        chat: CHANNEL,
        ids: vec![2, 3],
        option: option.to_vec(),
        comment: comment.into(),
    };
    assert_eq!(acted(&answer), [&asked(b"", "")]);
    let told = |step, options| {
        let title = "Що не так?".into();
        let chat = CHANNEL;
        vec![Told::Act(Box::new(ActTold::Report {
            chat,
            step,
            title,
            options,
        }))]
    };
    let options = vec![
        ("Спам".into(), b"s".to_vec()),
        ("Інше".into(), b"o".to_vec()),
    ];
    let answer = base.told(told(ReportStep::Choose, options));
    assert!(
        matches!(news(&answer)[..], [ActNews::Reported(info)] if info.options == ["Спам", "Інше"])
    );
    assert!(failed(&act(&mut base, report(CHANNEL, Some(2), ""))));
    let answer = act(&mut base, report(CHANNEL, Some(1), ""));
    assert_eq!(acted(&answer), [&asked(b"o", "")]);
    // Пояснити — тим самим варіантом, який сервер назвав разом із проханням.
    base.told(told(
        ReportStep::Explain,
        vec![(String::new(), b"oc".to_vec())],
    ));
    let answer = act(&mut base, report(CHANNEL, Some(0), " бо так "));
    assert_eq!(acted(&answer), [&asked(b"oc", "бо так")]);
    base.told(told(ReportStep::Done, Vec::new()));
    assert!(failed(&act(&mut base, report(CHANNEL, Some(0), ""))));
}

fn folder(id: i32, flags: u32, chats: Vec<(i64, i32)>) -> Folder {
    Folder {
        id,
        title: "Робота".into(),
        emoticon: String::new(),
        flags,
        color: None,
        tl: vec![9],
        chats,
    }
}

#[test]
fn only_a_plain_folder_is_shared() {
    let mut base = full();
    let public = peer_flags::PUBLIC | peer_flags::WRITE;
    base.apply(vec![
        peer(MEGA, ChatKind::Group, public),
        Change::Folders(vec![
            folder(2, 0, vec![(MEGA, 0), (PERSON, 0)]),
            folder(3, folder_flags::BOTS, vec![(MEGA, 0)]),
        ]),
    ]);
    base.filled(MEGA, 1..2, 1);
    let show = |folder| ActAsk::Invites(InviteAsk::Show(folder));
    let answer = act(&mut base, show(3));
    assert!(matches!(
        news(&answer)[..],
        [ActNews::Invites(list)] if list.why == Some(ChatRefusal::Forbidden) && !list.loading
    ));
    let answer = act(&mut base, show(2));
    assert_eq!(acted(&answer), [&ActWork::Invites(2)]);
    let [ActNews::Invites(list)] = news(&answer)[..] else {
        panic!();
    };
    let on: Vec<_> = list.chats.iter().map(|one| (one.chat, one.on)).collect();
    assert_eq!(on, [(MEGA, true), (PERSON, false)]);
    let new = |base: &mut Base, chats: &[i64]| {
        let chats = Numbers::pack(chats);
        let chats = Numbers::new(&chats).unwrap();
        base.ask(ActAsk::Invites(InviteAsk::New { folder: 2, chats }).into())
    };
    assert_eq!(
        refusal(&new(&mut base, &[MEGA, PERSON])),
        Some(ChatRefusal::Forbidden)
    );
    assert_eq!(acted(&new(&mut base, &[MEGA])).len(), 1);
    let one = |slug: &str| Invite {
        slug: slug.into(),
        url: format!("https://t.me/addlist/{slug}"),
        chats: 1,
    };
    let folder = 2;
    let listed = |base: &mut Base, all| {
        let told = Told::Act(Box::new(ActTold::Invites { folder, all }));
        let answer = base.told(vec![told]);
        let [ActNews::Invites(list)] = news(&answer)[..] else {
            panic!();
        };
        let all = list.invites.iter().map(|one| (one.at, one.url.clone()));
        (list.why, all.collect::<Vec<_>>())
    };
    let (_, all) = listed(&mut base, Ok(vec![one("abc"), one("xyz")]));
    let ats = [all[0].0, all[1].0];
    // Не вийшло нове — старі лишились: прибрати одне з них — єдиний спосіб звільнити місце.
    let (why, left) = listed(&mut base, Err(ChatRefusal::TooMany));
    assert!(why == Some(ChatRefusal::TooMany) && left == all);
    // Перелік змінився, поки людина натискала: прибереться те, що вона бачила, або нічого.
    let (_, left) = listed(&mut base, Ok(vec![one("new"), one("xyz")]));
    assert!(left[1].0 == ats[1] && !ats.contains(&left[0].0));
    let drop = |at| ActAsk::Invites(InviteAsk::Drop { folder: 2, at });
    assert!(acted(&act(&mut base, drop(ats[0]))).is_empty());
    let slug = "xyz".into();
    assert_eq!(
        acted(&act(&mut base, drop(ats[1]))),
        [&ActWork::Uninvite { folder, slug }]
    );
}

/// Прийняти можна лише те запрошення, яке показано, і лише чати з нього.
#[test]
fn only_a_shown_invitation_is_accepted() {
    let mut base = full();
    let join = |base: &mut Base, chats: &[i64]| {
        let chats = Numbers::pack(chats);
        let chats = Numbers::new(&chats).unwrap();
        base.ask(ActAsk::Invites(InviteAsk::Join(chats)).into())
    };
    assert!(acted(&join(&mut base, &[MEGA])).is_empty());
    let shown = Invitation {
        slug: "abc".into(),
        title: "Новини".into(),
        folder: None,
        missing: vec![MEGA],
        there: vec![CHANNEL],
        peers: Vec::new(),
    };
    let answer = base.told(vec![Told::Act(Box::new(ActTold::Invited(Some(Box::new(
        shown,
    )))))]);
    assert!(matches!(
        news(&answer)[..],
        [ActNews::Invited(Some(one))] if !one.joined && one.chats.len() == 2 && one.chats[1].on
    ));
    assert!(acted(&join(&mut base, &[MEGA, PERSON])).is_empty());
    let (slug, chats) = ("abc".into(), vec![MEGA]);
    assert_eq!(
        acted(&join(&mut base, &[MEGA])),
        [&ActWork::Accept { slug, chats }]
    );
}

#[test]
fn tags_are_for_premium() {
    let mut base = full();
    base.apply(vec![Change::Folders(vec![folder(2, 0, vec![(PERSON, 0)])])]);
    let color = |color| ActAsk::Tags(TagAsk::Color { folder: 2, color });
    for ask in [color(Some(3)), ActAsk::Tags(TagAsk::Show(true))] {
        assert_eq!(refusal(&act(&mut base, ask)), Some(ChatRefusal::Forbidden));
    }
    let own = super::duty::user(OWN, |me| {
        (me.is_self, me.premium) = (true, true);
    });
    base.apply(vec![Change::Peer(own)]);
    let answer = act(&mut base, color(Some(3)));
    assert!(matches!(
        answer.works.as_slice(),
        [Work::Talk(TalkWork::Folder(folder))] if folder.color == Some(3) && folder.tl == [9]
    ));
    // Тег у рядку — лише коли їх увімкнено й не в самій папці.
    let tags = |base: &mut Base, view| {
        let db = base.db.chats(1, None);
        let answer = base.book.list(&db, view, (0, 9), NOW).unwrap();
        let [ToUi::Chats(list)] = answer.tell.as_slice() else {
            panic!();
        };
        let row = list.rows.iter().find(|row| row.chat == PERSON);
        row.unwrap().tags.clone()
    };
    assert!(tags(&mut base, ChatView::All).is_empty());
    base.apply(vec![Change::Tags(true)]);
    assert_eq!(tags(&mut base, ChatView::All), [2]);
    assert!(tags(&mut base, ChatView::Folder(2)).is_empty());
}

fn swapped(base: &mut Base, id: i64, content: Content) -> Answer {
    let post = post(PERSON, content, "новий підпис");
    let Ask::Post {
        mut envelope,
        parcels,
    } = post
    else {
        panic!();
    };
    envelope.edit = id;
    base.ask(Ask::Post { envelope, parcels })
}

#[test]
fn a_file_is_replaced_in_its_own_message() {
    let mut base = full();
    let mut mine = row(PERSON, 12);
    (mine.out, mine.date) = (true, NOW - 60);
    mine.content = Content::File.code();
    let mut text = row(PERSON, 13);
    (text.out, text.date) = (true, NOW - 60);
    base.apply(vec![Change::New(mine), Change::New(text)]);
    base.ask(open(PERSON, 0));
    let answer = swapped(&mut base, 12, Content::Photo);
    assert!(matches!(
        answer.works.as_slice(),
        [Work::Send(out)] if out.edit == 12 && out.load.is_some() && out.text == "новий підпис"
    ));
    // Нового рядка немає: повідомлення те саме, лише в дорозі.
    let shown = messages(&answer);
    assert!(shown.len() == 1 && shown[0].id == 12 && shown[0].delivery == Delivery::Pending);
    let again = swapped(&mut base, 12, Content::Photo);
    assert_eq!(refusal(&again), Some(ChatRefusal::TooMany));
    // У тексті файла не буває, а чуже не змінити.
    for id in [13, 11] {
        let answer = swapped(&mut base, id, Content::Photo);
        assert_eq!(refusal(&answer), Some(ChatRefusal::Forbidden), "{id}");
    }
}
