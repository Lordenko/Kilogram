//! Кнопки ботів, inline-боти, коментарі, запрошення й «Збережене».

use super::*;
use crate::net::sync::reach::{
    Asker, Button, Choice, Goods, Invited, Outcome, Question, ReachTold, ReachWork, Saying,
};

const HASH: &str = "AbCd";

const fn at() -> Button {
    Button {
        chat: PERSON,
        id: 4,
        key: 0,
    }
}

fn press() -> ReachWork {
    ReachWork::Press {
        at: at(),
        data: vec![1, 2],
    }
}

fn told(sync: &mut Sync) -> ReachTold {
    let told = sync.told();
    let [Told::Reach(told)] = told.as_slice() else {
        panic!("{}", told.len());
    };
    ReachTold::clone(told)
}

/// Просить і відповідає — звичайною чергою.
fn done(sync: &mut Sync, work: ReachWork, body: Vec<u8>) -> ReachTold {
    sync.add(Work::Reach(work));
    let (ask, _) = is_work(sync.next());
    sync.answered(ask, Ok(body));
    told(sync)
}

/// Просить і відповідає — збоку.
fn aside(sync: &mut Sync, work: ReachWork, body: Vec<u8>) -> ReachTold {
    sync.add(Work::Reach(work));
    let (number, _) = sync.next_aside().unwrap();
    sync.ground(number, Some(Ok(body)));
    told(sync)
}

fn says(change: impl FnOnce(&mut types::messages::BotCallbackAnswer)) -> Vec<u8> {
    let mut answer = types::messages::BotCallbackAnswer {
        alert: false,
        has_url: false,
        native_ui: false,
        message: None,
        url: None,
        cache_time: 0,
    };
    change(&mut answer);
    enums::messages::BotCallbackAnswer::Answer(answer).to_bytes()
}

#[test]
fn a_silent_bot_holds_nobody_else() {
    let mut sync = settled(known());
    sync.add(Work::Reach(press()));
    let (number, body) = sync.next_aside().unwrap();
    let request = functions::messages::GetBotCallbackAnswer {
        game: false,
        peer: sync.input(PERSON).unwrap(),
        msg_id: 4,
        data: Some(vec![1, 2]),
        password: None,
    };
    assert_eq!(body, request.to_bytes());
    // У спільній черзі його немає, а решта йде далі.
    assert!(sync.next().is_none());
    sync.add(Work::Send(letter(1, PERSON)));
    is_work(sync.next());
    // Не дочекались: удруге не питаємо — натиснуте двічі буває й двома покупками.
    sync.ground(number, None);
    assert!(matches!(
        told(&mut sync),
        ReachTold::Pressed(place, Outcome::Failed) if place == at()
    ));
    assert!(sync.next_aside().is_none());
    // Запізніле слово вже ні до чого.
    sync.ground(number, Some(Ok(says(|_| {}))));
    assert!(sync.told().is_empty());
}

#[test]
fn what_the_bot_says_has_limits() {
    let mut sync = settled(known());
    let heard = aside(
        &mut sync,
        press(),
        says(|a| a.message = Some("я".repeat(5000))),
    );
    let ReachTold::Pressed(_, Outcome::Says(text, false)) = heard else {
        panic!();
    };
    assert!(text.len() <= kg_ipc::TOAST_MAX);
    let heard = aside(&mut sync, press(), says(|a| a.url = Some("x".repeat(5000))));
    assert!(matches!(heard, ReachTold::Pressed(_, Outcome::Failed)));
    let heard = aside(&mut sync, press(), says(|_| {}));
    assert!(matches!(heard, ReachTold::Pressed(_, Outcome::Done)));
    let heard = aside(&mut sync, press(), vec![1, 2, 3]);
    assert!(matches!(heard, ReachTold::Pressed(_, Outcome::Failed)));
}

