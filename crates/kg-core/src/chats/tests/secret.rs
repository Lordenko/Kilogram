//! Секретний чат між двома ядрами: справжній протокол, справжні бази, а сервер між ними — цей
//! файл. Він губить, переставляє й повторює, і вміє саме те, що й справжній: переносити.

use std::collections::VecDeque;

use grammers_crypto::dh::TELEGRAM_PRIME;
use grammers_tl_types::{Serializable, enums, types};
use kg_ipc::{SecretInfo, SecretStage};
use kg_store::RingKey;
use kg_store::chats::{SecretNews, secret_id, secret_number};

use super::*;
use crate::net::Parcel;

const A: usize = 0;
const B: usize = 1;
/// Номери людей: кожен знає іншого.
const PEOPLE: [i64; 2] = [71, 72];

struct Side {
    base: Base,
    works: VecDeque<SecretWork>,
    tell: Vec<ToUi>,
    qts: i32,
    /// Щоб числа повідомлень двох сторін не збігались.
    friend: i64,
}

struct World {
    sides: [Side; 2],
    now: i32,
    /// g_a запрошення, доки його не прийняли.
    g_a: Vec<u8>,
    /// Листи, які сервер узяв, а віддасть потім.
    held: Option<Vec<(usize, Change)>>,
}

fn side(friend: i64) -> Side {
    let mut base = base();
    let key = RingKey {
        root: &[1; 32],
        chip: Some(&[2; 32]),
    };
    let ring = base.db.create_ring(key, &mut OsEntropy, &base.arena);
    base.ring = Some(ring.unwrap());
    base.apply(vec![peer(friend, ChatKind::Person, peer_flags::WRITE)]);
    // Секретний чат починають зі звичайного.
    base.filled(friend, 1..2, 1);
    Side {
        base,
        works: VecDeque::new(),
        tell: Vec::new(),
        qts: 1,
        friend,
    }
}

impl Side {
    fn take(&mut self, answer: Answer) {
        for work in answer.works {
            match work {
                Work::Secret(work) => self.works.push_back(work),
                // Про секретний чат серверу немає чого сказати більше.
                _ => panic!("звичайна робота"),
            }
        }
        self.tell.extend(answer.tell);
    }

    fn ask(&mut self, ask: Ask, now: i32) {
        self.base.random += 1;
        let random = self.base.random * 1_000 + self.friend;
        let mut chats = self.base.db.chats(1, self.base.ring.as_ref());
        let answer = self.base.book.ask(&mut chats, ask, Stamp { now, random });
        self.take(answer.unwrap());
    }

    fn hear(&mut self, change: Change, now: i32) {
        let mut changes = vec![change];
        if matches!(changes[0], Change::Secret(SecretNews::Letter(_))) {
            self.qts += 1;
            let state = SyncState {
                pts: 1,
                qts: self.qts,
                date: 1,
                seq: 1,
            };
            changes.insert(0, Change::State(state));
        }
        let mut chats = self.base.db.chats(1, self.base.ring.as_ref());
        let answer = self.base.book.apply(&mut chats, &changes, now).unwrap();
        self.take(answer);
    }

    /// Профіль заблоковано й відкрито знову: пам'яті немає, лишилась база.
    fn reopen(&mut self, now: i32) {
        self.works.clear();
        self.base.book = Book::new(self.base.arena.clone());
        let mut chats = self.base.db.chats(1, self.base.ring.as_ref());
        let reads = chats.snapshot().unwrap().reads;
        for work in self.base.book.unanswered(&mut chats, &reads, now) {
            if let Work::Secret(work) = work {
                self.works.push_back(work);
            }
        }
    }

    fn info(&mut self, chat: i64) -> Option<SecretInfo> {
        let chats = self.base.db.chats(1, self.base.ring.as_ref());
        chats.secret(chat).unwrap().map(crate::secret::info)
    }

    fn stage(&mut self, chat: i64) -> Option<SecretStage> {
        self.info(chat).map(|info| info.stage)
    }

    fn shown(&mut self, chat: i64) -> Vec<Message> {
        let chats = self.base.db.chats(1, self.base.ring.as_ref());
        let Some(header) = chats.header(chat).unwrap() else {
            return Vec::new();
        };
        let rows = chats
            .older(chat.into(), None, 5_000, true)
            .unwrap()
            .messages;
        let view = View::new(&header, NOW);
        rows.iter().map(|row| view.message(row)).collect()
    }

    /// Тексти чату: чиї й які.
    fn texts(&mut self, chat: i64) -> Vec<(bool, String)> {
        let shown = self.shown(chat).into_iter();
        let shown = shown.filter(|m| m.content == Content::Text);
        shown.map(|m| (m.out, m.text)).collect()
    }

