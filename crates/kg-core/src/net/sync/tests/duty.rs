//! Реакції, голоси, відкладене, реклама, картка чату, боти й посилання.

use kg_ipc::{AdStep, BOT_CHATS_MAX, bot_chats, bot_rights, poll_bits};
use kg_store::chats::Mark;

use super::*;
use crate::net::Postponed;
use crate::net::sync::duty::{Allowed, Ballot, Connection, DutyTold, DutyWork, Full};

fn ask(sync: &mut Sync, work: DutyWork) -> (Ask, Vec<u8>) {
    sync.add(Work::Duty(work));
    is_work(sync.next())
}

/// Просить, відповідає й забирає те, що ядро з відповіді зрозуміло.
fn done(sync: &mut Sync, work: DutyWork, body: Vec<u8>) -> DutyTold {
    let (ask, _) = ask(sync, work);
    sync.answered(ask, Ok(body));
    told(sync)
}

fn told(sync: &mut Sync) -> DutyTold {
    let told = sync.told();
    let [Told::Duty(told)] = told.as_slice() else {
        panic!("{}", told.len());
    };
    DutyTold::clone(told)
}

fn settings() -> types::PeerSettings {
    blank(&[&[0; 4]])
}

fn user_full(change: impl FnOnce(&mut types::UserFull)) -> Vec<u8> {
    let mut full: types::UserFull = blank(&[
        &[0; 8],
        &PERSON.to_le_bytes(),
        &enums::PeerSettings::Settings(settings()).to_bytes(),
        &enums::PeerNotifySettings::Settings(blank(&[&[0; 4]])).to_bytes(),
        &0_i32.to_le_bytes(),
    ]);
    change(&mut full);
    enums::users::UserFull::Full(types::users::UserFull {
        full_user: full.into(),
        chats: Vec::new(),
        users: vec![person(PERSON)],
    })
    .to_bytes()
}

fn channel_full(change: impl FnOnce(&mut types::ChannelFull)) -> Vec<u8> {
    let photo = types::PhotoEmpty { id: 0 };
    let mut full: types::ChannelFull = blank(&[
        &[0; 8],
        &3_i64.to_le_bytes(),
        &String::from("Про канал").to_bytes(),
        &[0; 12],
        &enums::Photo::Empty(photo).to_bytes(),
        &enums::PeerNotifySettings::Settings(blank(&[&[0; 4]])).to_bytes(),
        &Vec::<enums::BotInfo>::new().to_bytes(),
        &50_i32.to_le_bytes(),
    ]);
    change(&mut full);
    enums::messages::ChatFull::Full(types::messages::ChatFull {
        full_chat: full.into(),
        chats: vec![channel(false)],
        users: Vec::new(),
    })
    .to_bytes()
}

fn full_of(told: DutyTold) -> Full {
    let DutyTold::Full {
        full: Some(full), ..
    } = told
    else {
        panic!();
    };
    *full
}

#[test]
fn a_reaction_goes_with_the_ones_already_set() {
    let mut sync = settled(known());
    let marks = vec![Mark::Emoji("👍".into()), Mark::Custom(9)];
    let (chat, id) = (PERSON, 4);
    let (_, body) = ask(&mut sync, DutyWork::React { chat, id, marks });
    let emoticon = "👍".into();
    let expected = functions::messages::SendReaction {
        big: false,
        add_to_recent: true,
        peer: sync.input(PERSON).unwrap(),
        msg_id: 4,
        reaction: Some(vec![
            types::ReactionEmoji { emoticon }.into(),
            types::ReactionCustomEmoji { document_id: 9 }.into(),
        ]),
    };
    assert_eq!(body, expected.to_bytes());
}

#[test]
fn shown_reactions_are_refreshed_only_while_someone_looks() {
    let mut sync = settled(known());
    sync.add(Work::Duty(DutyWork::Watch(Some(PERSON))));
    assert!(sync.next().is_none());
    let soon = Instant::now() + Duration::from_secs(60);
    sync.duty_due(soon);
    assert!(sync.told().is_empty() && sync.duty_deadline().is_none());
    sync.add(Work::Presence(true));
    answer(&mut sync, Ask::Work(1), true.to_bytes());
    assert!(sync.duty_deadline().is_some());
    sync.duty_due(Instant::now());
    assert!(sync.told().is_empty());
    sync.duty_due(soon);
    assert_eq!(told(&mut sync), DutyTold::Stale(PERSON));
    sync.add(Work::Duty(DutyWork::Watch(None)));
    assert!(sync.duty_deadline().is_none());
}

