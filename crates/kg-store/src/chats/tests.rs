//! Чати у справжній базі: діри, лічильники, черга, повтори, стирання.

use super::*;
use crate::db::tests::{Dir, arena, canary, file_has, key};

mod acts;
mod extra;
mod library;
mod reach;
mod rooms;
mod songs;
mod stirs;

const SPACE: u32 = 0xfeed_beef;
const PERSON: i64 = 42;
const GROUP: i64 = -7;
const CHANNEL: i64 = -1_000_000_000_009;

fn with(name: &str, test: impl FnOnce(&mut Chats<'_>)) {
    let dir = Dir::new(&format!("chats-{name}"));
    let arena = arena();
    let mut db = Database::create(&dir.db(), &key(&arena, 1), &arena).unwrap();
    test(&mut db.chats(SPACE, None));
    db.check_integrity().unwrap();
}

fn peer(id: i64) -> Change {
    Change::Peer(Peer {
        id,
        hash: Some(id ^ 0x55),
        face: None,
        kind: 0,
        title: format!("peer {id}"),
        flags: peer_flags::WRITE,
        tl: vec![1, 2, 3],
    })
}

fn message(chat: i64, id: i32) -> Message {
    Message {
        chat,
        id,
        topic: 0,
        date: 1000 + id,
        sender: PERSON,
        out: false,
        content: 0,
        text: format!("text {id}"),
        marks: Vec::new(),
        detail: String::new(),
        origin: None,
        reply: None,
        quote: String::new(),
        edited: false,
        expires: None,
        flags: 0,
        file: None,
        extra: Extra::default(),
        album: None,
        tl: vec![9],
    }
}

fn dialog(chat: i64, top: i32, read_in: i32, unread: u32) -> Change {
    Change::Dialog(Dialog {
        lives: 0,
        chat,
        top,
        read_in,
        read_out: 0,
        unread,
        stirs: Stirs::default(),
        marked: false,
        pinned: false,
        archived: false,
    })
}

fn new(chat: i64, id: i32) -> Change {
    Change::New(message(chat, id))
}

fn page(chat: i64, lo: i32, next: i32, ids: &[i32]) -> Change {
    let messages = ids.iter().map(|id| message(chat, *id)).collect();
    Change::Page {
        room: chat.into(),
        lo,
        next,
        messages,
    }
}

fn apply(chats: &mut Chats<'_>, changes: &[Change]) -> Touched {
    chats.apply(237, changes).unwrap()
}

/// Чат, де сервер показав лише останнє повідомлення.
fn fresh(chats: &mut Chats<'_>, chat: i64, top: i32, read_in: i32, unread: u32) {
    let changes = [
        peer(chat),
        Change::Top(message(chat, top)),
        dialog(chat, top, read_in, unread),
    ];
    apply(chats, &changes);
}

fn ids(stretch: &Stretch) -> Vec<i64> {
    stretch.messages.iter().map(|m| m.id).collect()
}

fn unread(chats: &Chats<'_>, chat: i64) -> u32 {
    chats.header(chat).unwrap().unwrap().unread
}

/// Лічильник акаунта, якого немає на екрані: архів мовчить, а позначений чат — одне непрочитане.
#[test]
fn the_unread_count_leaves_the_archive_out() {
    with("count", |chats| {
        assert_eq!(chats.count_unread().unwrap(), 0);
        fresh(chats, PERSON, 100, 90, 4);
        fresh(chats, PERSON + 1, 100, 100, 0);
        fresh(chats, PERSON + 2, 100, 50, 30);
        // Чати, а не повідомлення в них.
        assert_eq!(chats.count_unread().unwrap(), 2);
        let Change::Dialog(quiet) = dialog(PERSON + 2, 100, 50, 30) else {
            return;
        };
        let Change::Dialog(marked) = dialog(PERSON + 1, 100, 100, 0) else {
            return;
        };
        let changes = [
            Change::Dialog(Dialog {
                archived: true,
                ..quiet
            }),
            Change::Dialog(Dialog {
                marked: true,
                ..marked
            }),
        ];
        apply(chats, &changes);
        assert_eq!(chats.count_unread().unwrap(), 2);
    });
}

#[test]
fn history_never_steps_over_a_hole() {
    with("holes", |chats| {
        fresh(chats, PERSON, 100, 100, 0);
        apply(chats, &[new(PERSON, 101), new(PERSON, 105)]);
        let end = chats.older(PERSON.into(), None, 50, false).unwrap();
        assert_eq!(ids(&end), [100, 101, 105]);
        assert!(end.hole && !end.done);
        // Далі — лише з сервера.
        let below = chats.older(PERSON.into(), Some(100), 50, false).unwrap();
        assert!(below.messages.is_empty() && below.hole);
        apply(chats, &[page(PERSON, 90, 100, &[90, 95])]);
        let below = chats.older(PERSON.into(), Some(100), 50, false).unwrap();
        assert_eq!(ids(&below), [90, 95]);
        assert!(below.hole && !below.done);
        // Порожня сторінка від початку: старіших немає.
        apply(chats, &[page(PERSON, 0, 90, &[])]);
        let all = chats.older(PERSON.into(), None, 50, false).unwrap();
        assert_eq!(ids(&all), [90, 95, 100, 101, 105]);
        assert!(all.done && !all.hole);
        let some = chats.older(PERSON.into(), None, 2, false).unwrap();
        assert_eq!(ids(&some), [101, 105]);
        assert!(!some.done && !some.hole);
    });
}

#[test]
fn newer_history_stops_at_a_hole_and_at_the_end() {
    with("newer", |chats| {
        fresh(chats, PERSON, 100, 100, 0);
        // Стрибок до старого повідомлення: шматок посередині.
        apply(chats, &[page(PERSON, 40, 45, &[40, 42, 44])]);
        let newer = chats.newer(PERSON.into(), 40, 50, false).unwrap();
        assert_eq!(ids(&newer), [42, 44]);
        assert!(newer.hole && !newer.done);
        // Сторінка новіших починається із самого 44.
        apply(chats, &[page(PERSON, 44, 101, &[44, 60, 100])]);
        let newer = chats.newer(PERSON.into(), 40, 50, false).unwrap();
        assert_eq!(ids(&newer), [42, 44, 60, 100]);
        assert!(newer.done && !newer.hole);
        let newer = chats.newer(PERSON.into(), 40, 2, false).unwrap();
        assert!(!newer.done && !newer.hole);
    });
}

/// Повідомлення, з якого просили сторінку, могли тим часом видалити.
#[test]
fn a_fetched_page_answers_even_when_its_edge_is_gone() {
    with("edge", |chats| {
        fresh(chats, PERSON, 100, 100, 0);
        let gone = Change::Deleted {
            channel: None,
            ids: vec![100],
        };
        apply(chats, &[new(PERSON, 101), gone]);
        apply(chats, &[page(PERSON, 80, 100, &[80, 81])]);
        assert!(
            chats
                .older(PERSON.into(), Some(100), 50, false)
                .unwrap()
                .hole
        );
        let below = chats.older(PERSON.into(), Some(100), 50, true).unwrap();
        assert_eq!(ids(&below), [80, 81]);
        let above = chats.newer(PERSON.into(), 100, 50, true).unwrap();
        assert_eq!(ids(&above), [101]);
        assert!(above.done);
    });
}

/// Оновлення, застосоване наперед, і те саме з різниці.
#[test]
fn repeated_and_late_messages_are_counted_once() {
    with("repeat", |chats| {
        fresh(chats, PERSON, 100, 100, 0);
        apply(chats, &[new(PERSON, 102)]);
        assert_eq!(unread(chats, PERSON), 1);
        apply(chats, &[new(PERSON, 101), new(PERSON, 102)]);
        assert_eq!(unread(chats, PERSON), 2);
        let end = chats.older(PERSON.into(), None, 50, false).unwrap();
        assert_eq!(ids(&end), [100, 101, 102]);
    });
    // Те саме, коли прочитане — за пропуском і порахувати самим не можна.
    with("repeat-hole", |chats| {
        fresh(chats, PERSON, 100, 50, 7);
        apply(chats, &[new(PERSON, 102)]);
        apply(chats, &[new(PERSON, 101), new(PERSON, 102)]);
        assert_eq!(unread(chats, PERSON), 9);
        // Названі сервером уже в його числі.
        apply(chats, &[new(PERSON, 99)]);
        assert_eq!(unread(chats, PERSON), 9);
    });
}

#[test]
fn a_dialog_does_not_undo_newer_messages() {
    with("stale-dialog", |chats| {
        fresh(chats, PERSON, 100, 100, 0);
        apply(chats, &[new(PERSON, 101)]);
        apply(chats, &[dialog(PERSON, 100, 100, 0)]);
        let header = chats.header(PERSON).unwrap().unwrap();
        assert_eq!((header.top, header.unread), (101, 1));
    });
}

#[test]
fn reading_counts_what_is_left() {
    with("reading", |chats| {
        fresh(chats, PERSON, 100, 100, 0);
        let mut own = message(PERSON, 103);
        own.out = true;
        let changes = [
            new(PERSON, 101),
            new(PERSON, 102),
            Change::New(own),
            new(PERSON, 104),
        ];
        apply(chats, &changes);
        assert_eq!(unread(chats, PERSON), 3);
        let (touched, fresh) = chats.read_up_to(PERSON.into(), 102).unwrap();
        assert!(fresh && touched.headers.contains(&PERSON));
        assert_eq!(unread(chats, PERSON), 1);
        // Назад не читають, а більше за останнє не буває.
        assert!(!chats.read_up_to(PERSON.into(), 101).unwrap().1);
        assert_eq!(chats.snapshot().unwrap().reads, [(PERSON, 102)]);
        // Старий список чатів прочитаного не скасовує.
        apply(chats, &[dialog(PERSON, 104, 100, 3)]);
        assert_eq!(unread(chats, PERSON), 1);
        assert!(chats.read_up_to(PERSON.into(), i32::MAX).unwrap().1);
        let told = Change::ReadTold {
            chat: PERSON,
            upto: 104,
        };
        apply(chats, &[told]);
        assert!(chats.snapshot().unwrap().reads.is_empty());
        apply(chats, &[new(PERSON, 105)]);
        assert_eq!(unread(chats, PERSON), 1);
        // Прочитано деінде.
        let there = Change::ReadIn {
            chat: PERSON,
            upto: 105,
            unread: 0,
        };
        apply(chats, &[there]);
        assert_eq!(unread(chats, PERSON), 0);
        assert!(chats.snapshot().unwrap().reads.is_empty());
    });
}

#[test]
fn deleting_the_last_message_asks_only_when_unsure() {
    with("delete", |chats| {
        fresh(chats, PERSON, 100, 90, 4);
        let delete = |id| Change::Deleted {
            channel: None,
            ids: vec![id],
        };
        apply(chats, &[new(PERSON, 101)]);
        let touched = apply(chats, &[delete(101)]);
        assert!(touched.gone.contains(&(PERSON, 101)) && touched.unsure.is_empty());
        let header = chats.header(PERSON).unwrap().unwrap();
        assert_eq!((header.top, header.unread), (100, 4));
        // Що було перед сотим, тут невідомо.
        let touched = apply(chats, &[delete(100)]);
        assert!(touched.unsure.contains(&PERSON));
        // Пропуск під видаленим не зникає разом із ним.
        fresh(chats, GROUP, 200, 200, 0);
        apply(chats, &[new(GROUP, 201), delete(200)]);
        assert!(chats.older(GROUP.into(), None, 50, false).unwrap().hole);
    });
}

/// У каналів своя нумерація: видалення поза ними їх не зачіпає, і навпаки.
#[test]
fn channels_have_their_own_numbers() {
    with("numbers", |chats| {
        for chat in [PERSON, CHANNEL] {
            fresh(chats, chat, 100, 100, 0);
        }
        let common = Change::Deleted {
            channel: None,
            ids: vec![100],
        };
        let touched = apply(chats, &[common]);
        assert_eq!(touched.gone, BTreeSet::from([(PERSON, 100)]));
        let own = Change::Deleted {
            channel: Some(CHANNEL),
            ids: vec![100],
        };
        let touched = apply(chats, &[own]);
        assert_eq!(touched.gone, BTreeSet::from([(CHANNEL, 100)]));
    });
}

#[test]
fn a_page_drops_what_the_server_no_longer_has() {
    with("page", |chats| {
        fresh(chats, PERSON, 100, 100, 0);
        apply(chats, &[page(PERSON, 90, 100, &[90, 92, 94])]);
        let touched = apply(chats, &[page(PERSON, 90, 100, &[90, 94, 777])]);
        assert_eq!(touched.gone, BTreeSet::from([(PERSON, 92)]));
        let all = chats.older(PERSON.into(), None, 50, false).unwrap();
        assert_eq!(ids(&all), [90, 94, 100]);
    });
}

#[test]
fn a_sent_message_replaces_the_queued_one() {
    let out = |random| Outgoing {
        edit: 0,
        excerpt: String::new(),
        quote: None,
        num: 0,
        random,
        chat: PERSON,
        text: "своє".into(),
        topic: 0,
        marks: Vec::new(),
        forward: None,
        reply: 100,
        load: None,
        album: None,
        quiet: false,
        later: 0,
    };
    with("outbox", |chats| {
        fresh(chats, PERSON, 100, 100, 0);
        let touched = chats.enqueue(vec![out(1)], 5000).unwrap().unwrap().touched;
        let (&(_, first), _) = touched.messages.first_key_value().unwrap();
        assert!(first < 0);
        chats.enqueue(vec![out(2)], 5001).unwrap().unwrap();
        let queued = chats.outbox(PERSON.into()).unwrap();
        assert!(queued[0].id == first && queued[1].id < first);
        assert_eq!(queued[0].reply.as_ref().unwrap().text, "text 100");
        assert_eq!(chats.snapshot().unwrap().outbox.len(), 2);
        // Номер прийшов раніше за саме повідомлення: бачити його треба вже тепер.
        let touched = apply(chats, &[Change::Sent { random: 1, id: 101 }]);
        assert_eq!(touched.messages.get(&(PERSON, 101)), Some(&first));
        let shown = chats.message(PERSON, 101).unwrap().unwrap();
        assert!(shown.out && shown.text == "своє");
        // І навпаки.
        let mut own = message(PERSON, 102);
        own.out = true;
        let touched = apply(
            chats,
            &[Change::New(own), Change::Sent { random: 2, id: 102 }],
        );
        assert!(touched.messages[&(PERSON, 102)] < 0);
        assert!(chats.outbox(PERSON.into()).unwrap().is_empty());
        assert_eq!(unread(chats, PERSON), 0);
        // Повтор відповіді нічого не міняє.
        assert_eq!(
            apply(chats, &[Change::Sent { random: 2, id: 102 }]),
            Touched::default()
        );
    });
    with("outbox-failed", |chats| {
        fresh(chats, PERSON, 100, 100, 0);
        let touched = chats.enqueue(vec![out(1)], 5000).unwrap().unwrap().touched;
        let id = touched.messages.first_key_value().unwrap().0.1;
        assert!(chats.retry(PERSON, id).unwrap().is_none(), "ще чекає");
        apply(chats, &[Change::SendFailed { random: 1 }]);
        assert!(chats.message(PERSON, id).unwrap().unwrap().failed);
        assert!(chats.snapshot().unwrap().outbox.is_empty());
        let (_, again) = chats.retry(PERSON, id).unwrap().unwrap();
        // Той самий номер у черзі: під ним, від'ємним, повідомлення й показано.
        let num = -id;
        assert!(
            again
                == Outgoing {
                    topic: 0,
                    marks: Vec::new(),
                    forward: None,
                    num,
                    ..out(1)
                }
        );
        assert!(
            chats.cancel(GROUP, &[id]).unwrap().1.is_empty(),
            "чужий чат"
        );
        let (touched, randoms) = chats.cancel(PERSON, &[id]).unwrap();
        assert_eq!(randoms, [1]);
        assert!(touched.gone.contains(&(PERSON, id)));
        // Номер не повторюється: запізніла дія не зачепить іншого повідомлення.
        let touched = chats.enqueue(vec![out(3)], 5000).unwrap().unwrap().touched;
        assert!(touched.messages.first_key_value().unwrap().0.1 < id);
        for random in 10..=i64::from(OUTBOX_MAX) + 8 {
            assert!(chats.enqueue(vec![out(random)], 0).unwrap().is_some());
        }
        assert!(chats.enqueue(vec![out(9)], 0).unwrap().is_none());
    });
}

/// Відкладене чекає окремо: у розмові й у списку чатів його немає, а номер, який дав сервер, —
/// не номер у розмові.
#[test]
fn a_postponed_one_stays_out_of_the_chat() {
    let out = |random, later| Outgoing {
        num: 0,
        random,
        chat: PERSON,
        text: "потім".into(),
        topic: 0,
        marks: Vec::new(),
        forward: None,
        reply: 0,
        quote: None,
        excerpt: String::new(),
        edit: 0,
        load: None,
        album: None,
        quiet: false,
        later,
    };
    with("postponed", |chats| {
        fresh(chats, PERSON, 100, 100, 0);
        let row = |chats: &Chats<'_>| {
            let row = &chats.list(Shelf::All, 0, 10, 0).unwrap().1[0];
            row.last.as_ref().map(|last| (last.id, last.date))
        };
        let was = row(chats);
        let touched = chats.enqueue(vec![out(1, 9000)], 5000).unwrap().unwrap();
        let touched = touched.touched;
        assert!(touched.messages.is_empty() && touched.later.contains(&PERSON));
        assert!(chats.outbox(PERSON.into()).unwrap().is_empty());
        assert!(row(chats) == was, "it moved the chat up");
        let waiting = chats.outbox_later(PERSON).unwrap();
        assert_eq!((waiting.len(), waiting[0].date), (1, 9000));
        let id = waiting[0].id;
        assert!(chats.message(PERSON, id).unwrap().is_some());
        // Після блокування черга та сама, разом із часом.
        assert_eq!(chats.snapshot().unwrap().outbox[0].later, 9000);

        let touched = apply(chats, &[Change::SendFailed { random: 1 }]);
        assert!(touched.messages.is_empty() && touched.later.contains(&PERSON));
        assert!(chats.outbox_later(PERSON).unwrap()[0].failed);
        let (touched, again) = chats.retry(PERSON, id).unwrap().unwrap();
        assert!(again.later == 9000 && touched.later.contains(&PERSON));

        // У розмові 77 — уже чиєсь: відкладене має власний лік.
        apply(chats, &[page(PERSON, 70, 80, &[77])]);
        let touched = apply(chats, &[Change::Sent { random: 1, id: 77 }]);
        assert!(touched.messages.is_empty() && touched.later.contains(&PERSON));
        assert!(chats.outbox_later(PERSON).unwrap().is_empty());
        let there = chats.message(PERSON, 77).unwrap().unwrap();
        assert_eq!(there.text, "text 77");

        chats.enqueue(vec![out(2, 9000)], 5000).unwrap().unwrap();
        let id = chats.outbox_later(PERSON).unwrap()[0].id;
        let (touched, _) = chats.cancel(PERSON, &[id]).unwrap();
        assert!(touched.later.contains(&PERSON));
        assert!(chats.outbox_later(PERSON).unwrap().is_empty());
    });
}