    fn last(&mut self, chat: i64) -> Message {
        self.shown(chat).pop().unwrap()
    }

    fn refusals(&mut self) -> Vec<ChatRefusal> {
        let tell = std::mem::take(&mut self.tell);
        let refused = tell.into_iter().filter_map(|told| match told {
            ToUi::ChatRefused { why, .. } => Some(why),
            _ => None,
        });
        refused.collect()
    }
}

fn chat_news(chat: impl Into<enums::EncryptedChat>) -> Change {
    let chat: enums::EncryptedChat = chat.into();
    let (tl, date) = (chat.to_bytes(), 0);
    Change::Secret(SecretNews::Chat { tl, date })
}

fn letter(chat: i64, date: i32, parcel: Parcel) -> Change {
    let message = types::EncryptedMessage {
        random_id: parcel.random,
        chat_id: secret_id(chat).unwrap(),
        date,
        bytes: parcel.bytes,
        file: enums::EncryptedFile::Empty,
    };
    let message = enums::EncryptedMessage::from(message);
    Change::Secret(SecretNews::Letter(message.to_bytes()))
}

impl World {
    fn new() -> Self {
        Self {
            sides: [side(PEOPLE[B]), side(PEOPLE[A])],
            now: NOW,
            g_a: Vec::new(),
            held: None,
        }
    }

    /// Разом із відкритим чатом.
    fn open() -> (Self, i64) {
        let mut world = Self::new();
        world.ask(A, Ask::StartSecret(PEOPLE[B]));
        world.settle();
        let chat = world.invited();
        world.ask(B, Ask::AcceptSecret(chat));
        world.settle();
        for side in &mut world.sides {
            assert_eq!(side.stage(chat), Some(SecretStage::Open));
        }
        (world, chat)
    }

    fn invited(&self) -> i64 {
        let ready = self.sides[A].tell.iter().find_map(|told| match told {
            ToUi::SecretReady { with, chat } => Some((*with, *chat)),
            _ => None,
        });
        let (with, chat) = ready.unwrap();
        assert_eq!(with, PEOPLE[B]);
        chat
    }

    fn ask(&mut self, who: usize, ask: Ask) {
        self.sides[who].ask(ask, self.now);
    }

    fn send(&mut self, who: usize, chat: i64, text: &str) {
        self.ask(who, super::send(chat, 0, text));
    }

    fn hear(&mut self, who: usize, change: Change) {
        self.sides[who].hear(change, self.now);
    }

    /// Доки є що нести.
    fn settle(&mut self) {
        while let Some(who) = [A, B]
            .into_iter()
            .find(|w| !self.sides[*w].works.is_empty())
        {
            let work = self.sides[who].works.pop_front().unwrap();
            self.serve(who, work);
        }
    }

    fn serve(&mut self, who: usize, work: SecretWork) {
        self.now += 1;
        let (other, date) = (1 - who, self.now);
        match work {
            SecretWork::Group(version) => {
                let known = version == 1;
                let p = if known {
                    Vec::new()
                } else {
                    TELEGRAM_PRIME.to_vec()
                };
                let news = SecretNews::Group {
                    version: 1,
                    g: 3,
                    p,
                    random: vec![5; 256],
                };
                self.hear(who, Change::Secret(news));
            }
            SecretWork::Request { chat, user, g_a } => {
                assert_eq!(user, PEOPLE[other]);
                let id = secret_id(chat).unwrap();
                self.g_a.clone_from(&g_a);
                let (access_hash, admin_id, participant_id) = (8, PEOPLE[who], user);
                let waiting = types::EncryptedChatWaiting {
                    id,
                    access_hash,
                    date,
                    admin_id,
                    participant_id,
                };
                self.hear(who, chat_news(waiting));
                let asked = types::EncryptedChatRequested {
                    folder_id: None,
                    id,
                    access_hash,
                    date,
                    admin_id,
                    participant_id,
                    g_a,
                };
                self.hear(other, chat_news(asked));
            }
            SecretWork::Accept { chat, g_b, key } => {
                let ready = |g_a_or_b| types::EncryptedChat {
                    id: secret_id(chat).unwrap(),
                    access_hash: 8,
                    date,
                    admin_id: PEOPLE[other],
                    participant_id: PEOPLE[who],
                    g_a_or_b,
                    key_fingerprint: key,
                };
                self.hear(other, chat_news(ready(g_b)));
                let g_a = self.g_a.clone();
                self.hear(who, chat_news(ready(g_a)));
            }
            SecretWork::Discard { chat, for_all } => {
                let closed = types::EncryptedChatDiscarded {
                    history_deleted: for_all,
                    id: secret_id(chat).unwrap(),
                };
                self.hear(who, Change::Secret(SecretNews::Left(chat)));
                self.hear(other, chat_news(closed));
            }
            SecretWork::Send(parcel) => {
                let (chat, number) = (parcel.chat, parcel.number);
                let sent = SecretNews::Sent { chat, number, date };
                self.hear(who, Change::Secret(sent));
                let news = letter(chat, date, parcel);
                match &mut self.held {
                    Some(held) => held.push((other, news)),
                    None => self.hear(other, news),
                }
            }
            SecretWork::Read {
                chat,
                upto,
                date: at,
            } => {
                self.hear(who, Change::ReadTold { chat, upto });
                let news = SecretNews::Read {
                    chat,
                    upto: at,
                    date,
                };
                self.hear(other, Change::Secret(news));
            }
            // Поки ця робота чекала, могло прийти ще.
            SecretWork::Received(qts) => assert!(qts <= self.sides[who].qts),
        }
    }
}

