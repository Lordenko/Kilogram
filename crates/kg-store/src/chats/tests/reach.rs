//! Кнопки, картки, коментарі й «Збережене».

use super::*;

const POST: i64 = CHANNEL;
/// Група, де коментарі до дописів каналу.
const TALK: i64 = -1_000_000_000_077;

const fn thread(topic: i32) -> Room {
    Room { chat: TALK, topic }
}

fn with_reach(m: Message, reach: Reach) -> Message {
    Message {
        extra: Extra {
            reach,
            ..Extra::default()
        },
        ..m
    }
}

fn reach(chats: &Chats<'_>, chat: i64, id: i64) -> Reach {
    chats.message(chat, id).unwrap().unwrap().extra.reach
}

fn rows(chats: &Chats<'_>, table: &str) -> u32 {
    let sql = format!("SELECT count(*) FROM {table}");
    chats.conn.query_row(&sql, [], |r| r.get(0)).unwrap()
}

/// Сказане під дописом 10 — і відповідь на інше таке.
fn comment(id: i32) -> Message {
    let strand = Reach {
        thread: 10,
        ..Reach::default()
    };
    Message {
        reply: Some(10),
        ..with_reach(message(TALK, id), strand)
    }
}

#[test]
fn buttons_live_and_die_with_their_message() {
    with("reach", |chats| {
        fresh(chats, PERSON, 10, 10, 0);
        // Кого названо, того й підписуємо; незнайомий лишається номером.
        let named = Who {
            id: PERSON,
            title: format!("peer {PERSON}"),
            flags: peer_flags::WRITE,
            bot: (0, Vec::new()),
        };
        let buttons = Reach {
            body: vec![1, 2, 3],
            who: vec![named, 77.into()],
            ..Reach::default()
        };
        apply(
            chats,
            &[Change::New(with_reach(
                message(PERSON, 11),
                buttons.clone(),
            ))],
        );
        assert!(reach(chats, PERSON, 11) == buttons);
        // Бот прибрав кнопки зміною повідомлення.
        apply(chats, &[Change::Edited(message(PERSON, 11))]);
        assert!(reach(chats, PERSON, 11) == Reach::default());
        assert_eq!(rows(chats, "tg_reach"), 0);
        apply(
            chats,
            &[Change::Edited(with_reach(message(PERSON, 11), buttons))],
        );
        let gone = Change::Deleted {
            channel: None,
            ids: vec![11],
        };
        apply(chats, &[gone]);
        assert_eq!(rows(chats, "tg_reach"), 0);
    });
}

#[test]
fn a_card_comes_later_to_everyone_who_waits() {
    with("card", |chats| {
        fresh(chats, PERSON, 10, 10, 0);
        fresh(chats, GROUP, 20, 20, 0);
        let waits = |chat, id| {
            let reach = Reach {
                body: vec![7],
                page: 500,
                ..Reach::default()
            };
            Change::New(with_reach(message(chat, id), reach))
        };
        apply(chats, &[waits(PERSON, 11), waits(GROUP, 21)]);
        let paged = Change::Paged {
            page: 500,
            card: vec![4, 5],
            file: Some(File {
                id: 900,
                place: vec![8],
            }),
        };
        let touched = apply(chats, &[paged]);
        assert_eq!(touched.messages.len(), 2);
        for (chat, id) in [(PERSON, 11), (GROUP, 21)] {
            let there = reach(chats, chat, id);
            assert_eq!(
                (there.card, there.page, there.body),
                (vec![4, 5], 0, vec![7])
            );
            let shown = chats.message(chat, id).unwrap().unwrap();
            assert!(matches!(shown.file, Some(Attached::There { file, .. }) if file.id == 900));
        }
    });
}

#[test]
fn the_last_keyboard_wins_whatever_the_order() {
    with("board", |chats| {
        fresh(chats, PERSON, 10, 10, 0);
        let brings = |id, body: Option<&[u8]>| {
            let reach = Reach {
                board: body.map(<[u8]>::to_vec),
                ..Reach::default()
            };
            with_reach(message(PERSON, id), reach)
        };
        let room = Room::from(PERSON);
        let touched = apply(chats, &[Change::New(brings(12, Some(&[1])))]);
        assert!(touched.boards.contains(&room));
        // Старіше прийшло пізніше — з історією.
        let touched = apply(chats, &[Change::Top(brings(5, Some(&[2])))]);
        assert!(touched.boards.is_empty());
        let board = chats.board(room, false).unwrap().unwrap();
        assert_eq!((board.id, board.used, board.body), (12, false, vec![1]));
        assert!(chats.use_board(PERSON, 12).unwrap());
        assert!(!chats.use_board(PERSON, 12).unwrap());
        // Те саме повідомлення знову: скористались нею все одно.
        apply(chats, &[Change::Edited(brings(12, Some(&[1])))]);
        assert!(chats.board(room, false).unwrap().unwrap().used);
        // Повідомлення без клавіатури її не чіпає, а «сховати» — ховає.
        apply(chats, &[new(PERSON, 13)]);
        assert!(chats.board(room, false).unwrap().is_some());
        apply(chats, &[Change::New(brings(14, Some(&[])))]);
        assert!(chats.board(room, false).unwrap().is_none());
        apply(chats, &[Change::Top(brings(6, Some(&[2])))]);
        assert!(chats.board(room, false).unwrap().is_none());
    });
}