/// Частини альбому стають у чергу разом або ніяк, а повторена йде вже сама.
#[test]
fn an_album_is_queued_whole() {
    let out = |random| Outgoing {
        edit: 0,
        excerpt: String::new(),
        quote: None,
        num: 0,
        random,
        chat: PERSON,
        topic: 0,
        text: String::new(),
        marks: Vec::new(),
        forward: None,
        reply: 0,
        load: None,
        album: Some(-7),
        quiet: false,
        later: 0,
    };
    with("album", |chats| {
        fresh(chats, PERSON, 100, 100, 0);
        let all: Vec<_> = (1..=3).map(out).collect();
        let Waiting {
            touched,
            all: queued,
            ..
        } = chats.enqueue(all, 5000).unwrap().unwrap();
        assert_eq!((queued.len(), touched.messages.len()), (3, 3));
        assert!(queued.is_sorted_by_key(|out| out.num));
        let second = queued[1].num;
        let queued = chats.snapshot().unwrap().outbox;
        assert!(queued.iter().all(|out| out.album == Some(-7)));
        apply(chats, &[Change::SendFailed { random: 2 }]);
        let (_, again) = chats.retry(PERSON, -second).unwrap().unwrap();
        assert_eq!(again.album, None);
        let shown = chats.outbox(PERSON.into()).unwrap();
        let albums: Vec<_> = shown.iter().map(|m| m.album).collect();
        assert_eq!(albums, [Some(-7), None, Some(-7)]);
        // Номер альбому від сервера приходить разом із повідомленням.
        apply(chats, &[Change::Sent { random: 1, id: 101 }]);
        let album = |chats: &Chats<'_>| chats.message(PERSON, 101).unwrap().unwrap().album;
        assert_eq!(album(chats), Some(-7));
        let mut whole = message(PERSON, 101);
        whole.album = Some(77);
        apply(chats, &[Change::New(whole.clone())]);
        assert_eq!(album(chats), Some(77));
        whole.id = 102;
        apply(chats, &[Change::New(whole)]);
        let history = chats.older(PERSON.into(), None, 2, false).unwrap().messages;
        assert!(history.iter().all(|m| m.album == Some(77)));
        // Для всіх місця немає — отже, ні для кого.
        let many: Vec<_> = (10..=i64::from(OUTBOX_MAX) + 8).map(out).collect();
        assert!(chats.enqueue(many, 0).unwrap().is_none());
        assert_eq!(chats.outbox(PERSON.into()).unwrap().len(), 2);
    });
}

