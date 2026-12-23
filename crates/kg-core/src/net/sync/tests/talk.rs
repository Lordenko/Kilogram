//! Теми, папки, закріплене, чернетки й пересилання.

use kg_ipc::{Mark, MarkKind, TypingAct, pack};
use kg_store::chats::{Draft, Folder, Forward, folder_flags};

use super::*;

const TOPIC: Room = Room {
    chat: CHANNEL,
    topic: 4,
};

fn topic(id: i32, top: i32, pinned: bool) -> enums::ForumTopic {
    let mut topic: types::ForumTopic = blank(&[
        &[0; 4],
        &id.to_le_bytes(),
        &500_i32.to_le_bytes(),
        &peer(CHANNEL).to_bytes(),
        &format!("Тема {id}").to_bytes(),
        &[0; 4],
        &top.to_le_bytes(),
        &[0; 24],
        &peer(PERSON).to_bytes(),
        &enums::PeerNotifySettings::Settings(blank(&[&[0; 4]])).to_bytes(),
    ]);
    topic.pinned = pinned;
    topic.into()
}

fn topics(count: i32, topics: Vec<enums::ForumTopic>) -> Vec<u8> {
    let tops = topics.iter().filter_map(|topic| match topic {
        enums::ForumTopic::Topic(t) => Some(message(CHANNEL, t.top_message)),
        enums::ForumTopic::Deleted(_) => None,
    });
    enums::messages::ForumTopics::Topics(types::messages::ForumTopics {
        order_by_create_date: false,
        top_icons: None,
        count,
        messages: tops.collect(),
        topics,
        chats: Vec::new(),
        users: Vec::new(),
        pts: 50,
    })
    .to_bytes()
}

fn talk(ask: TalkAsk) -> Ask {
    Ask::Talk(ask)
}

fn affected(pts: i32, offset: i32) -> Vec<u8> {
    let pts_count = 1;
    enums::messages::AffectedHistory::History(types::messages::AffectedHistory {
        pts,
        pts_count,
        offset,
    })
    .to_bytes()
}

#[test]
fn folders_and_silence_are_asked_at_the_start() {
    let mut sync = Sync::new(ME, 1, known());
    answer(&mut sync, Ask::Difference, no_difference());
    let filters = types::messages::DialogFilters {
        tags_enabled: false,
        filters: Vec::new(),
    };
    let body = enums::messages::DialogFilters::Filters(filters).to_bytes();
    answer(&mut sync, talk(TalkAsk::Folders), body);
    for scope in 0..3_u8 {
        let mut settings: types::PeerNotifySettings = blank(&[&[0; 4]]);
        settings.mute_until = (scope == 1).then_some(i32::MAX);
        let body = enums::PeerNotifySettings::Settings(settings).to_bytes();
        answer(&mut sync, talk(TalkAsk::Scope(scope)), body);
    }
    assert!(sync.next().is_none());
    let all = changes(&mut sync);
    // «Усі чати» є завжди, навіть якщо сервер їх не назвав.
    assert!(
        all.iter()
            .any(|c| matches!(c, Change::Folders(all) if all.len() == 1 && all[0].id == 0))
    );
    let (scope, until) = (1, i32::MAX);
    assert!(all.contains(&Change::ScopeMuted { scope, until }));

    // Папки змінили на іншому пристрої.
    sync.learn(vec![(enums::Update::DialogFilters, state_of(1))], &[], &[]);
    assert_eq!(sync.next().unwrap().0, talk(TalkAsk::Folders));
}

fn state_of(date: i32) -> grammers_session::updates::State {
    grammers_session::updates::State {
        date,
        seq: 1,
        message_box: None,
    }
}

