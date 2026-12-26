use grammers_tl_types::Identifiable;

use super::*;

mod act;
mod duty;
mod reach;
mod scene;
mod secret;
mod stock;
mod talk;

const ME: i64 = 7;
const PERSON: i64 = 5;
/// Канал 3, як його бачить решта ядра.
const CHANNEL: i64 = -1_000_000_000_003;
const LAYERED: usize = 4;

fn blank<T: Deserializable>(parts: &[&[u8]]) -> T {
    T::from_bytes(&parts.concat()).unwrap()
}

fn person(id: i64) -> enums::User {
    let mut user: types::User = blank(&[&[0; 8], &id.to_le_bytes()]);
    user.access_hash = Some(id * 100);
    user.first_name = Some(format!("Людина {id}"));
    user.into()
}

fn channel(left: bool) -> enums::Chat {
    let mut channel: types::Channel = blank(&[
        &[0; 8],
        &3_i64.to_le_bytes(),
        &String::from("Канал").to_bytes(),
        &enums::ChatPhoto::Empty.to_bytes(),
        &0_i32.to_le_bytes(),
    ]);
    channel.access_hash = Some(300);
    channel.broadcast = true;
    channel.left = left;
    channel.into()
}

fn peer(chat: i64) -> enums::Peer {
    if chat == CHANNEL {
        types::PeerChannel { channel_id: 3 }.into()
    } else {
        types::PeerUser { user_id: chat }.into()
    }
}

fn message(chat: i64, id: i32) -> enums::Message {
    let mut message: types::Message = blank(&[
        &[0; 8],
        &id.to_le_bytes(),
        &peer(chat).to_bytes(),
        &id.saturating_add(1000).to_le_bytes(),
        &format!("текст {id}").to_bytes(),
    ]);
    message.post = chat == CHANNEL;
    message.into()
}

fn dialog(chat: i64, top: i32) -> enums::Dialog {
    types::Dialog {
        pinned: false,
        unread_mark: false,
        view_forum_as_messages: false,
        spam: false,
        peer: peer(chat),
        top_message: top,
        read_inbox_max_id: 0,
        read_outbox_max_id: 0,
        unread_count: 1,
        unread_mentions_count: 0,
        unread_reactions_count: 0,
        unread_poll_votes_count: 0,
        notify_settings: enums::PeerNotifySettings::Settings(blank(&[&[0; 4]])),
        pts: (chat == CHANNEL).then_some(50),
        draft: None,
        folder_id: None,
        ttl_period: None,
    }
    .into()
}

fn state(pts: i32) -> types::updates::State {
    types::updates::State {
        pts,
        qts: 1,
        date: 900,
        seq: 1,
        unread_count: 0,
    }
}

fn dialogs(chats: &[(i64, i32)], whole: bool) -> Vec<u8> {
    let list = chats.iter().map(|&(chat, top)| dialog(chat, top)).collect();
    let messages = chats.iter().map(|&(chat, id)| message(chat, id)).collect();
    let users = vec![person(PERSON), person(ME)];
    let chats = vec![channel(false)];
    let answer: enums::messages::Dialogs = if whole {
        types::messages::Dialogs {
            topics: None,
            dialogs: list,
            messages,
            chats,
            users,
        }
        .into()
    } else {
        types::messages::DialogsSlice {
            count: 1000,
            topics: None,
            dialogs: list,
            messages,
            chats,
            users,
        }
        .into()
    };
    answer.to_bytes()
}

fn peer_dialogs(chats: &[(i64, i32)]) -> Vec<u8> {
    enums::messages::PeerDialogs::Dialogs(types::messages::PeerDialogs {
        topics: None,
        dialogs: chats.iter().map(|&(chat, top)| dialog(chat, top)).collect(),
        messages: chats.iter().map(|&(chat, id)| message(chat, id)).collect(),
        chats: Vec::new(),
        users: Vec::new(),
        state: state(1).into(),
    })
    .to_bytes()
}

fn no_difference() -> Vec<u8> {
    let empty = types::updates::DifferenceEmpty { date: 900, seq: 1 };
    enums::updates::Difference::Empty(empty).to_bytes()
}

fn difference(new: Vec<enums::Message>, other: Vec<enums::Update>, pts: i32) -> Vec<u8> {
    enums::updates::Difference::Difference(types::updates::Difference {
        topics: None,
        new_messages: new,
        new_encrypted_messages: Vec::new(),
        other_updates: other,
        chats: vec![channel(false)],
        users: vec![person(PERSON)],
        state: state(pts).into(),
    })
    .to_bytes()
}

fn refused(code: i32, name: &str, value: Option<u32>) -> RpcError {
    RpcError {
        code,
        name: name.into(),
        value,
        caused_by: None,
    }
}

fn letter(random: i64, chat: i64) -> Outgoing {
    Outgoing {
        edit: 0,
        excerpt: String::new(),
        quote: None,
        num: 0,
        random,
        chat,
        topic: 0,
        text: format!("лист {random}"),
        marks: Vec::new(),
        reply: 0,
        load: None,
        album: None,
        forward: None,
        quiet: false,
        later: 0,
    }
}

/// Акаунт, який уже працював: список є, стан є.
fn known() -> Snapshot {
    Snapshot {
        state: Some(SyncState {
            pts: 10,
            qts: 1,
            date: 900,
            seq: 1,
        }),
        listed: true,
        channels: vec![ChannelState {
            chat: CHANNEL,
            pts: 50,
            behind: false,
        }],
        hashes: vec![(PERSON, 500), (CHANNEL, 300), (ME, 700)],
        ..Snapshot::default()
    }
}

/// Синхронізація без того, про що вона питає на початку щоразу: папок і «без звуку».
fn started(snapshot: Snapshot) -> Sync {
    let mut sync = Sync::new(ME, 1, snapshot);
    sync.talk = Talk::new();
    sync
}

/// Акаунт, який наздогнав сервер.
fn settled(snapshot: Snapshot) -> Sync {
    let mut sync = started(snapshot);
    answer(&mut sync, Ask::Difference, no_difference());
    sync
}

/// Синхронізація питає саме це й отримує відповідь.
fn answer(sync: &mut Sync, expected: Ask, body: Vec<u8>) {
    let (ask, _) = sync.next().unwrap();
    assert_eq!(ask, expected);
    sync.answered(ask, Ok(body));
}

fn is_work(ask: Option<(Ask, Vec<u8>)>) -> (Ask, Vec<u8>) {
    let (ask, body) = ask.unwrap();
    assert!(matches!(ask, Ask::Work(_)), "{ask:?}");
    (ask, body)
}