#[test]
fn a_card_and_the_guard_come_from_the_full_answer() {
    let mut sync = settled(known());
    let body = user_full(|full| {
        full.about = Some("Про\nсебе".into());
        full.unofficial_security_risk = true;
        full.noforwards_peer_enabled = true;
        full.has_scheduled = true;
        let mut managed = settings();
        managed.business_bot_id = Some(8);
        managed.business_bot_manage_url = Some("https://t.me/some_bot".into());
        managed.business_bot_paused = true;
        full.settings = managed.into();
    });
    let full = full_of(done(&mut sync, DutyWork::Full(PERSON), body));
    assert!(full.risk && full.later && full.guards == (false, true));
    let manager = full.manager.unwrap();
    assert!(manager.bot == 8 && manager.paused && !manager.can_reply);
    let (chat, on) = (PERSON, true);
    assert!(changes(&mut sync).contains(&Change::Guarded { chat, on }));

    let body = channel_full(|full| {
        full.participants_count = Some(1200);
        full.reactions_limit = Some(3);
        let all = types::ChatReactionsAll {
            allow_custom: false,
        };
        full.available_reactions = Some(all.into());
    });
    let full = full_of(done(&mut sync, DutyWork::Full(CHANNEL), body));
    assert_eq!((full.members, full.unique), (1200, 3));
    assert!(full.allowed == Allowed::All(false) && full.manager.is_none());
    // Каналу захист дає сам його об'єкт.
    let guarded = |c: &Change| matches!(c, Change::Guarded { .. });
    assert!(!changes(&mut sync).iter().any(guarded));
}

#[test]
fn a_channel_that_says_nothing_about_reactions_allows_none() {
    let mut sync = settled(known());
    let body = channel_full(|_| ());
    let full = full_of(done(&mut sync, DutyWork::Full(CHANNEL), body));
    assert!(full.allowed == Allowed::None);
}

#[test]
fn a_service_message_turns_the_guard_and_closes_the_request() {
    let mut sync = settled(known());
    let mut service: types::MessageService = blank(&[
        &[0; 4],
        &12_i32.to_le_bytes(),
        &peer(PERSON).to_bytes(),
        &1012_i32.to_le_bytes(),
        &enums::MessageAction::PinMessage.to_bytes(),
    ]);
    service.action = types::MessageActionNoForwardsToggle {
        prev_value: true,
        new_value: false,
    }
    .into();
    let mut reply: types::MessageReplyHeader = blank(&[&[0; 4]]);
    reply.reply_to_msg_id = Some(9);
    service.reply_to = Some(reply.into());
    let new = types::UpdateNewMessage {
        message: service.into(),
        pts: 11,
        pts_count: 1,
    };
    let updates = types::Updates {
        updates: vec![new.into()],
        users: Vec::new(),
        chats: Vec::new(),
        date: 901,
        seq: 0,
    };
    sync.heard(vec![UpdatesLike::Updates(updates.into())]);
    assert_eq!(told(&mut sync), DutyTold::Guarded(PERSON));
    let all = changes(&mut sync);
    let (chat, on) = (PERSON, false);
    assert!(all.contains(&Change::Guarded { chat, on }));
    let detail = |c: &Change| matches!(c, Change::Detail { id: 9, detail, .. } if detail == "1");
    assert!(all.iter().any(detail));
    let row = all.iter().find_map(|c| match c {
        Change::New(m) => Some((m.content, m.detail.as_str())),
        _ => None,
    });
    assert_eq!(row, Some((Content::Guarded.code(), "0")));
}

#[test]
fn the_bar_of_a_bot_follows_the_settings() {
    let mut sync = settled(known());
    let mut managed = settings();
    managed.business_bot_id = Some(8);
    let update = |settings: types::PeerSettings| {
        let peer = peer(PERSON);
        let settings = settings.into();
        types::UpdatePeerSettings { peer, settings }.into()
    };
    // Без адреси, де ним керувати, це не панель.
    assert!(sync.overhear_duty(&update(managed.clone())));
    let (chat, manager) = (PERSON, None);
    assert_eq!(told(&mut sync), DutyTold::Managed { chat, manager });
    managed.business_bot_manage_url = Some("https://t.me/some_bot".into());
    assert!(sync.overhear_duty(&update(managed)));
    assert!(matches!(told(&mut sync), DutyTold::Managed { manager: Some(m), .. } if m.bot == 8));
    // Панель, яку вимкнули, оновлюємо цілою карткою.
    let (ask, _) = ask(&mut sync, DutyWork::Unmanage(PERSON));
    sync.answered(ask, Ok(true.to_bytes()));
    let (_, body) = is_work(sync.next());
    let id = sync.user(PERSON).unwrap();
    assert_eq!(body, functions::users::GetFullUser { id }.to_bytes());
}