#[test]
fn comments_are_a_conversation_of_their_own() {
    with("thread", |chats| {
        fresh(chats, TALK, 12, 12, 0);
        let page = |room, lo, next, messages| Change::Page {
            room,
            lo,
            next,
            messages,
        };
        // Доки коментарів не відкривали, це звичайна група.
        apply(
            chats,
            &[page(
                TALK.into(),
                9,
                13,
                vec![message(TALK, 10), comment(11), message(TALK, 12)],
            )],
        );
        assert!(chats.topic(thread(10)).unwrap().is_none());
        chats.open_thread(thread(10), "Канал", (11, 10, 1)).unwrap();
        let all = |chats: &Chats<'_>, room| ids(&chats.older(room, None, 50, false).unwrap());
        // Коментарі є, але які — ще не сказано.
        let stretch = chats.older(thread(10), None, 50, false).unwrap();
        assert!(stretch.messages.is_empty() && stretch.hole);
        apply(chats, &[page(thread(10), 0, i32::MAX, vec![comment(11)])]);
        assert_eq!(all(chats, thread(10)), [10, 11]);
        // Нове йде й у групу, і в розмову; решта групи — ні.
        apply(chats, &[Change::New(comment(13)), new(TALK, 14)]);
        assert_eq!(all(chats, thread(10)), [10, 11, 13]);
        assert_eq!(all(chats, TALK.into()), [10, 11, 12, 13, 14]);
        assert_eq!(chats.topic(thread(10)).unwrap().unwrap().unread, 2);
        // Групу прочитали наново: розмова лишається, і тексту в ній доки немає.
        apply(chats, &[Change::Forget(Some(TALK))]);
        assert!(chats.topic(thread(10)).unwrap().is_some());
        apply(chats, &[Change::Left(TALK)]);
        assert!(chats.topic(thread(10)).unwrap().is_none());
    });
}

#[test]
fn a_post_knows_how_many_comments_it_has() {
    with("comments", |chats| {
        fresh(chats, POST, 10, 10, 0);
        let talk = Talk {
            chat: TALK,
            count: 2,
            top: 50,
            seen: 0,
        };
        let post = Reach {
            talk: Some(talk),
            ..Reach::default()
        };
        apply(chats, &[Change::New(with_reach(message(POST, 11), post))]);
        let told = |count, top, seen| Change::Talked {
            chat: POST,
            id: 11,
            count,
            top,
            seen,
        };
        let touched = apply(chats, &[told(Some(3), 52, 0)]);
        assert_eq!(touched.messages.len(), 1);
        // Прочитали на іншому пристрої: скільки їх, там не сказано.
        apply(chats, &[told(None, 0, 51)]);
        let there = reach(chats, POST, 11).talk.unwrap();
        assert_eq!((there.count, there.top, there.seen), (3, 52, 51));
        assert!(apply(chats, &[told(Some(3), 52, 51)]).messages.is_empty());
    });
}

#[test]
fn saved_messages_known_before_their_chat_bring_it() {
    const ME: i64 = 1;
    with("saved-first", |chats| {
        let kept = || {
            let reach = Reach {
                saved: PERSON,
                ..Reach::default()
            };
            with_reach(message(ME, 11), reach)
        };
        let page = Change::Page {
            room: ME.into(),
            lo: 11,
            next: 12,
            messages: vec![kept()],
        };
        let all = Change::Saved {
            chat: ME,
            all: vec![(PERSON, 11, false)],
            whole: true,
        };
        let touched = apply(chats, &[peer(ME), page, all]);
        assert!(touched.list && touched.unsure.contains(&ME));
        // Нове, яке вже лежить тут, рядка чату не створило б.
        assert!(chats.header(ME).unwrap().is_some());
        // Чат уже відомий: питати про нього сервер щоразу нема чого.
        let again = Change::Saved {
            chat: ME,
            all: vec![(PERSON, 11, false)],
            whole: true,
        };
        assert!(
            apply(chats, &[Change::New(kept()), again])
                .unsure
                .is_empty()
        );
        // Порожній перелік чату не вигадує.
        let none = Change::Saved {
            chat: PERSON,
            all: Vec::new(),
            whole: true,
        };
        assert!(apply(chats, &[none]).unsure.is_empty());
    });
}