fn changes(sync: &mut Sync) -> Vec<Change> {
    sync.flush().map_or_else(Vec::new, |batch| batch.changes)
}

fn page(sync: &mut Sync, from: i32, side: Side, answer: enums::messages::Messages) -> (i32, i32) {
    let room = PERSON.into();
    sync.add(Work::Page(Page {
        room,
        from,
        side,
        within: Within::Topic,
    }));
    let (ask, _) = is_work(sync.next());
    sync.answered(ask, Ok(answer.to_bytes()));
    let mut found = None;
    for change in changes(sync) {
        if let Change::Page { room, lo, next, .. } = change {
            assert!(room == PERSON.into() && found.is_none());
            found = Some((lo, next));
        }
    }
    found.unwrap()
}

fn slice(count: i32, ids: &[i32]) -> enums::messages::Messages {
    types::messages::MessagesSlice {
        inexact: false,
        count,
        next_rate: None,
        offset_id_offset: None,
        search_flood: None,
        messages: ids.iter().map(|id| message(PERSON, *id)).collect(),
        topics: Vec::new(),
        chats: Vec::new(),
        users: Vec::new(),
    }
    .into()
}

#[test]
fn a_new_account_loads_both_folders() {
    let mut sync = started(Snapshot::default());
    answer(
        &mut sync,
        Ask::State,
        enums::updates::State::State(state(10)).to_bytes(),
    );
    let first = changes(&mut sync);
    // Рядок стану — перший: за ним іде все інше.
    assert!(matches!(first[0], Change::State(SyncState { pts: 10, .. })));
    assert!(first.contains(&Change::Listed(None)));

    answer(&mut sync, Ask::Dialogs, dialogs(&[(PERSON, 4)], false));
    answer(
        &mut sync,
        Ask::Pins { archived: false },
        peer_dialogs(&[(ME, 9)]),
    );
    // Друга сторінка — від останнього рядка першої.
    let (ask, body) = sync.next().unwrap();
    assert_eq!(ask, Ask::Dialogs);
    let expected = functions::messages::GetDialogs {
        exclude_pinned: true,
        folder_id: Some(0),
        offset_date: 1004,
        offset_id: 4,
        offset_peer: types::InputPeerUser {
            user_id: PERSON,
            access_hash: 500,
        }
        .into(),
        limit: DIALOGS,
        hash: 0,
    };
    assert_eq!(body, expected.to_bytes());
    sync.answered(ask, Ok(dialogs(&[(CHANNEL, 8)], true)));
    answer(&mut sync, Ask::Dialogs, dialogs(&[], true));
    answer(&mut sync, Ask::Pins { archived: true }, peer_dialogs(&[]));
    assert!(sync.next().is_none());

    let all = changes(&mut sync);
    assert!(all.contains(&Change::Pins {
        archived: false,
        order: vec![ME]
    }));
    assert!(all.contains(&Change::Listed(Some(vec![CHANNEL, PERSON, ME]))));
    let place = ChannelState {
        chat: CHANNEL,
        pts: 50,
        behind: false,
    };
    assert!(all.contains(&Change::Channel(place)));
    assert!(changes(&mut sync).is_empty());
}

#[test]
fn a_chat_that_appears_while_the_list_loads_stays() {
    let mut sync = started(Snapshot::default());
    answer(
        &mut sync,
        Ask::State,
        enums::updates::State::State(state(10)).to_bytes(),
    );
    let new = types::UpdateNewMessage {
        message: message(PERSON, 5),
        pts: 11,
        pts_count: 1,
    };
    sync.heard(vec![UpdatesLike::Updates(
        types::Updates {
            updates: vec![new.into()],
            users: vec![person(PERSON)],
            chats: Vec::new(),
            date: 901,
            seq: 0,
        }
        .into(),
    )]);
    for archived in [false, true] {
        answer(&mut sync, Ask::Dialogs, dialogs(&[], true));
        answer(&mut sync, Ask::Pins { archived }, peer_dialogs(&[]));
    }
    assert!(changes(&mut sync).contains(&Change::Listed(Some(vec![PERSON]))));
}

#[test]
fn the_difference_comes_before_the_outbox() {
    let outbox = vec![letter(1, PERSON), letter(2, PERSON)];
    let mut sync = started(Snapshot { outbox, ..known() });
    // Перший лист дійшов, а відповідь загубилась.
    let sent = types::UpdateMessageId {
        id: 20,
        random_id: 1,
    }
    .into();
    answer(
        &mut sync,
        Ask::Difference,
        difference(vec![message(PERSON, 20)], vec![sent], 12),
    );
    let (_, body) = is_work(sync.next());
    let text = "лист 2".to_owned().to_bytes();
    assert!(body.windows(text.len()).any(|w| w == text));
    let all = changes(&mut sync);
    assert!(all.contains(&Change::Sent { random: 1, id: 20 }));
    assert!(matches!(all[0], Change::State(SyncState { pts: 12, .. })));
}

#[test]
fn an_interrupted_request_is_asked_again() {
    let mut sync = started(known());
    let first = sync.next().unwrap();
    assert!(sync.next().unwrap() == first);
    sync.answered(first.0, Ok(no_difference()));

    sync.add(Work::Send(letter(1, PERSON)));
    let first = is_work(sync.next());
    assert!(is_work(sync.next()) == first);
    // Лист чекає скільки завгодно, а сторінку, яка щоразу рве з'єднання, просити годі.
    for _ in 0..10 {
        sync.interrupted(&first.0);
    }
    assert!(is_work(sync.next()) == first);
    sync.add(Work::Cancel(1));
    let page = Page {
        room: PERSON.into(),
        from: 9,
        side: Side::Older,
        within: Within::Topic,
    };
    sync.add(Work::Page(page));
    for _ in 0..BROKEN_MAX {
        let (ask, _) = is_work(sync.next());
        sync.interrupted(&ask);
    }
    assert!(sync.next().is_none());
    let why = ChatRefusal::Failed;
    assert_eq!(sync.told(), [Told::NoPage { page, why, wait: 0 }]);
}

#[test]
fn letters_of_one_chat_keep_their_order() {
    let mut sync = settled(known());
    sync.add(Work::Send(letter(1, CHANNEL)));
    sync.add(Work::Send(letter(2, CHANNEL)));
    sync.add(Work::Send(letter(2, CHANNEL)));
    sync.add(Work::Send(letter(3, PERSON)));
    let (first, _) = is_work(sync.next());
    // Повільний режим каналу: другий лист туди теж чекає, а решта — ні.
    sync.answered(first, Err(refused(420, "SLOWMODE_WAIT", Some(30))));
    let told = Told::Refused {
        chat: CHANNEL,
        why: ChatRefusal::TooMany,
        wait: 30,
        edit: 0,
    };
    assert_eq!(sync.told(), [told]);
    let (other, body) = is_work(sync.next());
    let text = "лист 3".to_owned().to_bytes();
    assert!(body.windows(text.len()).any(|w| w == text));
    sync.answered(other, Err(refused(500, "RANDOM_ID_DUPLICATE", None)));
    assert_eq!(sync.next().unwrap().0, Ask::Difference);
    assert_eq!(sync.works.len(), 2);
    assert!(changes(&mut sync).is_empty());
}

