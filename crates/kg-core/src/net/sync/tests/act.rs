//! Дії: що саме йде серверу й що чути від нього.

use kg_ipc::{MarkKind, ReportStep, pack};
use kg_store::chats::{Hush, Quote};

use super::*;
use crate::net::{ActTold, ActWork};

const TOPIC: Room = Room {
    chat: CHANNEL,
    topic: 4,
};

/// Ставить роботу й віддає запит, у який вона стала.
fn asks(sync: &mut Sync, work: ActWork) -> (Ask, Vec<u8>) {
    sync.add(Work::Act(work));
    is_work(sync.next())
}

/// Відповідь, про яку каже ядро UI.
fn done(sync: &mut Sync, work: ActWork, body: Vec<u8>) -> ActTold {
    let (ask, _) = asks(sync, work);
    sync.answered(ask, Ok(body));
    told(sync)
}

fn told(sync: &mut Sync) -> ActTold {
    let mut told = sync.told();
    let (Some(Told::Act(told)), true) = (told.pop(), told.is_empty()) else {
        panic!();
    };
    *told
}

fn name(body: &[u8]) -> u32 {
    u32::from_le_bytes(body[..4].try_into().unwrap())
}

fn found(ids: &[i32]) -> Vec<u8> {
    slice(100, ids).to_bytes()
}

#[test]
fn a_quote_goes_with_its_place_and_only_plain_marks() {
    let text = "жирне й посилання";
    let marks = vec![
        kg_ipc::Mark::plain(MarkKind::Bold, 0, 5),
        kg_ipc::Mark::plain(MarkKind::Code, 8, 9),
    ];
    let quote = Quote {
        text: text.into(),
        marks: pack(text, marks).0,
        at: 12,
    };
    let Some(enums::InputReplyTo::Message(to)) = reply_to(4, 9, Some(&quote)) else {
        panic!();
    };
    assert_eq!((to.reply_to_msg_id, to.top_msg_id), (9, Some(4)));
    assert_eq!(
        (to.quote_text.as_deref(), to.quote_offset),
        (Some(text), Some(12))
    );
    // Моноширинного в цитаті сервер не бере: з ним він відхилив би весь лист.
    assert!(matches!(
        to.quote_entities.as_deref(),
        Some([enums::MessageEntity::Bold(bold)]) if (bold.offset, bold.length) == (0, 5)
    ));
}

#[test]
fn a_mute_waits_for_the_server_and_the_last_one_wins() {
    let mut sync = settled(known());
    let mute = |until| ActWork::Mute {
        chat: PERSON,
        until,
    };
    sync.add(Work::Act(mute(5_000)));
    let (ask, body) = asks(&mut sync, mute(i32::MAX));
    let request = functions::account::UpdateNotifySettings {
        peer: types::InputNotifyPeer {
            peer: sync.input(PERSON).unwrap(),
        }
        .into(),
        settings: types::InputPeerNotifySettings {
            mute_until: Some(i32::MAX),
            ..blank(&[&[0; 4]])
        }
        .into(),
    };
    assert_eq!(body, request.to_bytes());
    assert!(changes(&mut sync).is_empty());
    sync.answered(ask, Ok(true.to_bytes()));
    assert!(sync.next().is_none());
    let (whom, until) = (Hush::Chat(PERSON), Some(i32::MAX));
    assert!(changes(&mut sync).contains(&Change::Hush { whom, until }));
}

#[test]
fn a_history_is_erased_until_nothing_is_left() {
    let part = |pts, offset| {
        let pts_count = 1;
        enums::messages::AffectedHistory::History(types::messages::AffectedHistory {
            pts,
            pts_count,
            offset,
        })
        .to_bytes()
    };
    let mut sync = settled(known());
    let clear = ActWork::Clear {
        chat: PERSON,
        both: true,
        upto: 40,
    };
    let (ask, body) = asks(&mut sync, clear);
    let request = functions::messages::DeleteHistory {
        just_clear: true,
        revoke: true,
        peer: sync.input(PERSON).unwrap(),
        max_id: 0,
        min_date: None,
        max_date: None,
    };
    assert_eq!(body, request.to_bytes());
    sync.answered(ask, Ok(part(11, 30)));
    assert!(!changes(&mut sync).contains(&Change::Cleared(PERSON)));
    // Що саме стерто, скаже різниця, а решту просимо знову.
    answer(&mut sync, Ask::Difference, no_difference());
    let (ask, again) = is_work(sync.next());
    assert_eq!(again, body);
    sync.answered(ask, Ok(part(12, 0)));
    assert!(changes(&mut sync).contains(&Change::Cleared(PERSON)));
    answer(&mut sync, Ask::Difference, no_difference());
    // У каналі — лише в себе й до останнього, що людина бачила.
    let clear = ActWork::Clear {
        chat: CHANNEL,
        both: true,
        upto: 40,
    };
    let (_, body) = asks(&mut sync, clear);
    let request = functions::channels::DeleteHistory {
        for_everyone: false,
        channel: sync.input_channel(CHANNEL).unwrap(),
        max_id: 40,
    };
    assert_eq!(body, request.to_bytes());
}