#[test]
fn a_new_connection_answers_for_the_lost_one() {
    let mut old = settled(known());
    old.add(Work::Reach(press()));
    let (number, _) = old.next_aside().unwrap();
    let (_answer, wait) = tokio::sync::oneshot::channel();
    old.fly(number, wait);
    assert!(old.next_aside().is_none(), "the bot hears it twice");
    old.add(Work::Reach(ReachWork::Check(3, HASH.into())));
    let lost = old.grounded();
    assert_eq!(lost.len(), 1, "only what flew is lost");
    let mut new = settled(known());
    new.recall(lost);
    assert!(matches!(
        told(&mut new),
        ReachTold::Pressed(_, Outcome::Failed)
    ));
    // Те, що ще не йшло, піде.
    for work in old.posted() {
        new.take(0, work);
    }
    is_work(new.next());
}

#[test]
fn a_place_says_who_is_waiting() {
    let mut sync = settled(known());
    let say = |asker| {
        ReachWork::Say(Box::new(Saying {
            asker,
            room: PERSON.into(),
            reply: 0,
            quote: None,
            random: 77,
            what: Goods::Place(50_450_000, -1),
        }))
    };
    sync.add(Work::Reach(say(Asker::Button(at()))));
    let (ask, body) = is_work(sync.next());
    let sent = functions::messages::SendMedia::from_bytes(&body[LAYERED..]).unwrap();
    let enums::InputMedia::GeoPoint(point) = sent.media else {
        panic!();
    };
    let enums::InputGeoPoint::Point(point) = point.geo_point else {
        panic!();
    };
    assert!((point.lat - 50.45).abs() < 1e-9 && sent.random_id == 77);
    sync.answered(ask, Err(refused(403, "CHAT_WRITE_FORBIDDEN", None)));
    let answers = sync.told();
    assert!(answers.iter().any(|told| matches!(
        told,
        Told::Reach(told) if matches!(**told, ReachTold::Pressed(_, Outcome::Failed))
    )));

    // Відповідь на перший раз загубилась, а місце вже в чаті: людині кажемо, що все гаразд.
    sync.add(Work::Reach(say(Asker::Number(4))));
    let (ask, _) = is_work(sync.next());
    sync.answered(ask, Err(refused(500, "RANDOM_ID_DUPLICATE", None)));
    assert!(sync.told().iter().any(|told| matches!(
        told,
        Told::Duty(told) if matches!(**told, DutyTold::Posted { number: 4, why: None })
    )));
}

#[test]
fn a_group_already_shown_as_one_chat_comes_so() {
    let enums::Dialog::Dialog(group) = dialog(CHANNEL, 5) else {
        panic!();
    };
    let flat = |on| {
        let dialog = types::Dialog {
            view_forum_as_messages: on,
            ..group.clone()
        };
        parse::dialog_flat(&dialog.into())
    };
    for on in [true, false] {
        assert!(flat(on) == Some(Change::Flat { chat: CHANNEL, on }));
    }
    assert!(parse::dialog_flat(&dialog(PERSON, 5)).is_none());
}

fn invitation() -> types::ChatInvite {
    let photo = types::PhotoEmpty { id: 0 };
    let mut raw: types::ChatInvite = blank(&[
        &[0; 4],
        &String::from("Клуб\u{202e}").to_bytes(),
        &enums::Photo::Empty(photo).to_bytes(),
        &12_i32.to_le_bytes(),
        &0_i32.to_le_bytes(),
    ]);
    raw.request_needed = true;
    raw
}

fn invited(told: ReachTold) -> (u32, Invited) {
    let ReachTold::Invite { number, what, .. } = told else {
        panic!();
    };
    (number, what)
}