#[test]
fn a_flood_wait_stops_only_its_kind() {
    let mut sync = settled(known());
    sync.add(Work::Send(letter(1, PERSON)));
    let (ask, _) = is_work(sync.next());
    sync.answered(ask, Err(refused(420, "FLOOD_WAIT", Some(60))));
    assert!(sync.next().is_none());
    let left = sync.deadline().duration_since(Instant::now());
    assert!((55..=60).contains(&left.as_secs()), "{left:?}");
    sync.add(Work::Read {
        room: PERSON.into(),
        upto: 4,
    });
    let (ask, _) = is_work(sync.next());
    sync.answered(ask, Ok(Vec::new()));
    let told = Change::ReadTold {
        chat: PERSON,
        upto: 4,
    };
    assert!(changes(&mut sync) == [told]);
}

#[test]
fn a_paused_difference_does_not_spin() {
    let mut sync = started(known());
    let (ask, _) = sync.next().unwrap();
    sync.answered(ask, Err(refused(500, "INTERNAL", None)));
    assert!(sync.next().is_none());
    let left = sync.deadline().duration_since(Instant::now());
    assert!(left > TROUBLE / 2, "{left:?}");

    let mut sync = started(Snapshot::default());
    let (ask, _) = sync.next().unwrap();
    sync.answered(ask, Ok(b"garbage".to_vec()));
    assert!(sync.next().is_none());
    assert!(sync.deadline() > Instant::now() + TROUBLE);
}

#[test]
fn a_refused_letter_is_marked_and_told() {
    let mut sync = settled(known());
    for (error, why) in [
        (
            refused(403, "CHAT_WRITE_FORBIDDEN", None),
            ChatRefusal::Forbidden,
        ),
        (refused(400, "MESSAGE_TOO_LONG", None), ChatRefusal::TooLong),
        (refused(400, "PEER_ID_INVALID", None), ChatRefusal::Gone),
        (refused(400, "PEER_FLOOD", None), ChatRefusal::TooMany),
        (refused(400, "SOMETHING_NEW", None), ChatRefusal::Failed),
    ] {
        sync.add(Work::Send(letter(1, PERSON)));
        let (ask, _) = is_work(sync.next());
        sync.answered(ask, Err(error));
        assert!(changes(&mut sync) == [Change::SendFailed { random: 1 }]);
        assert_eq!(
            sync.told(),
            [Told::Refused {
                chat: PERSON,
                why,
                wait: 0,
                edit: 0,
            }]
        );
    }
    // До чату, якого ми не знаємо, не звернутись.
    sync.add(Work::Send(letter(2, 999)));
    assert!(sync.next().is_none());
    let why = ChatRefusal::Gone;
    assert_eq!(
        sync.told(),
        [Told::Refused {
            chat: 999,
            why,
            wait: 0,
            edit: 0,
        }]
    );
}

#[test]
fn a_sent_letter_leaves_the_queue_with_its_number() {
    let mut sync = settled(known());
    sync.add(Work::Send(letter(1, PERSON)));
    let (ask, body) = is_work(sync.next());
    let request = functions::messages::SendMessage::from_bytes(&body[LAYERED..]).unwrap();
    assert_eq!(request.random_id, 1);
    let update = types::UpdateShortSentMessage {
        out: true,
        id: 21,
        pts: 11,
        pts_count: 1,
        date: 950,
        media: None,
        entities: None,
        ttl_period: None,
    };
    let body = enums::Updates::from(update.clone()).to_bytes();
    // Форк віддає це раніше за саму відповідь.
    sync.heard(vec![UpdatesLike::ShortSentMessage { request, update }]);
    sync.answered(ask, Ok(body));
    let all = changes(&mut sync);
    let sent = all
        .iter()
        .position(|c| *c == Change::Sent { random: 1, id: 21 });
    let new = all.iter().position(|c| {
        matches!(c, Change::New(m) if m.id == 21 && m.out && m.chat == PERSON && m.sender == ME)
    });
    assert!(sent.unwrap() < new.unwrap());
    assert!(sync.next().is_none() && sync.told().is_empty());
}

#[test]
fn a_stranger_in_a_short_message_is_asked_about() {
    let mut sync = settled(known());
    let short = |user_id, pts| {
        let mut short: types::UpdateShortMessage = blank(&[
            &[0; 4],
            &5_i32.to_le_bytes(),
            &user_id_bytes(user_id),
            &String::from("привіт").to_bytes(),
            &i32::to_le_bytes(pts),
            &1_i32.to_le_bytes(),
            &950_i32.to_le_bytes(),
        ]);
        short.silent = true;
        UpdatesLike::Updates(short.into())
    };
    sync.heard(vec![short(PERSON, 11)]);
    assert!(sync.next().is_none());
    assert!(
        changes(&mut sync)
            .iter()
            .any(|c| matches!(c, Change::New(m) if m.id == 5))
    );
    sync.heard(vec![short(12_345, 12)]);
    assert_eq!(sync.next().unwrap().0, Ask::Difference);
}

fn user_id_bytes(id: i64) -> [u8; 8] {
    id.to_le_bytes()
}

#[test]
fn a_lost_history_starts_the_list_over() {
    let mut sync = started(known());
    let lost = types::updates::DifferenceTooLong { pts: 999 };
    let lost = enums::updates::Difference::TooLong(lost).to_bytes();
    answer(&mut sync, Ask::Difference, lost);
    let all = changes(&mut sync);
    assert!(all.contains(&Change::Forget(None)) && all.contains(&Change::Listed(None)));
    // Далі — від названого місця.
    answer(&mut sync, Ask::Difference, no_difference());
    // Канал відстав, а його `pts` у списку це каже.
    let mut behind = dialog(CHANNEL, 8);
    if let enums::Dialog::Dialog(d) = &mut behind {
        d.pts = Some(60);
    }
    let list = types::messages::Dialogs {
        topics: None,
        dialogs: vec![behind],
        messages: vec![message(CHANNEL, 8)],
        chats: vec![channel(false)],
        users: Vec::new(),
    };
    answer(
        &mut sync,
        Ask::Dialogs,
        enums::messages::Dialogs::from(list).to_bytes(),
    );
    let (ask, body) = sync.next().unwrap();
    assert_eq!(ask, Ask::Channel(CHANNEL));
    let request = functions::updates::GetChannelDifference::from_bytes(&body[LAYERED..]).unwrap();
    assert_eq!((request.pts, request.limit), (50, CHANNEL_UPDATES));
    let access_hash = 300;
    assert_eq!(
        request.channel,
        types::InputChannel {
            channel_id: 3,
            access_hash
        }
        .into()
    );
}

