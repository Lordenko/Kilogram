//! На справжній зашифрованій базі: контейнер — у пам'яті, порожнє місце — нулі.

use std::collections::BTreeMap;

use kg_crypto::{GROUPS_PER_GIB, KEYRING_BODY_LEN, KeyringBody, Lane, OsEntropy, container_len};
use kg_secmem::Arena;
use kg_store::chats::{Dialog, Draft, Extra, Message as Row, Peer, Stirs, SyncState};
use kg_store::{Container, Database, Device, DeviceError, MediaId, Ring, Session};

use kg_ipc::TalkNews;

use super::*;
use crate::files::Label;

mod acts;
mod duty;
mod held;
mod reach;
mod scene;
mod secret;
mod stock;
mod talk;
mod warm;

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

const ARENA: usize = 128 * 1024;

fn arena() -> Arena {
    crate::test_arena(ARENA)
}

struct Base {
    db: Database,
    /// Кільце секретних чатів, якщо воно тут потрібне.
    ring: Option<Ring>,
    arena: Arena,
    book: Book,
    random: i64,
}

fn base() -> Base {
    let arena = arena();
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
        ring: None,
        book: Book::new(arena.clone()),
        arena,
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
            .apply(&mut self.db.chats(1, self.ring.as_ref()), &changes, NOW)
            .unwrap()
    }

    fn ask(&mut self, ask: Ask) -> Answer {
        self.random += 1;
        let random = self.random;
        self.book
            .ask(
                &mut self.db.chats(1, self.ring.as_ref()),
                ask,
                Stamp { now: NOW, random },
            )
            .unwrap()
    }

    fn told(&mut self, told: Vec<Told>) -> Answer {
        let mut chats = self.db.chats(1, self.ring.as_ref());
        self.book.told(&mut chats, told, NOW).unwrap()
    }

    /// Без того, про що питає кожна відкрита розмова.
    fn unanswered(&mut self) -> Vec<Work> {
        let works = self.all_unanswered().into_iter();
        works
            .filter(|work| !matches!(work, Work::Talk(_) | Work::Duty(_) | Work::Scene(_)))
            .collect()
    }

    fn all_unanswered(&mut self) -> Vec<Work> {
        self.book
            .unanswered(&mut self.db.chats(1, self.ring.as_ref()), &[], NOW)
            .0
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
            Change::AllPinned {
                chat,
                messages: Vec::new(),
            },
        ]);
    }
}