#[test]
fn an_invitation_names_the_chat_and_then_lets_in() {
    let mut sync = settled(known());
    let body = enums::ChatInvite::Invite(invitation()).to_bytes();
    let (number, what) = invited(done(&mut sync, ReachWork::Check(3, HASH.into()), body));
    let Invited::Ask(chat) = what else {
        panic!();
    };
    assert!(number == 3 && chat.title == "Клуб" && chat.members == 12 && chat.request);

    // Поруч названо ще один чат: впустили в той, про який каже оновлення.
    let enums::Chat::Channel(mut linked) = channel(false) else {
        panic!();
    };
    linked.id = 8;
    let entered = |updates: Vec<enums::Update>, chats: Vec<enums::Chat>| {
        let updates = types::Updates {
            updates,
            users: Vec::new(),
            chats,
            date: 900,
            seq: 0,
        };
        let joined = types::messages::ChatInviteJoinResultOk {
            updates: updates.into(),
        };
        enums::messages::ChatInviteJoinResult::Ok(joined).to_bytes()
    };
    let named = types::UpdateChannel { channel_id: 3 };
    let chats = vec![linked.into(), channel(false)];
    for body in [
        entered(Vec::new(), vec![channel(false)]),
        entered(vec![named.into()], chats),
    ] {
        let (_, what) = invited(done(&mut sync, ReachWork::Join(3, HASH.into()), body));
        assert!(what == Invited::Chat(CHANNEL));
    }
}

#[test]
fn a_refused_invitation_says_why() {
    for (name, why) in [
        ("INVITE_HASH_EXPIRED", Invited::Expired),
        ("INVITE_REQUEST_SENT", Invited::Requested),
        ("CHANNELS_TOO_MUCH", Invited::Full),
        ("SOMETHING_ELSE", Invited::Failed),
    ] {
        let mut sync = settled(known());
        sync.add(Work::Reach(ReachWork::Join(3, HASH.into())));
        let (ask, _) = is_work(sync.next());
        sync.answered(ask, Err(refused(400, name, None)));
        assert!(invited(told(&mut sync)) == (3, why), "{name}");
    }
    // Уже там: лишилось дізнатись, де це.
    let mut sync = settled(known());
    sync.add(Work::Reach(ReachWork::Join(3, HASH.into())));
    let (ask, _) = is_work(sync.next());
    sync.answered(ask, Err(refused(400, "USER_ALREADY_PARTICIPANT", None)));
    assert!(sync.told().is_empty());
    let chat = channel(false);
    let body = enums::ChatInvite::Already(types::ChatInviteAlready { chat }).to_bytes();
    let (ask, _) = is_work(sync.next());
    sync.answered(ask, Ok(body));
    assert!(invited(told(&mut sync)) == (3, Invited::Chat(CHANNEL)));
}

#[test]
fn comments_grow_from_the_first_message_of_the_album() {
    let mut sync = settled(known());
    let found = types::messages::DiscussionMessage {
        messages: vec![message(CHANNEL, 12), message(CHANNEL, 11)],
        max_id: Some(20),
        read_inbox_max_id: None,
        read_outbox_max_id: None,
        unread_count: 5,
        chats: vec![channel(false)],
        users: Vec::new(),
    };
    let body = enums::messages::DiscussionMessage::Message(found).to_bytes();
    let (chat, id) = (CHANNEL, 4);
    let told = done(&mut sync, ReachWork::Thread { chat, id }, body);
    let ReachTold::Thread { thread, peers } = told else {
        panic!();
    };
    let room = Room {
        chat: CHANNEL,
        topic: 11,
    };
    assert!(thread.room == room && thread.post == (CHANNEL, 4));
    assert!((thread.top, thread.seen, thread.unread) == (20, 0, 5));
    assert!(peers.len() == 1 && thread.messages.len() == 2);
    let told = done(&mut sync, ReachWork::Thread { chat, id }, vec![0; 8]);
    assert!(matches!(told, ReachTold::NoThread { .. }));
}

