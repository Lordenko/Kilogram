//! Теми, папки, чернетки, закріплені й черга пересилань.

use super::*;

/// Група з темами: «General» і ще дві.
pub(super) const FORUM: i64 = -1_000_000_000_050;
const CLASSES: [u32; 5] = [
    peer_flags::CONTACT,
    peer_flags::STRANGER,
    peer_flags::GROUP,
    peer_flags::BROADCAST,
    peer_flags::BOT,
];

const fn room(topic: i32) -> Room {
    Room { chat: FORUM, topic }
}

fn who(id: i64, flags: u32) -> Change {
    Change::Peer(Peer {
        id,
        hash: Some(1),
        face: None,
        kind: 0,
        title: format!("peer {id}"),
        flags,
        tl: id.to_le_bytes().to_vec(),
    })
}

fn said(topic: i32, id: i32) -> Message {
    Message {
        topic,
        ..message(FORUM, id)
    }
}

fn topic(id: i32, top: i32, read_in: i32, unread: u32) -> Topic {
    Topic {
        room: room(id),
        title: format!("topic {id}"),
        color: 0x6f_b9f0,
        icon: 0,
        flags: 0,
        top,
        read_in,
        read_out: 0,
        unread,
        stirs: Stirs::default(),
        pinned: false,
        muted: None,
    }
}

/// Теми 1, 10 і 20 з останніми 98, 99 і 100; у кожній прочитано все.
pub(super) fn forum(chats: &mut Chats<'_>) {
    let changes = [
        who(FORUM, peer_flags::FORUM | peer_flags::GROUP),
        Change::Top(said(20, 100)),
        dialog(FORUM, 100, 100, 0),
        Change::Top(said(0, 98)),
        Change::Top(said(10, 99)),
        Change::Topic(topic(1, 98, 98, 0)),
        Change::Topic(topic(10, 99, 99, 0)),
        Change::Topic(topic(20, 100, 100, 0)),
        Change::Topics {
            chat: FORUM,
            all: vec![1, 10, 20],
        },
    ];
    apply(chats, &changes);
}

fn whole(chats: &Chats<'_>, topic: i32) -> (Vec<i64>, bool, bool) {
    let stretch = chats.older(room(topic), None, 50, false).unwrap();
    (ids(&stretch), stretch.done, stretch.hole)
}

fn left(chats: &Chats<'_>, id: i32) -> u32 {
    chats.topic(room(id)).unwrap().unwrap().unread
}

fn order(chats: &Chats<'_>) -> Vec<i32> {
    let (total, rows) = chats.topics(FORUM, 0, 50, false).unwrap();
    assert_eq!(total as usize, rows.len());
    rows.iter().map(|row| row.topic.room.topic).collect()
}

#[test]
fn a_topic_has_its_own_history_and_counter() {
    with("topics", |chats| {
        forum(chats);
        assert_eq!(order(chats), [20, 10, 1]);
        let new = |topic, id| Change::New(said(topic, id));
        let touched = apply(chats, &[new(10, 101), new(0, 102), new(10, 103)]);
        assert!(touched.topics.contains(&FORUM) && touched.unsure_topics.is_empty());
        assert_eq!(
            [left(chats, 1), left(chats, 10), left(chats, 20)],
            [1, 2, 0]
        );
        // Лічильник групи — сума її тем.
        assert_eq!(unread(chats, FORUM), 3);
        assert_eq!(order(chats), [10, 1, 20]);
        assert_eq!(whole(chats, 10), (vec![99, 101, 103], false, true));
        assert_eq!(whole(chats, 1), (vec![98, 102], false, true));
        // Прочитане в темі решти не чіпає.
        let (_, fresh) = chats.read_up_to(room(10), 101).unwrap();
        assert!(fresh);
        assert_eq!([left(chats, 1), left(chats, 10)], [1, 1]);
        assert_eq!(unread(chats, FORUM), 2);
        assert_eq!(chats.snapshot().unwrap().topic_reads, [(room(10), 101)]);
        let told = Change::TopicReadTold {
            room: room(10),
            upto: 101,
        };
        apply(chats, &[told]);
        assert!(chats.snapshot().unwrap().topic_reads.is_empty());
        let next = chats.first_unread(room(10), 101).unwrap();
        assert!(next == Unread::At(103));
    });
}

/// Дзвонить тема, а не група: прочитано й вимкнено її окремо.
#[test]
fn a_topic_rings_for_itself() {
    let ring = |id| Change::Ring {
        chat: FORUM,
        id,
        how: Rings {
            loud: true,
            mentioned: false,
        },
    };
    let hush = |topic, until| Change::TopicHush {
        room: room(topic),
        until,
    };
    with("topic-rings", |chats| {
        forum(chats);
        let new = |topic, id| Change::New(said(topic, id));
        let news = [new(10, 101), ring(101), new(0, 102), ring(102)];
        let rung = |touched: &Touched| touched.rings.keys().copied().collect::<Vec<_>>();
        assert_eq!(rung(&apply(chats, &news)), [room(1), room(10)]);
        // Прочитане в іншій темі цієї не стосується.
        let read = Change::TopicRead {
            room: room(10),
            upto: 103,
        };
        let news = [new(10, 103), read, ring(103), new(20, 104), ring(104)];
        assert_eq!(rung(&apply(chats, &news)), [room(20)]);

        let muted = |chats: &Chats<'_>| chats.topic(room(10)).unwrap().unwrap().muted;
        let touched = apply(chats, &[hush(10, Some(9))]);
        assert!(touched.topics.contains(&FORUM));
        assert_eq!(muted(chats), Some(9));
        assert_eq!(chats.header(FORUM).unwrap().unwrap().muted, 0);
        apply(chats, &[hush(10, None)]);
        assert_eq!(muted(chats), None);
    });
}