#[test]
fn the_list_is_ordered_like_everywhere_else() {
    with("list", |chats| {
        for (chat, top) in [(1, 10), (2, 30), (3, 20), (4, 40), (5, 50)] {
            fresh(chats, chat, top, top, 0);
        }
        let order = |chats: &Chats<'_>| -> Vec<i64> {
            let (total, rows) = chats.list(Shelf::All, 0, 100, 0).unwrap();
            assert_eq!(usize::try_from(total).unwrap(), rows.len());
            rows.iter().map(|row| row.header.chat).collect()
        };
        assert_eq!(order(chats), [5, 4, 2, 3, 1]);
        apply(chats, &[Change::Pinned { chat: 1, on: true }]);
        apply(chats, &[Change::Pinned { chat: 3, on: true }]);
        assert_eq!(order(chats), [3, 1, 5, 4, 2]);
        let pins = Change::Pins {
            archived: false,
            order: vec![1, 4],
        };
        apply(chats, &[pins]);
        assert_eq!(order(chats), [1, 4, 5, 2, 3]);
        apply(chats, &[Change::Archived { chat: 1, on: true }]);
        assert_eq!(order(chats), [4, 5, 2, 3, 1]);
        assert!(!chats.header(1).unwrap().unwrap().pinned);
        let waiting = Outgoing {
            edit: 0,
            excerpt: String::new(),
            quote: None,
            topic: 0,
            marks: Vec::new(),
            forward: None,
            num: 0,
            random: 1,
            chat: 3,
            text: "чекає".into(),
            reply: 0,
            load: None,
            album: None,
            quiet: false,
            later: 0,
        };
        chats.enqueue(vec![waiting], 9999).unwrap().unwrap();
        assert_eq!(order(chats), [4, 3, 5, 2, 1]);
        let (total, rows) = chats.list(Shelf::All, 1, 1, 0).unwrap();
        assert_eq!((total, rows.len()), (5, 1));
        assert_eq!(rows[0].last.as_ref().unwrap().text, "чекає");
        // Завантажений список — увесь: чого в ньому немає, те зникло, поки нас не було.
        apply(chats, &[Change::Listed(Some(vec![1, 3, 4, 5]))]);
        assert_eq!(order(chats), [4, 3, 5, 1]);
        // Чату, з якого вийшли, в списку немає, і його історії — на диску теж.
        apply(chats, &[dialog(5, 0, 0, 0)]);
        assert_eq!(order(chats), [4, 3, 1]);
        assert!(chats.message(5, 50).unwrap().is_none());
    });
}