#[test]
fn saved_conversations_are_written_only_when_all_are_known() {
    let mut sync = settled(known());
    let dialogs = |peers: &[(i64, i32)]| {
        let one = |&(chat, top_message): &(i64, i32)| {
            types::SavedDialog {
                pinned: false,
                peer: peer(chat),
                top_message,
            }
            .into()
        };
        peers.iter().map(one).collect::<Vec<enums::SavedDialog>>()
    };
    let slice = |peers: &[(i64, i32)]| {
        enums::messages::SavedDialogs::Slice(types::messages::SavedDialogsSlice {
            count: 2,
            dialogs: dialogs(peers),
            messages: peers.iter().map(|(_, id)| message(ME, *id)).collect(),
            chats: Vec::new(),
            users: vec![person(PERSON)],
        })
        .to_bytes()
    };
    sync.add(Work::Reach(ReachWork::Saved));
    answer(&mut sync, Ask::Work(1), slice(&[(PERSON, 9)]));
    let listed = |sync: &mut Sync| {
        changes(sync).into_iter().find_map(|change| match change {
            Change::Saved { all, whole, .. } => Some((all, whole)),
            _ => None,
        })
    };
    assert!(listed(&mut sync).is_none() && sync.told().is_empty());
    let (ask, body) = is_work(sync.next());
    let next = functions::messages::GetSavedDialogs::from_bytes(&body[LAYERED..]).unwrap();
    assert_eq!((next.offset_id, next.offset_date), (9, 1009));
    // Далі нового немає: це й є кінець.
    sync.answered(ask, Ok(slice(&[(PERSON, 9)])));
    assert!(listed(&mut sync) == Some((vec![(PERSON, 9, false)], true)));
    assert!(matches!(told(&mut sync), ReachTold::Saved(true)));
}

/// Зламаний UI тисне всі кнопки підряд: сервер чує лише кілька водночас.
#[test]
fn only_a_few_bots_are_waited_for_at_once() {
    let mut sync = settled(known());
    let mut waits = Vec::new();
    for key in 0..12 {
        let mut one = press();
        if let ReachWork::Press { at, .. } = &mut one {
            at.key = key;
        }
        sync.add(Work::Reach(one));
    }
    while let Some((number, _)) = sync.next_aside() {
        let (answer, wait) = tokio::sync::oneshot::channel();
        waits.push(answer);
        sync.fly(number, wait);
    }
    assert_eq!(waits.len(), 8);
}

#[test]
fn a_bot_is_asked_about_what_is_typed_now() {
    let mut sync = settled(known());
    let query = |number, text: &str| {
        ReachWork::Query(Box::new(Question {
            number,
            bot: PERSON,
            chat: PERSON,
            text: text.into(),
            from: String::new(),
        }))
    };
    sync.add(Work::Reach(query(1, "к")));
    let (old, _) = sync.next_aside().unwrap();
    sync.add(Work::Reach(query(2, "кіт")));
    let (new, body) = sync.next_aside().unwrap();
    let asked = functions::messages::GetInlineBotResults::from_bytes(&body[LAYERED..]).unwrap();
    assert!(asked.query == "кіт" && asked.geo_point.is_none());
    let send = |id: String| {
        enums::BotInlineResult::Result(types::BotInlineResult {
            id,
            r#type: "article".into(),
            title: Some("Кіт".into()),
            description: None,
            url: None,
            thumb: None,
            content: None,
            send_message: types::BotInlineMessageText {
                no_webpage: false,
                invert_media: false,
                message: "Кіт".into(),
                entities: None,
                reply_markup: None,
            }
            .into(),
        })
    };
    let results = |next: &str| {
        let results = vec![send("a".into()), send("x".repeat(5000))];
        enums::messages::BotResults::Results(types::messages::BotResults {
            gallery: false,
            query_id: 70,
            next_offset: Some(next.into()),
            switch_pm: None,
            switch_webview: None,
            results,
            cache_time: 0,
            users: Vec::new(),
        })
        .to_bytes()
    };
    sync.ground(old, Some(Ok(results(""))));
    assert!(sync.told().is_empty(), "an answer to an older query");
    sync.ground(new, Some(Ok(results("далі"))));
    let ReachTold::Results(2, Some(found)) = told(&mut sync) else {
        panic!();
    };
    assert!(found.items.len() == 1 && found.next == "далі" && found.query == 70);
    let choice = Choice {
        room: PERSON.into(),
        reply: 0,
        quote: None,
        quiet: true,
        random: 9,
        query: 70,
        id: "a".into(),
    };
    sync.add(Work::Reach(ReachWork::Pick(Box::new(choice))));
    let (_, body) = is_work(sync.next());
    let sent = functions::messages::SendInlineBotResult::from_bytes(&body[LAYERED..]).unwrap();
    assert!(sent.silent && sent.random_id == 9 && sent.id == "a");
}