/// Сторінка однієї теми не каже нічого ні про решту тем, ні про чат загалом.
#[test]
fn a_page_of_a_topic_closes_only_its_own_hole() {
    with("topic-page", |chats| {
        forum(chats);
        let page = |topic, lo, next, ids: &[i32]| Change::Page {
            room: room(topic),
            lo,
            next,
            messages: ids.iter().map(|id| said(topic, *id)).collect(),
        };
        apply(chats, &[page(10, 0, 99, &[10, 50, 60])]);
        assert_eq!(whole(chats, 10), (vec![10, 50, 60, 99], true, false));
        // У чаті між ними — пропуски, і в темі 20 нічого не додалось.
        let all = chats.older(FORUM.into(), None, 50, false).unwrap();
        assert_eq!((ids(&all), all.hole), (vec![100], true));
        assert_eq!(whole(chats, 20), (vec![100], false, true));
        // Чуже в сторінці теми не записується.
        apply(chats, &[page(20, 40, 100, &[])]);
        let mut foreign = page(20, 40, 100, &[70]);
        if let Change::Page { messages, .. } = &mut foreign {
            messages.push(said(10, 80));
        }
        apply(chats, &[foreign]);
        assert_eq!(whole(chats, 20).0, [70, 100]);
        assert!(chats.message(FORUM, 80).unwrap().is_none());
        assert_eq!(whole(chats, 10).0, [10, 50, 60, 99]);
    });
}

/// А сторінка всього чату суцільна й для кожної теми, крім її найстаршого в ній.
#[test]
fn a_page_of_the_chat_joins_topics_inside_it() {
    with("chat-page", |chats| {
        forum(chats);
        let messages = [(10, 90), (0, 91), (10, 92), (0, 93), (0, 98), (10, 99)];
        let messages = messages.map(|(topic, id)| said(topic, id)).into();
        let change = Change::Page {
            room: FORUM.into(),
            lo: 90,
            next: 100,
            messages,
        };
        apply(chats, &[change]);
        assert_eq!(whole(chats, 10), (vec![90, 92, 99], false, true));
        assert_eq!(whole(chats, 1), (vec![91, 93, 98], false, true));
        let all = chats.older(FORUM.into(), None, 50, false).unwrap();
        assert_eq!(ids(&all), [90, 91, 92, 93, 98, 99, 100]);
        // Видалене на краю дірки дірою й лишається.
        let gone = Change::Deleted {
            channel: Some(FORUM),
            ids: vec![92, 98],
        };
        let touched = apply(chats, &[gone]);
        assert_eq!(whole(chats, 10).0, [90, 99]);
        assert_eq!(chats.topic(room(1)).unwrap().unwrap().top, 93);
        assert!(touched.unsure_topics.is_empty());
    });
}

#[test]
fn an_unknown_topic_is_asked_about_and_a_dead_one_is_gone() {
    with("unknown", |chats| {
        forum(chats);
        // Нова тема починається із самої себе, і старіших у ній немає.
        let touched = apply(chats, &[Change::New(said(101, 101))]);
        assert_eq!(touched.unsure_topics, BTreeSet::from([room(101)]));
        apply(chats, &[Change::Topic(topic(101, 101, 0, 1))]);
        apply(chats, &[Change::New(said(101, 105))]);
        assert_eq!(whole(chats, 101), (vec![101, 105], true, false));
        assert_eq!(left(chats, 101), 2);
        assert_eq!(unread(chats, FORUM), 2);
        let gone = Change::Deleted {
            channel: Some(FORUM),
            ids: vec![105, 101],
        };
        apply(chats, &[gone]);
        assert!(chats.topic(room(101)).unwrap().is_none());
        assert_eq!(unread(chats, FORUM), 0);
        // Група знову закінчується тим, що було до теми.
        assert_eq!(chats.header(FORUM).unwrap().unwrap().top, 100);
        // Теми ми не знаємо: порожньо в ній чи ні, скаже лише сервер.
        assert_eq!(whole(chats, 77), (vec![], false, true));
        // «General» починається не з першого повідомлення групи, тож і не зникає з ним.
        let first = Change::Page {
            room: room(1),
            lo: 0,
            next: 98,
            messages: vec![said(1, 1)],
        };
        let gone = Change::Deleted {
            channel: Some(FORUM),
            ids: vec![1],
        };
        apply(chats, &[first, gone]);
        assert_eq!(whole(chats, 1), (vec![98], true, false));
        assert!(chats.topic(room(1)).unwrap().is_some());
        // Без завантаженого списку тем про кожну нову не питаємо.
        apply(chats, &[Change::Forget(Some(FORUM))]);
        assert!(!chats.has_topics(FORUM).unwrap());
        let touched = apply(chats, &[Change::New(said(300, 300))]);
        assert!(touched.unsure_topics.is_empty());
    });
}