/// `min` не знає ні права звертатись, ні чи можна писати.
#[test]
fn an_incomplete_peer_does_not_replace_a_whole_one() {
    with("min", |chats| {
        let min = Peer {
            id: PERSON,
            hash: None,
            face: None,
            kind: 0,
            title: "неповний".into(),
            flags: 0,
            tl: Vec::new(),
        };
        apply(chats, &[Change::Peer(min.clone())]);
        assert!(chats.snapshot().unwrap().hashes.is_empty());
        fresh(chats, PERSON, 1, 1, 0);
        let touched = apply(chats, &[Change::Peer(min), peer(PERSON)]);
        assert!(!touched.list, "нічого не змінилось");
        assert_eq!(chats.header(PERSON).unwrap().unwrap().title, "peer 42");
        assert_eq!(chats.snapshot().unwrap().hashes.len(), 1);
    });
}

#[test]
fn timed_messages_go_in_time() {
    with("expire", |chats| {
        fresh(chats, PERSON, 100, 100, 0);
        let mut timed = message(PERSON, 101);
        timed.expires = Some(2000);
        let mut later = message(PERSON, 102);
        later.expires = Some(3000);
        apply(chats, &[Change::New(timed), Change::New(later)]);
        let (touched, next) = chats.expire(1999).unwrap();
        assert!(touched == Touched::default() && next == Some(2000));
        let (touched, next) = chats.expire(2000).unwrap();
        assert_eq!(touched.gone, BTreeSet::from([(PERSON, 101)]));
        assert_eq!(next, Some(3000));
        assert_eq!(unread(chats, PERSON), 1);
        assert_eq!(chats.expire(9000).unwrap().1, None);
    });
}

