//! Згадки й реакції, яких не бачили: лічильники чату й теми, черга «побачено», вигляд чату.

use super::*;

const MENTION: u32 = message_flags::MENTION;
const STIRRED: u32 = message_flags::STIRRED;

fn stirs(chats: &Chats<'_>, chat: i64) -> (u32, u32) {
    let stirs = chats.header(chat).unwrap().unwrap().stirs;
    (stirs.mentions, stirs.reactions)
}

fn flags(chats: &Chats<'_>, chat: i64, id: i32) -> u32 {
    chats.message(chat, id.into()).unwrap().unwrap().flags
}

fn told(chat: i64, top: i32, mentions: u32, reactions: u32) -> Change {
    let Change::Dialog(told) = dialog(chat, top, 0, 0) else {
        unreachable!()
    };
    Change::Dialog(Dialog {
        stirs: Stirs {
            mentions,
            reactions,
        },
        ..told
    })
}

fn mention(chat: i64, id: i32) -> Message {
    Message {
        flags: MENTION,
        ..message(chat, id)
    }
}

fn reaction(chat: i64, id: i32, fresh: Option<bool>) -> Change {
    Change::Reactions {
        chat,
        id,
        min: false,
        all: vec![Reaction {
            mark: Mark::Emoji("👍".into()),
            count: 1,
            mine: None,
        }],
        fresh,
    }
}

#[test]
fn a_mention_is_counted_until_it_is_seen() {
    with("mentions", |chats| {
        apply(chats, &[peer(GROUP), told(GROUP, 10, 2, 0)]);
        assert_eq!(stirs(chats, GROUP), (2, 0));
        apply(chats, &[Change::New(mention(GROUP, 11))]);
        // Те саме вдруге лічильника не міняє.
        apply(chats, &[Change::New(mention(GROUP, 11))]);
        assert_eq!(stirs(chats, GROUP), (3, 0));
        let seen = Change::SeenHere {
            chat: GROUP,
            id: 11,
        };
        let touched = apply(chats, std::slice::from_ref(&seen));
        assert!(touched.messages.contains_key(&(GROUP, 11)));
        assert!(touched.headers.contains(&GROUP));
        assert_eq!(stirs(chats, GROUP), (2, 0));
        assert_eq!(flags(chats, GROUP, 11), 0);
        assert_eq!(chats.snapshot().unwrap().heard, [(GROUP, 11)]);
        // Доки сервер не знає, він називає її новою.
        assert!(apply(chats, &[seen]).messages.is_empty());
        apply(chats, &[Change::New(mention(GROUP, 11))]);
        assert_eq!(flags(chats, GROUP, 11), 0);
        assert_eq!(stirs(chats, GROUP), (2, 0));
        let heard = Change::HeardTold {
            chat: GROUP,
            id: 11,
        };
        apply(chats, &[heard]);
        assert!(chats.snapshot().unwrap().heard.is_empty());
    });
}

#[test]
fn elsewhere_seen_or_deleted_is_no_longer_counted() {
    with("mentions-elsewhere", |chats| {
        apply(chats, &[peer(GROUP), told(GROUP, 10, 0, 0)]);
        apply(chats, &[peer(CHANNEL), told(CHANNEL, 10, 0, 0)]);
        for id in 11..=13 {
            apply(chats, &[Change::New(mention(GROUP, id))]);
            apply(chats, &[Change::New(mention(CHANNEL, id))]);
        }
        let ids = vec![11];
        let common = Change::Opened {
            ids: ids.clone(),
            date: None,
        };
        let channel = Change::Heard { chat: CHANNEL, ids };
        apply(chats, &[common, channel]);
        assert_eq!(stirs(chats, GROUP), (2, 0));
        assert_eq!(stirs(chats, CHANNEL), (2, 0));
        let gone = |channel| Change::Deleted {
            channel,
            ids: vec![12, 11],
        };
        apply(chats, &[gone(None), gone(Some(CHANNEL))]);
        assert_eq!(stirs(chats, GROUP), (1, 0));
        assert_eq!(stirs(chats, CHANNEL), (1, 0));
        // Сервер перелічив наново, а новіше за нього ми вже маємо.
        apply(chats, &[told(GROUP, 12, 5, 0)]);
        assert_eq!(stirs(chats, GROUP), (6, 0));
        // Правка прибрала згадку, якої ми не бачили: скільки їх тепер, знає сервер.
        let touched = apply(chats, &[Change::Edited(message(GROUP, 13))]);
        assert!(touched.unsure.contains(&GROUP));
    });
}

#[test]
fn a_voice_note_is_seen_when_it_is_heard() {
    with("mentions-voice", |chats| {
        apply(chats, &[peer(GROUP), told(GROUP, 10, 0, 0)]);
        let voice = Message {
            flags: MENTION | message_flags::UNHEARD,
            ..message(GROUP, 11)
        };
        apply(chats, &[Change::New(voice)]);
        assert_eq!(stirs(chats, GROUP), (1, 0));
        let heard = Change::HeardHere {
            chat: GROUP,
            id: 11,
        };
        apply(chats, &[heard]);
        assert_eq!(stirs(chats, GROUP), (0, 0));
        assert_eq!(flags(chats, GROUP, 11), 0);
    });
}