#[test]
fn topics_come_page_by_page() {
    let mut sync = settled(known());
    sync.add(Work::Talk(TalkWork::Topics(CHANNEL)));
    let first = topics(3, vec![topic(9, 20, true), topic(4, 18, false)]);
    answer(&mut sync, talk(TalkAsk::Topics), first);
    // Друга сторінка — від останньої теми першої.
    let (ask, body) = sync.next().unwrap();
    let expected = functions::messages::GetForumTopics {
        peer: sync.input(CHANNEL).unwrap(),
        q: None,
        icon_emoji_id: None,
        closed: None,
        offset_date: 1018,
        offset_id: 18,
        offset_topic: 4,
        limit: 100,
    };
    assert_eq!(body, expected.to_bytes());
    sync.answered(ask, Ok(topics(3, vec![topic(1, 7, false)])));
    assert!(sync.next().is_none());
    let all = changes(&mut sync);
    let (chat, order) = (CHANNEL, vec![9]);
    assert!(all.contains(&Change::TopicPins { chat, order }));
    let all_topics = Change::Topics {
        chat,
        all: vec![9, 4, 1],
    };
    assert!(all.contains(&all_topics));
    let named = |c: &&Change| matches!(c, Change::Topic(_));
    assert_eq!(all.iter().filter(named).count(), 3);
}

#[test]
fn a_list_of_topics_that_never_ends_ends() {
    let mut sync = settled(known());
    sync.add(Work::Talk(TalkWork::Topics(CHANNEL)));
    // Сервер обіцяє більше, ніж віддає: та сама сторінка вдруге — кінець.
    for _ in 0..2 {
        let page = topics(100, vec![topic(4, 18, false)]);
        answer(&mut sync, talk(TalkAsk::Topics), page);
    }
    assert!(sync.next().is_none());

    // Тем тут уже немає: людина чекає на відповідь.
    sync.add(Work::Talk(TalkWork::Topics(CHANNEL)));
    let (ask, _) = sync.next().unwrap();
    sync.answered(ask, Err(refused(400, "CHANNEL_FORUM_MISSING", None)));
    assert!(sync.next().is_none());
    assert!(matches!(
        sync.told()[..],
        [Told::Refused { chat: CHANNEL, .. }]
    ));
}

#[test]
fn a_deleted_topic_is_forgotten() {
    let mut sync = settled(known());
    sync.add(Work::Talk(TalkWork::TopicPeek(vec![TOPIC])));
    let gone = types::ForumTopicDeleted { id: 4 };
    let ask = talk(TalkAsk::TopicPeek(CHANNEL, vec![4]));
    answer(&mut sync, ask, topics(1, vec![gone.into()]));
    assert!(sync.next().is_none());
    assert!(changes(&mut sync).contains(&Change::TopicGone(TOPIC)));
}

/// Куди пішов лист: на що відповідає й чи названо тему.
fn sent_to(topic: i32, reply: i32) -> Option<(i32, Option<i32>)> {
    reply_to(topic, reply).map(|to| match to {
        enums::InputReplyTo::Message(to) => (to.reply_to_msg_id, to.top_msg_id),
        _ => panic!(),
    })
}

#[test]
fn a_letter_finds_its_topic() {
    assert_eq!(sent_to(0, 0), None);
    assert_eq!(sent_to(0, 9), Some((9, None)));
    assert_eq!(sent_to(1, 0), None);
    assert_eq!(sent_to(1, 9), Some((9, None)));
    assert_eq!(sent_to(4, 0), Some((4, None)));
    assert_eq!(sent_to(4, 9), Some((9, Some(4))));
    assert_eq!(sent_to(4, 4), Some((4, None)));
}

#[test]
fn a_page_of_a_topic_is_its_own() {
    let mut sync = settled(known());
    sync.add(Work::Page(Page {
        room: TOPIC,
        from: 30,
        side: Side::Newer,
    }));
    let (ask, body) = is_work(sync.next());
    assert_eq!(
        body[..4],
        functions::messages::GetReplies::CONSTRUCTOR_ID.to_le_bytes()
    );
    sync.answered(ask, Ok(slice(0, &[]).to_bytes()));
    // Новіших немає, а ми їх чекали: перепитати про саму тему, а не про чат.
    let (ask, _) = sync.next().unwrap();
    assert_eq!(ask, talk(TalkAsk::TopicPeek(CHANNEL, vec![4])));

    sync.add(Work::Read {
        room: TOPIC,
        upto: 40,
    });
    let (ask, _) = is_work(sync.next());
    sync.answered(ask, Ok(true.to_bytes()));
    let told = Change::TopicReadTold {
        room: TOPIC,
        upto: 40,
    };
    assert!(changes(&mut sync).contains(&told));
}