#[test]
fn unread_starts_after_what_was_read() {
    with("unread", |chats| {
        fresh(chats, PERSON, 100, 100, 0);
        assert_eq!(
            chats.first_unread(PERSON.into(), 100).unwrap(),
            Unread::Nothing
        );
        let mut own = message(PERSON, 101);
        own.out = true;
        apply(chats, &[Change::New(own), new(PERSON, 102)]);
        assert_eq!(
            chats.first_unread(PERSON.into(), 100).unwrap(),
            Unread::At(102)
        );
        assert_eq!(chats.first_unread(PERSON.into(), 50).unwrap(), Unread::Hole);
        assert_eq!(chats.nearest(PERSON.into(), 101).unwrap(), Some(101));
        assert_eq!(chats.nearest(PERSON.into(), 500).unwrap(), Some(102));
        assert_eq!(chats.nearest(GROUP.into(), 1).unwrap(), None);
    });
}

#[test]
fn state_survives_and_spaces_do_not_mix() {
    let dir = Dir::new("chats-spaces");
    let arena = arena();
    let mut db = Database::create(&dir.db(), &key(&arena, 1), &arena).unwrap();
    let state = SyncState {
        pts: 5,
        qts: 6,
        date: 7,
        seq: 8,
    };
    let channel = ChannelState {
        chat: CHANNEL,
        pts: 77,
        behind: true,
    };
    let changes = [
        Change::State(state),
        Change::Listed(Some(vec![PERSON])),
        Change::Channel(channel),
    ];
    for space in [SPACE, 3] {
        let mut chats = db.chats(space, None);
        fresh(&mut chats, PERSON, 100, 100, 0);
        apply(&mut chats, &changes);
    }
    assert_eq!(db.chat_spaces().unwrap(), [3, SPACE]);
    db.erase_chats(SPACE).unwrap();
    assert_eq!(db.chat_spaces().unwrap(), [3]);
    assert!(db.chats(SPACE, None).snapshot().unwrap().state.is_none());
    db.close_for_lock().unwrap();
    let mut db = Database::open(&dir.db(), &key(&arena, 1), &arena).unwrap();
    let chats = db.chats(3, None);
    let snapshot = chats.snapshot().unwrap();
    assert_eq!(snapshot.state, Some(state));
    assert!(snapshot.listed);
    assert_eq!(snapshot.channels, [channel]);
    assert_eq!(chats.list(Shelf::All, 0, 9, 0).unwrap().0, 1);
}