#[test]
fn a_group_that_became_a_forum_starts_over() {
    with("became", |chats| {
        fresh(chats, FORUM, 100, 100, 0);
        apply(chats, &[new(FORUM, 101)]);
        let touched = apply(chats, &[who(FORUM, peer_flags::FORUM)]);
        assert!(touched.forgotten.contains(&Some(FORUM)) && touched.unsure.contains(&FORUM));
        assert!(chats.message(FORUM, 101).unwrap().is_none());
        // Сказане без теми — у «General».
        apply(chats, &[Change::New(message(FORUM, 102))]);
        assert_eq!(chats.message(FORUM, 102).unwrap().unwrap().topic, GENERAL);
    });
}

/// Чернетка на старому місці йшла б серверу вічно: відповідь називає вже нове.
#[test]
fn an_unsent_draft_moves_when_the_group_changes_its_kind() {
    with("draft-moves", |chats| {
        fresh(chats, FORUM, 100, 100, 0);
        chats
            .set_draft(&draft(FORUM.into(), "лист", 5000))
            .unwrap()
            .unwrap();
        let waits = |chats: &Chats<'_>| {
            let drafts = chats.snapshot().unwrap().drafts;
            drafts.iter().map(|d| d.room.topic).collect::<Vec<_>>()
        };
        apply(chats, &[who(FORUM, peer_flags::FORUM)]);
        assert_eq!(
            (waits(chats), typed(chats, room(1))),
            (vec![1], "лист".into())
        );
        // Назад: чернетки решти тем лишитись нема де.
        chats.set_draft(&draft(room(9), "інша", 6000)).unwrap();
        apply(chats, &[who(FORUM, peer_flags::GROUP)]);
        assert_eq!(
            (waits(chats), typed(chats, room(0))),
            (vec![0], "лист".into())
        );
        let (room, date) = (FORUM.into(), 5000);
        apply(chats, &[Change::DraftTold { room, date }]);
        assert!(waits(chats).is_empty());
    });
}

#[test]
fn reading_elsewhere_is_counted_or_asked_about() {
    with("elsewhere", |chats| {
        forum(chats);
        apply(
            chats,
            &[Change::New(said(10, 101)), Change::New(said(10, 102))],
        );
        let read = |topic, upto| Change::TopicRead {
            room: room(topic),
            upto,
        };
        let touched = apply(chats, &[read(10, 101)]);
        assert_eq!(left(chats, 10), 1);
        assert!(touched.unsure_topics.contains(&room(10)));
        // Про групу загалом сервер каже своє число: межі тем воно не рушить.
        let all = Change::ReadIn {
            chat: FORUM,
            upto: 102,
            unread: 0,
        };
        let touched = apply(chats, &[all]);
        assert_eq!(left(chats, 10), 1);
        assert!(touched.unsure.contains(&FORUM));
        // Список тем не завантажено — лічильник назве сам сервер.
        apply(chats, &[Change::Forget(Some(FORUM))]);
        assert!(apply(chats, &[read(10, 102)]).unsure.contains(&FORUM));
    });
}

fn draft(room: Room, text: &str, date: i32) -> Draft {
    Draft {
        quote: None,
        room,
        text: text.into(),
        marks: vec![7],
        reply: 5,
        date,
    }
}

fn typed(chats: &Chats<'_>, room: Room) -> String {
    let draft = chats.draft(room).unwrap();
    draft.map(|draft| draft.text).unwrap_or_default()
}

#[test]
fn a_draft_waits_for_the_server_and_outlives_its_old_word() {
    with("drafts", |chats| {
        fresh(chats, PERSON, 100, 100, 0);
        let here = Room::from(PERSON);
        // Тема поза групою з темами — вигадка: чернетка все одно одна.
        let place = Room {
            chat: PERSON,
            topic: 9,
        };
        let (touched, kept) = chats
            .set_draft(&draft(place, "перша", 5000))
            .unwrap()
            .unwrap();
        assert!(kept.room == here && touched.list && touched.drafts.is_empty());
        assert!(
            chats
                .set_draft(&draft(here, "перша", 6000))
                .unwrap()
                .is_none()
        );
        // Та сама секунда: інакше відповідь на першу прийняли б за відповідь на другу.
        let second = chats.set_draft(&draft(here, "друга", 5000)).unwrap();
        assert_eq!(second.unwrap().1.date, 5001);
        let told = |date| Change::DraftTold { room: here, date };
        apply(chats, &[told(5000)]);
        assert_eq!(chats.snapshot().unwrap().drafts.len(), 1);
        // Сервер ще пам'ятає старе.
        let touched = apply(chats, &[Change::Draft(draft(here, "стара", 4000))]);
        assert!(touched.drafts.is_empty());
        assert_eq!(typed(chats, here), "друга");
        apply(chats, &[told(5001)]);
        assert!(chats.snapshot().unwrap().drafts.is_empty());
        let (_, rows) = chats.list(Shelf::All, 0, 5, 0).unwrap();
        assert_eq!(
            rows[0].draft.as_ref().map(|draft| draft.text.as_str()),
            Some("друга")
        );
        // Набране на іншому пристрої заступає наше, про яке він уже знав.
        let touched = apply(chats, &[Change::Draft(draft(here, "інша", 7000))]);
        assert_eq!(touched.drafts, BTreeSet::from([here]));
        assert_eq!(typed(chats, here), "інша");
        // Стерта чекає, доки про це дізнається сервер, але на екрані її вже немає.
        chats.set_draft(&draft(here, "", 8000)).unwrap().unwrap();
        assert_eq!(typed(chats, here), "");
        assert_eq!(chats.snapshot().unwrap().drafts.len(), 1);
        apply(chats, &[told(8000)]);
        assert!(chats.snapshot().unwrap().drafts.is_empty());
    });
}