fn sponsored(random: &[u8], url: &str) -> enums::SponsoredMessage {
    let mut ad: types::SponsoredMessage = blank(&[
        &[0; 4],
        &random.to_vec().to_bytes(),
        &url.to_string().to_bytes(),
        &String::from("Назва").to_bytes(),
        &String::from("Текст\nреклами").to_bytes(),
        &String::from("Далі").to_bytes(),
    ]);
    ad.can_report = true;
    ad.sponsor_info = Some("Хто\nплатить".into());
    ad.into()
}

#[test]
fn ads_are_taken_whole_and_counted_even_after_a_break() {
    let mut sync = settled(known());
    let found = types::messages::SponsoredMessages {
        posts_between: Some(10),
        start_delay: None,
        between_delay: None,
        first_after_posts: None,
        messages: vec![
            sponsored(&[1, 2], "https://t.me/x"),
            sponsored(&[], "https://t.me/x"),
            sponsored(&[3], &"x".repeat(5000)),
        ],
        chats: Vec::new(),
        users: vec![person(55)],
    };
    let body = enums::messages::SponsoredMessages::Messages(found).to_bytes();
    let DutyTold::Ads {
        chat,
        between,
        ads,
        peers,
    } = done(&mut sync, DutyWork::Ads(CHANNEL), body)
    else {
        panic!();
    };
    assert_eq!((chat, between, ads.len(), peers.len()), (CHANNEL, 10, 1, 1));
    assert!(ads[0].random == [1, 2] && ads[0].text == "Текст\nреклами");
    assert!(ads[0].sponsor == "Хто\nплатить" && ads[0].can_report);
    // Ні реклами, ні тих, про кого вона, у базі немає.
    assert!(changes(&mut sync).is_empty());

    // Облік показу зв'язок переживає, а решту людина попросить знову.
    sync.add(Work::Duty(DutyWork::AdSeen(vec![1, 2])));
    sync.add(Work::Duty(DutyWork::Bots));
    sync.offline();
    let told = sync.told();
    let bots = DutyTold::Bots {
        bots: None,
        peers: Vec::new(),
    };
    assert!(told == [Told::Duty(Box::new(bots))]);
    let (_, body) = is_work(sync.next());
    let random_id = vec![1, 2];
    let expected = functions::messages::ViewSponsoredMessage { random_id };
    assert_eq!(body, expected.to_bytes());
}

#[test]
fn the_card_of_the_shown_chat_waits_for_the_connection() {
    let mut sync = settled(known());
    sync.add(Work::Duty(DutyWork::Watch(Some(CHANNEL))));
    sync.add(Work::Duty(DutyWork::Full(CHANNEL)));
    sync.add(Work::Duty(DutyWork::Ads(CHANNEL)));
    sync.add(Work::Duty(DutyWork::Full(PERSON)));
    sync.offline();
    let (chat, full) = (PERSON, None);
    assert_eq!(told(&mut sync), DutyTold::Full { chat, full });
    assert_eq!(sync.works.len(), 2);
}

#[test]
fn a_report_says_why_it_failed() {
    let mut sync = settled(known());
    let work = |ad| DutyWork::AdReport {
        ad,
        random: vec![1],
        option: Vec::new(),
    };
    let choose = types::channels::SponsoredMessageReportResultChooseOption {
        title: "Чому?".into(),
        options: vec![
            types::SponsoredMessageReportOption {
                text: "Спам".into(),
                option: vec![7],
            }
            .into(),
        ],
    };
    let choose: enums::channels::SponsoredMessageReportResult = choose.into();
    let DutyTold::AdReport { step, options, .. } = done(&mut sync, work(5), choose.to_bytes())
    else {
        panic!();
    };
    assert!(step == AdStep::Choose && options == [("Спам".to_owned(), vec![7])]);
    for (name, wanted) in [
        ("AD_EXPIRED", AdStep::Expired),
        ("PREMIUM_ACCOUNT_REQUIRED", AdStep::Premium),
        ("OTHER", AdStep::Failed),
    ] {
        let (ask, _) = ask(&mut sync, work(5));
        sync.answered(ask, Err(refused(400, name, None)));
        assert!(
            matches!(told(&mut sync), DutyTold::AdReport { ad: 5, step, .. } if step == wanted)
        );
    }
}

