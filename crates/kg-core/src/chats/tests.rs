//! На справжній зашифрованій базі: контейнер — у пам'яті, порожнє місце — нулі.

use std::collections::BTreeMap;

use kg_crypto::{GROUPS_PER_GIB, KEYRING_BODY_LEN, KeyringBody, Lane, OsEntropy, container_len};
use kg_secmem::Arena;
use kg_store::chats::{Dialog, Message as Row, Peer, SyncState};
use kg_store::{Container, Database, Device, DeviceError, Session};

use super::*;

const PERSON: i64 = 5;
const GROUP: i64 = -6;
const CHANNEL: i64 = -1_000_000_000_003;
const NOW: i32 = 1_000_000;
const PAGE: usize = 4096;

#[derive(Default)]
struct Sparse {
    len: u64,
    pages: BTreeMap<u64, Box<[u8; PAGE]>>,
}

fn split(at: u64) -> (u64, usize) {
    let page = PAGE as u64;
    (at / page, usize::try_from(at % page).unwrap())
}

impl Device for Sparse {
    fn size(&self) -> Result<u64, DeviceError> {
        Ok(self.len)
    }

    fn read_at(&self, offset: u64, out: &mut [u8]) -> Result<(), DeviceError> {
        for (at, byte) in (offset..).zip(out) {
            let (page, place) = split(at);
            *byte = self.pages.get(&page).map_or(0, |page| page[place]);
        }
        Ok(())
    }

    fn write_at(&mut self, offset: u64, data: &[u8]) -> Result<(), DeviceError> {
        for (at, byte) in (offset..).zip(data) {
            let (page, place) = split(at);
            let page = self
                .pages
                .entry(page)
                .or_insert_with(|| Box::new([0; PAGE]));
            page[place] = *byte;
        }
        self.len = self.len.max(offset + data.len() as u64);
        Ok(())
    }

    fn sync(&mut self) -> Result<(), DeviceError> {
        Ok(())
    }

    fn set_len(&mut self, len: u64) -> Result<(), DeviceError> {
        self.len = len;
        Ok(())
    }
}

struct Base {
    db: Database,
    book: Book,
    random: i64,
}

fn base() -> Base {
    let arena = Arena::new(512 * 1024).unwrap();
    let disk = Sparse {
        len: container_len(GROUPS_PER_GIB).unwrap(),
        ..Sparse::default()
    };
    let rng = Box::new(OsEntropy);
    let container = Container::open(disk, &[1; 32], Lane::MAIN, &arena, 64, rng).unwrap();
    let session = Session::new(container);
    session.allow_alloc().unwrap();
    let mut keyring = [0; KEYRING_BODY_LEN];
    KeyringBody::init_empty(&mut keyring);
    let volume = session.create_volume(&[2; 32], &keyring).unwrap();
    let mut key = arena.array::<32>().unwrap();
    key.expose_mut().fill(3);
    let db = session
        .open_database(volume, &key, &arena)
        .unwrap()
        .finish()
        .unwrap();
    let mut base = Base {
        db,
        book: Book::default(),
        random: 0,
    };
    base.apply(vec![
        Change::State(SyncState {
            pts: 1,
            qts: 1,
            date: 1,
            seq: 1,
        }),
        peer(PERSON, ChatKind::Person, peer_flags::WRITE),
        peer(GROUP, ChatKind::Group, peer_flags::WRITE),
        peer(CHANNEL, ChatKind::Channel, 0),
    ]);
    base
}

impl Base {
    fn apply(&mut self, changes: Vec<Change>) -> Answer {
        self.book
            .apply(&mut self.db.chats(1), &changes, NOW)
            .unwrap()
    }

    fn ask(&mut self, ask: Ask) -> Answer {
        self.random += 1;
        let random = self.random;
        self.book
            .ask(&mut self.db.chats(1), ask, Mark { now: NOW, random })
            .unwrap()
    }

    /// Чат із повідомленнями `ids`, між якими немає пропусків.
    fn filled(&mut self, chat: i64, ids: std::ops::Range<i32>, read_in: i32) {
        let top = ids.end - 1;
        self.apply(vec![
            Change::Top(row(chat, top)),
            dialog(
                chat,
                top,
                read_in,
                u32::try_from((top - read_in).max(0)).unwrap(),
            ),
            page(chat, 0, ids.end, ids),
        ]);
    }
}