#[test]
fn a_draft_leaves_with_the_message_and_with_the_chat() {
    let out = |chat, random| Outgoing {
        edit: 0,
        excerpt: String::new(),
        quote: None,
        num: 0,
        random,
        chat,
        topic: 0,
        text: "надіслано".into(),
        marks: vec![1, 2],
        reply: 0,
        load: None,
        album: None,
        forward: None,
        quiet: false,
        later: 0,
    };
    with("draft-sent", |chats| {
        forum(chats);
        chats
            .set_draft(&draft(room(0), "у загальну", 5000))
            .unwrap();
        chats.set_draft(&draft(room(10), "у тему", 5000)).unwrap();
        let Waiting { all: sent, .. } = chats.enqueue(vec![out(FORUM, 1)], 6000).unwrap().unwrap();
        // Без теми — в «General», і чернетка пішла саме звідти.
        assert_eq!((sent[0].topic, sent[0].num), (1, 1));
        assert_eq!(typed(chats, room(1)), "");
        assert_eq!(typed(chats, room(10)), "у тему");
        assert_eq!(chats.outbox(room(1)).unwrap().len(), 1);
        assert!(chats.outbox(room(10)).unwrap().is_empty());
        // Файл без підпису йде повз поле вводу, а підпис набрано саме в ньому.
        let file = |random, text: &str, media: Option<i64>| Outgoing {
            topic: 10,
            text: text.into(),
            load: Some(Load {
                content: 1,
                name: String::new(),
                media: media.map(MediaId::from_raw),
                size: 0,
                sides: (1, 1),
                seconds: 0,
                length: 0,
                wave: Vec::new(),
                cover: Vec::new(),
                doc: None,
                spoiler: false,
            }),
            ..out(FORUM, random)
        };
        // Підпису одноразового тут уже не видно (`media` немає), та чернеткою він не лишається.
        let sent = [
            (7, "", Some(1), "у тему"),
            (8, "підпис", Some(1), ""),
            (9, "", None, ""),
        ];
        for (random, text, media, left) in sent {
            if left.is_empty() {
                chats.set_draft(&draft(room(10), "у тему", 5500)).unwrap();
            }
            let queued = chats.enqueue(vec![file(random, text, media)], 6000);
            let empty = queued.unwrap().unwrap().draft;
            assert_eq!(typed(chats, room(10)), left);
            // Файл іде довго: про порожню чернетку сервер дізнається окремо, навіть після входу.
            let told: Vec<_> = chats.snapshot().unwrap().drafts;
            assert_eq!(empty.is_some(), left.is_empty());
            assert!(empty.is_none_or(|empty| empty.text.is_empty() && told.contains(&empty)));
        }
        chats.set_draft(&draft(room(10), "знову", 7000)).unwrap();
        apply(chats, &[Change::Sent { random: 1, id: 101 }]);
        let shown = chats.message(FORUM, 101).unwrap().unwrap();
        assert_eq!((shown.topic, shown.marks), (1, vec![1, 2]));
        assert_eq!(whole(chats, 1).0, [98, 101]);
        apply(chats, &[Change::Left(FORUM)]);
        assert_eq!(typed(chats, room(10)), "");
    });
}

#[test]
fn forwards_wait_in_the_queue_together() {
    let out = |random, content| Outgoing {
        edit: 0,
        excerpt: String::new(),
        quote: None,
        num: 0,
        random,
        chat: PERSON,
        topic: 0,
        text: "підпис".into(),
        marks: Vec::new(),
        reply: 0,
        load: None,
        album: None,
        forward: Some(Forward {
            chat: CHANNEL,
            id: 7,
            content,
            bare: 0,
        }),
        quiet: false,
        later: 0,
    };
    with("forwards", |chats| {
        fresh(chats, PERSON, 100, 100, 0);
        // Усе чи нічого: половина альбому гірша за відмову.
        let many: Vec<_> = (0..=i64::from(OUTBOX_MAX)).map(|n| out(n, 1)).collect();
        assert!(chats.enqueue(many, 1).unwrap().is_none());
        assert!(chats.outbox(PERSON.into()).unwrap().is_empty());
        chats
            .enqueue(vec![out(1, 1), out(2, 0)], 5000)
            .unwrap()
            .unwrap();
        // Фото тут без самого файла, але це не одноразове, що загубилось разом із пам'яттю.
        chats.fail_lost().unwrap();
        let waiting = chats.outbox(PERSON.into()).unwrap();
        assert!(waiting.iter().all(|m| !m.failed && m.file.is_none()));
        assert_eq!(waiting[0].flags, message_flags::FORWARDED);
        let queued = chats.snapshot().unwrap().outbox;
        assert!(queued.iter().all(|out| out.load.is_none()));
        assert_eq!(queued[0].forward, out(1, 1).forward);
        apply(chats, &[Change::Sent { random: 1, id: 101 }]);
        let shown = chats.message(PERSON, 101).unwrap().unwrap();
        assert_eq!(shown.flags, message_flags::FORWARDED);
        assert_eq!((shown.content, shown.text.as_str()), (1, "підпис"));
    });
}