/// Половина пакета гірша за жодного: `pts` пішов би вперед без повідомлень.
#[test]
fn a_batch_is_all_or_nothing() {
    with("atomic", |chats| {
        fresh(chats, PERSON, 100, 100, 0);
        let state = SyncState {
            pts: 9,
            qts: 0,
            date: 0,
            seq: 0,
        };
        // Номер 0 відхиляє сама база.
        let broken = [Change::State(state), new(PERSON, 101), new(PERSON, 0)];
        assert!(chats.apply(237, &broken).is_err());
        assert!(chats.snapshot().unwrap().state.is_none());
        assert!(chats.message(PERSON, 101).unwrap().is_none());
    });
}

#[test]
fn text_is_not_on_disk_in_the_clear() {
    let dir = Dir::new("chats-canary");
    let arena = arena();
    let mut db = Database::create(&dir.db(), &key(&arena, 1), &arena).unwrap();
    let mark = canary("chat text");
    let mut secret = message(PERSON, 1);
    secret.text.clone_from(&mark);
    apply(
        &mut db.chats(SPACE, None),
        &[peer(PERSON), Change::New(secret)],
    );
    for file in [dir.db(), dir.side("-wal")] {
        assert!(!file_has(&file, &mark));
    }
}

#[test]
fn a_chat_that_is_gone_leaves_no_history() {
    let out = Outgoing {
        edit: 0,
        excerpt: String::new(),
        quote: None,
        topic: 0,
        marks: Vec::new(),
        forward: None,
        num: 0,
        random: 1,
        chat: CHANNEL,
        text: "своє".into(),
        reply: 0,
        load: None,
        album: None,
        quiet: false,
        later: 0,
    };
    let empty = |chats: &Chats<'_>| {
        let left = chats.older(CHANNEL.into(), None, 50, true).unwrap();
        left.messages.is_empty()
    };
    let gone = [dialog(CHANNEL, 0, 0, 0)];
    with("gone-listed", |chats| {
        fresh(chats, CHANNEL, 100, 100, 0);
        let touched = chats
            .enqueue(vec![out.clone()], 5000)
            .unwrap()
            .unwrap()
            .touched;
        let id = touched.messages.first_key_value().unwrap().0.1;
        apply(chats, &gone);
        // Ненадіслане видно лише в чаті, тож рядок чекає на нього, а історія — ні.
        assert!(empty(chats));
        assert_eq!(chats.outbox(CHANNEL.into()).unwrap().len(), 1);
        assert_eq!(chats.header(CHANNEL).unwrap().unwrap().top, 0);
        assert_eq!(chats.cancel(CHANNEL, &[id]).unwrap().1.len(), 1);
        assert!(chats.header(CHANNEL).unwrap().is_none());
    });
    with("gone-left", |chats| {
        fresh(chats, CHANNEL, 100, 100, 0);
        chats.enqueue(vec![out.clone()], 5000).unwrap().unwrap();
        apply(chats, &[Change::Left(CHANNEL)]);
        assert!(empty(chats) && chats.outbox(CHANNEL.into()).unwrap().is_empty());
        assert!(chats.header(CHANNEL).unwrap().is_none());
        assert!(chats.snapshot().unwrap().outbox.is_empty());
    });
}

/// Інваріант 15: підпис одноразового приходить ще й цитатою у відповіді на нього.
/// Сервер про перегляд іще не знає й називає фото новим — удруге воно не відкриється.
#[test]
fn a_seen_one_time_photo_stays_closed() {
    let mut once = message(PERSON, 101);
    once.flags = message_flags::ONE_TIME | message_flags::OPENABLE;
    let openable = |chats: &Chats<'_>, id| {
        let shown = chats.message(PERSON, id).unwrap().unwrap();
        shown.flags & message_flags::OPENABLE != 0
    };
    with("seen", |chats| {
        fresh(chats, PERSON, 100, 100, 0);
        apply(chats, &[Change::New(once.clone())]);
        assert!(openable(chats, 101));
        let touched = apply(chats, &[Change::OpenedHere(101)]);
        assert!(touched.messages.contains_key(&(PERSON, 101)));
        assert_eq!(chats.snapshot().unwrap().opened, [101]);
        let again = |chats: &mut Chats<'_>| {
            apply(chats, &[Change::Edited(once.clone())]);
            assert!(!openable(chats, 101));
        };
        again(chats);
        // Історію забули й забрали знову.
        chats.conn.execute("DELETE FROM tg_message", []).unwrap();
        apply(chats, &[Change::New(once.clone())]);
        assert!(!openable(chats, 101));
        apply(chats, &[Change::OpenedTold(101)]);
        assert!(chats.snapshot().unwrap().opened.is_empty());
        // Відповідь, яку сервер склав ще до цього, могла запізнитись.
        again(chats);
        // Інше таке саме — нове.
        once.id = 102;
        apply(chats, &[Change::New(once)]);
        assert!(openable(chats, 102));
    });
}