fn forward(random: i64, from: i64, id: i32) -> Outgoing {
    Outgoing {
        forward: Some(Forward {
            chat: from,
            id,
            content: 0,
            bare: 0,
        }),
        ..letter(random, PERSON)
    }
}

#[test]
fn forwarded_messages_go_together() {
    let mut sync = settled(known());
    for out in [
        forward(1, CHANNEL, 11),
        forward(2, CHANNEL, 12),
        letter(3, CHANNEL),
        forward(4, CHANNEL, 13),
        letter(5, PERSON),
        forward(6, CHANNEL, 14),
    ] {
        sync.add(Work::Send(out));
    }
    let (ask, body) = sync.next().unwrap();
    // Чуже посеред не заважає, а своє — межа: порядок у чаті мусить лишитись.
    let ids: Vec<u8> = vec![11, 12, 13].to_bytes();
    assert!(body.windows(ids.len()).any(|w| w == ids));
    let named = |random_id, id| types::UpdateMessageId { id, random_id }.into();
    let updates: enums::Updates = types::Updates {
        updates: vec![named(1, 20), named(4, 21)],
        users: Vec::new(),
        chats: Vec::new(),
        date: 1,
        seq: 0,
    }
    .into();
    sync.answered(ask, Ok(updates.to_bytes()));
    // Дванадцяте тим часом видалили, і сервер про нього промовчав.
    assert!(changes(&mut sync) == [Change::SendFailed { random: 2 }]);
    let gone = Told::Refused {
        chat: PERSON,
        why: ChatRefusal::Gone,
        wait: 0,
        edit: 0,
    };
    assert_eq!(sync.told(), [gone]);
    assert_eq!(sync.works.len(), 3);
}

#[test]
fn a_refused_forward_is_told_once() {
    let mut sync = settled(known());
    for n in 1..=50 {
        sync.add(Work::Send(forward(n, CHANNEL, 10)));
    }
    let (ask, _) = sync.next().unwrap();
    // Спершу зачекати, тоді — ті самі.
    sync.answered(ask.clone(), Err(refused(420, "FLOOD_WAIT", Some(9))));
    assert_eq!((sync.told().len(), sync.works.len()), (1, 50));
    sync.paused.clear();
    let again = sync.next().unwrap().0;
    assert_eq!(again, ask);
    sync.answered(again, Err(refused(406, "CHAT_FORWARDS_RESTRICTED", None)));
    assert_eq!((sync.told().len(), sync.works.len()), (1, 0));
    assert_eq!(changes(&mut sync).len(), 50);
}

/// «Зберегти» роблять, не виходячи з чату: про невдачу мусить почути й він.
#[test]
fn a_refused_save_is_told_to_the_chat_it_came_from() {
    let mut sync = settled(known());
    sync.hashes.insert(ME, 1);
    for n in 1..=3 {
        sync.add(Work::Send(Outgoing {
            chat: ME,
            ..forward(n, CHANNEL, 10)
        }));
    }
    let (ask, _) = sync.next().unwrap();
    sync.answered(ask, Err(refused(406, "CHAT_FORWARDS_RESTRICTED", None)));
    let told: Vec<_> = sync.told();
    let heard: Vec<_> = told
        .iter()
        .map(|told| match told {
            Told::Refused { chat, .. } => *chat,
            _ => 0,
        })
        .collect();
    assert_eq!(heard, [CHANNEL, ME]);
}

fn draft(text: &str, date: i32) -> Draft {
    Draft {
        room: PERSON.into(),
        text: text.into(),
        marks: Vec::new(),
        reply: 0,
        date,
    }
}