#[test]
fn the_origin_of_a_forward_has_a_name() {
    with("origin", |chats| {
        fresh(chats, PERSON, 100, 100, 0);
        apply(chats, &[who(77, 0)]);
        for (id, peer, name, shown) in [
            (101, 77, "", "peer 77"),
            (102, 0, "Сховане ім'я", "Сховане ім'я"),
            (103, 78, "", ""),
        ] {
            let mut m = message(PERSON, id);
            m.origin = Some(Origin {
                peer,
                name: name.into(),
            });
            apply(chats, &[Change::New(m)]);
            let row = chats.message(PERSON, id.into()).unwrap().unwrap();
            let origin = row.origin.unwrap();
            assert_eq!((origin.peer, origin.name.as_str()), (peer, shown));
        }
        let plain = chats.message(PERSON, 100).unwrap().unwrap();
        assert!(plain.origin.is_none());
    });
}

fn pinned(chats: &Chats<'_>, room: Room) -> Vec<i64> {
    let (total, rows) = chats.pinned(room, 50).unwrap();
    assert_eq!(total as usize, rows.len());
    rows.iter().map(|m| m.id).collect()
}

#[test]
fn pinned_messages_follow_the_server() {
    let pin = |chat, ids: &[i32], on| Change::PinnedMessages {
        chat,
        ids: ids.to_vec(),
        on,
    };
    with("pins", |chats| {
        fresh(chats, PERSON, 100, 100, 0);
        apply(chats, &[new(PERSON, 101)]);
        let touched = apply(chats, &[pin(PERSON, &[101], true)]);
        assert!(touched.pins.contains(&PERSON) && touched.unsure_pins.is_empty());
        assert!(touched.messages.contains_key(&(PERSON, 101)));
        assert_eq!(pinned(chats, PERSON.into()), [101]);
        // Закріплено те, чого тут немає: котре — скаже лише сервер.
        let touched = apply(chats, &[pin(PERSON, &[7], true)]);
        assert!(touched.unsure_pins.contains(&PERSON));
        let mut old = message(PERSON, 7);
        old.flags = message_flags::PINNED;
        let all = Change::AllPinned {
            chat: PERSON,
            messages: vec![old.clone()],
        };
        assert!(!chats.has_pins(PERSON).unwrap());
        let touched = apply(chats, &[all]);
        assert!(touched.unsure_pins.is_empty() && chats.has_pins(PERSON).unwrap());
        assert_eq!(pinned(chats, PERSON.into()), [7]);
        // Воно стоїть за пропуском, і той лишається пропуском.
        let end = chats.older(PERSON.into(), None, 50, false).unwrap();
        assert_eq!((ids(&end), end.hole), (vec![100, 101], true));
        // Правка, у якій позначки вже немає.
        old.flags = 0;
        let touched = apply(chats, &[Change::Edited(old)]);
        assert!(touched.pins.contains(&PERSON));
        assert!(pinned(chats, PERSON.into()).is_empty());
    });
}

fn folder(id: i32, flags: u32, chats: &[(i64, i32)]) -> Folder {
    Folder {
        color: None,
        id,
        title: format!("folder {id}"),
        emoticon: String::new(),
        flags,
        tl: vec![3],
        chats: chats.to_vec(),
    }
}

fn inside(chats: &Chats<'_>, shelf: Shelf) -> Vec<i64> {
    let (total, rows) = chats.list(shelf, 0, 50, 1000).unwrap();
    assert_eq!(total as usize, rows.len());
    rows.iter().map(|row| row.header.chat).collect()
}

/// Чати 1–5 — по одному кожного виду, від найстарішого.
fn five(chats: &mut Chats<'_>) {
    for (id, class) in (1..).zip(CLASSES) {
        let top = i32::try_from(id).unwrap();
        let changes = [
            who(id, class),
            Change::Top(message(id, top)),
            dialog(id, top, top, 0),
        ];
        apply(chats, &changes);
    }
}

#[test]
fn a_folder_takes_chats_by_kind_and_by_name() {
    use folder_flags as f;
    with("folders", |chats| {
        five(chats);
        let kinds = [f::CONTACTS, f::STRANGERS, f::GROUPS, f::BROADCASTS, f::BOTS];
        for (id, kind) in (1..).zip(kinds) {
            apply(chats, &[Change::Folder(folder(9, kind, &[]))]);
            assert_eq!(inside(chats, Shelf::Folder(9)), [id]);
        }
        // Вилучене — геть, додане — попри вид, закріплене — зверху й за своїм порядком.
        let all = kinds.into_iter().fold(0, |all, kind| all | kind);
        let named = [(5, -1), (1, 2), (2, 1)];
        apply(chats, &[Change::Folder(folder(9, all, &named))]);
        assert_eq!(inside(chats, Shelf::Folder(9)), [1, 2, 4, 3]);
        let (_, rows) = chats.list(Shelf::Folder(9), 0, 50, 0).unwrap();
        let pinned: Vec<_> = rows.iter().map(|row| row.header.pinned).collect();
        assert_eq!(pinned, [true, true, false, false]);
        assert_eq!(chats.list(Shelf::Folder(9), 1, 2, 0).unwrap().0, 4);
        assert!(inside(chats, Shelf::Folder(404)).is_empty());
        // Чого не брати за станом, те однаково береться, якщо додано прямо.
        let muted = |chat: i64, until| Change::Hush {
            whom: Hush::Chat(chat),
            until,
        };
        let archived = Change::Archived { chat: 3, on: true };
        apply(
            chats,
            &[muted(1, Some(2000)), muted(2, Some(500)), archived],
        );
        let sparing = all | f::NO_MUTED | f::NO_ARCHIVED;
        apply(chats, &[Change::Folder(folder(9, sparing, &[]))]);
        assert_eq!(inside(chats, Shelf::Folder(9)), [5, 4, 2]);
        apply(chats, &[Change::Folder(folder(9, sparing, &[(1, 0)]))]);
        assert_eq!(inside(chats, Shelf::Folder(9)), [5, 4, 2, 1]);
        // Увесь вид мовчить, крім того, що ввімкнено окремо.
        let scope = Change::Hush {
            whom: Hush::People,
            until: Some(i32::MAX),
        };
        apply(chats, &[scope, muted(2, Some(0))]);
        apply(chats, &[Change::Folder(folder(9, sparing, &[]))]);
        assert_eq!(inside(chats, Shelf::Folder(9)), [4, 2]);
        let unread_only = f::CONTACTS | f::STRANGERS | f::NO_READ;
        apply(chats, &[Change::Folder(folder(9, unread_only, &[]))]);
        assert!(inside(chats, Shelf::Folder(9)).is_empty());
        apply(chats, &[Change::Marked { chat: 1, on: true }]);
        assert_eq!(inside(chats, Shelf::Folder(9)), [1]);
        assert_eq!(chats.folders(1000).unwrap()[0].unread, 1);
        assert_eq!(inside(chats, Shelf::Archive), [3]);
        assert_eq!(inside(chats, Shelf::Main), [5, 4, 2, 1]);
        assert_eq!(inside(chats, Shelf::All), [5, 4, 2, 1, 3]);
    });
}