fn said(texts: &[(bool, &str)]) -> Vec<(bool, String)> {
    texts.iter().map(|(o, t)| (*o, (*t).to_owned())).collect()
}

#[test]
fn two_cores_agree_and_talk() {
    let mut world = World::new();
    world.ask(A, Ask::StartSecret(PEOPLE[B]));
    world.settle();
    let chat = world.invited();
    let [a, b] = &mut world.sides;
    assert_eq!(a.stage(chat), Some(SecretStage::Waiting));
    assert_eq!(b.stage(chat), Some(SecretStage::Invited));
    assert!(a.last(chat).content == Content::SecretInvite && a.last(chat).out);
    assert!(!b.last(chat).out && b.info(chat).unwrap().print.is_empty());

    // Доки не прийняли, писати нікуди.
    world.send(A, chat, "зарано");
    assert_eq!(world.sides[A].refusals(), [ChatRefusal::Forbidden]);

    world.ask(B, Ask::AcceptSecret(chat));
    world.settle();
    let prints = [A, B].map(|who| world.sides[who].info(chat).unwrap().print);
    assert!(prints[0].len() == 36 && prints[0] == prints[1]);

    world.send(A, chat, "привіт");
    assert!(world.sides[A].last(chat).delivery == Delivery::Pending);
    world.settle();
    assert!(world.sides[A].last(chat).delivery == Delivery::Sent);
    let id = world.sides[B].last(chat).id;
    world.ask(B, super::send(chat, id, "і тобі"));
    world.settle();
    assert_eq!(
        world.sides[A].texts(chat),
        said(&[(true, "привіт"), (false, "і тобі")])
    );
    let answer = world.sides[A].last(chat);
    assert!(answer.reply.unwrap().text == "привіт");
    assert!(answer.can_revoke && !answer.can_delete && !answer.can_edit);
}

/// Відкрити, погортати й відкрити біля повідомлення — без жодного питання серверу: `Side::take`
/// падає на звичайній роботі.
#[test]
fn history_never_asks_the_server() {
    let (mut world, chat) = World::open();
    world.ask(A, open(chat, 0));
    for n in 0..120 {
        world.send(B, chat, &format!("{n}"));
    }
    world.settle();
    world.ask(A, Ask::Close);
    for at in [0, 5, 9_999] {
        world.ask(A, open(chat, at));
    }
    let (from, newer) = (60, false);
    world.ask(A, Ask::Page { chat, from, newer });
    let header = world.sides[A].tell.iter().find_map(|told| match told {
        ToUi::Chat(info) => Some(info),
        _ => None,
    });
    assert_eq!(header.unwrap().kind, ChatKind::Secret);
    assert!(world.sides[A].works.is_empty());
}

/// Загублене допитуються, переставлене чекає своєї черги, повторене відкидають.
#[test]
fn lost_and_shuffled_letters_come_in_order() {
    let (mut world, chat) = World::open();
    world.held = Some(Vec::new());
    for n in 0..8 {
        world.send(A, chat, &format!("{n}"));
    }
    world.settle();
    let mut held = world.held.take().unwrap();
    held.remove(3);
    held.remove(0);
    held.reverse();
    let again = held[0].clone();
    held.push(again);
    for (who, news) in held {
        world.hear(who, news);
    }
    world.settle();
    let all: Vec<_> = (0..8).map(|n| (false, n.to_string())).collect();
    assert_eq!(world.sides[B].texts(chat), all);
    assert_eq!(world.sides[B].stage(chat), Some(SecretStage::Open));
}