fn peer(id: i64, kind: ChatKind, flags: u32) -> Change {
    Change::Peer(Peer {
        id,
        hash: Some(1),
        face: None,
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
        topic: 0,
        marks: Vec::new(),
        origin: None,
        detail: String::new(),
        reply: None,
        quote: String::new(),
        edited: false,
        expires: None,
        flags: 0,
        file: None,
        extra: Extra::default(),
        tl: vec![1],
        album: None,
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

fn page(chat: i64, lo: i32, next: i32, ids: std::ops::Range<i32>) -> Change {
    let messages = ids.map(|id| row(chat, id)).collect();
    Change::Page {
        room: chat.into(),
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

/// Роботи без того, про що питає кожен відкритий чат: картки, реклами, реакцій.
fn plain(answer: &Answer) -> Vec<&Work> {
    let works = answer.works.iter();
    works.filter(|w| !matches!(w, Work::Duty(_))).collect()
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

fn open(chat: i64, at: i64) -> Ask {
    Ask::Open {
        room: chat.into(),
        at,
        peek: false,
    }
}

fn send(chat: i64, reply: i64, text: &str) -> Ask {
    Ask::Send {
        room: chat.into(),
        reply: reply.into(),
        quiet: false,
        text: text.into(),
        marks: Vec::new(),
    }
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
    assert!(plain(&answer).is_empty());
}

#[test]
fn a_chat_opens_at_the_first_unread() {
    let mut base = base();
    base.filled(PERSON, 1..250, 150);
    let answer = base.ask(open(PERSON, 0));
    let shown = history(&answer);
    assert_eq!(shown.at, 151);
    assert!(!shown.start && !shown.end);
    // Повна частина з кожного боку: цим UI замінює показане, коли в чат вертаються.
    assert_eq!(ids(&shown.messages), (101..202).collect::<Vec<i64>>());
    // Далі — по частині в кожен бік, доки не скінчиться.
    let ask = |from, newer| Ask::Page {
        chat: PERSON,
        from,
        newer,
    };
    let answer = base.ask(ask(201, true));
    let newer = history(&answer);
    assert_eq!(ids(&newer.messages), (202..250).collect::<Vec<i64>>());
    assert!(newer.end && newer.part == Part::Newer);
    let answer = base.ask(ask(101, false));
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
        room: PERSON.into(),
        from: 90,
        side: Side::Older,
        within: Within::Topic,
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
        room: CHANNEL.into(),
        lo: 490,
        next: 510,
        messages,
    }]);
    assert_eq!(history(&answer).at, 501);
}

#[test]
fn a_deleted_message_opens_its_neighbour_without_the_server() {
    let mut base = base();
    base.filled(PERSON, 1..100, 99);
    let ids = vec![50];
    base.apply(vec![Change::Deleted { channel: None, ids }]);
    let answer = base.ask(open(PERSON, 50));
    let shown = history(&answer);
    assert_eq!(shown.at, 51);
    assert!(shown.start && shown.end && shown.messages.len() == 98);
    assert!(plain(&answer).is_empty());

    // Останнього, біля якого стояли, вже немає: чи не прийшло щось новіше, знає лише сервер.
    let ids = vec![99];
    base.apply(vec![Change::Deleted { channel: None, ids }]);
    let answer = base.ask(open(PERSON, 99));
    assert_eq!(asked_page(&answer).side, Side::Around);

    // Довкола пропуск: видалене було не тут, а там, де історії ще немає.
    base.apply(vec![
        Change::Top(row(CHANNEL, 900)),
        dialog(CHANNEL, 900, 900, 0),
    ]);
    let answer = base.ask(open(CHANNEL, 899));
    assert_eq!(asked_page(&answer).side, Side::Around);
}

#[test]
fn what_was_unpinned_or_erased_is_told_when_the_chat_opens() {
    let mut base = base();
    base.filled(PERSON, 1..11, 10);
    let answer = base.ask(open(PERSON, 0));
    let draft = |news: &TalkNews| matches!(news, TalkNews::Draft(d) if d.text.is_empty());
    let pins = |news: &TalkNews| matches!(news, TalkNews::Pins(p) if p.total == 0);
    let told = |is: &dyn Fn(&TalkNews) -> bool| {
        let mut news = answer.tell.iter();
        news.any(|told| matches!(told, ToUi::Talk(news) if is(news)))
    };
    assert!(told(&draft) && told(&pins));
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
        room: PERSON.into(),
        from: 12,
        side: Side::Newer,
        within: Within::Topic,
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
    assert!(messages(&base.apply(vec![edited(PERSON, 4)])).is_empty());
}

#[test]
fn a_letter_goes_from_the_queue_to_its_number() {
    let mut base = base();
    base.filled(PERSON, 1..11, 10);
    base.ask(open(PERSON, 0));
    let answer = base.ask(send(PERSON, 4, "  привіт \n"));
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
    let answer = base.ask(send(PERSON, 0, "лист"));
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
        ids: vec![id],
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
    let send = |chat, text: &str| send(chat, 0, text);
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
                marks: Vec::new(),
            },
            forbidden,
        ),
        (
            Ask::Delete {
                chat: CHANNEL,
                ids: vec![2],
                for_all: true,
            },
            forbidden,
        ),
        (
            Ask::Delete {
                chat: CHANNEL,
                ids: vec![2],
                for_all: false,
            },
            forbidden,
        ),
        (
            Ask::Delete {
                chat: PERSON,
                ids: vec![77],
                for_all: true,
            },
            Some(ChatRefusal::Gone),
        ),
        (
            Ask::Delete {
                chat: PERSON,
                ids: vec![i64::MAX],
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
        lives: 0,
        chat,
        kind: ChatKind::code(kind),
        title: String::new(),
        flags,
        top: 9,
        read_in: 0,
        read_out: 0,
        unread: 0,
        stirs: Stirs::default(),
        marked: false,
        pinned: false,
        archived: false,
        muted: 0,
        face: 0,
    };
    let shown = |out, age, flags| Shown {
        replacing: false,
        id: 3,
        date: NOW - age,
        sender: PERSON,
        author: "Хтось".into(),
        face: 0,
        out,
        content: 0,
        text: "слова".into(),
        topic: 0,
        marks: Vec::new(),
        origin: None,
        detail: String::new(),
        reply: None,
        edited: false,
        flags,
        failed: false,
        file: None,
        extra: Extra::default(),
        album: None,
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
    // «Лише в себе» тут немає навіть для свого: сервер видалив би в усіх.
    assert_eq!(can(big(1), &mine), (true, true, false));
    assert_eq!(can(big(peer_flags::DELETE), &theirs), (false, true, false));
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
    assert!(plain(&base.ask(open(PERSON, 0))) == [&Work::Unmark(PERSON)]);
    base.apply(vec![Change::Marked {
        chat: PERSON,
        on: false,
    }]);
    assert!(plain(&base.ask(open(PERSON, 0))).is_empty());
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
                room: PERSON.into(),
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
                room: PERSON.into(),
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
    // Звертатись до нього ми ще вміємо, тож чи його справді немає, скаже сервер.
    let answer = base.ask(open(CHANNEL, 0));
    assert_eq!(refusal(&answer), None);
    assert!(answer.works.contains(&Work::Peek(vec![CHANNEL])));
    // Про невідомий питати нічого.
    let answer = base.ask(open(-1_000_000_000_099, 0));
    assert_eq!(refusal(&answer), Some(ChatRefusal::Gone));
    assert!(answer.works.is_empty());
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
            room: PERSON.into(),
            from: 0,
            side: Side::Older,
            within: Within::Topic,
        }
    );
    // Нова синхронізація про цю сторінку не знає.
    assert!(base.unanswered() == [Work::Page(asked_page(&answer))]);
    let page = asked_page(&answer);
    let wait = 30;
    let told = Told::NoPage {
        page,
        why: ChatRefusal::TooMany,
        wait,
    };
    let answer = base.told(vec![told.clone(), told]);
    assert_eq!(answer.tell.len(), 1);
    assert!(base.unanswered().is_empty());
}

#[test]
fn an_expired_message_disappears_from_the_screen() {
    let mut base = base();
    base.filled(PERSON, 1..4, 3);
    base.ask(open(PERSON, 0));
    let mut short = row(PERSON, 4);
    short.expires = Some(NOW + 5);
    base.apply(vec![Change::New(short)]);
    let mut expire = |now| base.book.expire(&mut base.db.chats(1, None), now).unwrap();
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
            room: PERSON.into(),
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
    let view = ChatView::All;
    let ask = |first, count| Ask::List { view, first, count };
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

/// Відкритий чат, від якого відомо лише середину: 40..=60, а останнє — 90.
fn in_the_middle(base: &mut Base) {
    base.apply(vec![
        Change::Top(row(PERSON, 90)),
        dialog(PERSON, 90, 90, 0),
        page(PERSON, 40, 61, 40..61),
    ]);
    let shown = base.ask(open(PERSON, 50));
    let shown = history(&shown);
    assert_eq!((shown.start, shown.end), (false, false));
    assert_eq!(ids(&shown.messages), (40..61).collect::<Vec<i64>>());
}

#[test]
fn both_sides_are_asked_and_answered_together() {
    let mut base = base();
    in_the_middle(&mut base);
    let ask = |from, newer| Ask::Page {
        chat: PERSON,
        from,
        newer,
    };
    let older = asked_page(&base.ask(ask(40, false)));
    let newer = asked_page(&base.ask(ask(60, true)));
    assert!(base.unanswered() == [Work::Page(older), Work::Page(newer)]);
    let answer = base.apply(vec![page(PERSON, 0, 40, 30..40)]);
    let shown = history(&answer);
    assert!(shown.part == Part::Older && shown.start && shown.messages.len() == 10);
    let answer = base.apply(vec![page(PERSON, 60, 91, 60..91)]);
    let shown = history(&answer);
    assert!(shown.part == Part::Newer && shown.end);
    assert_eq!(ids(&shown.messages), (61..91).collect::<Vec<i64>>());
    assert!(base.unanswered().is_empty());
}

/// Чат показано до кінця, а нове повідомлення прийшло з пропуском перед ним.
fn a_gap(base: &mut Base, changes: Vec<Change>) -> Page {
    base.filled(PERSON, 1..11, 10);
    base.ask(open(PERSON, 0));
    let answer = base.apply(changes);
    assert!(messages(&answer).is_empty());
    asked_page(&answer)
}

#[test]
fn a_page_nobody_asked_for_is_not_given_up() {
    let mut base = base();
    // Діру лишає втрачена різниця: сервер назвав лише останнє.
    let last = vec![Change::Top(row(PERSON, 20)), dialog(PERSON, 20, 20, 0)];
    let page = a_gap(&mut base, last);
    let refuse = |why, wait| vec![Told::NoPage { page, why, wait }];
    // UI про неї не знає: казати йому нічого, а сторінка чекає далі.
    let answer = base.told(refuse(ChatRefusal::TooMany, 30));
    assert!(answer.tell.is_empty() && answer.works == [Work::Page(page)]);
    assert!(base.unanswered() == [Work::Page(page)]);
    // Без терміну — не по колу: ні від сервера, ні від повної черги.
    let answer = base.told(refuse(ChatRefusal::TooMany, 0));
    assert!(answer.tell.is_empty() && answer.works.is_empty());
    // Наступне повідомлення питає про пропуск знову.
    let answer = base.apply(vec![Change::New(row(PERSON, 21))]);
    assert_eq!(asked_page(&answer), page);
}

#[test]
fn a_gap_without_messages_is_asked_once() {
    let mut base = base();
    // Останнього сервер більше не має, а нового не назвав.
    let asked = a_gap(&mut base, vec![dialog(PERSON, 20, 20, 0)]);
    let nothing = || {
        page(
            PERSON,
            asked.from,
            asked.from + 1,
            asked.from..asked.from + 1,
        )
    };
    let answer = base.apply(vec![nothing()]);
    assert!(history(&answer).end && answer.works.is_empty());
    for _ in 0..3 {
        assert!(base.apply(vec![nothing()]).works.is_empty());
    }
    let answer = base.apply(vec![Change::New(row(PERSON, 22))]);
    assert_eq!(asked_page(&answer).side, Side::Newer);
}

#[test]
fn unsent_messages_never_overflow_a_frame() {
    let mut base = base();
    base.filled(PERSON, 1..41, 40);
    let text = "€".repeat(TEXT_MAX);
    for _ in 0..100 {
        assert_eq!(base.ask(send(PERSON, 0, &text)).works.len(), 1);
    }
    let answer = base.ask(open(PERSON, 0));
    let shown = history(&answer);
    assert!(shown.end && shown.messages.len() > 40);
    let sizes = answer.tell.iter().map(|told| told.frame().unwrap().len());
    assert!(sizes.max().unwrap() <= kg_ipc::MAX_BODY);
    // Решта — одразу за частиною й у тому ж порядку.
    let rest = messages(&answer).into_iter();
    let all: Vec<i64> = shown.messages.iter().chain(rest).map(|m| m.id).collect();
    assert_eq!(all.len(), 140);
    let queued = &all[40..];
    assert!(queued[0] < 0 && queued.windows(2).all(|pair| pair[1] < pair[0]));
}

#[test]
fn many_deleted_messages_are_told_in_parts() {
    let mut base = base();
    base.filled(PERSON, 1..4, 3);
    base.ask(open(PERSON, 0));
    let ids = (1..=2500).collect();
    let deleted = Change::Deleted { channel: None, ids };
    base.apply(vec![Change::New(row(PERSON, 4))]);
    let answer = base.apply(vec![deleted]);
    let gone = answer.tell.iter().filter_map(|told| match told {
        ToUi::Gone { ids, .. } => Some(ids.len()),
        _ => None,
    });
    assert!(gone.clone().sum::<usize>() >= 4);
    assert!(gone.max().unwrap() <= GONE_MAX);
}

#[test]
fn a_refused_edit_names_its_message() {
    let mut base = base();
    base.filled(PERSON, 1..4, 3);
    let edit = |id| Ask::Edit {
        chat: PERSON,
        id,
        text: "нове".into(),
        marks: Vec::new(),
    };
    // Чуже й неіснуюче.
    for id in [3, 99] {
        let answer = base.ask(edit(id));
        let named = |told: &ToUi| matches!(told, ToUi::ChatRefused { edit, .. } if *edit == id);
        assert!(answer.tell.iter().all(named) && answer.tell.len() == 1);
    }
}

#[test]
fn a_quote_of_what_is_not_here_is_not_told() {
    let mut base = base();
    base.filled(PERSON, 10..14, 13);
    base.ask(open(PERSON, 0));
    let mut answer = row(PERSON, 14);
    answer.reply = Some(4);
    answer.quote = "цитата".into();
    let answer = base.apply(vec![Change::New(answer)]);
    let reply = messages(&answer)[0].reply.clone().unwrap();
    assert_eq!((reply.content, reply.text.as_str()), (None, ""));
}

#[test]
fn a_page_does_not_push_out_the_opening_of_a_chat() {
    let mut base = base();
    base.apply(vec![dialog(PERSON, 90, 90, 0)]);
    let answer = base.ask(open(PERSON, 0));
    assert!(history(&answer).messages.is_empty());
    let first = asked_page(&answer);
    // UI ще має старе вікно й просить від нього.
    for newer in [false, true] {
        let answer = base.ask(Ask::Page {
            chat: PERSON,
            from: 40,
            newer,
        });
        assert!(answer.tell.is_empty() && answer.works.is_empty());
    }
    assert!(base.unanswered() == [Work::Page(first)]);
    let answer = base.apply(vec![page(PERSON, 0, 91, 60..91)]);
    let shown = history(&answer);
    assert!(shown.part == Part::Opened && shown.end && shown.messages.len() == 31);
}

fn post(chat: i64, content: Content, text: &str) -> Ask {
    let envelope = Envelope {
        chat,
        topic: 0,
        reply: ReplyTo::default(),
        edit: 0,
        text: text.into(),
        once: None,
        quiet: false,
        later: 0,
        marks: Vec::new(),
    };
    let parcels = vec![parcel(content, 1)];
    Ask::Post { envelope, parcels }
}

fn parcel(content: Content, random: i64) -> Parcel {
    let once = content == Content::OneTime;
    Parcel {
        letter: Letter {
            content,
            name: "звіт.pdf".into(),
            size: 3,
            sides: (4, 3),
            seconds: if once { 10 } else { 0 },
            length: 0,
            wave: Vec::new(),
            cover: Vec::new(),
            label: Label::default(),
        },
        cargo: if once {
            Cargo::Once(vec![1, 2, 3])
        } else {
            Cargo::Stored(MediaId::from_raw(9).into())
        },
        random,
    }
}

/// Фото й файли — два альбоми; підпис і відповідь — по одному на все вибране.
#[test]
fn picked_files_become_albums() {
    let mut base = base();
    base.filled(PERSON, 1..11, 10);
    base.ask(open(PERSON, 0));
    let mut last = 0;
    let bold = kg_ipc::pack(
        "підпис",
        vec![kg_ipc::Mark::plain(kg_ipc::MarkKind::Bold, 0, 6)],
    )
    .0;
    let mut sent = |contents: &[Content]| {
        let parcels = contents.iter().map(|one| {
            last += 1;
            parcel(*one, last)
        });
        let (reply, text) = (7, "підпис".into());
        let answer = base.ask(Ask::Post {
            envelope: Envelope {
                edit: 0,
                chat: PERSON,
                topic: 0,
                reply: ReplyTo::from(reply),
                text,
                once: None,
                quiet: false,
                later: 0,
                marks: bold.clone(),
            },
            parcels: parcels.collect(),
        });
        let shown: Vec<_> = messages(&answer).iter().map(|m| m.album).collect();
        let works = answer.works.into_iter().map(|work| match work {
            Work::Send(out) => out,
            _ => panic!("not sent"),
        });
        (works.collect::<Vec<_>>(), shown)
    };
    let (works, shown) = sent(&[Content::File, Content::Photo, Content::File, Content::Photo]);
    let numbers: Vec<_> = works.iter().map(|out| out.random).collect();
    assert_eq!(numbers, [2, 4, 1, 3]);
    let albums: Vec<_> = works.iter().map(|out| out.album.unwrap()).collect();
    assert!(albums[0] == albums[1] && albums[2] == albums[3] && albums[0] != albums[2]);
    assert!(albums.iter().all(|album| *album < 0) && shown == albums);
    let texts: Vec<_> = works.iter().map(|out| out.text.as_str()).collect();
    assert_eq!(texts, ["підпис", "", "", ""]);
    // Оформлення — там само, де й підпис.
    let marks: Vec<_> = works.iter().map(|out| out.marks.is_empty()).collect();
    assert_eq!(marks, [false, true, true, true]);
    let replies: Vec<_> = works.iter().map(|out| out.reply).collect();
    assert_eq!(replies, [7, 7, 0, 0]);
    // Самі файли: підпис — під останнім.
    let (works, _) = sent(&[Content::File, Content::File]);
    let texts: Vec<_> = works.iter().map(|out| out.text.as_str()).collect();
    assert_eq!(texts, ["", "підпис"]);
    // Відео — разом із фото.
    let (works, _) = sent(&[Content::Video, Content::File, Content::Photo]);
    let albums: Vec<_> = works.iter().map(|out| out.album.is_some()).collect();
    assert_eq!(albums, [true, true, false]);
    // Одне — не альбом.
    let (works, shown) = sent(&[Content::Photo]);
    assert!(works[0].album.is_none() && works[0].text == "підпис" && shown == [0]);
}

/// Свій підпис — у кожного, а спільний не губиться: він там, де своїх немає.
#[test]
fn every_file_may_have_its_own_caption() {
    let mut base = base();
    base.filled(PERSON, 1..11, 10);
    base.ask(open(PERSON, 0));
    let mut last = 0;
    let mut sent = |contents: &[(Content, &str)], shared: &str| {
        let parcels = contents.iter().map(|(content, own)| {
            last += 1;
            let mut parcel = parcel(*content, last);
            parcel.letter.label = Label {
                spoiler: *content == Content::Photo,
                text: (*own).into(),
                marks: Vec::new(),
            };
            parcel
        });
        let parcels = parcels.collect();
        let Ask::Post { mut envelope, .. } = post(PERSON, Content::Photo, shared) else {
            panic!("not a post");
        };
        envelope.quiet = true;
        base.ask(Ask::Post { envelope, parcels })
    };
    let texts = |answer: &Answer| -> Vec<(String, bool, bool)> {
        let works = answer.works.iter().map(|work| match work {
            Work::Send(out) => {
                let hidden = out.load.as_ref().unwrap().spoiler;
                (out.text.clone(), hidden, out.quiet)
            }
            _ => panic!("not sent"),
        });
        works.collect()
    };
    let (photo, file) = (Content::Photo, Content::File);
    let one = |text: &str, hidden| (text.to_owned(), hidden, true);
    let answer = sent(&[(photo, "а"), (photo, ""), (file, "б")], "");
    assert_eq!(
        texts(&answer),
        [one("а", true), one("", true), one("б", false)]
    );
    // Відправник бачить своє теж схованим.
    let hidden: Vec<_> = messages(&answer)
        .iter()
        .map(|m| m.media.as_ref().unwrap().spoiler)
        .collect();
    assert_eq!(hidden, [true, true, false]);
    let answer = sent(&[(photo, "а"), (photo, "")], "спільний");
    assert_eq!(texts(&answer), [one("а", true), one("спільний", true)]);
    let answer = sent(&[(photo, "а"), (file, "б")], "зайвий");
    assert!(answer.works.is_empty() && answer.trouble().is_some());
}

#[test]
fn a_file_goes_with_or_without_a_caption() {
    let mut base = base();
    base.filled(PERSON, 1..11, 10);
    base.ask(open(PERSON, 0));
    let answer = base.ask(post(PERSON, Content::Photo, "  "));
    assert!(answer.trouble().is_none() && answer.once.is_none());
    let shown = messages(&answer)[0];
    let media = shown.media.as_ref().unwrap();
    assert!(media.kind.is_picture() && !media.save && (media.width, media.height) == (4, 3));
    let [Work::Send(out)] = answer.works.as_slice() else {
        panic!("not sent");
    };
    let load = out.load.as_ref().unwrap();
    assert!(out.text.is_empty() && load.media == Some(MediaId::from_raw(9)));
    // Номер у черзі — той, під яким повідомлення показано: за ним UI бачить, скільки пройшло.
    assert_eq!(-out.num, shown.id);
    let answer = base.ask(post(PERSON, Content::File, &"я".repeat(CAPTION_MAX + 1)));
    assert_eq!(answer.trouble(), Some(FileTrouble::Failed));
    assert!(answer.works.is_empty());
    base.filled(CHANNEL, 1..11, 10);
    let mut answer = base.ask(post(CHANNEL, Content::File, ""));
    assert_eq!(answer.trouble(), Some(FileTrouble::Forbidden));
    // Відмову скажуть файли, а решта відповіді від цього не губиться.
    let other = ToUi::SecretReady { with: 1, chat: 2 };
    answer.tell.push(other.clone());
    assert_eq!(answer.take_trouble(), Some(FileTrouble::Forbidden));
    assert!(answer.tell == [other] && answer.take_trouble().is_none());
}

#[test]
fn a_one_time_photo_goes_only_to_a_person_and_is_never_shown() {
    let mut base = base();
    base.filled(PERSON, 1..11, 10);
    base.ask(open(PERSON, 0));
    // Набране раніше вже могло стати чернеткою: підписом до одноразового воно її стирає (S124).
    let chats = &mut base.db.chats(1, base.ring.as_ref());
    let typed = Draft {
        quote: None,
        room: PERSON.into(),
        reply: 0,
        text: "підпис".into(),
        marks: Vec::new(),
        date: 5,
    };
    chats.set_draft(&typed).unwrap();
    assert_eq!(chats.snapshot().unwrap().drafts.len(), 1);
    let mut ask = post(PERSON, Content::OneTime, "підпис");
    if let Ask::Post { parcels, .. } = &mut ask {
        let letter = &mut parcels[0].letter;
        (letter.wave, letter.cover) = (vec![9; 63], vec![8; 40]);
    }
    let answer = base.ask(ask);
    let chats = base.db.chats(1, base.ring.as_ref());
    assert!(chats.draft(PERSON.into()).unwrap().is_none());
    let snapshot = chats.snapshot().unwrap();
    let (untold, kept) = (snapshot.drafts, &snapshot.outbox[0]);
    let [Work::Send(out), Work::Talk(TalkWork::Draft(empty))] = answer.works.as_slice() else {
        panic!("not sent");
    };
    let load = out.load.as_ref().unwrap();
    assert!(empty.text.is_empty() && untold == [empty.clone()]);
    // Серверу хвиля й кадр підуть, а в базі, як і підпису, їх немає.
    assert!(load.wave == [9; 63] && load.cover == [8; 40]);
    assert!(kept.random == out.random && kept.text.is_empty());
    let kept = kept.load.as_ref().unwrap();
    assert!(kept.wave.is_empty() && kept.cover.is_empty());
    assert!(load.media.is_none() && load.seconds == 10);
    assert!(answer.once == Some((out.random, vec![1, 2, 3])));
    assert!(messages(&answer)[0].media.is_none());
    // Голосове йде повз поле: набраного поруч воно не чіпає, хай і одноразове.
    let chats = &mut base.db.chats(1, base.ring.as_ref());
    chats.set_draft(&typed).unwrap();
    let mut voice = post(PERSON, Content::OneTime, "");
    if let Ask::Post { parcels, .. } = &mut voice {
        parcels[0].random = 2;
        let letter = &mut parcels[0].letter;
        (letter.sides, letter.length) = ((0, 0), 7);
    }
    let spoken = base.ask(voice);
    assert!(matches!(spoken.works.as_slice(), [Work::Send(_)]));
    let chats = base.db.chats(1, base.ring.as_ref());
    assert!(chats.draft(PERSON.into()).unwrap().is_some());
    // Підпис — теж вміст: серверу — так, а в базу й на екран — ні.
    assert!(out.text == "підпис" && messages(&answer)[0].text.is_empty());
    base.filled(GROUP, 1..11, 10);
    let answer = base.ask(post(GROUP, Content::OneTime, ""));
    assert_eq!(answer.trouble(), Some(FileTrouble::Forbidden));
    assert!(answer.once.is_none() && answer.works.is_empty());
}

#[test]
fn a_one_time_photo_opens_once() {
    let mut base = base();
    let mut secret = row(PERSON, 11);
    secret.content = Content::OneTime.code();
    secret.flags = message_flags::ONE_TIME | message_flags::OPENABLE;
    base.filled(PERSON, 1..11, 10);
    base.apply(vec![Change::New(secret)]);
    let answer = base.ask(open(PERSON, 0));
    let last = history(&answer).messages.last().unwrap();
    assert!(last.once == Once::Fresh && last.media.is_none());
    let answer = base.ask(Ask::Opened {
        chat: PERSON,
        id: 11,
    });
    assert!(answer.works == [Work::Opened(11)]);
    let shown = messages(&answer);
    assert!(shown.len() == 1 && shown[0].once == Once::Viewed);
    // Відкрите на іншому пристрої — так само.
    let told = |id| Change::Opened {
        ids: vec![id],
        date: Some(77),
    };
    for (id, flag, before) in [
        (12, message_flags::OPENABLE, Once::Fresh),
        (13, message_flags::WHOLE, Once::Foreign),
    ] {
        let mut secret = row(PERSON, id);
        secret.content = Content::OneTime.code();
        secret.flags = message_flags::ONE_TIME | flag;
        let answer = base.apply(vec![Change::New(secret)]);
        assert_eq!(messages(&answer)[0].once, before);
        let answer = base.apply(vec![told(id)]);
        assert_eq!(messages(&answer)[0].once, Once::Viewed);
    }
}

/// Прослухане чуже — вже не нове, і відправник про це дізнається; своє — лише за словом сервера.
#[test]
fn a_voice_is_heard_and_told_once() {
    let mut base = base();
    base.filled(PERSON, 1..11, 10);
    let mut voice = row(PERSON, 11);
    voice.content = Content::Voice.code();
    voice.flags = message_flags::UNHEARD;
    let mut ours = voice.clone();
    (ours.id, ours.out) = (12, true);
    base.apply(vec![Change::New(voice), Change::New(ours)]);
    base.ask(open(PERSON, 0));
    let heard = |id| Ask::Heard { chat: PERSON, id };
    let answer = base.ask(heard(11));
    let work = Work::Heard {
        chat: PERSON,
        id: 11,
    };
    assert!(answer.works == [work] && messages(&answer).len() == 1);
    for id in [11, 12, -3, i64::MAX] {
        assert!(base.ask(heard(id)).works.is_empty(), "{id}");
    }
}

/// `AUDIT.md` U28: своє «відкрито» людина бачить, лише коли його сказав сервер.
#[test]
fn our_one_time_photo_tells_when_it_was_opened() {
    let mut base = base();
    base.filled(PERSON, 1..11, 10);
    base.ask(open(PERSON, 0));
    let queued = base.ask(post(PERSON, Content::OneTime, ""));
    // Ще не дійшло: казати нічого.
    assert_eq!(messages(&queued)[0].once, Once::No);
    let mut ours = row(PERSON, 11);
    (ours.out, ours.content) = (true, Content::OneTime.code());
    ours.flags = message_flags::ONE_TIME | message_flags::WHOLE;
    ours.detail = String::new();
    let answer = base.apply(vec![Change::New(ours)]);
    assert_eq!(messages(&answer)[0].once, Once::Waiting);
    let answer = base.apply(vec![Change::Opened {
        ids: vec![11],
        date: Some(77),
    }]);
    let seen = &messages(&answer)[0];
    assert_eq!((seen.once, seen.detail.as_str()), (Once::Seen, "77"));
}

/// Невідоме — мовчки: рядок, записаний до появи позначок, не каже ні «відкрито», ні «ще ні».
#[test]
fn an_unknown_one_time_state_is_not_guessed() {
    let state = |secret, out, flags| once(Content::OneTime, secret, out, flags);
    for out in [false, true] {
        assert_eq!(state(false, out, message_flags::ONE_TIME), Once::No);
        assert_eq!(once(Content::Photo, false, out, u32::MAX), Once::No);
    }
    // У секретному чаті прапорців немає: вид вмісту знає лише запечатане.
    assert_eq!(state(true, false, 0), Once::Foreign);
}

#[test]
fn a_protected_file_is_shown_but_not_saved() {
    let mut base = base();
    base.filled(PERSON, 1..11, 10);
    let photo = |id, flags| {
        let mut photo = row(PERSON, id);
        let place = Remote::sample(50, 1000).encode().unwrap();
        photo.file = Some(chats::File { id: 50, place });
        photo.content = Content::Photo.code();
        photo.flags = flags;
        photo
    };
    base.apply(vec![
        Change::New(photo(11, 0)),
        Change::New(photo(12, message_flags::PROTECTED)),
    ]);
    let answer = base.ask(open(PERSON, 0));
    let shown = &history(&answer).messages;
    let media = |place: usize| shown[place].media.as_ref().unwrap();
    assert!(media(10).kind.is_picture() && media(10).save && media(10).size == 1000);
    assert!(media(11).kind.is_picture() && !media(11).save);
}

#[test]
fn a_caption_can_be_removed_but_a_text_cannot() {
    let mut base = base();
    base.filled(PERSON, 1..11, 10);
    let mut photo = row(PERSON, 11);
    (photo.out, photo.content) = (true, Content::Photo.code());
    let mut text = row(PERSON, 12);
    text.out = true;
    base.apply(vec![Change::New(photo), Change::New(text)]);
    let edit = |id, text: &str| Ask::Edit {
        chat: PERSON,
        id,
        text: text.into(),
        marks: Vec::new(),
    };
    assert!(matches!(
        base.ask(edit(11, " ")).works.as_slice(),
        [Work::Edit { id: 11, .. }]
    ));
    let long = "я".repeat(CAPTION_MAX + 1);
    assert_eq!(
        refusal(&base.ask(edit(11, &long))),
        Some(ChatRefusal::TooLong)
    );
    assert!(refusal(&base.ask(edit(12, " "))).is_some());
    assert!(refusal(&base.ask(edit(12, &long))).is_none());
}