fn too_long(channel_id: i64) -> UpdatesLike {
    let update = types::UpdateChannelTooLong {
        channel_id,
        pts: Some(60),
        last_msg_id: None,
        last_msg_date: None,
    }
    .into();
    UpdatesLike::Updates(types::UpdateShort { update, date: 950 }.into())
}

#[test]
fn a_closed_channel_leaves_the_list() {
    let mut sync = settled(known());
    sync.add(Work::Send(letter(1, CHANNEL)));
    sync.pause(Kind::Send, TROUBLE);
    sync.heard(vec![too_long(3)]);
    let (ask, _) = sync.next().unwrap();
    assert_eq!(ask, Ask::Channel(CHANNEL));
    sync.answered(ask, Err(refused(400, "CHANNEL_PRIVATE", None)));
    // І лист туди теж уже ні до чого.
    assert!(sync.next().is_none() && sync.works.is_empty());
    let all = changes(&mut sync);
    assert!(all.contains(&Change::Left(CHANNEL)));
    assert!(!all.iter().any(|c| matches!(c, Change::Channel(_))));
    // Канал, до якого немає права звертатись, не зупиняє решти.
    sync.heard(vec![too_long(4)]);
    assert!(sync.next().is_none());
}

#[test]
fn a_channel_we_left_does_not_come_back_with_a_late_message() {
    let mut sync = settled(known());
    let news = |updates, left| {
        UpdatesLike::Updates(
            types::Updates {
                updates,
                users: Vec::new(),
                chats: vec![channel(left)],
                date: 950,
                seq: 0,
            }
            .into(),
        )
    };
    let joined = |channel_id| enums::Update::from(types::UpdateChannel { channel_id });
    sync.heard(vec![news(vec![joined(3)], true)]);
    let late = types::UpdateNewChannelMessage {
        message: message(CHANNEL, 9),
        pts: 51,
        pts_count: 1,
    };
    sync.heard(vec![news(vec![late.into()], true)]);
    assert!(sync.next().is_none());
    let all = changes(&mut sync);
    assert!(all.contains(&Change::Left(CHANNEL)));
    assert!(
        !all.iter()
            .any(|c| matches!(c, Change::New(_) | Change::Channel(_)))
    );
    // Повернулись — про нього треба спитати.
    sync.heard(vec![news(vec![joined(3)], false)]);
    assert_eq!(sync.next().unwrap().0, Ask::Peek(vec![CHANNEL]));
}

#[test]
fn pages_say_exactly_what_they_cover() {
    use Side::{Around, Newer, Older};
    let mut sync = settled(known());
    let sync = &mut sync;
    // Кінець чату, його середина й початок.
    assert_eq!(page(sync, 0, Older, slice(900, &[90, 88, 81])), (81, 91));
    assert_eq!(page(sync, 81, Older, slice(900, &[80, 70])), (70, 81));
    assert_eq!(page(sync, 70, Older, slice(900, &[])), (0, 70));
    assert_eq!(page(sync, 90, Older, slice(2, &[80, 70])), (0, 90));
    assert_eq!(page(sync, 0, Older, slice(0, &[])), (0, 1));
    // Новіші про старіших не кажуть нічого, навіть коли сервер назвав список повним.
    assert_eq!(page(sync, 70, Newer, slice(900, &[80, 75, 70])), (70, 81));
    assert_eq!(page(sync, 70, Newer, slice(2, &[80, 75])), (70, 81));
    assert_eq!(page(sync, 90, Around, slice(900, &[95, 90, 85])), (85, 96));
    assert_eq!(page(sync, 90, Around, slice(900, &[85])), (85, 91));
    assert!(sync.next().is_none());
    // Новіших немає, а ми їх чекали: про останнє треба перепитати.
    assert_eq!(page(sync, 70, Newer, slice(900, &[70])), (70, 71));
    assert_eq!(sync.next().unwrap().0, Ask::Peek(vec![PERSON]));
}

#[test]
fn the_edge_of_numbers_is_not_an_overflow() {
    let mut sync = settled(known());
    let top = i32::MAX;
    assert_eq!(
        page(&mut sync, top, Side::Newer, slice(9, &[top])),
        (top, top)
    );
    assert_eq!(
        page(&mut sync, 0, Side::Older, slice(9, &[top, -5, 0])),
        (top, top)
    );
}

#[test]
fn a_bad_peek_costs_one_chat() {
    let mut sync = settled(known());
    sync.add(Work::Peek(vec![PERSON, CHANNEL, 999]));
    let (ask, _) = sync.next().unwrap();
    assert_eq!(ask, Ask::Peek(vec![CHANNEL, PERSON]));
    sync.answered(ask, Err(refused(400, "CHANNEL_INVALID", None)));
    let (ask, _) = sync.next().unwrap();
    assert_eq!(ask, Ask::Peek(vec![CHANNEL]));
    sync.answered(ask, Err(refused(400, "CHANNEL_INVALID", None)));
    answer(
        &mut sync,
        Ask::Peek(vec![PERSON]),
        peer_dialogs(&[(PERSON, 30)]),
    );
    assert!(sync.next().is_none());
    assert!(
        changes(&mut sync)
            .iter()
            .any(|c| matches!(c, Change::Top(m) if m.id == 30))
    );
}

#[test]
fn works_have_a_limit_and_the_last_wish_wins() {
    let mut sync = settled(known());
    for upto in 1..200 {
        let room = PERSON.into();
        sync.add(Work::Read { room, upto });
        sync.add(Work::Typing(PERSON.into()));
        sync.add(Work::Page(Page {
            room: PERSON.into(),
            from: upto,
            side: Side::Older,
            within: Within::Topic,
        }));
    }
    assert_eq!(sync.works.len(), 3);
    for id in 1..=400 {
        sync.add(Work::Delete {
            chat: PERSON,
            ids: vec![id],
            for_all: true,
        });
    }
    // «Прочитано» межі не займає.
    assert_eq!(sync.works.len(), WORKS_MAX + 1);
    let told = Told::Refused {
        chat: PERSON,
        why: ChatRefusal::TooMany,
        wait: 0,
        edit: 0,
    };
    assert_eq!(sync.told(), vec![told; 400 - WORKS_MAX + 2]);
    // Без зв'язку лишається тільки те, що може зачекати.
    sync.offline();
    assert_eq!(sync.works.len(), 2);
    assert!(sync.told().iter().all(|t| matches!(
        t,
        Told::Refused {
            why: ChatRefusal::Offline,
            ..
        }
    )));
}