#[test]
fn folders_of_this_device_outlive_the_server_list() {
    let names = |chats: &Chats<'_>| -> Vec<i32> {
        let rows = chats.folders(0).unwrap();
        rows.iter().map(|row| row.folder.id).collect()
    };
    with("own-folders", |chats| {
        five(chats);
        let all = |ids: &[i32]| {
            let folders = ids.iter().map(|id| folder(*id, 0, &[(1, 0)]));
            Change::Folders(folders.collect())
        };
        apply(chats, &[all(&[0, 2, 3])]);
        let (_, own) = chats.save_folder(&folder(0, 0, &[(2, 0), (3, 5)])).unwrap();
        let (_, second) = chats.save_folder(&folder(0, 0, &[])).unwrap();
        assert_eq!((own, second), (-1, -2));
        assert_eq!(names(chats), [0, 2, 3, -1, -2]);
        apply(chats, &[Change::FolderOrder(vec![-1, 0, 2, 3])]);
        assert_eq!(names(chats), [-1, 0, 2, 3, -2]);
        // Сервер своїх не знає: ні видаляє, ні рушить.
        apply(chats, &[all(&[3, 0, 4])]);
        assert_eq!(names(chats), [-1, 3, 0, -2, 4]);
        assert_eq!(inside(chats, Shelf::Folder(own)), [3, 2]);
        let (kept, _) = chats.folder(own).unwrap().unwrap();
        assert_eq!(kept.chats, [(3, 5), (2, 0)]);
        apply(chats, &[Change::FolderGone(own)]);
        assert_eq!(names(chats), [3, 0, -2, 4]);
        assert!(chats.folder(own).unwrap().is_none());
    });
}

#[test]
fn a_new_name_reaches_the_list() {
    with("renamed", |chats| {
        fresh(chats, PERSON, 100, 100, 0);
        let renamed = Change::Renamed {
            id: PERSON,
            title: "Нове ім'я".into(),
        };
        let touched = apply(chats, std::slice::from_ref(&renamed));
        assert!(touched.list && touched.headers.contains(&PERSON));
        let header = chats.header(PERSON).unwrap().unwrap();
        assert_eq!(header.title, "Нове ім'я");
        assert!(!apply(chats, &[renamed]).list);
    });
}

/// База, яку записала попередня версія: чати лишаються, а решту доведеться перепитати.
#[test]
fn an_older_base_asks_again() {
    use crate::migrate::{MIGRATIONS, migrate};
    crate::check_build().unwrap();
    let mut conn = Connection::open_in_memory().unwrap();
    migrate(&mut conn, &MIGRATIONS[..5]).unwrap();
    conn.execute_batch(
        "INSERT INTO tg_sync VALUES (1, 5, 5, 5, 5, 1);
         INSERT INTO tg_peer VALUES (1, 42, 9, 0, 'Оля', 1, 237, x'01');
         INSERT INTO tg_dialog VALUES (1, 42, 11, 11, 11, 11, 11, 0, 0, 0, 0, 1000);
         INSERT INTO tg_message (space, chat, id, date, sender, out, content, text, detail, quote,
             edited, flags, joined, layer, tl)
         VALUES (1, 42, 11, 1000, 42, 0, 0, 'привіт', '', '', 0, 0, 1, 237, x'01');",
    )
    .unwrap();
    migrate(&mut conn, MIGRATIONS).unwrap();
    let chats = Chats {
        conn: &mut conn,
        space: 1,
        ring: None,
    };
    let snapshot = chats.snapshot().unwrap();
    assert!(!snapshot.listed && snapshot.state.is_some());
    let end = chats.older(PERSON.into(), None, 50, false).unwrap();
    assert_eq!((ids(&end), end.hole), (vec![11], true));
}