/// Блокування посеред кожного кроку: усе, що сказано, але не дійшло, лежить у базі.
#[test]
fn locking_at_any_step_loses_nothing() {
    let mut world = World::new();
    world.ask(A, Ask::StartSecret(PEOPLE[B]));
    let group = world.sides[A].works.pop_front().unwrap();
    world.serve(A, group);
    let chat = world.invited();
    let asked = world.sides[A].works[0].clone();
    assert!(matches!(asked, SecretWork::Request { .. }));
    let now = world.now;
    world.sides[A].reopen(now);
    // Той самий секрет, а не новий: перша спроба могла дійти.
    assert!(world.sides[A].works == [asked]);
    world.settle();

    world.ask(B, Ask::AcceptSecret(chat));
    let group = world.sides[B].works.pop_front().unwrap();
    world.serve(B, group);
    let agreed = world.sides[B].works[0].clone();
    assert!(matches!(agreed, SecretWork::Accept { .. }));
    let now = world.now;
    world.sides[B].reopen(now);
    assert!(world.sides[B].works == [agreed]);
    world.settle();

    world.send(A, chat, "перше");
    world.send(A, chat, "друге");
    let sent = world.sides[A].works.clone();
    let now = world.now;
    world.sides[A].reopen(now);
    assert!(world.sides[A].works == sent);
    world.settle();
    let id = world.sides[B].last(chat).id;
    world.ask(B, Ask::Read { chat, id });
    let read = world.sides[B].works.clone();
    assert!(matches!(read[0], SecretWork::Read { .. }));
    let now = world.now;
    world.sides[B].reopen(now);
    assert!(world.sides[B].works == read);
    world.settle();
    world.sides[B].reopen(now);
    assert!(world.sides[B].works.is_empty());
    assert_eq!(
        world.sides[B].texts(chat),
        said(&[(false, "перше"), (false, "друге")])
    );
}

/// Наш лист про згоду дійшов, а відповідь на нього — ні: про це каже й сам сервер, і перше ж
/// повідомлення.
#[test]
fn a_lost_agreement_is_not_a_lost_chat() {
    for told in [true, false] {
        let mut world = World::new();
        world.ask(A, Ask::StartSecret(PEOPLE[B]));
        world.settle();
        let chat = world.invited();
        world.ask(B, Ask::AcceptSecret(chat));
        let group = world.sides[B].works.pop_front().unwrap();
        world.serve(B, group);
        let Some(SecretWork::Accept { g_b, key, .. }) = world.sides[B].works.pop_front() else {
            panic!("не згода");
        };
        let ready = types::EncryptedChat {
            id: secret_id(chat).unwrap(),
            access_hash: 8,
            date: NOW,
            admin_id: PEOPLE[A],
            participant_id: PEOPLE[B],
            g_a_or_b: g_b,
            key_fingerprint: key,
        };
        world.hear(A, chat_news(ready));
        if told {
            world.hear(B, Change::Secret(SecretNews::Accepted(chat)));
        }
        world.send(A, chat, "чути?");
        world.settle();
        assert_eq!(world.sides[B].stage(chat), Some(SecretStage::Open));
        assert_eq!(world.sides[B].texts(chat), said(&[(false, "чути?")]));
    }
}

#[test]
fn deleting_reaches_the_other_side() {
    let (mut world, chat) = World::open();
    world.send(A, chat, "зайве");
    world.send(B, chat, "лишиться");
    world.settle();
    let shown = world.sides[A].shown(chat);
    let id = shown.iter().find(|m| m.text == "зайве").unwrap().id;
    let for_all = true;
    world.ask(A, Ask::Delete { chat, id, for_all });
    world.settle();
    assert_eq!(world.sides[A].texts(chat), said(&[(false, "лишиться")]));
    assert_eq!(world.sides[B].texts(chat), said(&[(true, "лишиться")]));

    // Ще не надіслане: під його номером іде порожнє, а сам текст — ні.
    world.held = Some(Vec::new());
    world.send(A, chat, "передумав");
    let was = world.sides[A].works.pop_back().unwrap();
    let id = world.sides[A].last(chat).id;
    world.ask(A, Ask::Delete { chat, id, for_all });
    let works = world.sides[A].works.clone();
    let (SecretWork::Send(was), SecretWork::Send(blank)) = (was, &works[0]) else {
        panic!("не пакети");
    };
    assert_eq!((was.number, was.random), (blank.number, blank.random));
    assert!(blank.service && was.bytes != blank.bytes);
    let now = world.now;
    world.sides[A].reopen(now);
    assert_eq!(world.sides[A].works.len(), works.len());
    world.settle();
    for (who, news) in world.held.take().unwrap() {
        world.hear(who, news);
    }
    world.settle();
    assert_eq!(world.sides[B].texts(chat), said(&[(true, "лишиться")]));
    assert_eq!(world.sides[B].stage(chat), Some(SecretStage::Open));
}