fn peer(id: i64, kind: ChatKind, flags: u32) -> Change {
    Change::Peer(Peer {
        id,
        hash: Some(1),
        kind: kind.code(),
        title: format!("Чат {id}"),
        flags,
        tl: vec![1],
    })
}

fn row(chat: i64, id: i32) -> Row {
    Row {
        chat,
        id,
        date: NOW - 10_000 + id,
        sender: PERSON,
        out: false,
        content: 0,
        text: format!("текст {id}"),
        detail: String::new(),
        reply: None,
        quote: String::new(),
        edited: false,
        expires: None,
        flags: 0,
        tl: vec![1],
    }
}

fn dialog(chat: i64, top: i32, read_in: i32, unread: u32) -> Change {
    Change::Dialog(Dialog {
        chat,
        top,
        read_in,
        read_out: 0,
        unread,
        marked: false,
        pinned: false,
        archived: false,
    })
}

fn page(chat: i64, lo: i32, next: i32, ids: std::ops::Range<i32>) -> Change {
    let messages = ids.map(|id| row(chat, id)).collect();
    Change::Page {
        chat,
        lo,
        next,
        messages,
    }
}

fn history(answer: &Answer) -> &History {
    let mut found = answer.tell.iter().filter_map(|told| match told {
        ToUi::History(history) => Some(history),
        _ => None,
    });
    let history = found.next().unwrap();
    assert!(found.next().is_none());
    history
}

fn messages(answer: &Answer) -> Vec<&Message> {
    let told = answer.tell.iter().filter_map(|told| match told {
        ToUi::Messages { messages, .. } => Some(messages),
        _ => None,
    });
    told.flatten().collect()
}

fn ids(messages: &[Message]) -> Vec<i64> {
    messages.iter().map(|m| m.id).collect()
}

fn asked_page(answer: &Answer) -> Page {
    let found = answer.works.iter().find_map(|work| match work {
        Work::Page(page) => Some(*page),
        _ => None,
    });
    found.unwrap()
}

fn refusal(answer: &Answer) -> Option<ChatRefusal> {
    answer.tell.iter().find_map(|told| match told {
        ToUi::ChatRefused { why, .. } => Some(*why),
        _ => None,
    })
}

const fn open(chat: i64, at: i64) -> Ask {
    Ask::Open { chat, at }
}

#[test]
fn a_known_chat_opens_without_the_server() {
    let mut base = base();
    base.filled(PERSON, 1..11, 10);
    let answer = base.ask(open(PERSON, 0));
    assert!(matches!(&answer.tell[0], ToUi::Chat(info) if info.can_write && info.unread == 0));
    let shown = history(&answer);
    assert_eq!(ids(&shown.messages), (1..11).collect::<Vec<i64>>());
    assert!(shown.start && shown.end && shown.at == 0 && shown.part == Part::Opened);
    assert!(answer.works.is_empty());
}

#[test]
fn a_chat_opens_at_the_first_unread() {
    let mut base = base();
    base.filled(PERSON, 1..200, 150);
    let answer = base.ask(open(PERSON, 0));
    let shown = history(&answer);
    assert_eq!(shown.at, 151);
    assert!(!shown.start && !shown.end);
    assert_eq!(
        (shown.messages[0].id, shown.messages.last().unwrap().id),
        (126, 176)
    );
    // Далі — по частині в кожен бік, доки не скінчиться.
    let ask = |from, newer| Ask::Page {
        chat: PERSON,
        from,
        newer,
    };
    let answer = base.ask(ask(176, true));
    let newer = history(&answer);
    assert_eq!(ids(&newer.messages), (177..200).collect::<Vec<i64>>());
    assert!(newer.end && newer.part == Part::Newer);
    let answer = base.ask(ask(126, false));
    assert_eq!(history(&answer).messages.len(), usize::from(PART));
    let answer = base.ask(ask(26, false));
    let first = history(&answer);
    assert_eq!(ids(&first.messages), (1..26).collect::<Vec<i64>>());
    assert!(first.start && first.part == Part::Older);
}