#[test]
fn the_next_mention_is_the_oldest_unseen_one() {
    let mut sync = settled(known());
    let room = Room::from(PERSON);
    let unseen = |after| ActWork::Unseen {
        room,
        mentions: true,
        after,
    };
    let place = |id| ActTold::Place {
        room,
        id,
        unseen: Some(true),
    };
    assert_eq!(done(&mut sync, unseen(0), found(&[9, 5, 7])), place(5));
    assert_eq!(done(&mut sync, unseen(5), found(&[9, 5, 7])), place(7));
    // Саму п'яту щойно побачили, і в переліку її вже немає: лік іде від наступної за нею.
    let (ask, body) = asks(&mut sync, unseen(5));
    let request = functions::messages::GetUnreadMentions {
        peer: sync.input(PERSON).unwrap(),
        top_msg_id: None,
        offset_id: 6,
        add_offset: -10,
        limit: 10,
        max_id: 0,
        min_id: 0,
    };
    assert_eq!(body, request.to_bytes());
    sync.answered(ask, Ok(found(&[9, 7])));
    assert_eq!(told(&mut sync), place(7));
    // Після останньої — знову перша.
    let (ask, _) = asks(&mut sync, unseen(9));
    sync.answered(ask, Ok(found(&[9])));
    assert!(sync.told().is_empty());
    let (ask, _) = is_work(sync.next());
    sync.answered(ask, Ok(found(&[5, 7])));
    assert_eq!(told(&mut sync), place(5));
    // Сервер каже, що побачено все: лічильник у нас помилявся.
    assert_eq!(done(&mut sync, unseen(0), found(&[])), place(0));
    let mentions = true;
    assert!(changes(&mut sync).contains(&Change::AllLooked { room, mentions }));
}

/// Дата `id`-го повідомлення — `1000 + id`.
#[test]
fn a_date_leads_to_the_first_message_from_it() {
    let mut sync = settled(known());
    for (date, room, wanted) in [
        (1_006, Room::from(PERSON), 7),
        (1_007, TOPIC, 7),
        // Пізніше за останнє — до останнього.
        (9_000, TOPIC, 9),
    ] {
        let (ask, body) = asks(&mut sync, ActWork::Date { room, date });
        let method = if room.topic == 0 {
            functions::messages::GetHistory::CONSTRUCTOR_ID
        } else {
            functions::messages::GetReplies::CONSTRUCTOR_ID
        };
        assert_eq!(name(&body), method);
        sync.answered(ask, Ok(found(&[9, 7, 5])));
        let (id, unseen) = (wanted, None);
        assert_eq!(told(&mut sync), ActTold::Place { room, id, unseen });
    }
    let (room, date) = (Room::from(PERSON), 1_006);
    let (ask, _) = asks(&mut sync, ActWork::Date { room, date });
    sync.answered(ask, Ok(vec![1, 2, 3]));
    assert!(matches!(
        sync.told()[..],
        [Told::Refused { chat: PERSON, .. }]
    ));
}

/// Канал тут — супергрупа: сервер відповідає самими числами, а людині потрібні імена.
#[test]
fn readers_get_their_names() {
    let mut sync = settled(known());
    let read = |users: &[i64]| {
        let one = |user_id| -> enums::ReadParticipantDate {
            types::ReadParticipantDate { user_id, date: 900 }.into()
        };
        users.iter().map(|user| one(*user)).collect::<Vec<_>>()
    };
    let work = || ActWork::Readers {
        chat: CHANNEL,
        id: 4,
    };
    let known = done(&mut sync, work(), read(&[PERSON]).to_bytes());
    assert!(matches!(known, ActTold::Read { read: Some(all), .. } if all == [(PERSON, 900)]));
    let (ask, _) = asks(&mut sync, work());
    sync.answered(ask, Ok(read(&[PERSON, 88]).to_bytes()));
    let (ask, body) = is_work(sync.next());
    assert_eq!(
        name(&body),
        functions::channels::GetParticipants::CONSTRUCTOR_ID
    );
    // Учасників не дали — хоч числа лишаються.
    sync.answered(ask, Err(refused(400, "CHAT_ADMIN_REQUIRED", None)));
    assert!(matches!(
        told(&mut sync),
        ActTold::Read { read: Some(all), .. } if all.len() == 2
    ));
    // Особисте: ще не читали — це відповідь, а «не скаже» — ні.
    let work = || ActWork::Readers {
        chat: PERSON,
        id: 4,
    };
    for (error, wanted) in [
        ("MESSAGE_NOT_READ_YET", Some(Vec::new())),
        ("USER_PRIVACY_RESTRICTED", None),
    ] {
        let (ask, _) = asks(&mut sync, work());
        sync.answered(ask, Err(refused(403, error, None)));
        assert!(matches!(told(&mut sync), ActTold::Read { read, .. } if read == wanted));
    }
}