#[test]
fn the_timer_runs_from_reading_on_both_sides() {
    let (mut world, chat) = World::open();
    let seconds = 60;
    world.ask(A, Ask::SecretTimer { chat, seconds });
    world.settle();
    for side in &mut world.sides {
        assert_eq!(side.info(chat).unwrap().timer, 60);
        let note = side.last(chat);
        assert!(note.content == Content::TimerChanged && note.detail == "60");
    }
    world.send(B, chat, "зникне");
    world.settle();
    let expire = |world: &mut World, who: usize, now: i32| {
        let base = &mut world.sides[who].base;
        let mut chats = base.db.chats(1, base.ring.as_ref());
        base.book.expire(&mut chats, now).unwrap();
    };
    // Не прочитане чекає скільки завгодно.
    for who in [A, B] {
        expire(&mut world, who, i32::MAX - 1);
        assert_eq!(world.sides[who].texts(chat).len(), 1);
    }
    let id = world.sides[A].last(chat).id;
    world.ask(A, Ask::Read { chat, id });
    world.settle();
    let read = world.now;
    for who in [A, B] {
        expire(&mut world, who, read + 50);
        assert_eq!(world.sides[who].texts(chat).len(), 1);
        expire(&mut world, who, read + 61);
        assert!(world.sides[who].texts(chat).is_empty());
    }
}

#[test]
fn a_refused_message_fails_but_the_chat_goes_on() {
    let (mut world, chat) = World::open();
    world.send(A, chat, "не візьмуть");
    let Some(SecretWork::Send(parcel)) = world.sides[A].works.pop_front() else {
        panic!("не пакет");
    };
    let number = parcel.number;
    let refused = SecretNews::Refused { chat, number };
    world.hear(A, Change::Secret(refused.clone()));
    assert!(world.sides[A].last(chat).delivery == Delivery::Failed);
    world.settle();
    world.send(A, chat, "наступне");
    world.settle();
    assert_eq!(world.sides[B].texts(chat), said(&[(false, "наступне")]));

    let shown = world.sides[A].shown(chat);
    let id = shown.iter().find(|m| m.text == "не візьмуть").unwrap().id;
    world.ask(A, Ask::Retry { chat, id });
    world.settle();
    assert_eq!(
        world.sides[B].texts(chat),
        said(&[(false, "наступне"), (false, "не візьмуть")])
    );
    assert_eq!(world.sides[A].texts(chat).len(), 2);

    // Не взяли й порожнього — чат мертвий, і мовчати про це не можна.
    world.send(A, chat, "ще");
    world.hear(
        A,
        Change::Secret(SecretNews::Refused {
            chat,
            number: number + 2,
        }),
    );
    world.sides[A].works.clear();
    world.hear(
        A,
        Change::Secret(SecretNews::Refused {
            chat,
            number: number + 2,
        }),
    );
    assert_eq!(world.sides[A].stage(chat), Some(SecretStage::Closed));
    assert!(matches!(
        world.sides[A].works[0],
        SecretWork::Discard { .. }
    ));
}

/// Сервер може підкинути що завгодно: сміття чат переживає, а чужий ключ його закриває.
#[test]
fn garbage_is_ignored_and_a_wrong_key_closes() {
    let (mut world, chat) = World::open();
    for bytes in [Vec::new(), vec![1; 7], vec![0; 24], vec![9; 400]] {
        let parcel = Parcel {
            chat,
            number: 0,
            random: 1,
            service: false,
            bytes,
        };
        world.hear(B, letter(chat, NOW, parcel));
    }
    world.hear(B, Change::Secret(SecretNews::Letter(vec![1, 2, 3])));
    let (tl, date) = (vec![4; 40], 0);
    world.hear(B, Change::Secret(SecretNews::Chat { tl, date }));
    world.settle();
    world.send(A, chat, "живі");
    world.settle();
    assert_eq!(world.sides[B].texts(chat), said(&[(false, "живі")]));

    let mut world = World::new();
    world.ask(A, Ask::StartSecret(PEOPLE[B]));
    world.settle();
    let chat = world.invited();
    let stranger = types::EncryptedChat {
        id: secret_id(chat).unwrap(),
        access_hash: 8,
        date: NOW,
        admin_id: PEOPLE[A],
        participant_id: PEOPLE[B],
        g_a_or_b: world.g_a.clone(),
        key_fingerprint: 1,
    };
    world.hear(A, chat_news(stranger));
    assert_eq!(world.sides[A].stage(chat), Some(SecretStage::Closed));
    assert!(matches!(
        world.sides[A].works[0],
        SecretWork::Discard { .. }
    ));
}