/// Чуже, якого тут не показуємо, відкривають на іншому пристрої, а запізніла відповідь сервера
/// відкритого не повертає.
#[test]
fn media_opened_elsewhere_stays_opened() {
    let mut once = message(PERSON, 101);
    once.flags = message_flags::ONE_TIME | message_flags::WHOLE;
    let flags = |chats: &Chats<'_>| chats.message(PERSON, 101).unwrap().unwrap().flags;
    let told = |ids: Vec<i32>| Change::Opened { ids, date: Some(9) };
    with("elsewhere", |chats| {
        fresh(chats, PERSON, 100, 100, 0);
        apply(chats, &[Change::New(once.clone())]);
        assert_eq!(flags(chats), once.flags);
        // Номери звичайних повідомлень там теж бувають: голосове «прослухано» так само.
        let touched = apply(chats, &[told(vec![100, 101])]);
        assert!(!touched.messages.contains_key(&(PERSON, 100)));
        let spent = message_flags::ONE_TIME | message_flags::SPENT;
        assert_eq!(flags(chats), spent);
        apply(chats, &[Change::Edited(once.clone())]);
        let shown = chats.message(PERSON, 101).unwrap().unwrap();
        assert_eq!((shown.flags, shown.detail), (spent, once.detail.clone()));
        // Записане до появи позначок: сервер каже ще раз — і стан стає відомим.
        let sql = "UPDATE tg_message SET flags = ?1 WHERE id = 101";
        chats.conn.execute(sql, [message_flags::ONE_TIME]).unwrap();
        apply(chats, &[Change::Edited(once.clone())]);
        assert_eq!(flags(chats), once.flags);
    });
}

/// Чуже голосове прослухано тут: сервер, що цього ще не знає, новим його вже не зробить, а своє
/// «прослухано» каже лише він.
#[test]
fn a_voice_is_heard_once() {
    let voice = |chat, id, out| {
        let mut voice = message(chat, id);
        (voice.flags, voice.out) = (message_flags::UNHEARD, out);
        voice
    };
    let unheard = |chats: &Chats<'_>, chat, id| {
        let shown = chats.message(chat, id).unwrap().unwrap();
        shown.flags & message_flags::UNHEARD != 0
    };
    let here = |chat, id| Change::HeardHere { chat, id };
    with("heard", |chats| {
        fresh(chats, PERSON, 100, 100, 0);
        fresh(chats, CHANNEL, 100, 100, 0);
        for chat in [PERSON, CHANNEL] {
            apply(chats, &[Change::New(voice(chat, 101, false))]);
            assert!(unheard(chats, chat, 101));
            let touched = apply(chats, &[here(chat, 101)]);
            assert!(touched.messages.contains_key(&(chat, 101)));
            // Удруге — вже нічого нового.
            assert!(apply(chats, &[here(chat, 101)]).messages.is_empty());
            apply(chats, &[Change::Edited(voice(chat, 101, false))]);
            assert!(!unheard(chats, chat, 101));
        }
        let mut waiting = chats.snapshot().unwrap().heard;
        waiting.sort_unstable();
        assert_eq!(waiting, [(CHANNEL, 101), (PERSON, 101)]);
        // Історію забули й забрали знову, а сервер відповіді ще не дав.
        chats.conn.execute("DELETE FROM tg_message", []).unwrap();
        apply(chats, &[Change::New(voice(PERSON, 101, false))]);
        assert!(!unheard(chats, PERSON, 101));
        for chat in [PERSON, CHANNEL] {
            apply(chats, &[Change::HeardTold { chat, id: 101 }]);
        }
        assert!(chats.snapshot().unwrap().heard.is_empty());

        // Своє від того, що його слухали тут, прослуханим не стає.
        apply(chats, &[Change::New(voice(PERSON, 102, true))]);
        assert!(apply(chats, &[here(PERSON, 102)]).messages.is_empty());
        assert!(unheard(chats, PERSON, 102) && chats.snapshot().unwrap().heard.is_empty());
        let told = |ids: Vec<i32>| Change::Opened { ids, date: Some(9) };
        apply(chats, &[told(vec![102])]);
        assert!(!unheard(chats, PERSON, 102));
        // У каналу своя нумерація, і про нього сервер каже окремо.
        apply(chats, &[Change::New(voice(CHANNEL, 102, false))]);
        apply(chats, &[told(vec![102])]);
        assert!(unheard(chats, CHANNEL, 102));
        let (chat, ids) = (CHANNEL, vec![102]);
        // У різниці новина стоїть перед самим повідомленням.
        let next = Change::New(voice(CHANNEL, 103, false));
        apply(chats, &[Change::Heard { chat, ids }, next]);
        assert!(!unheard(chats, CHANNEL, 102) && unheard(chats, CHANNEL, 103));
    });
}

/// `AUDIT.md` U28: своє відкрили — лише коли це сказав сервер, і часу вже ніщо не стирає.
#[test]
fn our_one_time_photo_is_seen_once_told() {
    let mut once = message(PERSON, 101);
    once.flags = message_flags::ONE_TIME | message_flags::WHOLE;
    (once.out, once.detail) = (true, String::new());
    let shown = |chats: &Chats<'_>, id| {
        let shown = chats.message(PERSON, id).unwrap().unwrap();
        let seen = shown.flags & message_flags::SPENT != 0;
        (seen, shown.detail)
    };
    let told_of = |id, date| Change::Opened {
        ids: vec![id],
        date,
    };
    let told = |date| told_of(101, date);
    with("ours", |chats| {
        fresh(chats, PERSON, 100, 100, 0);
        apply(chats, &[Change::New(once.clone())]);
        assert_eq!(shown(chats, 101), (false, String::new()));
        let touched = apply(chats, &[told(Some(1_766_400_001))]);
        assert!(touched.messages.contains_key(&(PERSON, 101)));
        let seen = (true, "1766400001".to_owned());
        assert_eq!(shown(chats, 101), seen);
        // Повторене, запізніле й порожнє від сервера нічого не міняють.
        let mut spent = once.clone();
        spent.flags |= message_flags::SPENT;
        for change in [
            told(Some(1_766_500_000)),
            told(None),
            Change::Edited(once.clone()),
            Change::Edited(spent.clone()),
        ] {
            apply(chats, &[change]);
            assert_eq!(shown(chats, 101), seen);
        }
        // Прийшло вже порожнім: відкрили, а коли — невідомо.
        spent.id = 102;
        apply(chats, &[Change::New(spent)]);
        assert_eq!(shown(chats, 102), (true, String::new()));
        // Час, названий згодом, доповнює.
        apply(chats, &[told_of(102, Some(7))]);
        assert_eq!(shown(chats, 102), (true, "7".to_owned()));
        // У різниці новина стоїть перед самим повідомленням.
        once.id = 103;
        apply(chats, &[told_of(103, Some(8)), Change::New(once)]);
        assert_eq!(shown(chats, 103), (true, "8".to_owned()));
    });
}