/// Чат із пошуку: видно його, лише коли в ньому щось є, а наступний такий його заступає.
#[test]
fn a_chat_that_was_only_looked_at_is_not_in_the_list() {
    with("guests", |chats| {
        let listed = |chats: &Chats<'_>| inside(chats, Shelf::All);
        let stranger = |id| match who(id, peer_flags::STRANGER) {
            Change::Peer(peer) => peer,
            _ => unreachable!(),
        };
        // Права звертатись немає: такого чату не відкрити.
        let mut unknown = stranger(5);
        unknown.hash = None;
        assert!(chats.meet(1, 5, None, 0).unwrap().is_none());
        assert!(chats.meet(1, 5, Some(&unknown), 0).unwrap().is_none());

        let touched = chats.meet(1, 5, Some(&stranger(5)), 0).unwrap().unwrap();
        assert!(touched.unsure.contains(&5) && listed(chats).is_empty());
        // Порожнє тут — «ще не питали», а не «ні слова».
        let hole = |chats: &Chats<'_>| chats.older(5.into(), None, 9, false).unwrap().hole;
        assert!(hole(chats));
        let asks = chats.apply(1, &[dialog(5, 0, 0, 0)]).unwrap();
        assert!(asks.unsure.is_empty() && chats.header(5).unwrap().is_some());
        assert!(!hole(chats));
        // Позначений непрочитаним, він однаково не в списку — і не в лічильнику акаунта.
        let Change::Dialog(looked) = dialog(5, 0, 0, 0) else {
            return;
        };
        let marked = Dialog {
            marked: true,
            ..looked
        };
        chats.apply(1, &[Change::Dialog(marked)]).unwrap();
        assert_eq!(chats.count_unread().unwrap(), 0);

        chats.meet(1, 6, Some(&stranger(6)), 0).unwrap();
        assert!(chats.header(5).unwrap().is_none());
        // Відомого базі називати вдруге не треба.
        chats.meet(1, 5, None, 6).unwrap().unwrap();
        assert!(
            chats.header(6).unwrap().is_some(),
            "the post lost its channel"
        );
        chats.meet(1, 5, None, 0).unwrap().unwrap();
        assert!(chats.header(6).unwrap().is_none());
        chats.apply(1, &[dialog(5, 0, 0, 0), new(5, 9)]).unwrap();
        assert_eq!(listed(chats), [5]);
        // Перше слово: старіших за нього немає, і питати про них нічого.
        let all = chats.older(5.into(), None, 9, false).unwrap();
        assert!(all.done && !all.hole && all.messages.len() == 1);

        // Написали першими — і він лишається, хоч далі відкрили іншого.
        chats.meet(1, 6, None, 0).unwrap().unwrap();
        assert_eq!(listed(chats), [5]);
        // Список чатів перечитали: про щойно відкритий сервер у ньому не каже.
        chats.apply(1, &[Change::Listed(Some(vec![5]))]).unwrap();
        assert!(chats.header(6).unwrap().is_some());

        // Канал, де нас немає: історію видно, а в списку й лічильниках його немає.
        let channel = -1_000_000_000_060;
        let mut open = stranger(channel);
        open.flags = peer_flags::HIDDEN | peer_flags::BROADCAST;
        chats.meet(1, channel, Some(&open), 0).unwrap();
        let there = [
            Change::Top(message(channel, 30)),
            dialog(channel, 30, 0, 30),
        ];
        chats.apply(1, &there).unwrap();
        assert_eq!(chats.header(channel).unwrap().unwrap().top, 30);
        assert!(!listed(chats).contains(&channel));
        // Приєднались — і далі він як усі, навіть коли відкрили інший.
        open.flags = peer_flags::BROADCAST;
        let joined = [Change::Peer(open), dialog(channel, 30, 0, 30)];
        chats.apply(1, &joined).unwrap();
        chats.meet(1, 6, None, 0).unwrap();
        assert!(listed(chats).contains(&channel));
    });
}

#[test]
fn chats_and_contacts_are_found_by_name() {
    with("named", |chats| {
        five(chats);
        chats
            .apply(1, &[who(700, peer_flags::CONTACT), who(701, 0)])
            .unwrap();
        let named = |chats: &Chats<'_>, limit| -> Vec<i64> {
            let found = chats
                .named(|title| title.starts_with("peer"), limit)
                .unwrap();
            found.into_iter().map(|chat| chat.chat).collect()
        };
        let all = named(chats, 100);
        // Контакт — після тих, з ким говорили, а просто знайомого базі немає.
        assert_eq!(all.last(), Some(&700));
        assert!(!all.contains(&701));
        assert_eq!(named(chats, 2), all[..2]);
    });
}

const fn stands(room: Room, id: i32) -> Place {
    Place {
        room,
        id,
        shift: -3,
    }
}

fn stand_at(chats: &mut Chats<'_>, all: &[Place], open: Option<Room>) {
    let all = all.to_vec();
    let places = Places { all, open };
    super::super::places::put(chats.conn, &[(SPACE, places)]).unwrap();
}

/// Місця повертаються такими, якими їх записали, а нові заступають старі цілком.
#[test]
fn places_are_kept_whole() {
    with("places", |chats| {
        forum(chats);
        fresh(chats, PERSON, 100, 100, 0);
        assert!(chats.places().unwrap() == Places::default());
        let all = [stands(room(10), 99), stands(PERSON.into(), 40)];
        for open in [Some(PERSON.into()), Some(room(20)), None] {
            stand_at(chats, &all, open);
            let places = chats.places().unwrap();
            assert!(places.all == all && places.open == open);
        }
        stand_at(chats, &all[1..], None);
        assert!(chats.places().unwrap().all == all[1..]);
        // Більше, ніж пам'ятаємо: лишаються найсвіжіші.
        let many: Vec<i64> = (1000..).take(PLACES_MAX + 5).collect();
        let peers: Vec<_> = many
            .iter()
            .flat_map(|chat| {
                [
                    peer(*chat),
                    Change::Top(message(*chat, 9)),
                    dialog(*chat, 9, 9, 0),
                ]
            })
            .collect();
        apply(chats, &peers);
        let all: Vec<_> = many.iter().map(|c| stands((*c).into(), 5)).collect();
        stand_at(chats, &all, None);
        assert!(chats.places().unwrap().all == all[..PLACES_MAX]);
    });
}

