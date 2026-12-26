//! Секретний чат між двома ядрами: справжній протокол, справжні бази, а сервер між ними — цей
//! файл. Він губить, переставляє й повторює, і вміє саме те, що й справжній: переносити.

use std::collections::VecDeque;

use grammers_crypto::dh::TELEGRAM_PRIME;
use grammers_tl_types::{Deserializable, Serializable, enums, types};
use kg_crypto::{Entropy, KeyKind};
use kg_e2e::chat::{self as e2e, FileKey, FileNote, Kind};
use kg_ipc::{Once, SecretInfo, SecretStage};
use kg_store::chats::{SecretNews, secret_id, secret_number};
use kg_store::{Lock, RingKey};

use super::*;
use crate::net::Parcel;

const A: usize = 0;
const B: usize = 1;
/// Номери людей: кожен знає іншого.
const PEOPLE: [i64; 2] = [71, 72];

struct Side {
    base: Base,
    works: VecDeque<SecretWork>,
    /// Файли, які чекають на сервер, і ті, яких він уже не дістане.
    loads: VecDeque<Unloaded>,
    stopped: Vec<i64>,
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
        loads: VecDeque::new(),
        stopped: Vec::new(),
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
                Work::Cancel(random) => {
                    self.loads.retain(|load| load.random != random);
                    self.stopped.push(random);
                }
                // Про секретний чат серверу немає чого сказати більше.
                _ => panic!("звичайна робота"),
            }
        }
        self.loads.extend(answer.loads);
        self.tell.extend(answer.tell);
    }

    /// Файл у сховищі, під новим замком.
    fn stash(&self, content: &[u8]) -> Stash {
        let mut lock = Lock::default();
        OsEntropy.fill(&mut lock).unwrap();
        let mut keyring = [0; KEYRING_BODY_LEN];
        KeyringBody::init_empty(&mut keyring)
            .insert(KeyKind::MEDIA, 0, &[6; 32])
            .unwrap();
        let keys = KeyringBody::parse(&mut keyring).unwrap();
        let db = &self.base.db;
        let (len, arena) = (content.len() as u64, &self.base.arena);
        let upload = db.create_file(len, Some(&lock), &keys, &mut OsEntropy, arena);
        let mut upload = upload.unwrap().unwrap();
        upload.write(db, content).unwrap();
        let media = upload.finish(db).unwrap();
        Stash {
            media,
            lock: Some(lock),
        }
    }

    fn random(&mut self) -> i64 {
        self.base.random += 1;
        self.base.random * 1_000 + self.friend
    }

    /// Де файл повідомлення й чим його відкрити.
    fn file(&mut self, chat: i64, id: i64) -> Option<Remote> {
        let chats = self.base.db.chats(1, self.base.ring.as_ref());
        match chats.message(chat, id).unwrap().unwrap().file {
            Some(chats::Attached::There { file, .. }) => Remote::decode(file.id, &file.place),
            _ => None,
        }
    }

    fn ask(&mut self, ask: Ask, now: i32) {
        let random = self.random();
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
        self.loads.clear();
        self.base.book = Book::new(self.base.arena.clone());
        let mut chats = self.base.db.chats(1, self.base.ring.as_ref());
        let reads = chats.snapshot().unwrap().reads;
        let (works, loads) = self.base.book.unanswered(&mut chats, &reads, now);
        self.loads.extend(loads);
        for work in works {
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
    let file = parcel.file.as_deref().map(on_server);
    let message = types::EncryptedMessage {
        random_id: parcel.random,
        chat_id: secret_id(chat).unwrap(),
        date,
        bytes: parcel.bytes,
        file: file.unwrap_or(enums::EncryptedFile::Empty),
    };
    let message = enums::EncryptedMessage::from(message);
    Change::Secret(SecretNews::Letter(message.to_bytes()))
}

/// Довжина файла в цих тестах: не цілий блок.
const LEN: usize = 1_000;

/// Чим сервер запише вивантажений файл.
fn on_server(input: &[u8]) -> enums::EncryptedFile {
    let input = enums::InputEncryptedFile::from_bytes(input).unwrap();
    let (id, key_fingerprint) = match input {
        enums::InputEncryptedFile::Uploaded(file) => (file.id, file.key_fingerprint),
        enums::InputEncryptedFile::BigUploaded(file) => (file.id, file.key_fingerprint),
        _ => panic!("не вивантажений"),
    };
    types::EncryptedFile {
        id: id + 5_000,
        access_hash: 6,
        size: i64::try_from(LEN.next_multiple_of(16)).unwrap(),
        dc_id: 2,
        key_fingerprint,
    }
    .into()
}

impl World {
    /// Надсилає файли; сервер їх ще не має.
    fn post(&mut self, who: usize, chat: i64, contents: &[Content], text: &str) {
        self.post_marked(who, chat, contents, (text, Vec::new()));
    }

    fn post_marked(
        &mut self,
        who: usize,
        chat: i64,
        contents: &[Content],
        (text, marks): (&str, Vec<u8>),
    ) {
        let side = &mut self.sides[who];
        let parcels = contents.iter().map(|content| {
            let mut parcel = super::parcel(*content, side.random());
            parcel.letter.size = LEN as u64;
            if *content == Content::Voice {
                (parcel.letter.length, parcel.letter.wave) = (7, vec![5; 63]);
            }
            if *content != Content::OneTime {
                parcel.cargo = Cargo::Stored(side.stash(&[4; LEN]));
            }
            parcel
        });
        let parcels = parcels.collect();
        let (reply, text) = (ReplyTo::default(), text.to_owned());
        let envelope = Envelope {
            chat,
            topic: 0,
            reply,
            edit: 0,
            text,
            marks,
            once: None,
            quiet: false,
            later: 0,
        };
        self.ask(who, Ask::Post { envelope, parcels });
    }

    /// Файл, який чекав найдовше, вивантажено чи не вийшло.
    fn load(&mut self, who: usize, there: bool) -> Unloaded {
        let load = self.sides[who].loads.pop_front().unwrap();
        let upload = there.then_some(Uploaded {
            file: load.random,
            parts: 1,
            big: load.id % 2 == 0,
            thumb: None,
        });
        let (chat, id) = (load.chat, load.id);
        self.ask(who, Ask::Loaded { chat, id, upload });
        load
    }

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
                let file = parcel.file.as_deref().map(on_server);
                let sent = SecretNews::Sent {
                    chat,
                    number,
                    date,
                    file: file.map(|file| file.to_bytes()),
                };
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
    world.ask(
        A,
        Ask::Delete {
            chat,
            ids: vec![id],
            for_all,
        },
    );
    world.settle();
    assert_eq!(world.sides[A].texts(chat), said(&[(false, "лишиться")]));
    assert_eq!(world.sides[B].texts(chat), said(&[(true, "лишиться")]));

    // Ще не надіслане: під його номером іде порожнє, а сам текст — ні.
    world.held = Some(Vec::new());
    world.send(A, chat, "передумав");
    let was = world.sides[A].works.pop_back().unwrap();
    let id = world.sides[A].last(chat).id;
    world.ask(
        A,
        Ask::Delete {
            chat,
            ids: vec![id],
            for_all,
        },
    );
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
            file: None,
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
        file: None,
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
        file: None,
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

/// Файл доходить тим самим файлом: той самий ключ, та сама довжина, свій замок із кожного боку.
#[test]
fn files_reach_the_other_side() {
    let (mut world, chat) = World::open();
    let contents = [Content::File, Content::Photo, Content::Voice];
    world.post(A, chat, &contents, "підпис");
    // Доки файл не на сервері, пакета немає: у ньому мусить бути його номер.
    assert!(world.sides[A].works.is_empty() && world.sides[A].loads.len() == 3);
    // Написане після файла на нього не чекає.
    world.send(A, chat, "вже тут");
    world.settle();
    assert_eq!(world.sides[B].texts(chat), said(&[(false, "вже тут")]));
    for _ in 0..3 {
        world.load(A, true);
    }
    world.settle();
    let came = world.sides[B].shown(chat);
    let came: Vec<_> = came.iter().filter(|m| m.media.is_some()).collect();
    // Фото й голосові — раніше за файли, а підпис — при першому.
    let kinds: Vec<_> = came.iter().map(|m| (m.content, m.text.as_str())).collect();
    let expected = [
        (Content::Photo, "підпис"),
        (Content::Voice, ""),
        (Content::File, ""),
    ];
    assert!(kinds == expected);
    let media = |n: usize| came[n].media.as_ref().unwrap();
    assert!(media(0).kind == MediaKind::Picture && (media(0).width, media(0).height) == (4, 3));
    assert!(media(1).kind == MediaKind::Voice && media(1).seconds == 7);
    assert!(media(1).wave == [5; 63] && came[2].detail == "звіт.pdf");
    assert!(came.iter().all(|m| m.media.as_ref().unwrap().save));

    let ids: Vec<_> = came.iter().map(|m| m.id).collect();
    let sent = world.sides[A].shown(chat);
    let sent = sent.iter().filter(|m| m.media.is_some());
    let sent: Vec<_> = sent.map(|m| (m.id, m.delivery)).collect();
    for ((id, delivery), theirs) in sent.into_iter().zip(ids) {
        assert!(delivery == Delivery::Sent);
        let ours = world.sides[A].file(chat, id).unwrap();
        let theirs = world.sides[B].file(chat, theirs).unwrap();
        assert!(ours.is_there() && theirs.is_there() && ours.size == LEN as u64);
        assert!(ours.size == theirs.size && ours.file != theirs.file);
        // Номер у відкритій колонці — свій, а не серверний.
        assert!(ours.file < 0 && theirs.file < 0);
        let (ours, theirs) = (ours.keys.unwrap(), theirs.keys.unwrap());
        assert!(ours.file == theirs.file && ours.lock != theirs.lock);
    }
}

/// Блокування посеред вивантаження: після відкриття чекають ті самі файли.
#[test]
fn an_unloaded_file_survives_a_lock() {
    let (mut world, chat) = World::open();
    world.post(A, chat, &[Content::Photo, Content::Photo], "");
    let randoms = |side: &Side| side.loads.iter().map(|l| l.random).collect::<Vec<_>>();
    let before = randoms(&world.sides[A]);
    let now = world.now;
    world.sides[A].reopen(now);
    assert!(randoms(&world.sides[A]) == before && before.len() == 2);
    // Перший дійшов до пакета, але не до сервера: удруге його вивантажувати не треба.
    world.load(A, true);
    world.sides[A].reopen(now);
    assert_eq!(randoms(&world.sides[A]), before[1..]);
    let sends = |work: &&SecretWork| matches!(work, SecretWork::Send(p) if p.file.is_some());
    assert_eq!(world.sides[A].works.iter().filter(sends).count(), 1);
    world.load(A, true);
    // Запізніле слово про той самий файл — нічого не міняє.
    let (id, upload) = (1, None);
    world.ask(A, Ask::Loaded { chat, id, upload });
    world.settle();
    let came = world.sides[B].shown(chat);
    assert_eq!(came.iter().filter(|m| m.media.is_some()).count(), 2);
}

#[test]
fn a_file_that_failed_can_go_again() {
    let (mut world, chat) = World::open();
    world.post(A, chat, &[Content::File], "ось");
    let first = world.load(A, false);
    let shown = world.sides[A].last(chat);
    assert!(shown.delivery == Delivery::Failed && world.sides[A].works.is_empty());
    let id = shown.id;
    world.ask(A, Ask::Retry { chat, id });
    let again = world.load(A, true);
    assert!(again.random != first.random && again.stash == first.stash);
    // Двічі тим самим ключем нічого не шифрують.
    assert!(again.key != first.key);
    world.settle();
    let came = world.sides[B].last(chat);
    assert!(came.text == "ось" && came.content == Content::File && came.media.is_some());
    assert!(world.sides[A].last(chat).delivery == Delivery::Sent);
}

/// Замок файла лежав під коміркою чату, а та живе, доки живе чат: під новим таймером такий файл
/// відновився б після стирання (інваріант 16).
#[test]
fn a_file_from_before_the_timer_does_not_go_under_it() {
    let (mut world, chat) = World::open();
    world.post(A, chat, &[Content::File], "");
    world.load(A, false);
    let id = world.sides[A].last(chat).id;
    world.ask(A, Ask::SecretTimer { chat, seconds: 30 });
    world.settle();
    world.sides[A].tell.clear();
    world.ask(A, Ask::Retry { chat, id });
    assert_eq!(world.sides[A].refusals(), [ChatRefusal::Attach]);
    assert!(world.sides[A].loads.is_empty());
    // Вкладений уже під таймером повторити можна.
    world.post(A, chat, &[Content::File], "");
    world.load(A, false);
    let id = world.sides[A].last(chat).id;
    world.ask(A, Ask::Retry { chat, id });
    assert_eq!(world.sides[A].loads.len(), 1);
}

/// Зв'язку не було довго, і сервер забув вивантажене: файл іде знову сам, але лише раз.
#[test]
fn a_file_the_server_forgot_goes_again_once() {
    let (mut world, chat) = World::open();
    world.post(A, chat, &[Content::File], "ось");
    let lose = |world: &mut World| {
        let Some(SecretWork::Send(parcel)) = world.sides[A].works.pop_front() else {
            panic!("не пакет");
        };
        assert!(parcel.file.is_some());
        let number = parcel.number;
        world.hear(A, Change::Secret(SecretNews::Lost { chat, number }));
        // Номер іде порожнім: співрозмовник чекав би на нього вічно.
        let blank = world.sides[A].works.front();
        let blank = blank.is_some_and(
            |work| matches!(work, SecretWork::Send(p) if p.number == number && p.file.is_none()),
        );
        assert!(blank);
        world.settle();
    };
    let first = world.load(A, true);
    lose(&mut world);
    world.send(A, chat, "далі");
    world.settle();
    assert!(world.sides[A].last(chat).text == "далі" && world.sides[A].loads.len() == 1);
    let again = world.load(A, true);
    assert!(again.random != first.random && again.key != first.key && again.stash == first.stash);
    world.settle();
    let came = world.sides[B].shown(chat);
    let came: Vec<_> = came
        .iter()
        .map(|m| (m.text.as_str(), m.media.is_some()))
        .collect();
    assert!(came.ends_with(&[("далі", false), ("ось", true)]));
    let shown = world.sides[A].shown(chat);
    assert!(shown.iter().all(|m| m.delivery != Delivery::Pending));

    // Загубилось і вдруге: далі вирішує людина.
    world.post(A, chat, &[Content::File], "");
    for _ in 0..2 {
        world.load(A, true);
        lose(&mut world);
    }
    assert!(world.sides[A].last(chat).delivery == Delivery::Failed);
    assert!(world.sides[A].loads.is_empty());
}

/// Файл, для якого в застосунку співрозмовника немає запису, — невдача, а не вічне «надсилається».
#[test]
fn a_file_the_other_app_cannot_describe_fails() {
    let mut world = World::new();
    world.ask(A, Ask::StartSecret(PEOPLE[B]));
    world.settle();
    let chat = world.invited();
    // Що вміє співрозмовник, ще невідомо.
    world.held = Some(Vec::new());
    world.ask(B, Ask::AcceptSecret(chat));
    world.settle();
    let side = &mut world.sides[A];
    let mut parcel = super::parcel(Content::File, side.random());
    parcel.letter.size = 3 << 30;
    parcel.cargo = Cargo::Stored(side.stash(&[4; LEN]));
    let (reply, text, parcels) = (ReplyTo::default(), String::new(), vec![parcel]);
    let envelope = Envelope {
        chat,
        topic: 0,
        reply,
        edit: 0,
        text,
        marks: Vec::new(),
        once: None,
        quiet: false,
        later: 0,
    };
    world.ask(A, Ask::Post { envelope, parcels });
    world.load(A, true);
    assert!(world.sides[A].last(chat).delivery == Delivery::Failed);
    assert_eq!(world.sides[A].stage(chat), Some(SecretStage::Open));
    assert!(world.sides[A].works.is_empty());
}

/// Один файл із кількох зіпсовано: не йде жоден, інакше людина бачила б відмову, а половина пішла б.
#[test]
fn files_go_all_or_none() {
    let (mut world, chat) = World::open();
    let before = world.sides[A].shown(chat).len();
    let side = &mut world.sides[A];
    let parcels = [true, false].map(|locked| {
        let mut parcel = super::parcel(Content::File, side.random());
        parcel.letter.size = LEN as u64;
        let mut stash = side.stash(&[4; LEN]);
        stash.lock = stash.lock.filter(|_| locked);
        parcel.cargo = Cargo::Stored(stash);
        parcel
    });
    let (reply, text, parcels) = (ReplyTo::default(), String::new(), parcels.into());
    let envelope = Envelope {
        chat,
        topic: 0,
        reply,
        edit: 0,
        text,
        marks: Vec::new(),
        once: None,
        quiet: false,
        later: 0,
    };
    world.ask(A, Ask::Post { envelope, parcels });
    assert_eq!(world.sides[A].refusals(), [ChatRefusal::Failed]);
    assert_eq!(world.sides[A].shown(chat).len(), before);
    assert!(world.sides[A].loads.is_empty());
}

/// Прибране раніше, ніж дійшло: про нього не чує ніхто, і файл на сервер більше не йде.
#[test]
fn a_file_taken_back_stops_loading() {
    for forget in [false, true] {
        let (mut world, chat) = World::open();
        world.post(A, chat, &[Content::File], "");
        let random = world.sides[A].loads[0].random;
        let (id, for_all) = (world.sides[A].last(chat).id, true);
        if forget {
            let for_all = false;
            let close = Ask::CloseSecret {
                chat,
                forget,
                for_all,
            };
            world.ask(A, close);
        } else {
            world.ask(
                A,
                Ask::Delete {
                    chat,
                    ids: vec![id],
                    for_all,
                },
            );
            assert!(world.sides[A].works.is_empty());
        }
        assert_eq!(world.sides[A].stopped, [random]);
        assert!(world.sides[A].loads.is_empty());
        world.settle();
        let came = world.sides[B].shown(chat);
        assert!(came.iter().all(|m| m.media.is_none()));
    }
}

/// Чужий сервер чи чужий застосунок: ключ не від того файла, файл коротший — повідомлення є, а
/// відкрити в ньому нічого.
#[test]
fn a_file_that_does_not_match_is_not_offered() {
    let (mut world, chat) = World::open();
    world.held = Some(Vec::new());
    for _ in 0..3 {
        world.post(A, chat, &[Content::File], "");
        world.load(A, true);
    }
    world.settle();
    let held = world.held.take().unwrap();
    for (n, (who, news)) in held.into_iter().enumerate() {
        let Change::Secret(SecretNews::Letter(tl)) = news else {
            panic!("не лист");
        };
        let mut message = match enums::EncryptedMessage::from_bytes(&tl).unwrap() {
            enums::EncryptedMessage::Message(message) => message,
            enums::EncryptedMessage::Service(_) => panic!("службовий"),
        };
        if let enums::EncryptedFile::File(file) = &mut message.file {
            match n {
                0 => file.key_fingerprint ^= 1,
                1 => file.size = 16,
                _ => message.file = enums::EncryptedFile::Empty,
            }
        }
        let tl = enums::EncryptedMessage::from(message).to_bytes();
        world.hear(who, Change::Secret(SecretNews::Letter(tl)));
    }
    let came = world.sides[B].shown(chat);
    let files = came.iter().filter(|m| m.content == Content::File);
    assert!(files.clone().count() == 3 && files.clone().all(|m| m.media.is_none()));
    assert_eq!(world.sides[B].stage(chat), Some(SecretStage::Open));
}

/// Файл із таймером живе не довше за своє повідомлення: зберегти його не можна. Фото з коротким
/// таймером решта застосунків показали б одноразовим, тож воно йде файлом.
#[test]
fn a_timer_guards_the_file() {
    let (mut world, chat) = World::open();
    world.ask(A, Ask::SecretTimer { chat, seconds: 30 });
    world.settle();
    world.post(A, chat, &[Content::Photo], "");
    world.load(A, true);
    world.settle();
    for side in &mut world.sides {
        let last = side.last(chat);
        assert!(last.content == Content::File && last.protected);
        assert!(!last.media.unwrap().save && last.detail == "photo.jpg");
    }
    // Одноразове в секретному чаті — це таймер самого чату.
    world.post(A, chat, &[Content::OneTime], "");
    assert_eq!(world.sides[A].refusals(), [ChatRefusal::Forbidden]);
}

/// Чужий застосунок надсилає одноразове: таймер до хвилини на фото чи відео.
fn send_once(world: &mut World, chat: i64, kind: Kind, size: i64) {
    let random_id = world.sides[A].random();
    let key = FileKey {
        key: [0xa7; 32],
        iv: [0xb8; 32],
    };
    let key_fingerprint = key.fingerprint();
    let note = FileNote {
        kind,
        size,
        key,
        name: "паспорт.mp4".to_owned(),
        mime: "video/mp4".to_owned(),
        sides: (40, 30),
        seconds: 50,
        wave: vec![0xd5; 63],
        thumb: vec![0xc9; 64],
    };
    let input = types::InputEncryptedFileUploaded {
        id: random_id,
        parts: 1,
        md5_checksum: String::new(),
        key_fingerprint,
    };
    let message = e2e::Message {
        random_id,
        ttl: 30,
        text: "підпис".to_owned(),
        spans: Vec::new(),
        media: e2e::Media::File(Box::new(note)),
        reply_to: None,
    };
    let side = &mut world.sides[A];
    let mut chats = side.base.db.chats(1, side.base.ring.as_ref());
    let input = enums::InputEncryptedFile::from(input).to_bytes();
    let book = &mut side.base.book;
    let out = book
        .whisper
        .forge(&mut chats, chat, message, input, world.now);
    side.works
        .extend(out.works.into_iter().map(|work| match work {
            Work::Secret(work) => work,
            _ => panic!("звичайна робота"),
        }));
}

/// Одноразове від чужого застосунку: ключ чекає в запечатаному, екран знає лише, що воно є, а після
/// відкриття немає ні ключа, ні другого разу — і співрозмовник про це знає.
#[test]
fn one_time_media_of_a_friend_opens_once() {
    for early in [false, true] {
        let (mut world, chat) = World::open();
        if early {
            // Перше губиться в дорозі: одноразове чекає на нього вже в базі.
            world.held = Some(Vec::new());
            world.send(A, chat, "перше");
        }
        send_once(&mut world, chat, Kind::Photo, i64::try_from(LEN).unwrap());
        world.settle();
        if let Some(held) = world.held.take() {
            for (who, news) in held.into_iter().rev() {
                world.hear(who, news);
            }
            world.settle();
        }
        let find = |world: &mut World| {
            let shown = world.sides[B].shown(chat).into_iter();
            shown.rev().find(|m| m.content == Content::OneTime).unwrap()
        };
        let came = find(&mut world);
        assert!(came.once == Once::Fresh && came.media.is_none());
        assert!(came.text.is_empty() && came.protected && !came.can_forward);
        let id = came.id;
        // Ключ — і нічого з того, що сказав відправник: прийшло воно вчасно чи ні.
        let kept = world.sides[B].file(chat, id).unwrap();
        assert!(kept.name.is_empty() && kept.wave.is_empty() && kept.tiny.is_empty());
        assert_eq!(kept.keys.unwrap().file.key, [0xa7; 32]);

        // Прочитати чат — ще не відкрити: доки не показали, таймер стоїть.
        world.ask(B, Ask::Read { chat, id });
        world.settle();
        let later = world.now + 40;
        for side in &mut world.sides {
            let mut chats = side.base.db.chats(1, side.base.ring.as_ref());
            chats.expire(later).unwrap();
        }
        assert!(find(&mut world).once == Once::Fresh);

        world.sides[B].reopen(world.now);
        world.ask(B, Ask::Opened { chat, id });
        assert!(world.sides[B].refusals().is_empty());
        assert!(find(&mut world).once == Once::Viewed);
        assert!(world.sides[B].file(chat, id).is_none());
        world.ask(B, Ask::Opened { chat, id });
        assert_eq!(world.sides[B].refusals(), [ChatRefusal::Gone]);
        world.settle();
        // Відлік пішов в обох: співрозмовник дізнався, що його відкрили.
        let later = world.now + 40;
        for side in &mut world.sides {
            let mut chats = side.base.db.chats(1, side.base.ring.as_ref());
            chats.expire(later).unwrap();
            let left = side.shown(chat);
            assert!(left.iter().all(|m| m.content != Content::OneTime));
            assert!(left.iter().all(|m| m.content != Content::File));
        }
    }
}

/// Відео довше за таймер мусить дограти: разом із рядком зник би й екран, а вдруге не відкрити.
#[test]
fn a_one_time_film_outlives_its_timer() {
    let (mut world, chat) = World::open();
    send_once(&mut world, chat, Kind::Video, i64::try_from(LEN).unwrap());
    world.settle();
    let id = world.sides[B].last(chat).id;
    world.ask(B, Ask::Opened { chat, id });
    for (passed, there) in [(31, true), (80, true), (95, false)] {
        let later = world.now + passed;
        let side = &mut world.sides[B];
        let mut chats = side.base.db.chats(1, side.base.ring.as_ref());
        chats.expire(later).unwrap();
        let left = side.shown(chat).iter().any(|m| m.id == id);
        assert_eq!(left, there, "{passed}");
    }
}

/// Чат зламано, а ключа вже немає: чат закривається, але показати одноразове однаково можна.
#[test]
fn one_time_media_of_a_broken_chat_still_opens() {
    let (mut world, chat) = World::open();
    send_once(&mut world, chat, Kind::Photo, i64::try_from(LEN).unwrap());
    world.settle();
    let now = world.now;
    let side = &mut world.sides[B];
    let id = side.last(chat).id;
    let mut chats = side.base.db.chats(1, side.base.ring.as_ref());
    let broken = chats.with_secrets(&mut OsEntropy, |s| s.save(chat, b"broken", false));
    broken.unwrap();
    let ask = Ask::Opened { chat, id };
    let answer = side
        .base
        .book
        .ask(&mut chats, ask, Stamp { now, random: 1 });
    let answer = answer.unwrap();
    assert!(answer.opened);
    side.take(answer);
    assert!(side.refusals().is_empty());
    assert!(side.shown(chat).iter().any(|m| m.once == Once::Viewed));
    assert_eq!(side.stage(chat), Some(SecretStage::Closed));
}

/// Одноразового, якого не вміємо показати, не обіцяємо: і ключа до нього не бережемо.
#[test]
fn one_time_media_that_cannot_be_shown_is_named_only() {
    let (mut world, chat) = World::open();
    send_once(&mut world, chat, Kind::Video, 1 << 40);
    world.settle();
    let last = world.sides[B].last(chat);
    assert!(last.content == Content::OneTime && last.once == Once::Foreign);
    assert!(world.sides[B].file(chat, last.id).is_none());
    world.ask(B, Ask::Opened { chat, id: last.id });
    assert_eq!(world.sides[B].refusals(), [ChatRefusal::Gone]);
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
            reply: ReplyTo::default(),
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

    // Підпис до файла — теж надіслане, а файл без підпису набраного не чіпає.
    world.ask(A, draft(text));
    world.post(A, chat, &[Content::File], "");
    assert_eq!(world.sides[A].base.book.secret_draft(chat), text);
    world.post(A, chat, &[Content::File], text);
    assert!(world.sides[A].base.book.secret_draft(chat).is_empty());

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

/// Архів і закріплення — лише тут, а решти не можна: сервер секретного чату не знає й знати не
/// мусить.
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
        TalkAsk::Arrange(ChatAct::Pin {
            view,
            chat,
            on: true,
        }),
        TalkAsk::Arrange(ChatAct::Archive { chat, on: true }),
    ] {
        world.sides[A].tell.clear();
        world.ask(A, ask.into());
        let side = &mut world.sides[A];
        assert!(side.works.is_empty() && side.refusals().is_empty());
    }
    let mut listed = |shelf| {
        let base = &mut world.sides[A].base;
        let (_, rows) = base
            .db
            .chats(1, base.ring.as_ref())
            .list(shelf, 0, 10, NOW)
            .unwrap();
        let row = rows.into_iter().find(|row| row.header.chat == chat);
        row.map(|row| row.header.pinned)
    };
    // В архіві закріплення своє, тож старе туди не переходить.
    assert_eq!(listed(kg_store::chats::Shelf::Archive), Some(false));
    assert_eq!(listed(kg_store::chats::Shelf::Main), None);
    for ask in [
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

/// Оформлене слово доходить оформленим, сховане ніде не видно, а адреса під словами питає згоди —
/// так само, як у звичайному чаті.
#[test]
fn formatting_reaches_the_other_side() {
    use kg_ipc::{DutyAsk, DutyNews, LinkAsk, LinkStep, Mark, MarkKind, pack, unpack};
    let (mut world, chat) = World::open();
    let text = "банк таємно жирно";
    let site = "https://evil.example/x";
    let marks = vec![
        Mark {
            detail: site.into(),
            ..Mark::plain(MarkKind::Link, 0, 4)
        },
        Mark::plain(MarkKind::Spoiler, 5, 6),
        Mark::plain(MarkKind::Bold, 12, 5),
    ];
    let bytes = pack(text, marks.clone()).0;
    world.ask(
        A,
        Ask::Send {
            room: chat.into(),
            reply: ReplyTo::default(),
            text: text.into(),
            marks: bytes.clone(),
            quiet: false,
        },
    );
    world.settle();
    for side in &mut world.sides {
        let shown = side.last(chat);
        assert!((shown.text.as_str(), &shown.marks) == (text, &marks));
        let base = &mut side.base;
        let chats = base.db.chats(1, base.ring.as_ref());
        let (_, rows) = chats
            .list(kg_store::chats::Shelf::Main, 0, 10, NOW)
            .unwrap();
        let row = rows.into_iter().find(|row| row.header.chat == chat);
        let last = row.unwrap().last.unwrap();
        assert!(unpack(&last.text, &last.marks).unwrap() == marks);
        assert!(!kg_ipc::cover(&last.text, &last.marks).contains("таємно"));
    }

    let id = world.sides[B].last(chat).id;
    let (at, sure) = (0, false);
    world.sides[B].tell.clear();
    let ask = DutyAsk::Link(LinkAsk::Mark { chat, id, at, sure });
    world.ask(B, Ask::Duty(Box::new(ask.into())));
    let asked = world.sides[B].tell.iter().any(|told| {
        matches!(told, ToUi::Duty(DutyNews::Link(link))
            if link.step == LinkStep::Confirm && link.url == site)
    });
    assert!(asked);

    // Підпис файла — теж текст, а повтор невдалого несе те саме.
    world.post_marked(A, chat, &[Content::File], (text, bytes.clone()));
    world.load(A, true);
    world.settle();
    assert!(world.sides[B].last(chat).marks == marks);
    world.ask(
        A,
        Ask::Send {
            room: chat.into(),
            reply: ReplyTo::default(),
            text: text.into(),
            marks: bytes,
            quiet: false,
        },
    );
    let Some(SecretWork::Send(parcel)) = world.sides[A].works.pop_front() else {
        panic!("не пакет");
    };
    let number = parcel.number;
    let refused = SecretNews::Refused { chat, number };
    world.hear(A, Change::Secret(refused));
    world.settle();
    let id = world.sides[A].last(chat).id;
    world.ask(A, Ask::Retry { chat, id });
    world.settle();
    assert!(world.sides[A].last(chat).marks == marks);
    assert!(world.sides[B].last(chat).marks == marks);
}

/// Чи вміє застосунок співрозмовника ховати слова, ще невідомо: відмова, а набране лишається в людини.
#[test]
fn hidden_words_wait_for_an_app_that_hides_them() {
    use kg_ipc::{Mark, MarkKind, pack};
    let mut world = World::new();
    world.ask(A, Ask::StartSecret(PEOPLE[B]));
    world.settle();
    let chat = world.invited();
    world.held = Some(Vec::new());
    world.ask(B, Ask::AcceptSecret(chat));
    world.settle();
    let before = world.sides[A].shown(chat).len();
    let marks = pack("слово", vec![Mark::plain(MarkKind::Spoiler, 0, 5)]).0;
    let ask = || Ask::Send {
        room: chat.into(),
        reply: ReplyTo::default(),
        text: "слово".into(),
        marks: marks.clone(),
        quiet: false,
    };
    world.ask(A, ask());
    assert_eq!(world.sides[A].refusals(), [ChatRefusal::Forbidden]);
    // Те саме підпис до файла: відмова — до вивантаження, а не після.
    world.post_marked(A, chat, &[Content::File], ("слово", marks.clone()));
    assert_eq!(world.sides[A].refusals(), [ChatRefusal::Forbidden]);
    assert!(world.sides[A].loads.is_empty());
    assert_eq!(world.sides[A].shown(chat).len(), before);
    assert!(world.sides[A].works.is_empty());
    for (who, news) in world.held.take().unwrap() {
        world.hear(who, news);
    }
    world.settle();
    world.ask(A, ask());
    world.settle();
    assert_eq!(world.sides[B].texts(chat), said(&[(false, "слово")]));
}

/// Позначку «непрочитане», поставлену руками, знімає відкритий чат: сервер про неї не знає.
/// Переглянути секретний без прочитання не можна: у нього просто заходять.
#[test]
fn an_opened_secret_chat_loses_its_mark() {
    use kg_ipc::{ActAsk, Numbers, RowAct};
    let (mut world, chat) = World::open();
    let marked = |world: &mut World| {
        let base = &mut world.sides[A].base;
        let chats = base.db.chats(1, base.ring.as_ref());
        chats.header(chat).unwrap().unwrap().marked
    };
    for peek in [false, true] {
        let chats = Numbers::pack(&[chat]);
        let chats = Numbers::new(&chats).unwrap();
        let act = RowAct::Read(false);
        world.ask(A, ActAsk::Chats { act, chats }.into());
        assert!(marked(&mut world));
        let (topic, at) = (0, 0);
        let look = ActAsk::Peek { chat, topic, at }.into();
        world.ask(A, if peek { look } else { open(chat, 0) });
        assert!(!marked(&mut world));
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
