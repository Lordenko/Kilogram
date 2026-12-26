//! Цитата, заміна файла, згадки й реакції, очищення, автовидалення й теги.

use super::*;

const TOPIC: Room = Room {
    chat: super::rooms::FORUM,
    topic: 20,
};

fn out(random: i64) -> Outgoing {
    Outgoing {
        num: 0,
        random,
        chat: PERSON,
        topic: 0,
        text: "згоден".into(),
        marks: Vec::new(),
        reply: 100,
        quote: None,
        excerpt: String::new(),
        edit: 0,
        load: None,
        album: None,
        forward: None,
        quiet: false,
        later: 0,
    }
}

fn flagged(chat: i64, id: i32, flags: u32) -> Message {
    Message {
        flags,
        ..message(chat, id)
    }
}

/// (згадок, реакцій), яких ще не бачили.
fn stirred(chats: &Chats<'_>, chat: i64) -> (u32, u32) {
    let header = chats.header(chat).unwrap().unwrap();
    (header.stirs.mentions, header.stirs.reactions)
}

/// Серверу йде сам фрагмент, а показують його рядком без схованого — і після того, як дійшло, теж.
#[test]
fn a_fragment_waits_with_its_message() {
    with("fragment", |chats| {
        fresh(chats, PERSON, 100, 100, 0);
        let quote = Quote {
            text: "сховане слово".into(),
            marks: vec![5, 0, 0, 7, 0],
            at: 12,
        };
        let mine = Outgoing {
            quote: Some(Box::new(quote.clone())),
            excerpt: "▒▒▒▒▒▒▒ слово".into(),
            ..out(1)
        };
        chats.enqueue(vec![mine], 5000).unwrap().unwrap();
        assert!(chats.snapshot().unwrap().outbox[0].quote.as_deref() == Some(&quote));
        let queued = chats.outbox(PERSON.into()).unwrap();
        assert_eq!(queued[0].reply.as_ref().unwrap().text, "▒▒▒▒▒▒▒ слово");
        apply(chats, &[Change::Sent { random: 1, id: 101 }]);
        let sent = chats.message(PERSON, 101).unwrap().unwrap();
        assert_eq!(sent.reply.unwrap().text, "▒▒▒▒▒▒▒ слово");

        let typed = Draft {
            room: PERSON.into(),
            text: "бо".into(),
            marks: Vec::new(),
            reply: 100,
            quote: Some(quote),
            date: 1,
        };
        chats.set_draft(&typed).unwrap().unwrap();
        assert!(chats.draft(PERSON.into()).unwrap() == Some(typed.clone()));
        assert!(chats.set_draft(&typed).unwrap().is_none(), "та сама");
        let whole = Draft {
            quote: None,
            ..typed
        };
        assert!(chats.set_draft(&whole).unwrap().is_some(), "інша цитата");
    });
}

/// Стерте не живе далі фрагментом: ні в ненадісланій відповіді, ні в чернетці.
#[test]
fn a_fragment_goes_with_its_message() {
    let quote = || {
        Some(Quote {
            text: "фрагмент".into(),
            marks: Vec::new(),
            at: 0,
        })
    };
    let typed = |date| Draft {
        room: PERSON.into(),
        text: "бо".into(),
        marks: Vec::new(),
        reply: 100,
        quote: quote(),
        date,
    };
    let gone = || Change::Deleted {
        channel: None,
        ids: vec![100],
    };
    for (name, change) in [("gone", gone()), ("cleared", Change::Cleared(PERSON))] {
        with(name, |chats| {
            fresh(chats, PERSON, 100, 100, 0);
            let mine = Outgoing {
                quote: quote().map(Box::new),
                excerpt: "фрагмент".into(),
                ..out(1)
            };
            chats.enqueue(vec![mine], 5000).unwrap().unwrap();
            chats.set_draft(&typed(1)).unwrap().unwrap();
            apply(chats, &[change]);
            let left = chats.snapshot().unwrap().outbox.remove(0);
            assert!(left.quote.is_none() && left.excerpt.is_empty());
            let draft = chats.draft(PERSON.into()).unwrap().unwrap();
            assert!(draft.quote.is_none() && draft.text == "бо");
        });
    }
    // Чернетка з іншого пристрою може цитувати й підпис одноразового, якого тут немає чи не видно.
    with("server-draft", |chats| {
        fresh(chats, PERSON, 100, 100, 0);
        let told = |chats: &mut Chats<'_>, date| {
            apply(chats, &[Change::Draft(typed(date))]);
            chats.draft(PERSON.into()).unwrap().unwrap().quote
        };
        assert!(told(chats, 1) == quote());
        let once = flagged(PERSON, 100, message_flags::ONE_TIME);
        apply(chats, &[Change::Edited(once)]);
        assert!(told(chats, 2).is_none());
        apply(chats, &[gone()]);
        assert!(told(chats, 3).is_none());
    });
}