/// Лист у чат, якого тут немає: співрозмовник має це побачити, але одного разу на партію досить.
#[test]
fn letters_to_nowhere_close_the_chat_once() {
    let mut world = World::new();
    let chat = secret_number(500);
    let parcel = |random| Parcel {
        chat,
        number: 0,
        random,
        service: false,
        bytes: vec![1; 300],
    };
    let base = &mut world.sides[A].base;
    let changes = [letter(chat, NOW, parcel(1)), letter(chat, NOW, parcel(2))];
    let mut chats = base.db.chats(1, base.ring.as_ref());
    let answer = base.book.apply(&mut chats, &changes, NOW).unwrap();
    let discard = SecretWork::Discard {
        chat,
        for_all: false,
    };
    assert!(answer.works == [Work::Secret(discard)]);
}

#[test]
fn invitations_have_a_limit() {
    let mut world = World::new();
    for id in 1..=25 {
        let asked = types::EncryptedChatRequested {
            folder_id: None,
            id,
            access_hash: 8,
            date: NOW,
            admin_id: PEOPLE[B],
            participant_id: PEOPLE[A],
            g_a: vec![7; 256],
        };
        world.hear(A, chat_news(asked));
    }
    assert_eq!(
        world.sides[A].stage(secret_number(20)),
        Some(SecretStage::Invited)
    );
    assert_eq!(world.sides[A].stage(secret_number(21)), None);
    assert_eq!(world.sides[A].works.len(), 5);

    // Відхилене зникає, і місце звільняється.
    let chat = secret_number(3);
    let (forget, for_all) = (false, false);
    world.ask(
        A,
        Ask::CloseSecret {
            chat,
            forget,
            for_all,
        },
    );
    assert_eq!(world.sides[A].stage(chat), None);
    assert!(world.sides[A].shown(chat).is_empty());
}

#[test]
fn closing_leaves_history_unless_asked() {
    let (mut world, chat) = World::open();
    world.send(A, chat, "пам'ять");
    world.settle();
    let (forget, for_all) = (false, false);
    world.ask(
        A,
        Ask::CloseSecret {
            chat,
            forget,
            for_all,
        },
    );
    world.settle();
    for side in &mut world.sides {
        assert_eq!(side.stage(chat), Some(SecretStage::Closed));
        assert_eq!(side.texts(chat).len(), 1);
        // У закритому видаляють лише в себе.
        let last = side.last(chat);
        assert!(last.can_delete && !last.can_revoke);
    }
    world.send(B, chat, "пізно");
    assert_eq!(world.sides[B].refusals(), [ChatRefusal::Forbidden]);
    let forget = true;
    world.ask(
        B,
        Ask::CloseSecret {
            chat,
            forget,
            for_all,
        },
    );
    assert_eq!(world.sides[B].stage(chat), None);
    assert_eq!(world.sides[A].texts(chat).len(), 1);

    let (mut world, chat) = World::open();
    world.send(A, chat, "без сліду");
    world.settle();
    let for_all = true;
    world.ask(
        A,
        Ask::CloseSecret {
            chat,
            forget,
            for_all,
        },
    );
    world.settle();
    for side in &mut world.sides {
        assert_eq!(side.stage(chat), None);
        assert!(side.shown(chat).is_empty());
    }
}

/// Співрозмовник стер історію: чат на екрані порожніє, а не зникає.
#[test]
fn a_cleared_history_empties_the_open_chat() {
    let (mut world, chat) = World::open();
    world.send(A, chat, "було");
    world.settle();
    world.ask(B, open(chat, 0));
    let side = &mut world.sides[B];
    side.tell.clear();
    let mut chats = side.base.db.chats(1, side.base.ring.as_ref());
    let done = chats.with_secrets(&mut OsEntropy, |s| s.clear(chat));
    let (touched, ()) = done.unwrap();
    let answer = side.base.book.show_all(&chats, touched, NOW).unwrap();
    let left: Vec<_> = answer
        .tell
        .iter()
        .filter_map(|told| match told {
            ToUi::History(history) => Some((history.part, history.messages.len())),
            ToUi::ChatRefused { .. } => panic!("чат зник"),
            _ => None,
        })
        .collect();
    assert_eq!(left, [(Part::Opened, 0)]);
}