#[test]
fn saved_messages_fall_apart_by_whom_they_are_from() {
    const ME: i64 = 1;
    with("saved", |chats| {
        fresh(chats, ME, 10, 10, 0);
        let from = |peer, id| {
            let reach = Reach {
                saved: peer,
                ..Reach::default()
            };
            Change::New(with_reach(message(ME, id), reach))
        };
        apply(
            chats,
            &[from(PERSON, 11), from(CHANNEL, 12), from(PERSON, 13)],
        );
        // Доки сервер не назвав усіх, списку немає.
        assert!(!chats.has_topics(ME).unwrap());
        let all = vec![(CHANNEL, 12, true), (PERSON, 13, false), (GROUP, 9, false)];
        let listed = |all, whole| Change::Saved {
            chat: ME,
            all,
            whole,
        };
        apply(chats, &[listed(all, true)]);
        assert!(chats.has_topics(ME).unwrap());
        let (total, rows) = chats.topics(ME, 0, 50, false).unwrap();
        let peers: Vec<i64> = rows.iter().map(|row| row.peer).collect();
        assert_eq!((total, peers), (3, vec![CHANNEL, PERSON, GROUP]));
        let of = |peer| {
            let row = rows.iter().find(|row| row.peer == peer).unwrap();
            row.topic.room
        };
        let own = ids(&chats.older(of(PERSON), None, 50, false).unwrap());
        assert_eq!(own, [11, 13]);
        assert_eq!(chats.saved_from(of(CHANNEL)).unwrap(), CHANNEL);
        // Названо не всіх: решта від цього не зникла.
        apply(chats, &[listed(vec![(PERSON, 13, false)], false)]);
        assert_eq!(chats.topics(ME, 0, 50, false).unwrap().0, 3);
        // Когось прибрали: його розмови вже немає, а решта — на своїх місцях.
        let (person, channel) = (of(PERSON), of(CHANNEL));
        apply(chats, &[listed(vec![(PERSON, 13, false)], true)]);
        let (_, rows) = chats.topics(ME, 0, 50, false).unwrap();
        assert!(rows.iter().map(|row| row.topic.room).eq([person]));
        // Номер забутої розмови ще стоїть на її повідомленні: новій він дістатись не може.
        apply(chats, &[from(PERSON + 1, 14)]);
        let new = chats.message(ME, 14).unwrap().unwrap().topic;
        assert!(new > channel.topic.max(person.topic));
    });
}

#[test]
fn a_bot_is_trusted_once_and_only_here() {
    with("inline", |chats| {
        assert!(!chats.trusts_bot(5).unwrap());
        chats.trust_bot(5).unwrap();
        chats.trust_bot(5).unwrap();
        assert!(chats.trusts_bot(5).unwrap() && !chats.trusts_bot(6).unwrap());
        // Чат із ботом видалено — і згоди вже немає.
        apply(chats, &[Change::Left(5)]);
        assert!(!chats.trusts_bot(5).unwrap());
    });
}

#[test]
fn a_group_may_be_shown_as_one_chat() {
    with("flat", |chats| {
        fresh(chats, TALK, 10, 10, 0);
        let flat = |on| Change::Flat { chat: TALK, on };
        assert!(apply(chats, &[flat(true)]).headers.contains(&TALK));
        let shown = |chats: &Chats<'_>| chats.header(TALK).unwrap().unwrap().flags;
        assert!(shown(chats) & peer_flags::FLAT != 0);
        assert!(!apply(chats, &[flat(true)]).list);
        apply(chats, &[flat(false)]);
        assert!(shown(chats) & peer_flags::FLAT == 0);
    });
}

#[test]
fn hints_of_tags_come_from_the_latest_messages() {
    with("tagged", |chats| {
        fresh(chats, PERSON, 10, 10, 0);
        let said = |id, out, text: &str| {
            Change::New(Message {
                out,
                text: text.into(),
                ..message(PERSON, id)
            })
        };
        let all = [
            said(11, true, "про #роботу"),
            said(12, false, "без них"),
            said(13, false, "#дім"),
        ];
        apply(chats, &all);
        let found = chats.hashtagged(PERSON).unwrap();
        assert_eq!(
            found,
            [(false, "#дім".into()), (true, "про #роботу".into())]
        );
        assert!(chats.hashtagged(GROUP).unwrap().is_empty());
    });
}