#[test]
fn an_unknown_history_comes_from_the_server() {
    let mut base = base();
    base.apply(vec![
        Change::Top(row(PERSON, 90)),
        dialog(PERSON, 90, 90, 0),
    ]);
    let answer = base.ask(open(PERSON, 0));
    // Останнє відоме, і воно вже видно; а старіші треба питати.
    let shown = history(&answer);
    assert_eq!(ids(&shown.messages), [90]);
    assert!(!shown.start && shown.end);
    let ask = Ask::Page {
        chat: PERSON,
        from: 90,
        newer: false,
    };
    let answer = base.ask(ask);
    assert!(answer.tell.is_empty());
    let wanted = Page {
        chat: PERSON,
        from: 90,
        side: Side::Older,
    };
    assert_eq!(asked_page(&answer), wanted);

    // Сторінка іншого місця — не та, якої чекаємо.
    let other = base.apply(vec![page(PERSON, 10, 12, 10..12)]);
    assert!(!other.tell.iter().any(|t| matches!(t, ToUi::History(_))));
    let answer = base.apply(vec![page(PERSON, 40, 90, 40..90)]);
    let older = history(&answer);
    assert!(messages(&answer).is_empty(), "the page came twice");
    assert_eq!((older.part, older.start), (Part::Older, false));
    assert_eq!(ids(&older.messages), (40..90).collect::<Vec<i64>>());

    // Старіших немає зовсім: удруге не питаємо.
    base.ask(Ask::Page {
        chat: PERSON,
        from: 40,
        newer: false,
    });
    let answer = base.apply(vec![page(PERSON, 0, 40, 0..0)]);
    let nothing = history(&answer);
    assert!(nothing.start && nothing.messages.is_empty() && answer.works.is_empty());
}

#[test]
fn a_message_far_away_is_fetched_with_its_neighbours() {
    let mut base = base();
    base.apply(vec![
        Change::Top(row(CHANNEL, 900)),
        dialog(CHANNEL, 900, 900, 0),
    ]);
    let answer = base.ask(open(CHANNEL, 500));
    let empty = history(&answer);
    assert!(empty.messages.is_empty() && !empty.start && !empty.end);
    assert_eq!(asked_page(&answer).side, Side::Around);
    let answer = base.apply(vec![page(CHANNEL, 475, 525, 475..525)]);
    let shown = history(&answer);
    assert_eq!((shown.at, shown.part), (500, Part::Opened));
    assert_eq!(shown.messages[0].id, 475);
    assert_eq!(shown.messages.last().unwrap().id, 524);
    assert!(!shown.end);
    // Нове в кінці чату сюди не потрапляє: між ним і показаним — 375 повідомлень.
    let answer = base.apply(vec![Change::New(row(CHANNEL, 901))]);
    assert!(!answer.tell.iter().any(|t| matches!(t, ToUi::History(_))));
    assert!(answer.works.is_empty());
}

#[test]
fn a_missing_message_opens_its_neighbour() {
    let mut base = base();
    base.apply(vec![
        Change::Top(row(CHANNEL, 900)),
        dialog(CHANNEL, 900, 900, 0),
    ]);
    base.ask(open(CHANNEL, 500));
    let mut around = (490..510).map(|id| row(CHANNEL, id)).collect::<Vec<_>>();
    around.retain(|m| m.id != 500);
    let messages = around;
    let answer = base.apply(vec![Change::Page {
        chat: CHANNEL,
        lo: 490,
        next: 510,
        messages,
    }]);
    assert_eq!(history(&answer).at, 501);
}