/// Ядро пише лише через `apply_with`: порядок мусить бути той самий і там (`AUDIT.md` C120).
#[test]
fn an_opening_named_first_is_written_last() {
    with("turn", |chats| {
        fresh(chats, PERSON, 100, 100, 0);
        let mut once = message(PERSON, 101);
        once.flags = message_flags::ONE_TIME | message_flags::WHOLE;
        once.out = true;
        let changes = [
            Change::Opened {
                ids: vec![101],
                date: Some(8),
            },
            Change::New(once),
        ];
        let mut rng = kg_crypto::OsEntropy;
        let hand = &mut |_: &mut Secrets<'_, '_>, _: &SecretNews| Ok(());
        chats.apply_with(237, &changes, &mut rng, hand).unwrap();
        let shown = chats.message(PERSON, 101).unwrap().unwrap();
        assert!(shown.flags & message_flags::SPENT != 0);
        assert_eq!(shown.detail, "8");
    });
}

#[test]
fn a_quote_of_one_time_media_is_not_kept() {
    let mut once = message(PERSON, 101);
    once.flags = message_flags::ONE_TIME;
    let mut reply = message(PERSON, 102);
    reply.reply = Some(101);
    reply.quote = "підпис".into();
    let kept = |chats: &Chats<'_>| -> String {
        let sql = "SELECT quote FROM tg_message WHERE id = 102";
        chats.conn.query_row(sql, [], |r| r.get(0)).unwrap()
    };
    with("quote", |chats| {
        fresh(chats, PERSON, 100, 100, 0);
        // Поки процитованого немає, воно може бути будь-чим.
        let changes = [Change::New(reply.clone()), Change::New(once.clone())];
        for change in changes {
            apply(chats, &[change]);
            assert_eq!(kept(chats), "");
        }
        apply(chats, &[Change::New(reply.clone())]);
        assert_eq!(kept(chats), "");
        // Звичайне цитується, і в сторінці порядок не важить: сервер шле її від новіших.
        once.flags = 0;
        let messages = vec![reply, once];
        apply(
            chats,
            &[Change::Page {
                room: PERSON.into(),
                lo: 101,
                next: 103,
                messages,
            }],
        );
        assert_eq!(kept(chats), "підпис");
    });
}

#[test]
fn only_what_is_unread_here_rings() {
    let ring = |id, loud, mentioned| Change::Ring {
        chat: GROUP,
        id,
        how: Rings { loud, mentioned },
    };
    with("rings", |chats| {
        apply(chats, &[peer(GROUP), dialog(GROUP, 5, 5, 0)]);
        let touched = apply(chats, &[new(GROUP, 6), ring(6, false, true)]);
        let quiet = Rings {
            loud: false,
            mentioned: true,
        };
        assert_eq!(touched.rings, BTreeMap::from([(GROUP.into(), quiet)]));
        // Прочитане на іншому пристрої приходить у тій самій різниці.
        let read = Change::ReadIn {
            chat: GROUP,
            upto: 7,
            unread: 0,
        };
        let touched = apply(chats, &[read, new(GROUP, 7), ring(7, true, false)]);
        assert_eq!(touched.rings, BTreeMap::new());
        let two = [new(GROUP, 8), ring(8, true, false), ring(9, false, true)];
        let both = Rings {
            loud: true,
            mentioned: true,
        };
        assert_eq!(
            apply(chats, &two).rings,
            BTreeMap::from([(GROUP.into(), both)])
        );
        // Чату в списку немає — і казати ні про що.
        let stranger = Change::Ring {
            chat: PERSON,
            id: 1,
            how: both,
        };
        assert_eq!(apply(chats, &[stranger]).rings, BTreeMap::new());
    });
}

#[test]
fn a_chat_is_hushed_by_its_own_setting_or_by_the_common_one() {
    let hush = |whom, until| Change::Hush { whom, until };
    let of = |chats: &Chats<'_>| {
        chats
            .header(GROUP)
            .unwrap()
            .map_or(0, |header| header.muted)
    };
    with("hush", |chats| {
        let group = Peer {
            flags: peer_flags::GROUP,
            ..match peer(GROUP) {
                Change::Peer(peer) => peer,
                _ => unreachable!(),
            }
        };
        let joined = [Change::Peer(group), dialog(GROUP, 1, 1, 0)];
        apply(chats, &joined);
        assert_eq!(chats.snapshot().unwrap().unhushed, Hush::COMMON);
        assert_eq!(of(chats), 0);
        apply(chats, &[hush(Hush::Groups, Some(9))]);
        assert_eq!(of(chats), 9);
        let rest = [Hush::People, Hush::Channels];
        assert_eq!(chats.snapshot().unwrap().unhushed, rest);
        // Увімкнений окремо дзвонить, хоч групи й мовчать.
        let own = Hush::Chat(GROUP);
        apply(chats, &[hush(own, Some(0))]);
        assert_eq!(of(chats), 0);
        apply(chats, &[hush(own, Some(7)), hush(own, Some(8))]);
        assert_eq!(of(chats), 8);
        apply(chats, &[hush(own, None)]);
        assert_eq!(of(chats), 9);
        // Хто вийшов і повернувся, свого строку вже не має.
        apply(chats, &[hush(own, Some(7)), Change::Left(GROUP)]);
        apply(chats, &joined);
        assert_eq!(of(chats), 9);
    });
}