/// Заміна файла чекає в черзі, але повідомленням не є: ні в історії, ні у списку її не видно.
#[test]
fn a_replaced_file_is_not_a_message() {
    with("replace", |chats| {
        fresh(chats, PERSON, 100, 100, 0);
        let load = Load {
            content: 1,
            name: String::new(),
            media: Some(MediaId::from_raw(9)),
            size: 10,
            sides: (1, 1),
            seconds: 0,
            length: 0,
            wave: Vec::new(),
            cover: Vec::new(),
            doc: None,
            spoiler: false,
        };
        let edit = |random| Outgoing {
            edit: 100,
            reply: 0,
            load: Some(load.clone()),
            ..out(random)
        };
        for (random, kept) in [(1, false), (2, true)] {
            let touched = chats.enqueue(vec![edit(random)], 9000).unwrap().unwrap();
            assert_eq!(touched.touched.messages.len(), 1);
            assert!(touched.touched.messages.contains_key(&(PERSON, 100)));
            assert!(chats.outbox(PERSON.into()).unwrap().is_empty());
            let (_, rows) = chats.list(Shelf::All, 0, 10, 0).unwrap();
            assert_eq!(rows[0].last.as_ref().unwrap().id, 100);
            assert_eq!(rows[0].last.as_ref().unwrap().date, 1100);
            assert!(chats.message(PERSON, 100).unwrap().unwrap().replacing);
            assert_eq!(chats.snapshot().unwrap().outbox[0].edit, 100);
            let touched = apply(chats, &[Change::Replaced { random, kept }]);
            assert!(touched.messages.contains_key(&(PERSON, 100)));
            assert!(!chats.message(PERSON, 100).unwrap().unwrap().replacing);
            assert!(chats.snapshot().unwrap().outbox.is_empty());
        }
        // Звичайне ненадіслане так не прибрати.
        chats.enqueue(vec![out(3)], 1).unwrap().unwrap();
        let gone = Change::Replaced {
            random: 3,
            kept: true,
        };
        assert_eq!(apply(chats, &[gone]), Touched::default());
        assert_eq!(chats.outbox(PERSON.into()).unwrap().len(), 1);
    });
}

#[test]
fn mentions_and_reactions_are_counted_until_seen() {
    let mention = message_flags::MENTION;
    with("mentions", |chats| {
        fresh(chats, GROUP, 100, 100, 0);
        let changes = [
            Change::New(flagged(GROUP, 101, mention)),
            Change::New(flagged(GROUP, 102, mention)),
            Change::New(flagged(GROUP, 103, 0)),
            Change::Reactions {
                chat: GROUP,
                id: 103,
                min: false,
                all: Vec::new(),
                fresh: Some(true),
            },
        ];
        apply(chats, &changes);
        // Те саме вдруге лічильника не рухає.
        apply(chats, &changes);
        assert_eq!(stirred(chats, GROUP), (2, 1));
        // Сервер порахував до 101: решта прийшла, поки він відповідав.
        let told = Dialog {
            chat: GROUP,
            top: 101,
            read_in: 100,
            read_out: 0,
            unread: 1,
            marked: false,
            pinned: false,
            archived: false,
            stirs: Stirs {
                mentions: 1,
                reactions: 0,
            },
            lives: 86_400,
        };
        apply(chats, &[Change::Dialog(told)]);
        assert_eq!(stirred(chats, GROUP), (2, 1));
        assert_eq!(chats.header(GROUP).unwrap().unwrap().lives, 86_400);
        // Побачили на іншому пристрої: сервер називає лише номери.
        let ids = vec![101, 103];
        apply(chats, &[Change::Opened { ids, date: None }]);
        assert_eq!(stirred(chats, GROUP), (1, 0));
        let saw = |id| Change::SeenHere { chat: GROUP, id };
        let touched = apply(chats, &[saw(102), saw(102), saw(777)]);
        assert!(touched.messages.contains_key(&(GROUP, 102)));
        assert_eq!(stirred(chats, GROUP), (0, 0));
        // Видалене й перечитане вже побаченим теж не рахується.
        let fresh = [
            Change::New(flagged(GROUP, 104, mention)),
            Change::New(flagged(GROUP, 105, mention)),
            Change::Reactions {
                chat: GROUP,
                id: 105,
                min: false,
                all: Vec::new(),
                fresh: Some(true),
            },
        ];
        apply(chats, &fresh);
        assert_eq!(stirred(chats, GROUP), (2, 1));
        let gone = Change::Deleted {
            channel: None,
            ids: vec![104],
        };
        // Чи бачили реакцію, сервер цього разу не сказав: вона лишається.
        let mut edited = message(GROUP, 105);
        edited.extra.min = true;
        apply(chats, &[gone, Change::Edited(edited)]);
        assert_eq!(stirred(chats, GROUP), (0, 1));
        apply(chats, &[Change::Edited(message(GROUP, 105))]);
        assert_eq!(stirred(chats, GROUP), (0, 0));
    });
}