#[test]
fn a_draft_waits_for_the_connection() {
    let mut sync = settled(known());
    let work = |text, date| Work::Talk(TalkWork::Draft(draft(text, date)));
    sync.add(work("при", 5));
    sync.add(work("привіт", 6));
    sync.offline();
    assert!(sync.works.len() == 1 && sync.told().is_empty());
    let (ask, body) = is_work(sync.next());
    let text = "привіт".to_owned().to_bytes();
    assert!(body.windows(text.len()).any(|w| w == text));
    sync.answered(ask, Ok(true.to_bytes()));
    let (room, date) = (PERSON.into(), 6);
    assert!(changes(&mut sync) == [Change::DraftTold { room, date }]);
    // Не взяв — нагадувати щоразу ні до чого, а людина нічого й не просила.
    sync.add(work("далі", 7));
    let (ask, _) = is_work(sync.next());
    sync.answered(ask, Err(refused(400, "PEER_ID_INVALID", None)));
    assert!(changes(&mut sync) == [Change::DraftTold { room, date: 7 }]);
    assert!(sync.told().is_empty());
    // Сказане робить чернетку зайвою.
    sync.add(work("ще", 8));
    sync.add(Work::Send(letter(1, PERSON)));
    assert_eq!(sync.works.len(), 1);
}

#[test]
fn formatting_goes_with_the_text() {
    let mut sync = settled(known());
    let out = Outgoing {
        marks: pack("лист 1", vec![Mark::plain(MarkKind::Bold, 0, 4)]).0,
        ..letter(1, PERSON)
    };
    sync.add(Work::Send(out));
    let (_, body) = is_work(sync.next());
    let bold = types::MessageEntityBold {
        offset: 0,
        length: 4,
    };
    let bold = enums::MessageEntity::from(bold).to_bytes();
    assert!(body.windows(bold.len()).any(|w| w == bold));
}

#[test]
fn a_folder_keeps_what_we_do_not_show() {
    let mut sync = settled(known());
    let user = |user_id| -> enums::InputPeer {
        let access_hash = 8;
        types::InputPeerUser {
            user_id,
            access_hash,
        }
        .into()
    };
    let title = types::TextWithEntities {
        text: "Робота".into(),
        entities: vec![
            types::MessageEntityBold {
                offset: 0,
                length: 6,
            }
            .into(),
        ],
    };
    let old = types::DialogFilter {
        contacts: false,
        non_contacts: false,
        groups: true,
        broadcasts: false,
        bots: false,
        exclude_muted: false,
        exclude_read: false,
        exclude_archived: false,
        title_noanimate: true,
        id: 4,
        title: title.into(),
        emoticon: None,
        color: Some(3),
        pinned_peers: Vec::new(),
        // Людини 99 в нас немає, але з папки вона не зникає.
        include_peers: vec![user(99)],
        exclude_peers: Vec::new(),
    };
    let folder = Folder {
        id: 4,
        title: "Робота".into(),
        emoticon: "💼".into(),
        flags: folder_flags::BOTS,
        tl: enums::DialogFilter::from(old.clone()).to_bytes(),
        chats: vec![(99, 0), (ME, 1), (CHANNEL, 2), (PERSON, -1), (77, 0)],
    };
    sync.add(Work::Talk(TalkWork::Folder(folder)));
    let (ask, body) = is_work(sync.next());
    let new = types::DialogFilter {
        groups: false,
        bots: true,
        emoticon: Some("💼".into()),
        pinned_peers: vec![sync.input(CHANNEL).unwrap(), enums::InputPeer::PeerSelf],
        include_peers: vec![user(99)],
        exclude_peers: vec![sync.input(PERSON).unwrap()],
        ..old
    };
    let request = functions::messages::UpdateDialogFilter {
        id: 4,
        filter: Some(new.into()),
    };
    assert_eq!(body, request.to_bytes());
    sync.answered(ask, Ok(true.to_bytes()));
    let kept = changes(&mut sync);
    let [Change::Folder(kept)] = kept.as_slice() else {
        panic!();
    };
    assert_eq!(kept.chats, [(PERSON, -1), (99, 0), (CHANNEL, 2), (ME, 1)]);
}