#[test]
fn a_report_is_told_in_the_words_of_the_server() {
    let mut sync = settled(known());
    let work = || ActWork::Report {
        chat: CHANNEL,
        ids: vec![4],
        option: b"o".to_vec(),
        comment: String::new(),
    };
    let option = |text: &str, option: &[u8]| -> enums::MessageReportOption {
        types::MessageReportOption {
            text: text.into(),
            option: option.to_vec(),
        }
        .into()
    };
    let choose = types::ReportResultChooseOption {
        title: "Що\nне так?".into(),
        // Варіант без назви для сервера чи завеликий — не його.
        options: vec![option("Спам", b"s"), option("", b""), option("", &[7; 300])],
    };
    let choose = enums::ReportResult::from(choose).to_bytes();
    let ActTold::Report {
        step,
        title,
        options,
        ..
    } = done(&mut sync, work(), choose)
    else {
        panic!();
    };
    assert_eq!((step, title.as_str()), (ReportStep::Choose, "Що не так?"));
    assert_eq!(options, [("Спам".into(), b"s".to_vec())]);
    let add = types::ReportResultAddComment {
        optional: false,
        option: b"oc".to_vec(),
    };
    let step = |told| match told {
        ActTold::Report { step, options, .. } => (step, options.len()),
        _ => panic!(),
    };
    let add = enums::ReportResult::from(add).to_bytes();
    let answer = done(&mut sync, work(), add);
    assert_eq!(step(answer), (ReportStep::MustExplain, 1));
    let thanks = enums::ReportResult::Reported.to_bytes();
    let answer = done(&mut sync, work(), thanks);
    assert_eq!(step(answer), (ReportStep::Done, 0));
    let (ask, _) = asks(&mut sync, work());
    sync.answered(ask, Err(refused(400, "MESSAGE_ID_INVALID", None)));
    assert_eq!(step(told(&mut sync)), (ReportStep::Failed, 0));
}

#[test]
fn a_link_of_a_folder_is_only_one_of_telegram() {
    let mut sync = settled(known());
    let invite = |url: &str| -> enums::ExportedChatlistInvite {
        types::ExportedChatlistInvite {
            title: String::new(),
            url: url.into(),
            peers: vec![peer(CHANNEL)],
        }
        .into()
    };
    let all = types::chatlists::ExportedInvites {
        invites: vec![
            invite("https://t.me/addlist/aB-1_c"),
            invite("javascript:addlist/x"),
            invite("https://t.me/addlist/a/b"),
        ],
        chats: vec![channel(false)],
        users: Vec::new(),
    };
    let all = enums::chatlists::ExportedInvites::from(all).to_bytes();
    let ActTold::Invites { folder: 2, all } = done(&mut sync, ActWork::Invites(2), all) else {
        panic!();
    };
    let all = all.ok().unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!((all[0].slug.as_str(), all[0].chats), ("aB-1_c", 1));

    let already = types::chatlists::ChatlistInviteAlready {
        filter_id: 2,
        missing_peers: vec![peer(CHANNEL)],
        already_peers: vec![peer(PERSON)],
        chats: vec![channel(false)],
        users: Vec::new(),
    };
    let already = enums::chatlists::ChatlistInvite::from(already).to_bytes();
    let told = done(&mut sync, ActWork::Invited("abc".into()), already);
    let ActTold::Invited(Some(one)) = told else {
        panic!();
    };
    assert!(one.folder == Some(2) && one.missing == [CHANNEL] && one.there == [PERSON]);
    // Хеш каналу вже відомий: без нього до папки його не додати.
    let accept = ActWork::Accept {
        slug: one.slug,
        chats: one.missing,
    };
    let (_, body) = asks(&mut sync, accept);
    let request = functions::chatlists::JoinChatlistInvite {
        slug: "abc".into(),
        peers: vec![sync.input(CHANNEL).unwrap()],
    };
    assert_eq!(body, request.to_bytes());
}