#[test]
fn a_deleted_message_is_named_by_its_chat() {
    let mut sync = settled(known());
    for (chat, channel) in [(PERSON, None), (CHANNEL, Some(CHANNEL))] {
        sync.add(Work::Delete {
            chat,
            ids: vec![4],
            for_all: false,
        });
        let (ask, body) = is_work(sync.next());
        let id = u32::from_le_bytes(body[..4].try_into().unwrap());
        let in_channel = id == functions::channels::DeleteMessages::CONSTRUCTOR_ID;
        assert_eq!(in_channel, channel.is_some());
        sync.answered(ask, Ok(Vec::new()));
        assert!(
            changes(&mut sync)
                == [Change::Deleted {
                    channel,
                    ids: vec![4]
                }]
        );
    }
}

#[test]
fn the_mark_is_gone_when_the_server_agrees() {
    let mut sync = settled(known());
    sync.flush();
    sync.take(1, Work::Unmark(PERSON));
    let (ask, body) = sync.next().unwrap();
    let request = functions::messages::MarkDialogUnread::from_bytes(&body[4..]).unwrap();
    assert!(!request.unread);
    assert!(sync.flush().is_none());
    sync.answered(ask, Ok(true.to_bytes()));
    let changes = sync.flush().unwrap().changes;
    assert!(matches!(
        changes[..],
        [Change::Marked {
            chat: PERSON,
            on: false
        }]
    ));
}

#[test]
fn a_channel_that_cannot_answer_now_is_asked_again() {
    let mut sync = settled(known());
    sync.heard(vec![too_long(3)]);
    let ask = |sync: &mut Sync| {
        sync.paused.clear();
        let (ask, _) = sync.next().unwrap();
        assert_eq!(ask, Ask::Channel(CHANNEL));
        ask
    };
    // Скільки б разів сервер не просив зачекати, канал лишається першим у черзі.
    for _ in 0..5 {
        let first = ask(&mut sync);
        sync.answered(first, Err(refused(420, "FLOOD_WAIT", Some(60))));
        assert!(sync.next().is_none());
        let left = sync.deadline().duration_since(Instant::now());
        assert!((55..=60).contains(&left.as_secs()), "{left:?}");
    }
    let first = ask(&mut sync);
    let empty = types::updates::ChannelDifferenceEmpty {
        r#final: true,
        pts: 60,
        timeout: None,
    };
    let empty = enums::updates::ChannelDifference::Empty(empty);
    sync.answered(first, Ok(empty.to_bytes()));
    assert!(sync.next().is_none());
    // Збій лише цього каналу решти не тримає.
    sync.heard(vec![too_long(3)]);
    for _ in 0..BROKEN_MAX {
        let first = ask(&mut sync);
        sync.answered(first, Err(refused(-503, "Timeout", None)));
    }
    sync.paused.clear();
    assert!(sync.next().is_none());
    assert!(!changes(&mut sync).contains(&Change::Left(CHANNEL)));
}

#[test]
fn a_refused_place_in_a_channel_is_not_the_loss_of_it() {
    let mut sync = settled(known());
    sync.heard(vec![too_long(3)]);
    let (ask, _) = sync.next().unwrap();
    let error = refused(400, "PERSISTENT_TIMESTAMP_INVALID", None);
    sync.answered(ask, Err(error));
    // Про чат питаємо знову: разом із ним сервер назве й нове місце.
    answer(
        &mut sync,
        Ask::Peek(vec![CHANNEL]),
        peer_dialogs(&[(CHANNEL, 9)]),
    );
    sync.paused.clear();
    assert!(sync.next().is_none());
    let all = changes(&mut sync);
    assert!(all.contains(&Change::Forget(Some(CHANNEL))));
    assert!(!all.contains(&Change::Left(CHANNEL)));
    let place = ChannelState {
        chat: CHANNEL,
        pts: 50,
        behind: false,
    };
    assert!(all.contains(&Change::Channel(place)));
}

#[test]
fn pinned_chats_are_asked_until_the_server_names_them() {
    let mut sync = settled(known());
    sync.pins.insert(false);
    let pins = Ask::Pins { archived: false };
    let (ask, _) = sync.next().unwrap();
    assert_eq!(ask, pins);
    sync.answered(ask, Err(refused(500, "INTERNAL", None)));
    assert!(sync.next().is_none());
    sync.paused.clear();
    answer(&mut sync, pins, peer_dialogs(&[(PERSON, 9)]));
    assert!(sync.next().is_none());
    let order = vec![PERSON];
    let archived = false;
    assert!(changes(&mut sync).contains(&Change::Pins { archived, order }));
}

#[test]
fn a_server_timeout_does_not_lose_a_letter() {
    let mut sync = settled(known());
    sync.add(Work::Send(letter(1, PERSON)));
    let (ask, _) = is_work(sync.next());
    sync.answered(ask.clone(), Err(refused(-503, "Timeout", None)));
    assert!(sync.told().is_empty() && changes(&mut sync).is_empty());
    sync.paused.clear();
    assert_eq!(is_work(sync.next()).0, ask);
}

#[test]
fn pages_of_both_sides_wait_together() {
    use Side::{Around, Newer, Older};
    let mut sync = settled(known());
    let add = |sync: &mut Sync, chat: i64, from, side| {
        let room = chat.into();
        sync.add(Work::Page(Page {
            room,
            from,
            side,
            within: Within::Topic,
        }));
        let pages = sync.works.iter().filter_map(|q| match &q.work {
            Work::Page(page) => Some(page.from),
            _ => None,
        });
        pages.collect::<Vec<_>>()
    };
    assert_eq!(add(&mut sync, PERSON, 50, Around), [50]);
    assert_eq!(add(&mut sync, PERSON, 40, Older), [40]);
    assert_eq!(add(&mut sync, PERSON, 60, Newer), [40, 60]);
    assert_eq!(add(&mut sync, PERSON, 30, Older), [60, 30]);
    assert_eq!(add(&mut sync, PERSON, 70, Newer), [30, 70]);
    // Чат відкрито наново чи інший.
    assert_eq!(add(&mut sync, PERSON, 0, Older), [0]);
    assert_eq!(add(&mut sync, PERSON, 70, Newer), [0, 70]);
    assert_eq!(add(&mut sync, CHANNEL, 5, Older), [5]);
}