#[test]
fn postponed_messages_never_reach_the_base() {
    let mut sync = settled(known());
    let body = enums::messages::Messages::Messages(types::messages::Messages {
        messages: vec![message(PERSON, 2), message(PERSON, 1)],
        topics: Vec::new(),
        chats: Vec::new(),
        users: Vec::new(),
    });
    let found = done(&mut sync, DutyWork::Later(PERSON), body.to_bytes());
    assert!(matches!(found, DutyTold::Later { messages: Some(all), .. } if all.len() == 2));
    let message = message(PERSON, 3);
    let new = enums::Update::from(types::UpdateNewScheduledMessage { message });
    let gone = types::UpdateDeleteScheduledMessages {
        peer: peer(PERSON),
        messages: vec![3],
        sent_messages: None,
    };
    assert!(sync.overhear_duty(&new) && sync.overhear_duty(&gone.into()));
    let all = sync.told();
    let [Told::Duty(new), Told::Duty(gone)] = all.as_slice() else {
        panic!();
    };
    assert!(matches!(&**new, DutyTold::LaterNew(m) if m.id == 3));
    let (chat, ids) = (PERSON, vec![3]);
    assert!(**gone == DutyTold::LaterGone { chat, ids });
    assert!(changes(&mut sync).is_empty());

    let postponed = Postponed {
        quote: None,
        number: 9,
        chat: PERSON,
        topic: 0,
        reply: 4,
        random: 77,
        date: 5000,
        text: "потім".into(),
        marks: Vec::new(),
    };
    let (_, body) = ask(&mut sync, DutyWork::SendLater(Box::new(postponed)));
    let sent = functions::messages::SendMessage::from_bytes(&body[4..]).unwrap();
    assert_eq!((sent.schedule_date, sent.random_id), (Some(5000), 77));
    // Переглядів посилань не просимо, доки людина їх не ввімкнула (F28).
    assert!(sent.no_webpage);
}

#[test]
fn previews_are_asked_for_only_when_turned_on() {
    let mut sync = settled(known());
    for on in [false, true] {
        sync.add(Work::Duty(DutyWork::Previews(on)));
        sync.add(Work::Send(letter(5, PERSON)));
        let (ask, body) = is_work(sync.next());
        let sent = functions::messages::SendMessage::from_bytes(&body[4..]).unwrap();
        assert_eq!(sent.no_webpage, !on);
        sync.answered(ask, Err(refused(400, "OTHER", None)));
    }
}

#[test]
fn a_quiz_names_its_right_answer() {
    let mut sync = settled(known());
    let new = Ballot {
        number: 9,
        chat: PERSON,
        topic: 0,
        random: 6,
        flags: poll_bits::QUIZ,
        correct: 1,
        solution: "бо так".into(),
        question: "Коли?".into(),
        answers: vec!["Зараз".into(), "Потім".into()],
    };
    let (first, body) = ask(&mut sync, DutyWork::NewPoll(Box::new(new)));
    let sent = functions::messages::SendMedia::from_bytes(&body[4..]).unwrap();
    let enums::InputMedia::Poll(media) = sent.media else {
        panic!();
    };
    let enums::Poll::Poll(poll) = media.poll;
    assert!(poll.quiz && !poll.multiple_choice && poll.answers.len() == 2);
    assert_eq!(media.correct_answers, Some(vec![1]));
    assert_eq!(media.solution.as_deref(), Some("бо так"));

    sync.answered(first, Ok(enums::Updates::TooLong.to_bytes()));

    // Закрити — той самий, лише з позначкою.
    let poll = enums::Poll::Poll(poll).to_bytes();
    let (chat, id) = (PERSON, 4);
    let (_, body) = ask(&mut sync, DutyWork::ClosePoll { chat, id, poll });
    let edit = functions::messages::EditMessage::from_bytes(&body[4..]).unwrap();
    let Some(enums::InputMedia::Poll(media)) = edit.media else {
        panic!();
    };
    let enums::Poll::Poll(poll) = media.poll;
    assert!(poll.closed && poll.answers.len() == 2 && edit.message.is_none());
}