#[test]
fn a_topic_counts_its_own_mentions() {
    with("topic-mentions", |chats| {
        super::rooms::forum(chats);
        let topic = |chats: &Chats<'_>| chats.topic(TOPIC).unwrap().unwrap().stirs.mentions;
        let said = Message {
            topic: TOPIC.topic,
            ..flagged(TOPIC.chat, 900, message_flags::MENTION)
        };
        apply(chats, &[Change::New(said)]);
        assert_eq!((topic(chats), stirred(chats, TOPIC.chat).0), (1, 1));
        let seen = Change::AllLooked {
            room: TOPIC,
            mentions: true,
        };
        let touched = apply(chats, &[seen]);
        assert_eq!((topic(chats), stirred(chats, TOPIC.chat).0), (0, 0));
        // Скільки лишилось у решті тем, знає лише сервер.
        assert!(touched.unsure.contains(&TOPIC.chat));
    });
}

/// Очищений чат лишається у списку, а історії в базі вже немає.
#[test]
fn a_cleared_chat_keeps_its_place() {
    with("cleared", |chats| {
        fresh(chats, PERSON, 100, 90, 5);
        apply(chats, &[new(PERSON, 101)]);
        let touched = apply(chats, &[Change::Cleared(PERSON)]);
        assert!(touched.unsure.contains(&PERSON));
        assert!(touched.forgotten.contains(&Some(PERSON)));
        let header = chats.header(PERSON).unwrap().unwrap();
        assert_eq!((header.top, header.unread), (0, 0));
        assert!(chats.message(PERSON, 101).unwrap().is_none());
        let left: u32 = chats
            .conn
            .query_row("SELECT count(*) FROM tg_message", [], |r| r.get(0))
            .unwrap();
        assert_eq!(left, 0);
    });
}

#[test]
fn unseen_chats_are_named_beyond_the_screen() {
    with("unseen", |chats| {
        fresh(chats, PERSON, 100, 90, 4);
        fresh(chats, PERSON + 1, 100, 100, 0);
        fresh(chats, GROUP, 100, 100, 0);
        let changes = [
            Change::Marked {
                chat: GROUP,
                on: true,
            },
            Change::Archived {
                chat: GROUP,
                on: true,
            },
        ];
        apply(chats, &changes);
        let named = |shelf| -> Vec<(i64, bool)> {
            let all = chats.unseen(shelf, 0).unwrap();
            all.iter().map(|one| (one.chat, one.marked)).collect()
        };
        assert_eq!(named(Shelf::Main), [(PERSON, false)]);
        assert_eq!(named(Shelf::Archive), [(GROUP, true)]);
        assert_eq!(named(Shelf::All).len(), 2);
        assert!(named(Shelf::Folder(5)).is_empty());
    });
}

#[test]
fn tags_are_kept_with_their_folders() {
    with("tags", |chats| {
        let state = SyncState {
            pts: 1,
            qts: 0,
            date: 1,
            seq: 0,
        };
        let folder = Folder {
            id: 2,
            title: "Робота".into(),
            emoticon: String::new(),
            flags: 0,
            color: Some(4),
            tl: Vec::new(),
            chats: Vec::new(),
        };
        assert!(!chats.has_tags().unwrap());
        let changes = [
            Change::State(state),
            Change::Tags(true),
            Change::Folders(vec![folder]),
        ];
        assert!(apply(chats, &changes).folders);
        assert!(chats.has_tags().unwrap());
        assert_eq!(chats.folders(0).unwrap()[0].folder.color, Some(4));
        // Новий стан потоку подій налаштувань не чіпає.
        apply(chats, &[Change::State(SyncState { pts: 2, ..state })]);
        assert!(chats.has_tags().unwrap());
        assert_eq!(apply(chats, &[Change::Tags(true)]), Touched::default());
    });
}

/// «Без звуку, крім згадок» і теги: чат видно в папці, доки в ньому звертаються до людини.
#[test]
fn a_mention_shows_a_hushed_chat() {
    with("tagged", |chats| {
        fresh(chats, GROUP, 100, 100, 0);
        let folder = |id, color| Folder {
            id,
            title: format!("folder {id}"),
            emoticon: String::new(),
            flags: folder_flags::GROUPS | folder_flags::NO_MUTED,
            color,
            tl: Vec::new(),
            chats: Vec::new(),
        };
        let group = Peer {
            id: GROUP,
            hash: Some(1),
            face: None,
            kind: 0,
            title: "group".into(),
            flags: peer_flags::GROUP,
            tl: Vec::new(),
        };
        let all = vec![folder(0, Some(1)), folder(2, Some(1)), folder(3, None)];
        let hush = |until| Change::Hush {
            whom: Hush::Chat(GROUP),
            until: Some(until),
        };
        apply(chats, &[Change::Peer(group), Change::Folders(all)]);
        let tags = |chats: &Chats<'_>| chats.tagged(&[GROUP, PERSON], 50).unwrap();
        assert_eq!(tags(chats), [(GROUP, 2)]);
        apply(chats, &[hush(i32::MAX)]);
        assert!(tags(chats).is_empty());
        apply(
            chats,
            &[Change::New(flagged(GROUP, 101, message_flags::MENTION))],
        );
        assert_eq!(tags(chats), [(GROUP, 2)]);
        // Прочитали згадку — і чату в папці знову немає.
        let (chat, id) = (GROUP, 101);
        let touched = apply(chats, &[Change::SeenHere { chat, id }]);
        assert!(touched.list && tags(chats).is_empty());
    });
}