/// Ключ міняється сам, і старий іде в стирання.
#[test]
fn keys_change_and_old_ones_are_marked_for_erasure() {
    let (mut world, chat) = World::open();
    let print = world.sides[A].info(chat).unwrap().print;
    // Секрети самого обміну вже зайві.
    for n in 0..130 {
        world.send(n % 2, chat, &format!("{n}"));
        world.settle();
    }
    for side in &mut world.sides {
        assert_eq!(side.texts(chat).len(), 130);
        assert_eq!(side.stage(chat), Some(SecretStage::Open));
        assert!(side.base.db.has_dead_cells().unwrap());
        // Картинка для звірки — з першого ключа, і вона лишається.
        assert!(side.info(chat).unwrap().print == print);
    }
}

#[test]
fn without_a_ring_nothing_starts_and_nothing_breaks() {
    let mut world = World::new();
    world.sides[A].base.ring = None;
    world.ask(A, Ask::StartSecret(PEOPLE[B]));
    assert_eq!(world.sides[A].refusals(), [ChatRefusal::Failed]);
    let parcel = Parcel {
        chat: secret_number(1),
        number: 0,
        random: 1,
        service: false,
        bytes: vec![1; 300],
    };
    world.hear(A, letter(secret_number(1), NOW, parcel));
    // Серверу не кажемо, що отримали: воно не записане.
    assert!(world.sides[A].works.is_empty());
}

#[test]
fn a_group_that_never_comes_is_told_about() {
    let mut world = World::new();
    world.ask(A, Ask::StartSecret(PEOPLE[B]));
    let why = ChatRefusal::Offline;
    let told = vec![Told::NoGroup { why, wait: 0 }];
    let answer = world.sides[A].base.told(told);
    let refused = ToUi::ChatRefused {
        chat: PEOPLE[B],
        why,
        wait: 0,
        edit: 0,
    };
    assert!(answer.tell == [refused]);
    // Небезпечна група — теж відмова, а не чат на ній.
    world.sides[A].works.clear();
    world.ask(A, Ask::StartSecret(PEOPLE[B]));
    let news = SecretNews::Group {
        version: 2,
        g: 3,
        p: vec![0xff; 256],
        random: Vec::new(),
    };
    world.hear(A, Change::Secret(news));
    assert_eq!(world.sides[A].refusals(), [ChatRefusal::Failed]);
    world.sides[A].works.clear();
}

/// Прощання «в обох» переживає блокування: інакше в співрозмовника лишилось би все, а ми сказали б,
/// що стерто.
#[test]
fn a_goodbye_is_repeated_until_the_server_answers() {
    let (mut world, chat) = World::open();
    world.send(A, chat, "секрет");
    world.settle();
    let (forget, for_all) = (true, true);
    world.ask(
        A,
        Ask::CloseSecret {
            chat,
            forget,
            for_all,
        },
    );
    assert_eq!(world.sides[A].stage(chat), None);
    let goodbye = [SecretWork::Discard { chat, for_all }];
    for _ in 0..2 {
        let now = world.now;
        world.sides[A].reopen(now);
        assert!(world.sides[A].works == goodbye);
    }
    world.settle();
    assert!(world.sides[B].shown(chat).is_empty());
    let now = world.now;
    world.sides[A].reopen(now);
    assert!(world.sides[A].works.is_empty());
}

/// Група прийшла, а чат не записався: людина чекає на відповідь і мусить її отримати.
#[test]
fn a_chat_that_was_not_written_is_told_about() {
    let mut world = World::new();
    world.ask(A, Ask::StartSecret(PEOPLE[B]));
    let side = &mut world.sides[A];
    assert!(matches!(side.works.pop_front(), Some(SecretWork::Group(_))));
    let mut hog = Vec::new();
    while let Ok(buf) = side.base.arena.buf(64) {
        hog.push(buf);
    }
    let news = [Change::Secret(SecretNews::Group {
        version: 1,
        g: 3,
        p: TELEGRAM_PRIME.to_vec(),
        random: vec![5; 256],
    })];
    let mut chats = side.base.db.chats(1, side.base.ring.as_ref());
    assert!(side.base.book.apply(&mut chats, &news, NOW).is_err());
    drop(hog);
    let mut chats = side.base.db.chats(1, side.base.ring.as_ref());
    let answer = side.base.book.apply(&mut chats, &[], NOW).unwrap();
    side.take(answer);
    assert_eq!(side.refusals(), [ChatRefusal::Failed]);
}