#[test]
fn a_list_row_knows_what_happened() {
    with("deed", |chats| {
        fresh(chats, PERSON, 10, 10, 0);
        let happened = Reach {
            body: vec![1, 2],
            who: vec![PERSON.into()],
            ..Reach::default()
        };
        let last = |chats: &Chats<'_>| {
            let (_, rows) = chats.list(Shelf::All, 0, 10, 0).unwrap();
            rows[0].last.clone().unwrap()
        };
        let event = Message {
            flags: message_flags::SERVICE,
            ..with_reach(message(PERSON, 11), happened)
        };
        apply(chats, &[Change::New(event)]);
        let shown = last(chats).extra.reach;
        assert_eq!(shown.body, [1, 2]);
        assert_eq!(shown.who[0].title, format!("peer {PERSON}"));
        // Кнопок звичайного повідомлення рядок не читає: показати їх там нема де.
        let buttons = Reach {
            body: vec![3],
            ..Reach::default()
        };
        apply(
            chats,
            &[Change::New(with_reach(message(PERSON, 12), buttons))],
        );
        assert!(last(chats).extra.reach.body.is_empty());
    });
}

/// Групу читають одним чатом, а серверу кажуть про кожну тему, де справді є що читати.
#[test]
fn reading_a_group_whole_reads_its_topics() {
    with("unread", |chats| {
        super::rooms::forum(chats);
        let unread = |chats: &Chats<'_>, upto| {
            let rooms = chats.unread_topics(super::rooms::FORUM, upto).unwrap();
            rooms.iter().map(|room| room.topic).collect::<Vec<_>>()
        };
        assert!(unread(chats, i32::MAX).is_empty());
        let said = |id, topic| {
            Change::New(Message {
                topic,
                ..message(super::rooms::FORUM, id)
            })
        };
        apply(chats, &[said(101, 10), said(102, 20)]);
        assert_eq!(unread(chats, 101), [10]);
        assert_eq!(unread(chats, 102), [10, 20]);
        assert!(unread(chats, 100).is_empty());
    });
}

#[test]
fn an_answer_in_general_makes_no_new_topic() {
    use super::rooms::FORUM;
    with("general", |chats| {
        super::rooms::forum(chats);
        let strand = Reach {
            thread: 98,
            ..Reach::default()
        };
        let answer = Message {
            reply: Some(98),
            ..with_reach(message(FORUM, 101), strand)
        };
        apply(chats, &[Change::New(answer)]);
        assert_eq!(chats.message(FORUM, 101).unwrap().unwrap().topic, GENERAL);
        assert_eq!(chats.topics(FORUM, 0, 50, false).unwrap().0, 3);
    });
}

#[test]
fn topics_shown_as_one_chat_share_the_last_keyboard_and_the_draft() {
    use super::rooms::FORUM;
    with("whole", |chats| {
        super::rooms::forum(chats);
        let brings = |topic, id, body: &[u8]| {
            let board = Reach {
                board: Some(body.to_vec()),
                ..Reach::default()
            };
            Change::New(Message {
                topic,
                ..with_reach(message(FORUM, id), board)
            })
        };
        let whole = Room::from(FORUM);
        apply(chats, &[brings(20, 101, &[1]), brings(10, 102, &[2])]);
        assert_eq!(chats.board(whole, true).unwrap().unwrap().id, 102);
        assert!(chats.board(whole, false).unwrap().is_none());
        assert!(chats.use_board(FORUM, 102).unwrap());
        // Остання сховала клавіатуру: попередня від цього не вертається.
        apply(chats, &[brings(20, 103, &[])]);
        assert!(chats.board(whole, true).unwrap().is_none());

        let typed = Draft {
            room: whole,
            text: "ще пишу".into(),
            marks: Vec::new(),
            reply: 0,
            date: 5,
            quote: None,
        };
        chats.set_draft(&typed).unwrap().unwrap();
        let listed = |chats: &Chats<'_>| {
            let (_, rows) = chats.list(Shelf::All, 0, 10, 0).unwrap();
            rows[0].draft.is_some()
        };
        assert!(!listed(chats));
        apply(
            chats,
            &[Change::Flat {
                chat: FORUM,
                on: true,
            }],
        );
        assert!(listed(chats));
    });
}