#[test]
fn a_new_file_goes_into_the_old_message() {
    let mut sync = settled(known());
    let swap = || Outgoing {
        edit: 30,
        text: "підпис".into(),
        ..parcel(1, Content::File)
    };
    sync.add(Work::Send(swap()));
    sync.add(Work::Uploaded {
        random: 1,
        file: FILE,
    });
    let (ask, body) = is_work(sync.next());
    assert_eq!(
        name(&body),
        functions::messages::EditMessage::CONSTRUCTOR_ID
    );
    let edited = types::UpdateEditMessage {
        message: message(PERSON, 30),
        pts: 11,
        pts_count: 1,
    };
    let updates = types::Updates {
        updates: vec![edited.into()],
        users: Vec::new(),
        chats: Vec::new(),
        date: 900,
        seq: 0,
    };
    sync.answered(ask, Ok(enums::Updates::from(updates).to_bytes()));
    let all = changes(&mut sync);
    let place = |wanted: fn(&Change) -> bool| all.iter().position(wanted);
    let edited = place(|change| matches!(change, Change::Edited(m) if m.id == 30));
    let kept = |change: &Change| {
        matches!(
            change,
            Change::Replaced {
                random: 1,
                kept: true
            }
        )
    };
    // Спершу нове повідомлення: вивантажене дістається файлу з нього, а не старому.
    assert!(edited.is_some() && edited < place(kept));
    // Відмова повертає старий файл, а не лишає повідомлення «в дорозі».
    sync.add(Work::Send(swap()));
    sync.add(Work::Uploaded {
        random: 1,
        file: FILE,
    });
    let (ask, _) = is_work(sync.next());
    sync.answered(ask, Err(refused(400, "MESSAGE_EDIT_TIME_EXPIRED", None)));
    let kept = false;
    assert!(changes(&mut sync).contains(&Change::Replaced { random: 1, kept }));
}

/// «General» — теж тема: без неї сервер зняв би згадки в усій групі.
#[test]
fn the_general_topic_is_named() {
    let mut sync = settled(known());
    for (topic, top_msg_id) in [(0, None), (1, Some(1)), (4, Some(4))] {
        let room = Room {
            chat: CHANNEL,
            topic,
        };
        let mentions = true;
        let (ask, body) = asks(&mut sync, ActWork::AllLooked { room, mentions });
        let peer = sync.input(CHANNEL).unwrap();
        let request = functions::messages::ReadMentions { peer, top_msg_id };
        assert_eq!(body, request.to_bytes());
        sync.answered(ask, Err(refused(400, "PEER_ID_INVALID", None)));
        sync.told();
    }
}

/// Побачене, доки сервер відповідає на попереднє, йде своїм запитом: той уже не доповнити.
#[test]
fn what_was_seen_meanwhile_is_told_too() {
    let mut sync = settled(known());
    let looked = |id| ActWork::Looked {
        chat: PERSON,
        ids: vec![id],
    };
    let (ask, _) = asks(&mut sync, looked(7));
    sync.add(Work::Act(looked(8)));
    sync.add(Work::Act(looked(9)));
    let affected = types::messages::AffectedMessages {
        pts: 0,
        pts_count: 0,
    };
    let body = enums::messages::AffectedMessages::from(affected).to_bytes();
    sync.answered(ask, Ok(body));
    let (chat, ids) = (PERSON, vec![7]);
    assert!(changes(&mut sync).contains(&Change::Looked { chat, ids }));
    let (_, body) = is_work(sync.next());
    let request = functions::messages::ReadMessageContents { id: vec![8, 9] };
    assert_eq!(body, request.to_bytes());
}

#[test]
fn what_was_seen_goes_in_one_request() {
    let mut sync = settled(known());
    let looked = |ids: &[i32]| {
        Work::Act(ActWork::Looked {
            chat: PERSON,
            ids: ids.to_vec(),
        })
    };
    for ids in [&[9, 7][..], &[8], &[7]] {
        sync.add(looked(ids));
    }
    let (ask, body) = is_work(sync.next());
    let id = vec![7, 8, 9];
    let request = functions::messages::ReadMessageContents { id };
    assert_eq!(body, request.to_bytes());
    sync.answered(ask, Err(refused(420, "FLOOD_WAIT_9", Some(9))));
    assert!(sync.next().is_none());
    // Людина про це не просила: ні помилки, ні пауз для її дій.
    assert!(sync.told().is_empty());
    let (_, body) = asks(&mut sync, ActWork::Mark(PERSON));
    assert_eq!(
        name(&body),
        functions::messages::MarkDialogUnread::CONSTRUCTOR_ID
    );
}