#[test]
fn a_refused_change_names_its_message() {
    let mut sync = settled(known());
    sync.add(Work::Edit {
        chat: PERSON,
        id: 4,
        text: "нове".into(),
        marks: Vec::new(),
    });
    let (ask, _) = is_work(sync.next());
    sync.answered(ask, Err(refused(400, "MESSAGE_EDIT_TIME_EXPIRED", None)));
    let told = Told::Refused {
        chat: PERSON,
        why: ChatRefusal::Forbidden,
        wait: 0,
        edit: 4,
    };
    assert_eq!(sync.told(), [told]);
}

#[test]
fn a_failed_record_stops_every_request() {
    let outbox = vec![letter(1, PERSON)];
    let mut sync = started(Snapshot { outbox, ..known() });
    sync.add(Work::Typing(PERSON.into()));
    sync.rest(TROUBLE);
    assert!(sync.next().is_none());
    // Коротша пауза не скасовує довшої, а довша — діє.
    sync.pause(Kind::Send, Duration::from_secs(60));
    sync.rest(TROUBLE);
    let left = sync.paused[&Kind::Send].duration_since(Instant::now());
    assert!(left > TROUBLE, "{left:?}");
}

const FILE: Uploaded = Uploaded {
    file: 77,
    parts: 3,
    big: false,
    thumb: None,
};

fn parcel(random: i64, content: Content) -> Outgoing {
    Outgoing {
        load: Some(Load {
            content: content.code(),
            name: "Звіт.PDF".into(),
            media: None,
            size: 10,
            sides: (4, 3),
            seconds: if content == Content::OneTime { 10 } else { 0 },
            length: if content == Content::Voice { 7 } else { 0 },
            wave: vec![5; 63],
            cover: Vec::new(),
            doc: None,
            spoiler: false,
        }),
        ..letter(random, PERSON)
    }
}

fn sent_media(body: &[u8]) -> enums::InputMedia {
    // Перші чотири байти — назва запиту: читають її, а решта — сам запит.
    let request = functions::messages::SendMedia::from_bytes(&body[4..]).unwrap();
    request.media
}

#[test]
fn a_file_waits_for_its_upload_and_texts_do_not() {
    let mut sync = settled(known());
    sync.add(Work::Send(parcel(1, Content::File)));
    sync.add(Work::Send(letter(2, PERSON)));
    let (text, body) = is_work(sync.next());
    let words = "лист 2".to_owned().to_bytes();
    assert!(body.windows(words.len()).any(|w| w == words));
    sync.answered(text, Ok(Vec::new()));
    // Відповіді не розібрати: синхронізація перепитує. Файл однаково чекає.
    answer(&mut sync, Ask::Difference, no_difference());
    assert!(sync.next().is_none());
    // Обрив не робить його невдалим.
    sync.offline();
    let (random, file) = (1, FILE);
    sync.add(Work::Uploaded { random, file });
    let (ask, body) = is_work(sync.next());
    let enums::InputMedia::UploadedDocument(document) = sent_media(&body) else {
        panic!("not a document");
    };
    assert!(document.force_file && document.mime_type == "application/pdf");
    assert!(matches!(document.file, enums::InputFile::File(f) if f.id == 77 && f.parts == 3));
    // Сервер файл забув: вивантажити знову, і не вічно. Обриви в цей рахунок не йдуть: саме за
    // довгої перерви він і забуває.
    for _ in 0..2 * BROKEN_MAX {
        sync.interrupted(&ask);
    }
    for _ in 0..BROKEN_MAX {
        sync.answered(ask.clone(), Err(refused(400, "FILE_PART_MISSING", Some(2))));
        assert_eq!(sync.told(), [Told::Again(1)]);
        assert!(sync.next().is_none());
        sync.add(Work::Uploaded { random, file });
        assert_eq!(is_work(sync.next()).0, ask);
    }
    sync.answered(ask, Err(refused(400, "FILE_PART_MISSING", Some(2))));
    assert!(matches!(
        changes(&mut sync).as_slice(),
        [Change::SendFailed { random: 1 }]
    ));
}

#[test]
fn a_photo_does_not_tell_the_name_of_its_file() {
    for (content, ttl) in [(Content::Photo, None), (Content::OneTime, Some(10))] {
        let mut sync = settled(known());
        sync.add(Work::Send(parcel(1, content)));
        let file = Uploaded { big: true, ..FILE };
        sync.add(Work::Uploaded { random: 1, file });
        let (_, body) = is_work(sync.next());
        let enums::InputMedia::UploadedPhoto(photo) = sent_media(&body) else {
            panic!("not a photo");
        };
        assert_eq!(photo.ttl_seconds, ttl);
        assert!(matches!(photo.file, enums::InputFile::Big(f) if f.name == "photo.jpg"));
    }
}

#[test]
fn a_file_that_cannot_be_uploaded_fails_its_message() {
    let mut sync = settled(known());
    sync.add(Work::Send(parcel(1, Content::Photo)));
    sync.add(Work::NotUploaded(2));
    assert!(changes(&mut sync).is_empty());
    sync.add(Work::NotUploaded(1));
    assert!(matches!(
        changes(&mut sync).as_slice(),
        [Change::SendFailed { random: 1 }]
    ));
    assert_eq!(sync.told().len(), 1);
    assert!(sync.works.is_empty());
}

fn photo(id: i64) -> Vec<u8> {
    let photo = types::Photo {
        has_stickers: false,
        id,
        access_hash: id * 10,
        file_reference: vec![1, 2, 3],
        date: 900,
        sizes: Vec::new(),
        video_sizes: None,
        dc_id: 2,
    };
    let media: enums::MessageMedia = types::MessageMediaPhoto {
        spoiler: false,
        live_photo: false,
        photo: Some(photo.into()),
        ttl_seconds: None,
        video: None,
    }
    .into();
    media.to_bytes()
}

/// Скільки повідомлень і які фото в запиті альбому.
fn album_of(body: &[u8]) -> Vec<(i64, i64)> {
    let request = functions::messages::SendMultiMedia::from_bytes(&body[4..]).unwrap();
    let parts = request.multi_media.into_iter();
    let parts = parts.map(|enums::InputSingleMedia::Media(single)| {
        let enums::InputMedia::Photo(photo) = single.media else {
            panic!("the server has not taken this part");
        };
        let enums::InputPhoto::Photo(photo) = photo.id else {
            panic!("empty");
        };
        (single.random_id, photo.id)
    });
    parts.collect()
}

fn album_part(random: i64) -> Outgoing {
    Outgoing {
        album: Some(-9),
        ..parcel(random, Content::Photo)
    }
}