#[test]
fn new_messages_follow_the_shown_ones_without_gaps() {
    let mut base = base();
    base.filled(PERSON, 1..11, 10);
    base.ask(open(PERSON, 0));
    let answer = base.apply(vec![
        Change::New(row(PERSON, 11)),
        Change::New(row(PERSON, 12)),
    ]);
    let new: Vec<i64> = messages(&answer).iter().map(|m| m.id).collect();
    assert_eq!(new, [11, 12]);
    assert!(answer.list);

    // Сервер назвав нове останнє, а що між ними — ні.
    let answer = base.apply(vec![
        Change::Top(row(PERSON, 40)),
        dialog(PERSON, 40, 12, 28),
    ]);
    assert!(messages(&answer).is_empty());
    let wanted = Page {
        chat: PERSON,
        from: 12,
        side: Side::Newer,
    };
    assert_eq!(asked_page(&answer), wanted);
    // Доки чекаємо, нове не показується й удруге не питаємо.
    let answer = base.apply(vec![Change::New(row(PERSON, 41))]);
    assert!(messages(&answer).is_empty() && answer.works.is_empty());
    let answer = base.apply(vec![page(PERSON, 12, 42, 12..42)]);
    let newer = history(&answer);
    assert_eq!(ids(&newer.messages), (13..42).collect::<Vec<i64>>());
    assert!(newer.end && newer.part == Part::Newer);
    let answer = base.apply(vec![Change::New(row(PERSON, 42))]);
    assert_eq!(messages(&answer).len(), 1);
}

#[test]
fn changes_and_removals_reach_only_the_open_chat() {
    let mut base = base();
    base.filled(PERSON, 1..11, 10);
    base.filled(GROUP, 20..31, 30);
    base.ask(open(PERSON, 0));
    let edited = |chat, id| {
        let mut row = row(chat, id);
        row.text = "інакше".into();
        row.edited = true;
        Change::Edited(row)
    };
    let ids = vec![5, 25];
    let gone = Change::Deleted { channel: None, ids };
    let answer = base.apply(vec![edited(PERSON, 3), edited(GROUP, 22), gone]);
    let changed = messages(&answer);
    assert_eq!(changed.len(), 1);
    assert!(changed[0].id == 3 && changed[0].edited && changed[0].text == "інакше");
    let gone = ToUi::Gone {
        chat: PERSON,
        ids: vec![5],
    };
    assert!(answer.tell.contains(&gone));
    base.ask(Ask::Close);
    assert!(base.apply(vec![edited(PERSON, 4)]).tell.is_empty());
}

#[test]
fn a_letter_goes_from_the_queue_to_its_number() {
    let mut base = base();
    base.filled(PERSON, 1..11, 10);
    base.ask(open(PERSON, 0));
    let text = "  привіт \n".to_owned();
    let answer = base.ask(Ask::Send {
        chat: PERSON,
        reply: 4,
        text,
    });
    let queued = messages(&answer)[0].clone();
    assert!(queued.id < 0 && queued.out && queued.delivery == Delivery::Pending);
    assert_eq!(queued.text, "привіт");
    let reply = queued.reply.as_ref().unwrap();
    assert_eq!((reply.id, reply.text.as_str()), (4, "текст 4"));
    let [Work::Send(out)] = answer.works.as_slice() else {
        panic!();
    };
    assert_eq!((out.reply, out.text.as_str()), (4, "привіт"));

    // Інше вікно того самого чату бачить його в кінці.
    let answer = base.ask(open(PERSON, 0));
    assert_eq!(history(&answer).messages.last().unwrap().id, queued.id);

    let sent = Change::Sent {
        random: out.random,
        id: 11,
    };
    let mut own = row(PERSON, 11);
    own.out = true;
    let answer = base.apply(vec![sent, Change::New(own)]);
    let told = messages(&answer);
    assert_eq!(told.len(), 1);
    assert_eq!(
        (told[0].id, told[0].was, told[0].delivery),
        (11, queued.id, Delivery::Sent)
    );
}

#[test]
fn a_refused_letter_can_be_sent_again_or_removed() {
    let mut base = base();
    base.filled(PERSON, 1..3, 2);
    base.ask(open(PERSON, 0));
    let text = "лист".to_owned();
    let answer = base.ask(Ask::Send {
        chat: PERSON,
        reply: 0,
        text,
    });
    let id = messages(&answer)[0].id;
    assert_eq!(
        refusal(&base.ask(Ask::Retry { chat: PERSON, id })),
        Some(ChatRefusal::Gone)
    );
    let answer = base.apply(vec![Change::SendFailed { random: 1 + 1 }]);
    assert_eq!(messages(&answer)[0].delivery, Delivery::Failed);
    let answer = base.ask(Ask::Retry { chat: PERSON, id });
    assert_eq!(messages(&answer)[0].delivery, Delivery::Pending);
    assert!(matches!(answer.works.as_slice(), [Work::Send(out)] if out.random == 2));
    let answer = base.ask(Ask::Delete {
        chat: PERSON,
        id,
        for_all: false,
    });
    assert!(answer.works.contains(&Work::Cancel(2)));
    assert!(answer.tell.contains(&ToUi::Gone {
        chat: PERSON,
        ids: vec![id]
    }));
}