#[test]
fn a_long_topic_is_deleted_to_the_end() {
    let mut sync = settled(known());
    let edit = TopicEdit::Delete;
    sync.add(Work::Talk(TalkWork::Topic { room: TOPIC, edit }));
    let (ask, _) = is_work(sync.next());
    sync.answered(ask.clone(), Ok(affected(50, 1)));
    assert!(changes(&mut sync).is_empty());
    let again = is_work(sync.next()).0;
    assert_eq!(again, ask);
    sync.answered(again, Ok(affected(60, 0)));
    assert!(changes(&mut sync).contains(&Change::TopicGone(TOPIC)));
    // Які повідомлення зникли, скаже різниця каналу.
    assert_eq!(sync.next().unwrap().0, Ask::Channel(CHANNEL));
}

#[test]
fn typing_and_notices_are_told_and_not_kept() {
    let mut sync = settled(known());
    let types_in = |user_id, action| {
        let top_msg_id = None;
        let update = types::UpdateUserTyping {
            user_id,
            top_msg_id,
            action,
        };
        (update.into(), state_of(1))
    };
    let typing = enums::SendMessageAction::SendMessageTypingAction;
    let voice = enums::SendMessageAction::SendMessageRecordAudioAction;
    let notice = types::UpdateServiceNotification {
        popup: true,
        invert_media: false,
        inbox_date: None,
        r#type: "AUTH_KEY".into(),
        message: "Увага".into(),
        media: enums::MessageMedia::Empty,
        entities: Vec::new(),
    };
    let updates = vec![
        types_in(PERSON, typing.clone()),
        types_in(PERSON, voice),
        types_in(ME, typing),
        (notice.into(), state_of(1)),
    ];
    sync.learn(updates, &[], &[]);
    assert!(changes(&mut sync).is_empty());
    let told = sync.told();
    let [Told::Typing { room, who, act }, Told::Notice(notice)] = told.as_slice() else {
        panic!("{told:?}");
    };
    assert_eq!(
        (*room, *who, *act),
        (PERSON.into(), PERSON, TypingAct::Voice)
    );
    assert!(notice.popup && notice.text == "Увага");
    assert!(!format!("{told:?}").contains("Увага"));
}

fn search(sync: &mut Sync, number: u32, room: Option<Room>, query: &str) {
    let filter = kg_ipc::SearchFilter::All;
    let query = query.into();
    let what = Search {
        number,
        room,
        filter,
        query,
    };
    sync.add(Work::Talk(TalkWork::Search(SearchWork::Start(what))));
}

fn found(sync: &mut Sync) -> Found {
    let mut told = sync.told();
    let Some(Told::Found(found)) = told.pop() else {
        panic!();
    };
    assert!(told.is_empty());
    *found
}

fn no_contacts() -> Vec<u8> {
    enums::contacts::Contacts::Contacts(types::contacts::Contacts {
        contacts: Vec::new(),
        saved_count: 0,
        users: vec![person(77)],
    })
    .to_bytes()
}