/// Сервер бере файли альбому по одному, а повідомлення — лише всі разом.
fn take_parts(sync: &mut Sync, randoms: &[i64]) {
    for &random in randoms {
        assert!(sync.next().is_none());
        sync.add(Work::Uploaded { random, file: FILE });
        let (ask, _) = sync.next().unwrap();
        assert!(matches!(ask, Ask::Part(_)));
        sync.answered(ask, Ok(photo(random * 100)));
    }
}

#[test]
fn an_album_goes_as_one_request() {
    let mut sync = settled(known());
    for random in 1..=3 {
        sync.add(Work::Send(album_part(random)));
    }
    take_parts(&mut sync, &[2, 1, 3]);
    let (ask, body) = sync.next().unwrap();
    assert!(matches!(&ask, Ask::Album(all) if all.len() == 3));
    assert_eq!(album_of(&body), [(1, 100), (2, 200), (3, 300)]);
    // Сервер просить зачекати: разом і лишаються.
    sync.answered(ask, Err(refused(420, "SLOWMODE_WAIT", Some(40))));
    assert_eq!(sync.told().len(), 1);
    assert!(sync.next().is_none());
    for queued in &mut sync.works {
        queued.after = None;
    }
    let (ask, _) = sync.next().unwrap();
    // Посилання на файли застаріли: вивантажити всі знову.
    sync.answered(ask, Err(refused(400, "FILE_REFERENCE_EXPIRED", Some(1))));
    assert_eq!(sync.told(), [1, 2, 3].map(Told::Again));
    take_parts(&mut sync, &[1, 2, 3]);
    let (ask, _) = sync.next().unwrap();
    // Відмова — усім, а людині про неї — раз.
    sync.answered(ask, Err(refused(403, "CHAT_SEND_PHOTOS_FORBIDDEN", None)));
    assert_eq!(changes(&mut sync).len(), 3);
    assert_eq!(sync.told().len(), 1);
    assert!(sync.works.is_empty());
}

/// Файл відкладено — час каже запит, і в альбому він один. Поки файл ішов, час минув — надсилаємо
/// одразу: минулого сервер не бере.
#[test]
fn a_postponed_file_names_its_time() {
    let far = i32::MAX - 5;
    for (later, said) in [
        (far, Some(far)),
        (kg_ipc::WHEN_ONLINE, Some(kg_ipc::WHEN_ONLINE)),
        (1000, None),
        (0, None),
    ] {
        let mut sync = settled(known());
        let out = Outgoing {
            later,
            ..parcel(1, Content::File)
        };
        sync.add(Work::Send(out));
        let (random, file) = (1, FILE);
        sync.add(Work::Uploaded { random, file });
        let (_, body) = is_work(sync.next());
        let request = functions::messages::SendMedia::from_bytes(&body[4..]).unwrap();
        assert_eq!(request.schedule_date, said);

        let mut sync = settled(known());
        for random in 1..=2 {
            sync.add(Work::Send(Outgoing {
                later,
                ..album_part(random)
            }));
        }
        take_parts(&mut sync, &[1, 2]);
        let (_, body) = sync.next().unwrap();
        let request = functions::messages::SendMultiMedia::from_bytes(&body[4..]).unwrap();
        assert_eq!(request.schedule_date, said);
    }
}

/// Оформлення підпису йде з ним, а чернетки альбом не чіпає: поки йшли файли, могли набрати нову.
#[test]
fn a_caption_of_an_album_keeps_its_look() {
    for text in ["", "підпис"] {
        let mut sync = settled(known());
        let marks = vec![kg_ipc::Mark::plain(kg_ipc::MarkKind::Bold, 0, 6)];
        sync.add(Work::Send(Outgoing {
            text: text.into(),
            marks: kg_ipc::pack(text, marks).0,
            ..album_part(1)
        }));
        sync.add(Work::Send(Outgoing {
            text: String::new(),
            ..album_part(2)
        }));
        take_parts(&mut sync, &[1, 2]);
        let (_, body) = sync.next().unwrap();
        let request = functions::messages::SendMultiMedia::from_bytes(&body[4..]).unwrap();
        assert!(!request.clear_draft);
        let marked = request.multi_media.iter();
        let marked = marked.map(|enums::InputSingleMedia::Media(one)| one.entities.is_some());
        assert_eq!(marked.collect::<Vec<_>>(), [!text.is_empty(), false]);
    }
}

#[test]
fn a_lost_part_does_not_hold_the_rest_of_an_album() {
    let mut sync = settled(known());
    for random in 1..=3 {
        sync.add(Work::Send(album_part(random)));
    }
    take_parts(&mut sync, &[1, 2]);
    // Сервер не взяв, а людина передумала: лишилось одне, і воно йде саме.
    sync.add(Work::NotUploaded(3));
    let (ask, body) = sync.next().unwrap();
    assert_eq!(album_of(&body).len(), 2);
    sync.answered(ask, Err(refused(-503, "Timeout", None)));
    sync.paused.clear();
    sync.add(Work::Cancel(1));
    let (_, body) = is_work(sync.next());
    assert!(matches!(sent_media(&body), enums::InputMedia::Photo(_)));
}

/// Куди писати, ми не знаємо: альбом каже «ні», як і поодиноке, а не «надсилається» довіку.
#[test]
fn an_album_to_an_unknown_chat_is_refused() {
    let mut sync = settled(known());
    for random in 1..=3 {
        sync.add(Work::Send(Outgoing {
            chat: 12_345,
            ..album_part(random)
        }));
    }
    for random in 1..=3 {
        assert!(sync.next().is_none());
        sync.add(Work::Uploaded { random, file: FILE });
    }
    assert!(sync.next().is_none());
    assert!(sync.works.is_empty());
    assert_eq!(changes(&mut sync).len(), 3);
    assert!(!sync.told().is_empty());
}

/// Відправник одноразового мусить дізнатись, що його відкрили, хоч би зв'язок саме зник.
#[test]
fn an_opened_photo_is_told_after_a_break() {
    let mut sync = settled(known());
    sync.add(Work::Opened(5));
    sync.offline();
    let (_, body) = is_work(sync.next());
    let request = functions::messages::ReadMessageContents { id: vec![5] };
    assert_eq!(body, request.to_bytes());
}