/// Рядок із номером чату чи теми зникає разом із ними: з чатом, з якого вийшли, з темою, з групою,
/// що перестала мати теми, і зі списком, у якому чату вже немає.
#[test]
fn a_place_vanishes_with_its_chat_and_topic() {
    with("places-gone", |chats| {
        forum(chats);
        fresh(chats, PERSON, 100, 100, 0);
        fresh(chats, GROUP, 100, 100, 0);
        let all = [
            stands(room(10), 99),
            stands(room(20), 100),
            stands(PERSON.into(), 40),
            stands(GROUP.into(), 41),
        ];
        stand_at(chats, &all, Some(room(20)));
        let rooms = |chats: &Chats<'_>| {
            let places = chats.places().unwrap();
            let rooms: Vec<Room> = places.all.iter().map(|place| place.room).collect();
            (rooms, places.open)
        };
        apply(chats, &[Change::TopicGone(room(20))]);
        assert_eq!(
            rooms(chats),
            (vec![room(10), PERSON.into(), GROUP.into()], None)
        );
        apply(chats, &[Change::Left(GROUP)]);
        assert_eq!(rooms(chats).0, [room(10), PERSON.into()]);
        apply(chats, &[who(FORUM, peer_flags::GROUP)]);
        assert_eq!(rooms(chats).0, [PERSON.into()]);
        apply(chats, &[Change::Listed(Some(vec![FORUM]))]);
        assert!(rooms(chats).0.is_empty());

        // Пам'ять ядра про зниклий чат знає довше за базу: записати його вдруге вона не мусить.
        stand_at(chats, &all, Some(GROUP.into()));
        assert_eq!(rooms(chats), (Vec::new(), None));
    });
}

/// Після довгої перерви сервер каже забути історію групи, і список тем читається наново: місця в них
/// це переживають, крім тих, чиєї теми вже немає.
#[test]
fn a_place_outlives_the_topics_read_anew() {
    with("places-anew", |chats| {
        forum(chats);
        let all = [stands(room(10), 99), stands(room(20), 100)];
        stand_at(chats, &all, Some(room(20)));
        apply(chats, &[Change::Forget(Some(FORUM))]);
        assert!(chats.places().unwrap().all == all);
        // Заблокували раніше, ніж теми прочитано.
        stand_at(chats, &all, Some(room(10)));
        assert!(chats.places().unwrap().all == all);
        let (chat, all_topics) = (FORUM, vec![10]);
        let read = Change::Topics {
            chat,
            all: all_topics,
        };
        apply(chats, &[Change::Topic(topic(10, 99, 99, 0)), read]);
        let places = chats.places().unwrap();
        assert!(places.all == all[..1] && places.open == Some(room(10)));
    });
}

/// Про секретний чат на диску не лишається й цього (інваріант 16).
#[test]
fn a_secret_chat_leaves_no_place() {
    with("places-secret", |chats| {
        let secret = secret_number(7);
        fresh(chats, secret, 10, 10, 0);
        fresh(chats, PERSON, 100, 100, 0);
        let all = [stands(secret.into(), 5), stands(PERSON.into(), 40)];
        stand_at(chats, &all, Some(secret.into()));
        let places = chats.places().unwrap();
        assert!(places.all == all[1..] && places.open.is_none());
        let count = "SELECT count(*) FROM tg_place";
        let rows: i64 = chats.conn.query_row(count, [], |r| r.get(0)).unwrap();
        assert_eq!(rows, 1);
    });
}

/// Те, що читається пачкою, — те саме, що й по одному, і за номерами, яких уже немає, — нічого.
#[test]
fn several_messages_read_like_one_by_one() {
    with("messages", |chats| {
        fresh(chats, PERSON, 100, 100, 0);
        let reply = Message {
            reply: Some(97),
            ..message(PERSON, 99)
        };
        let reacted = Message {
            extra: Extra {
                rank: "admin".into(),
                reactions: vec![Reaction {
                    mark: Mark::Emoji("👍".into()),
                    count: 2,
                    mine: None,
                }],
                ..Extra::default()
            },
            ..message(PERSON, 98)
        };
        let messages = vec![message(PERSON, 97), reacted, reply];
        apply(
            chats,
            &[Change::Page {
                room: PERSON.into(),
                lo: 0,
                next: 100,
                messages,
            }],
        );
        let all = chats.messages(PERSON, &[100, 98, 99, 55]).unwrap();
        assert_eq!(all.iter().map(|m| m.id).collect::<Vec<_>>(), [98, 99, 100]);
        for one in &all {
            assert!(chats.message(PERSON, one.id).unwrap().as_ref() == Some(one));
        }
        assert!(all[0].extra.rank == "admin" && all[0].extra.reactions.len() == 1);
        let quoted = all[1].reply.as_ref().unwrap();
        assert!(quoted.text == "text 97" && quoted.content == Some(0));
        assert!(chats.messages(PERSON, &[]).unwrap().is_empty());
    });
}