#[test]
fn what_is_not_allowed_never_reaches_the_server() {
    let mut base = base();
    base.filled(PERSON, 1..5, 4);
    base.filled(CHANNEL, 1..5, 4);
    let send = |chat, text: &str| Ask::Send {
        chat,
        reply: 0,
        text: text.into(),
    };
    let forbidden = Some(ChatRefusal::Forbidden);
    for (ask, why) in [
        (send(CHANNEL, "лист"), forbidden),
        (send(999, "лист"), Some(ChatRefusal::Gone)),
        (send(PERSON, " \n "), Some(ChatRefusal::Failed)),
        (
            send(PERSON, &"я".repeat(TEXT_MAX + 1)),
            Some(ChatRefusal::TooLong),
        ),
        (
            send(PERSON, &"😀".repeat(TEXT_MAX / 2 + 1)),
            Some(ChatRefusal::TooLong),
        ),
        (
            Ask::Edit {
                chat: PERSON,
                id: 2,
                text: "чуже".into(),
            },
            forbidden,
        ),
        (
            Ask::Delete {
                chat: CHANNEL,
                id: 2,
                for_all: true,
            },
            forbidden,
        ),
        (
            Ask::Delete {
                chat: CHANNEL,
                id: 2,
                for_all: false,
            },
            forbidden,
        ),
        (
            Ask::Delete {
                chat: PERSON,
                id: 77,
                for_all: true,
            },
            Some(ChatRefusal::Gone),
        ),
        (
            Ask::Delete {
                chat: PERSON,
                id: i64::MAX,
                for_all: true,
            },
            Some(ChatRefusal::Gone),
        ),
    ] {
        let answer = base.ask(ask);
        assert_eq!(refusal(&answer), why);
        assert!(answer.works.is_empty());
    }
    let whole = "😀".repeat(TEXT_MAX / 2);
    assert_eq!(base.ask(send(PERSON, &whole)).works.len(), 1);
}

#[test]
fn what_can_be_done_with_a_message() {
    let header = |kind, chat, flags| Header {
        chat,
        kind: ChatKind::code(kind),
        title: String::new(),
        flags,
        top: 9,
        read_in: 0,
        read_out: 0,
        unread: 0,
        marked: false,
        pinned: false,
        archived: false,
    };
    let shown = |out, age, flags| Shown {
        id: 3,
        date: NOW - age,
        sender: PERSON,
        author: "Хтось".into(),
        out,
        content: 0,
        text: "слова".into(),
        detail: String::new(),
        reply: None,
        edited: false,
        flags,
        failed: false,
    };
    let can = |header: Header, shown: &Shown| {
        let message = View::new(&header, NOW).message(shown);
        (message.can_edit, message.can_revoke, message.can_delete)
    };
    let (mine, theirs) = (shown(true, 10, 0), shown(false, 10, 0));
    let person = || header(ChatKind::Person, PERSON, 1);
    assert_eq!(can(person(), &mine), (true, true, true));
    assert_eq!(can(person(), &theirs), (false, true, true));
    assert_eq!(
        can(person(), &shown(true, 3 * 86_400, 0)),
        (false, true, true)
    );
    assert_eq!(
        can(person(), &shown(true, 10, message_flags::FORWARDED)),
        (false, true, true)
    );
    assert_eq!(
        can(person(), &shown(true, 10, message_flags::SERVICE)),
        (false, true, true)
    );
    let bold = shown(true, 10, message_flags::FORMATTED);
    assert_eq!(can(person(), &bold), (false, true, true));
    let saved = header(ChatKind::Saved, 7, 1);
    assert_eq!(can(saved, &shown(true, 9 * 86_400, 0)), (true, false, true));
    assert_eq!(
        can(header(ChatKind::Group, GROUP, 1), &theirs),
        (false, false, true)
    );
    let big = |flags| header(ChatKind::Group, CHANNEL, flags);
    assert_eq!(can(big(1), &theirs), (false, false, false));
    assert_eq!(can(big(1), &mine), (true, true, true));
    assert_eq!(can(big(peer_flags::DELETE), &theirs), (false, true, true));
    let channel = header(ChatKind::Channel, CHANNEL, peer_flags::EDIT);
    assert_eq!(can(channel, &theirs), (true, false, false));
}