#[test]
fn a_search_everywhere_asks_for_messages_names_and_contacts() {
    let mut sync = settled(known());
    search(&mut sync, 5, None, "слово");
    let mut stranger: types::Channel = match channel(true) {
        enums::Chat::Channel(c) => c,
        _ => panic!(),
    };
    stranger.id = 9;
    stranger.username = Some("elsewhere".into());
    let far = -1_000_000_000_009;
    let page = |rate| {
        enums::messages::Messages::Slice(types::messages::MessagesSlice {
            inexact: false,
            count: 3,
            next_rate: rate,
            offset_id_offset: None,
            search_flood: None,
            messages: vec![message(PERSON, 40)],
            topics: Vec::new(),
            chats: vec![stranger.clone().into()],
            users: vec![person(PERSON)],
        })
        .to_bytes()
    };
    answer(&mut sync, talk(TalkAsk::Search(5)), page(Some(700)));
    let first = found(&mut sync);
    assert!(first.loading && first.more && first.total == Some(3));
    assert_eq!((first.messages.len(), first.peers.len()), (1, 2));

    let names = enums::contacts::Found::Found(types::contacts::Found {
        my_results: vec![peer(PERSON)],
        results: vec![peer(PERSON), types::PeerChannel { channel_id: 9 }.into()],
        chats: vec![stranger.clone().into()],
        users: vec![person(PERSON)],
    });
    answer(&mut sync, talk(TalkAsk::Names(5)), names.to_bytes());
    let named = found(&mut sync);
    // Наступна сторінка нікуди не зникла: про неї сказали ще повідомлення.
    assert!(!named.loading && named.more && named.total.is_none());
    let chats = vec![
        (PERSON, String::new(), true),
        (far, "elsewhere".into(), false),
    ];
    assert_eq!(named.chats, chats);
    // У базу зі знайденого не йде нічого, а з контактів — вони самі.
    assert!(changes(&mut sync).is_empty());
    answer(&mut sync, talk(TalkAsk::Contacts), no_contacts());
    assert!(matches!(&changes(&mut sync)[..], [Change::Peer(p)] if p.id == 77));
    assert_eq!(sync.told(), [Told::Contacts]);

    // Далі — від рейтингу, який назвав сервер.
    let more = SearchWork::More(5);
    sync.add(Work::Talk(TalkWork::Search(more)));
    let (ask, body) = sync.next().unwrap();
    let rate = 700_i32.to_le_bytes();
    assert!(body.windows(4).any(|w| w == rate));
    // Та сама сторінка вдруге — кінець, хоч скільки обіцяно.
    sync.answered(ask, Ok(page(Some(700))));
    assert!(!found(&mut sync).more && sync.next().is_none());
    // Канал із пошуку покинутим не став: ми в ньому й не були.
    assert!(sync.hidden.contains(&far) && sync.input(far).is_some());
    sync.peers(&[], &[stranger.into()]);
    assert!(!changes(&mut sync).contains(&Change::Left(far)));
}

#[test]
fn an_old_search_is_not_answered() {
    let mut sync = settled(known());
    sync.searching.contacts = Some(false);
    search(&mut sync, 5, None, "сло");
    let (ask, _) = sync.next().unwrap();
    search(&mut sync, 6, Some(TOPIC), "слово");
    sync.answered(ask, Ok(slice(1, &[4]).to_bytes()));
    assert!(sync.told().is_empty());
    let (ask, body) = sync.next().unwrap();
    assert_eq!(ask, talk(TalkAsk::Search(6)));
    assert_eq!(
        body[..4],
        functions::messages::Search::CONSTRUCTOR_ID.to_le_bytes()
    );
    // Зачекати просять пошук, а не повідомлення.
    sync.answered(ask, Err(refused(420, "FLOOD_WAIT", Some(30))));
    assert_eq!(found(&mut sync).trouble, Some(ChatRefusal::TooMany));
    sync.add(Work::Send(letter(1, PERSON)));
    let (ask, _) = is_work(sync.next());
    sync.answered(ask, Ok(Vec::new()));
    search(&mut sync, 7, None, "ще");
    assert_eq!(sync.next().unwrap().0, Ask::Difference);
    // Без зв'язку відповідь потрібна зараз.
    sync.offline();
    assert_eq!(found(&mut sync).trouble, Some(ChatRefusal::Offline));
    let stop = SearchWork::Stop;
    sync.add(Work::Talk(TalkWork::Search(stop)));
    assert!(sync.searching.now.is_none());
}