/// «Прослухано» переживає і обрив, і блокування, а відмову сервера вдруге не випробовує.
#[test]
fn a_heard_voice_is_told_wherever_it_came_from() {
    // Каналу 7 ми не знаємо: його номер серед особистих повідомлень означав би чуже.
    let stranger = parse::channel_number(7).unwrap();
    let heard = vec![(stranger, 5), (PERSON, 5), (CHANNEL, 6)];
    let mut sync = settled(Snapshot { heard, ..known() });
    let (first, body) = is_work(sync.next());
    let request = functions::messages::ReadMessageContents { id: vec![5] };
    assert_eq!(body, request.to_bytes());
    sync.answered(first, Err(refused(400, "MESSAGE_ID_INVALID", None)));
    let (second, body) = is_work(sync.next());
    let channel = types::InputChannel {
        channel_id: 3,
        access_hash: 300,
    };
    let request = functions::channels::ReadMessageContents {
        channel: channel.into(),
        id: vec![6],
    };
    assert_eq!(body, request.to_bytes());
    sync.answered(second, Ok(true.to_bytes()));
    let changes = changes(&mut sync);
    for (chat, id) in [(stranger, 5), (PERSON, 5), (CHANNEL, 6)] {
        assert!(changes.contains(&Change::HeardTold { chat, id }));
    }
    // Людина цього не просила, тож і про відмову їй знати нема чого.
    assert!(sync.told.is_empty());
}

/// Записане голосове лишається голосовим: із довжиною, хвилею й без імені файла.
#[test]
fn a_voice_is_sent_as_a_voice() {
    let mut sync = settled(known());
    sync.add(Work::Send(parcel(1, Content::Voice)));
    let (random, file) = (1, FILE);
    sync.add(Work::Uploaded { random, file });
    let (_, body) = is_work(sync.next());
    let enums::InputMedia::UploadedDocument(sent) = sent_media(&body) else {
        panic!("not a document");
    };
    assert_eq!(sent.mime_type, "audio/ogg");
    assert!(!sent.force_file);
    let voice = types::DocumentAttributeAudio {
        voice: true,
        duration: 7,
        title: None,
        performer: None,
        waveform: Some(vec![5; 63]),
    };
    assert_eq!(sent.attributes, [voice.into()]);
    let enums::InputFile::File(file) = sent.file else {
        panic!("not a small file");
    };
    assert_eq!(file.name, "voice.ogg");
}

/// Відео лишається відео, з обкладинкою й без імені файла.
#[test]
fn a_video_is_sent_as_a_video() {
    let mut sync = settled(known());
    let mut new = parcel(1, Content::Video);
    new.load.as_mut().unwrap().length = 7;
    sync.add(Work::Send(new));
    let thumb = Some(78);
    let file = Uploaded { thumb, ..FILE };
    sync.add(Work::Uploaded { random: 1, file });
    let (_, body) = is_work(sync.next());
    let enums::InputMedia::UploadedDocument(sent) = sent_media(&body) else {
        panic!("not a document");
    };
    assert_eq!(sent.mime_type, "video/mp4");
    // Без «звуку немає навмисно» сервер зробив би з нього анімацію.
    assert!(!sent.force_file && sent.nosound_video && sent.ttl_seconds.is_none());
    let [enums::DocumentAttribute::Video(video)] = sent.attributes.as_slice() else {
        panic!("not a video");
    };
    assert_eq!((video.w, video.h, video.duration), (4, 3, 7.0));
    let name = |file| match file {
        enums::InputFile::File(file) => (file.id, file.parts, file.name),
        _ => panic!("not a small file"),
    };
    assert_eq!(name(sent.file), (77, 3, "video.mp4".into()));
    assert_eq!(name(sent.thumb.unwrap()), (78, 1, "cover.jpg".into()));
}

/// Що одноразове, сервер знає про кожен вид, і кожен лишається собою.
#[test]
fn one_time_media_keep_their_kind() {
    for (content, sides, wave, round) in [
        (Content::OneTime, (4, 3), 0, false),
        (Content::OneTime, (0, 0), 63, false),
        (Content::OneTime, (384, 384), 63, true),
        (Content::VideoNote, (384, 384), 63, true),
    ] {
        let mut sync = settled(known());
        let mut new = parcel(1, content);
        let load = new.load.as_mut().unwrap();
        (load.length, load.sides, load.wave) = (7, sides, vec![1; wave]);
        sync.add(Work::Send(new));
        let (random, file) = (1, FILE);
        sync.add(Work::Uploaded { random, file });
        let (_, body) = is_work(sync.next());
        let enums::InputMedia::UploadedDocument(sent) = sent_media(&body) else {
            panic!("not a document");
        };
        assert_eq!(sent.ttl_seconds.is_some(), content == Content::OneTime);
        let video = match &sent.attributes[0] {
            enums::DocumentAttribute::Video(video) => {
                assert_eq!(video.round_message, round);
                assert_eq!(sent.nosound_video, !round);
                true
            }
            _ => false,
        };
        assert_eq!(video, sides.0 > 0);
        assert_eq!(sent.mime_type == "audio/ogg", !video);
    }
}

/// І хоч би профіль саме заблокували: база пам'ятає, доки сервер не скаже «прийняв».
#[test]
fn an_opened_photo_is_told_after_a_lock() {
    let opened = vec![5];
    let mut sync = settled(Snapshot { opened, ..known() });
    let (ask, body) = is_work(sync.next());
    let request = functions::messages::ReadMessageContents { id: vec![5] };
    assert_eq!(body, request.to_bytes());
    let done = types::messages::AffectedMessages {
        pts: 10,
        pts_count: 0,
    };
    let done = enums::messages::AffectedMessages::Messages(done);
    sync.answered(ask, Ok(done.to_bytes()));
    assert!(changes(&mut sync).contains(&Change::OpenedTold(5)));
}

#[test]
fn common_mutes_are_asked_until_the_server_answers() {
    let settings = |until| {
        let mut settings: types::PeerNotifySettings = blank(&[&[0; 4]]);
        settings.mute_until = until;
        enums::PeerNotifySettings::Settings(settings).to_bytes()
    };
    let unhushed = vec![Hush::People, Hush::Channels];
    let mut sync = settled(Snapshot {
        unhushed,
        ..known()
    });
    // Пауза сервера — не відповідь.
    let (ask, _) = sync.next().unwrap();
    assert_eq!(ask, Ask::Hush(Hush::People));
    sync.answered(ask, Err(refused(420, "FLOOD_WAIT", Some(9))));
    assert!(sync.next().is_none());
    sync.paused = Pauses::new();
    answer(&mut sync, Ask::Hush(Hush::People), settings(Some(77)));
    answer(&mut sync, Ask::Hush(Hush::Channels), settings(None));
    assert!(sync.next().is_none());
    let hushes: Vec<_> = changes(&mut sync)
        .into_iter()
        .filter_map(|change| match change {
            Change::Hush { whom, until } => Some((whom, until)),
            _ => None,
        })
        .collect();
    let expected = [(Hush::People, Some(77)), (Hush::Channels, Some(0))];
    assert_eq!(hushes, expected);
}