#[test]
fn opening_a_chat_clears_the_mark_set_by_hand() {
    let mut base = base();
    base.filled(PERSON, 1..4, 3);
    base.apply(vec![Change::Marked {
        chat: PERSON,
        on: true,
    }]);
    assert!(base.ask(open(PERSON, 0)).works == [Work::Unmark(PERSON)]);
    base.apply(vec![Change::Marked {
        chat: PERSON,
        on: false,
    }]);
    assert!(base.ask(open(PERSON, 0)).works.is_empty());
}

#[test]
fn a_new_message_brings_the_unread_count() {
    let mut base = base();
    base.filled(PERSON, 1..4, 3);
    base.ask(open(PERSON, 0));
    let answer = base.apply(vec![Change::New(row(PERSON, 4))]);
    let unread = answer.tell.iter().find_map(|told| match told {
        ToUi::Chat(info) => Some(info.unread),
        _ => None,
    });
    assert_eq!(unread, Some(1));
}

#[test]
fn a_quote_of_one_time_media_has_no_text() {
    let mut base = base();
    base.filled(PERSON, 1..4, 3);
    base.ask(open(PERSON, 0));
    let mut once = row(PERSON, 4);
    once.content = Content::OneTime.code();
    once.text = String::new();
    let mut answer = row(PERSON, 5);
    answer.reply = Some(4);
    answer.quote = "підпис".into();
    let answer = base.apply(vec![Change::New(once), Change::New(answer)]);
    let reply = messages(&answer)[1].reply.clone().unwrap();
    assert_eq!(
        (reply.content, reply.text.as_str()),
        (Some(Content::OneTime), "")
    );
}

#[test]
fn reading_is_told_once() {
    let mut base = base();
    base.filled(PERSON, 1..11, 5);
    base.ask(open(PERSON, 0));
    let read = |id| Ask::Read { chat: PERSON, id };
    let answer = base.ask(read(8));
    assert!(
        answer.works
            == [Work::Read {
                chat: PERSON,
                upto: 8
            }]
    );
    assert!(matches!(&answer.tell[..], [ToUi::Chat(info)] if info.unread == 2));
    assert!(base.ask(read(7)).works.is_empty());
    // Далі за останнє прочитати не можна.
    let answer = base.ask(read(i64::MAX));
    assert!(
        answer.works
            == [Work::Read {
                chat: PERSON,
                upto: 10
            }]
    );
}

#[test]
fn a_chat_that_is_gone_closes() {
    let mut base = base();
    base.filled(CHANNEL, 1..5, 4);
    base.ask(open(CHANNEL, 0));
    let answer = base.apply(vec![dialog(CHANNEL, 0, 0, 0)]);
    assert_eq!(refusal(&answer), Some(ChatRefusal::Gone));
    assert!(base.book.open.is_none());
    assert_eq!(
        refusal(&base.ask(open(CHANNEL, 0))),
        Some(ChatRefusal::Gone)
    );
}

#[test]
fn a_forgotten_history_is_asked_again() {
    let mut base = base();
    base.filled(PERSON, 1..11, 10);
    base.ask(open(PERSON, 0));
    let answer = base.apply(vec![Change::Forget(None)]);
    let shown = history(&answer);
    assert!(shown.part == Part::Opened && shown.messages.is_empty() && !shown.start);
    assert_eq!(
        asked_page(&answer),
        Page {
            chat: PERSON,
            from: 0,
            side: Side::Older
        }
    );
    // Нова синхронізація про цю сторінку не знає.
    assert!(base.book.unanswered() == Some(Work::Page(asked_page(&answer))));
    let page = asked_page(&answer);
    let wait = 30;
    let told = Told::NoPage {
        page,
        why: ChatRefusal::TooMany,
        wait,
    };
    let answer = base.book.told(vec![told, told]);
    assert_eq!(answer.tell.len(), 1);
    assert!(base.book.unanswered().is_none());
}