/// Чернетка секретного чату не лягає ні в базу, ні на сервер (інваріант 16).
#[test]
fn a_draft_of_a_secret_chat_lives_in_memory() {
    let long = "я".repeat(4097);
    let (mut world, chat) = World::open();
    let text = "не для сервера";
    let draft = |text| {
        Ask::from(kg_ipc::TalkAsk::Draft {
            chat,
            topic: 0,
            reply: 0,
            marks: &[],
            text,
        })
    };
    let drafts = |side: &Side| {
        let drafts = side.tell.iter().filter_map(|told| match told {
            ToUi::Talk(kg_ipc::TalkNews::Draft(draft)) => Some(draft.text.clone()),
            _ => None,
        });
        drafts.collect::<Vec<_>>()
    };
    world.ask(A, draft(text));
    let side = &mut world.sides[A];
    assert!(side.works.is_empty());
    let chats = side.base.db.chats(1, side.base.ring.as_ref());
    assert!(chats.draft(chat.into()).unwrap().is_none());
    side.tell.clear();
    world.ask(A, open(chat, 0));
    assert_eq!(drafts(&world.sides[A]), [text]);
    let (view, first, count) = (ChatView::All, 0, 9);
    world.ask(A, Ask::List { view, first, count });
    let listed = world.sides[A].tell.iter().any(|told| match told {
        ToUi::Chats(list) => list.rows.iter().any(|row| row.draft == text),
        _ => false,
    });
    assert!(listed);
    // Надіслане робить її зайвою.
    world.send(A, chat, text);
    world.sides[A].tell.clear();
    world.ask(A, open(chat, 0));
    assert!(drafts(&world.sides[A]).is_empty());

    // Зайвого в пам'яті не тримаємо: ні задовгого, ні для чату, якого немає чи вже не стало.
    world.ask(A, draft(&long));
    assert_eq!(world.sides[A].refusals(), [ChatRefusal::TooLong]);
    world.ask(A, draft("ще не надіслане"));
    let (forget, for_all) = (true, false);
    let close = Ask::CloseSecret {
        chat,
        forget,
        for_all,
    };
    world.ask(A, close);
    assert!(world.sides[A].base.book.secret_draft(chat).is_empty());
    world.sides[A].tell.clear();
    world.ask(A, draft("запізніле"));
    assert_eq!(world.sides[A].refusals(), [ChatRefusal::Gone]);
    assert!(world.sides[A].base.book.secret_draft(chat).is_empty());
}

/// Ні закріпити, ні в архів, ні переслати: сервер секретного чату не знає й знати не мусить.
#[test]
fn a_secret_chat_is_not_named_to_the_server() {
    use kg_ipc::{Bare, ChatAct, FolderAsk, Numbers, PinAct, Places, TalkAsk};
    let (mut world, chat) = World::open();
    world.send(A, chat, "слово");
    world.settle();
    let id = world.sides[A].last(chat).id;
    let ids = Numbers::pack(&[id]);
    let chats = Places::pack(&[(chat, 0)]);
    let view = ChatView::All;
    let act = PinAct::Unpin;
    for ask in [
        TalkAsk::Arrange(ChatAct::Archive { chat, on: true }),
        TalkAsk::Arrange(ChatAct::Pin {
            view,
            chat,
            on: true,
        }),
        TalkAsk::Arrange(ChatAct::Join { chat, on: false }),
        TalkAsk::Pin { chat, id, act },
        TalkAsk::Forward {
            from: chat,
            to: PEOPLE[B],
            topic: 0,
            bare: Bare::Whole,
            ids: Numbers::new(&ids).unwrap(),
        },
        TalkAsk::Folders(FolderAsk::Save {
            id: 0,
            local: false,
            flags: 0,
            title: "Робота",
            emoticon: "",
            chats: Places::new(&chats).unwrap(),
        }),
    ] {
        world.sides[A].tell.clear();
        world.ask(A, ask.into());
        let side = &world.sides[A];
        assert!(side.works.is_empty());
        let refused = |told: &ToUi| matches!(told, ToUi::ChatRefused { .. });
        assert!(side.tell.iter().any(refused));
    }
}

/// Слова з секретного чату в запит до сервера не потрапляють: там не шукаємо взагалі.
#[test]
fn a_secret_chat_is_not_searched() {
    let (mut world, chat) = World::open();
    let ask = kg_ipc::SearchAsk::Start {
        search: 5,
        chat,
        topic: 0,
        filter: kg_ipc::SearchFilter::All,
        query: "слово",
    };
    world.sides[A].tell.clear();
    world.ask(A, kg_ipc::TalkAsk::Search(ask).into());
    let side = &world.sides[A];
    assert!(side.works.is_empty());
    let forbidden = |told: &ToUi| {
        matches!(told, ToUi::Talk(kg_ipc::TalkNews::Found(found))
            if found.trouble == Some(ChatRefusal::Forbidden))
    };
    assert!(side.tell.iter().any(forbidden));
}