#[test]
fn a_connected_bot_gets_exactly_the_chosen_rights() {
    let mut sync = settled(known());
    sync.peers(&[person(8)], &[]);
    let how = Connection {
        bot: 8,
        rights: bot_rights::REPLY | bot_rights::STORIES,
        who: bot_chats::NEW,
        chosen: Vec::new(),
        except: vec![PERSON],
    };
    let (ask_, body) = ask(&mut sync, DutyWork::Connect(Box::new(how.clone())));
    let sent = functions::account::UpdateConnectedBot::from_bytes(&body[4..]).unwrap();
    let Some(enums::BusinessBotRights::Rights(rights)) = sent.rights else {
        panic!();
    };
    let expected = types::BusinessBotRights {
        reply: true,
        manage_stories: true,
        ..crate::net::sync::duty::no_rights()
    };
    assert!(rights == expected && !sent.deleted);
    let enums::InputBusinessBotRecipients::Recipients(who) = sent.recipients;
    assert!(who.new_chats && !who.existing_chats && who.users.is_none());
    assert_eq!(who.exclude_users.map(|all| all.len()), Some(1));

    // Список після зміни — від сервера.
    let updates = enums::Updates::TooLong;
    sync.answered(ask_, Ok(updates.to_bytes()));
    let bot = types::ConnectedBot {
        bot_id: 8,
        recipients: types::BusinessBotRecipients {
            existing_chats: false,
            new_chats: true,
            contacts: false,
            non_contacts: false,
            exclude_selected: false,
            users: None,
            exclude_users: Some(vec![PERSON]),
        }
        .into(),
        rights: expected.into(),
        device: Some("Linux".into()),
        date: Some(5),
        location: None,
    };
    let all = types::account::ConnectedBots {
        connected_bots: vec![bot.into()],
        users: vec![person(8)],
    };
    let body = enums::account::ConnectedBots::Bots(all).to_bytes();
    let work = sync.next().unwrap().0;
    sync.answered(work, Ok(body));
    let DutyTold::Bots {
        bots: Some(bots),
        peers,
    } = told(&mut sync)
    else {
        panic!();
    };
    assert!(bots[0].how == how && bots[0].device == "Linux" && bots[0].whole);
    // Ім'я їде з новиною: у базі цієї людини ще немає.
    assert_eq!(peers[0].id, 8);

    // Виняток, якого ми не знаємо, — відмова, а не бот у чаті, який людина закрила.
    let except = vec![12345];
    let unknown = Connection { except, ..how };
    sync.add(Work::Duty(DutyWork::Connect(Box::new(unknown))));
    assert!(sync.next().is_none());
    assert!(matches!(sync.told()[..], [Told::Refused { chat: 8, .. }]));
}

#[test]
fn a_bot_with_more_exceptions_than_fit_is_not_whole() {
    let recipients = |count: i64| types::BusinessBotRecipients {
        existing_chats: true,
        new_chats: false,
        contacts: false,
        non_contacts: false,
        exclude_selected: false,
        users: None,
        exclude_users: Some((1..=count).collect()),
    };
    let most = i64::try_from(BOT_CHATS_MAX).unwrap();
    for (count, whole) in [(most, true), (most + 1, false)] {
        let mut sync = settled(known());
        let bot = types::ConnectedBot {
            bot_id: 8,
            recipients: recipients(count).into(),
            rights: crate::net::sync::duty::no_rights().into(),
            device: None,
            date: None,
            location: None,
        };
        let all = types::account::ConnectedBots {
            connected_bots: vec![bot.into()],
            users: vec![person(8)],
        };
        let body = enums::account::ConnectedBots::Bots(all).to_bytes();
        let DutyTold::Bots {
            bots: Some(bots), ..
        } = done(&mut sync, DutyWork::Bots, body)
        else {
            panic!();
        };
        assert!(bots[0].whole == whole && bots[0].how.except.len() == BOT_CHATS_MAX);
    }
}