#[test]
fn an_expired_message_disappears_from_the_screen() {
    let mut base = base();
    base.filled(PERSON, 1..4, 3);
    base.ask(open(PERSON, 0));
    let mut short = row(PERSON, 4);
    short.expires = Some(NOW + 5);
    base.apply(vec![Change::New(short)]);
    let mut expire = |now| base.book.expire(&mut base.db.chats(1), now).unwrap();
    let (answer, next) = expire(NOW);
    assert!(answer.tell.is_empty() && next == Some(NOW + 5));
    let (answer, next) = expire(NOW + 5);
    assert!(next.is_none());
    assert!(answer.tell.contains(&ToUi::Gone {
        chat: PERSON,
        ids: vec![4]
    }));
}

#[test]
fn a_part_fits_into_a_frame() {
    let mut base = base();
    let big = |id| {
        let mut row = row(PERSON, id);
        row.text = "x".repeat(kg_ipc::SHOWN_MESSAGE_MAX);
        row
    };
    let messages = (1..41).map(big).collect();
    base.apply(vec![
        Change::Top(big(40)),
        dialog(PERSON, 40, 40, 0),
        Change::Page {
            chat: PERSON,
            lo: 0,
            next: 41,
            messages,
        },
    ]);
    let answer = base.ask(open(PERSON, 0));
    let shown = history(&answer);
    assert!(!shown.start && shown.end);
    assert_eq!(shown.messages.last().unwrap().id, 40);
    let mut oldest = shown.messages[0].id;
    let mut seen = shown.messages.len();
    for told in &answer.tell {
        assert!(told.frame().unwrap().len() <= kg_ipc::MAX_BODY);
    }
    while oldest > 1 {
        let answer = base.ask(Ask::Page {
            chat: PERSON,
            from: oldest,
            newer: false,
        });
        let older = history(&answer);
        assert_eq!(older.messages.last().unwrap().id, oldest - 1);
        assert_eq!(older.start, older.messages[0].id == 1);
        oldest = older.messages[0].id;
        seen += older.messages.len();
    }
    assert_eq!(seen, 40);
    // Стільки ж змінених разом — кілька кадрів.
    let edited = (1..41).map(|id| Change::Edited(big(id))).collect();
    let answer = base.apply(edited);
    assert!(answer.tell.len() > 2);
    assert!(
        answer
            .tell
            .iter()
            .all(|t| t.frame().unwrap().len() <= kg_ipc::MAX_BODY)
    );
    assert_eq!(messages_of(&answer), 40);
}

fn messages_of(answer: &Answer) -> usize {
    messages(answer).len()
}

#[test]
fn the_list_is_a_window() {
    let mut base = base();
    base.filled(PERSON, 1..11, 5);
    base.filled(GROUP, 20..31, 30);
    let ask = |first, count| Ask::List { first, count };
    let answer = base.ask(ask(0, 1));
    let ToUi::Chats(list) = &answer.tell[0] else {
        panic!();
    };
    assert_eq!((list.total, list.rows.len(), list.loading), (2, 1, true));
    assert_eq!(
        (list.rows[0].chat, list.rows[0].author.as_str()),
        (GROUP, "Чат 5")
    );
    base.apply(vec![Change::Listed(Some(vec![PERSON, GROUP]))]);
    let answer = base.ask(ask(1, u16::MAX));
    let ToUi::Chats(list) = &answer.tell[0] else {
        panic!();
    };
    assert!(!list.loading);
    let row = &list.rows[0];
    assert_eq!(
        (row.chat, row.unread, row.text.as_str()),
        (PERSON, 5, "текст 10")
    );
    // Для чату з однією людиною автор зрозумілий і так.
    assert_eq!(row.author, "");
}