#[test]
fn joining_a_channel_brings_its_dialog() {
    let mut sync = settled(Snapshot {
        channels: Vec::new(),
        ..known()
    });
    sync.peers(&[], &[channel(true)]);
    changes(&mut sync);
    let join = |on| Work::Talk(TalkWork::Join { chat: CHANNEL, on });
    sync.add(join(true));
    let (ask, _) = is_work(sync.next());
    let updates = types::Updates {
        updates: vec![types::UpdateChannel { channel_id: 3 }.into()],
        users: Vec::new(),
        chats: vec![channel(false)],
        date: 1,
        seq: 0,
    };
    let done = types::messages::ChatInviteJoinResultOk {
        updates: updates.into(),
    };
    let done = enums::messages::ChatInviteJoinResult::Ok(done).to_bytes();
    sync.answered(ask, Ok(done));
    assert!(!sync.hidden.contains(&CHANNEL));
    assert_eq!(sync.next().unwrap().0, Ask::Peek(vec![CHANNEL]));
    // У вікно бота звідси не потрапити.
    sync.peeks.clear();
    sync.add(join(true));
    let (ask, _) = is_work(sync.next());
    let bot = types::messages::ChatInviteJoinResultWebView {
        bot_id: 1,
        query_id: 2,
        users: Vec::new(),
    };
    let bot = enums::messages::ChatInviteJoinResult::WebView(bot).to_bytes();
    sync.answered(ask, Ok(bot));
    let why = ChatRefusal::Forbidden;
    assert!(matches!(sync.told()[..], [Told::Refused { why: w, .. }] if w == why));
    // Приймає адміністратор: це не збій, заявка вже в нього.
    sync.add(join(true));
    let (ask, _) = is_work(sync.next());
    sync.answered(ask, Err(refused(400, "INVITE_REQUEST_SENT", None)));
    let why = ChatRefusal::Requested;
    assert!(matches!(sync.told()[..], [Told::Refused { why: w, .. }] if w == why));
}

/// Папку міняємо в себе одразу, тож відповідь на стару зміну чи старий перелік її б повернули.
#[test]
fn a_change_of_a_folder_waits_for_its_own_answer() {
    let mut sync = settled(known());
    let folder = |title: &str| Folder {
        id: 4,
        title: title.into(),
        emoticon: String::new(),
        flags: folder_flags::BOTS,
        tl: Vec::new(),
        chats: Vec::new(),
    };
    let change = |title| Work::Talk(TalkWork::Folder(folder(title)));
    let title = |sync: &mut Sync| match changes(sync).as_slice() {
        [] => String::new(),
        [Change::Folder(folder)] => folder.title.clone(),
        _ => panic!(),
    };
    sync.add(change("перша"));
    let (first, _) = is_work(sync.next());
    sync.add(change("друга"));
    sync.answered(first, Ok(true.to_bytes()));
    assert_eq!(title(&mut sync), "");
    // Перелік питаємо лише після зміни: до неї в ньому старе.
    sync.learn(vec![(enums::Update::DialogFilters, state_of(1))], &[], &[]);
    let (second, _) = is_work(sync.next());
    assert!(
        sync.next()
            .is_none_or(|(ask, _)| ask != talk(TalkAsk::Folders))
    );
    sync.answered(second, Ok(true.to_bytes()));
    assert_eq!(title(&mut sync), "друга");
    assert_eq!(sync.next().unwrap().0, talk(TalkAsk::Folders));
    sync.talk = Talk::new();
    // Відмова: у нас уже нове, а в сервера — ні.
    sync.add(change("третя"));
    let (third, _) = is_work(sync.next());
    sync.answered(third, Err(refused(400, "FILTER_ID_INVALID", None)));
    assert_eq!(sync.next().unwrap().0, talk(TalkAsk::Folders));
    // Зв'язок зник, поки зміна чекала.
    sync.talk = Talk::new();
    sync.add(Work::Talk(TalkWork::FolderGone(4)));
    sync.offline();
    assert_eq!(sync.next().unwrap().0, talk(TalkAsk::Folders));
}

#[test]
fn local_folders_are_not_named_to_the_server() {
    let mut sync = settled(known());
    let order = vec![2, -1, 0];
    sync.add(Work::Talk(TalkWork::FolderOrder(order.clone())));
    let (ask, body) = is_work(sync.next());
    let request = functions::messages::UpdateDialogFiltersOrder { order: vec![2, 0] };
    assert_eq!(body, request.to_bytes());
    sync.answered(ask, Ok(true.to_bytes()));
    assert!(changes(&mut sync) == [Change::FolderOrder(order)]);
}