#[test]
fn a_pause_of_the_card_does_not_hold_what_a_person_does() {
    let mut sync = settled(known());
    for work in [
        DutyWork::Full(PERSON),
        DutyWork::Resolve(1, "someone".into()),
    ] {
        let (ask, _) = ask(&mut sync, work);
        sync.answered(ask, Err(refused(420, "FLOOD_WAIT", Some(600))));
    }
    sync.told();
    let (chat, id, marks) = (PERSON, 4, Vec::new());
    sync.add(Work::Duty(DutyWork::Full(CHANNEL)));
    sync.add(Work::Duty(DutyWork::FindBot("someone".into())));
    sync.add(Work::Duty(DutyWork::React { chat, id, marks }));
    let (_, body) = is_work(sync.next());
    assert!(functions::messages::SendReaction::from_bytes(&body[4..]).is_ok());
}

#[test]
fn whatever_was_typed_gets_its_answer() {
    let postponed = || {
        DutyWork::SendLater(Box::new(Postponed {
            quote: None,
            number: 9,
            chat: PERSON,
            topic: 0,
            reply: 0,
            random: 77,
            date: 5000,
            text: "потім".into(),
            marks: Vec::new(),
        }))
    };
    let mut sync = settled(known());
    let taken = done(&mut sync, postponed(), enums::Updates::TooLong.to_bytes());
    let number = 9;
    assert!(taken == DutyTold::Posted { number, why: None });
    let posted = |sync: &mut Sync| {
        let all = sync.told();
        let [Told::Duty(posted), Told::Refused { chat: PERSON, .. }] = all.as_slice() else {
            panic!();
        };
        DutyTold::clone(posted)
    };
    let (ask, _) = ask(&mut sync, postponed());
    sync.answered(ask, Err(refused(400, "SCHEDULE_TOO_MUCH", None)));
    let DutyTold::Posted { why: Some(_), .. } = posted(&mut sync) else {
        panic!();
    };
    sync.add(Work::Duty(postponed()));
    sync.offline();
    let why = Some(ChatRefusal::Offline);
    assert!(posted(&mut sync) == DutyTold::Posted { number, why });
    // Синхронізацію почали наново: зі знімка бази вона про це не дізнається.
    sync.add(Work::Duty(postponed()));
    sync.add(Work::Duty(DutyWork::Bots));
    assert!(sync.posted() == [Work::Duty(postponed())]);
    // Так само — якщо робота розминулась із перезапуском.
    let mut sync = settled(known());
    let old = sync.epoch().wrapping_add(1);
    sync.take(old, Work::Duty(DutyWork::Bots));
    sync.take(old, Work::Duty(postponed()));
    assert!(sync.posted().len() == 1 && sync.works.len() == 1);
}

#[test]
fn a_link_resolves_to_someone_it_can_open() {
    let mut sync = settled(known());
    let body = enums::contacts::ResolvedPeer::Peer(types::contacts::ResolvedPeer {
        peer: peer(55),
        chats: Vec::new(),
        users: vec![person(55)],
    });
    let work = DutyWork::Resolve(3, "someone".into());
    let DutyTold::Resolved {
        number,
        chat,
        peers,
    } = done(&mut sync, work, body.to_bytes())
    else {
        panic!();
    };
    assert_eq!((number, chat, peers.len()), (3, Some(55), 1));
    assert!(changes(&mut sync).is_empty() && sync.user(55).is_some());
    let (ask, _) = ask(&mut sync, DutyWork::Resolve(4, "nobody".into()));
    sync.answered(ask, Err(refused(400, "USERNAME_NOT_OCCUPIED", None)));
    let missing = told(&mut sync);
    assert!(matches!(
        missing,
        DutyTold::Resolved {
            number: 4,
            chat: None,
            ..
        }
    ));
}

#[test]
fn a_new_question_replaces_the_old_one() {
    let mut sync = settled(known());
    let click = |random| DutyWork::AdClick {
        random: vec![random],
        media: false,
        full: false,
    };
    for work in [
        DutyWork::Resolve(1, "a".into()),
        DutyWork::Resolve(2, "b".into()),
        DutyWork::Full(PERSON),
        DutyWork::Full(CHANNEL),
        DutyWork::Full(PERSON),
        DutyWork::AdSeen(vec![1]),
        DutyWork::AdSeen(vec![2]),
        // Без зв'язку натискання чекають, але по одному на рекламу.
        click(1),
        click(2),
        click(1),
    ] {
        sync.add(Work::Duty(work));
    }
    assert_eq!(sync.works.len(), 7);
}