#[test]
fn a_reaction_to_own_message_is_counted_once() {
    with("reactions-new", |chats| {
        apply(chats, &[peer(PERSON), told(PERSON, 10, 0, 0)]);
        let own = Message {
            out: true,
            ..message(PERSON, 11)
        };
        apply(chats, &[Change::New(own)]);
        for _ in 0..2 {
            apply(chats, &[reaction(PERSON, 11, Some(true))]);
            assert_eq!(stirs(chats, PERSON), (0, 1));
        }
        assert_eq!(flags(chats, PERSON, 11), STIRRED);
        // Неповне про це мовчить, а не каже «ні».
        apply(chats, &[reaction(PERSON, 11, None)]);
        assert_eq!(stirs(chats, PERSON), (0, 1));
        // Змінене повідомлення з неповними реакціями — так само.
        let mut own = Message {
            out: true,
            edited: true,
            ..message(PERSON, 11)
        };
        own.extra.min = true;
        apply(chats, &[Change::Edited(own)]);
        assert_eq!(flags(chats, PERSON, 11), STIRRED);
        apply(chats, &[reaction(PERSON, 11, Some(false))]);
        assert_eq!(stirs(chats, PERSON), (0, 0));
        // Старе, якого тут немає: лічильник скаже сервер.
        let touched = apply(chats, &[reaction(PERSON, 5, Some(true))]);
        assert!(touched.unsure.contains(&PERSON));
    });
}

/// Побачити реакцію на своє голосове — не те саме, що співрозмовник його прослухав.
#[test]
fn a_seen_reaction_does_not_make_own_voice_heard() {
    with("reactions-voice", |chats| {
        apply(chats, &[peer(PERSON), told(PERSON, 10, 0, 0)]);
        let own = Message {
            out: true,
            flags: message_flags::UNHEARD | STIRRED,
            ..message(PERSON, 11)
        };
        apply(chats, &[Change::New(own.clone())]);
        let (chat, id) = (PERSON, 11);
        apply(chats, &[Change::SeenHere { chat, id }]);
        assert_eq!(chats.snapshot().unwrap().heard, [(PERSON, 11)]);
        apply(chats, &[Change::Edited(own.clone())]);
        assert_eq!(flags(chats, PERSON, 11), message_flags::UNHEARD);
        let own = Message { flags: 0, ..own };
        apply(chats, &[Change::Edited(own)]);
        assert_eq!(flags(chats, PERSON, 11), 0);
    });
}

#[test]
fn topics_count_their_own() {
    with("mentions-topics", |chats| {
        let place = Room {
            chat: CHANNEL,
            topic: 5,
        };
        let topic = Change::Topic(Topic {
            room: place,
            title: "тема".into(),
            color: 0,
            icon: 0,
            flags: 0,
            top: 10,
            read_in: 10,
            read_out: 0,
            unread: 0,
            stirs: Stirs {
                mentions: 1,
                reactions: 0,
            },
            pinned: false,
            muted: None,
        });
        let all = Change::Topics {
            chat: CHANNEL,
            all: vec![5],
        };
        let forum = Peer {
            id: CHANNEL,
            hash: Some(1),
            kind: 0,
            title: "група".into(),
            flags: peer_flags::FORUM,
            tl: Vec::new(),
            face: None,
        };
        apply(
            chats,
            &[Change::Peer(forum), told(CHANNEL, 10, 1, 0), topic, all],
        );
        let new = Message {
            topic: 5,
            ..mention(CHANNEL, 11)
        };
        apply(chats, &[Change::New(new)]);
        let count = |chats: &Chats<'_>| chats.topic(place).unwrap().unwrap().stirs.mentions;
        assert_eq!((stirs(chats, CHANNEL).0, count(chats)), (2, 2));
        let seen = Change::SeenHere {
            chat: CHANNEL,
            id: 11,
        };
        apply(chats, &[seen]);
        assert_eq!((stirs(chats, CHANNEL).0, count(chats)), (1, 1));
    });
}

#[test]
fn a_scene_goes_with_its_chat() {
    with("scene", |chats| {
        assert!(!chats.set_scene(PERSON, b"x").unwrap());
        apply(chats, &[peer(PERSON), told(PERSON, 10, 0, 0)]);
        assert!(chats.set_scene(PERSON, b"theme").unwrap());
        assert!(!chats.set_scene(PERSON, b"theme").unwrap());
        assert_eq!(chats.scene(PERSON).unwrap(), b"theme");
        apply(chats, &[told(PERSON, 0, 0, 0)]);
        assert_eq!(chats.scene(PERSON).unwrap(), b"");
        // Ненадіслане лишає рядок чату в базі, а мініатюрі шпалер у ньому вже не місце.
        apply(chats, &[told(PERSON, 10, 0, 0)]);
        assert!(chats.set_scene(PERSON, b"theme").unwrap());
        let queued = Outgoing {
            num: 0,
            random: 1,
            chat: PERSON,
            text: "своє".into(),
            topic: 0,
            marks: Vec::new(),
            forward: None,
            reply: 0,
            load: None,
            album: None,
            quote: None,
            excerpt: String::new(),
            edit: 0,
            quiet: false,
            later: 0,
        };
        chats.enqueue(vec![queued], 5000).unwrap().unwrap();
        apply(chats, &[told(PERSON, 0, 0, 0)]);
        assert!(!chats.outbox(PERSON.into()).unwrap().is_empty());
        assert_eq!(chats.scene(PERSON).unwrap(), b"");
    });
}
