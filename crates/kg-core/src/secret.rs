//! Секретні чати: протокол (`kg-e2e`), база (`kg-store`) і бажання людини. Живе в потоці сховища.
//!
//! **Усе одним записом.** Номер повідомлення, стан протоколу й готовий пакет лягають у базу
//! транзакцією, і лише тоді пакет іде в мережу: номер, використаний двічі, співрозмовник сприйме
//! як підробку й обірве чат. Тож у пам'яті тут — лише те, що не шкода загубити.
//!
//! **Кому вірити.** Сервер переставить, загубить чи підкине що завгодно, а співрозмовник може бути
//! зловмисником. Незрозумілий пакет — у смітник; порушений протокол закриває чат, але не ядро.

use std::sync::Arc;

use grammers_tl_types::{Deserializable, Serializable, enums, types};
use kg_crypto::{Entropy, OsEntropy, padme};
use kg_e2e::chat::{
    Action, Chat as Protocol, ChatError, Context, Effect, FileKey, FileNote, Kind, Media, Message,
    Packet, key_print,
};
use kg_e2e::{E2eError, Group, Secret};
use kg_ipc::{
    ChatKind, ChatRefusal, Content, MediaKind, SHOWN_MESSAGE_MAX, SecretInfo, SecretStage, ToUi,
};
use kg_secmem::{Arena, SecretBuf};
use kg_store::chats::{
    Chats, Early, File, SecretChat, SecretMessage, SecretNews, SecretPacket, Secrets, Stored,
    Timers, Touched, message_flags, secret_id, secret_number,
};
use kg_store::{Lock, StoreError};

use crate::files::{Letter, Stash, Unloaded, fits_once};
use crate::net::marks::{overheard, whispered};
use crate::net::{Parcel, Remote, SecretWork, Uploaded, Work, cut, mime};

/// Стільки чатів разом із закритими: у кожного свої дві комірки кільця, а частина з них завжди
/// чекає на стирання.
const CHATS_MAX: usize = 100;
/// Стільки запрошень чекає на відповідь: далі чужі займали б місце своїх.
const INVITES_MAX: usize = 20;
/// Стільки прохань чекає на групу.
const WANTS_MAX: usize = 8;
/// Стільки своїх повідомлень чекає на зв'язок.
const WAITING_MAX: u32 = 100;
/// Найдовший таймер: тиждень, як і в решти застосунків.
const TIMER_MAX: u32 = 7 * 24 * 60 * 60;
/// Найдовше число групи.
const NUMBER_MAX: usize = 256;
/// Найбільший стан, який лягає в базу.
const STATE_MAX: usize = 1024;

/// Кроки чату: числа лежать у базі, тож не міняються.
mod stage {
    /// Запрошення створено, а чи дійшло до сервера, ще не знаємо. Стан — наш секрет.
    pub(super) const ASKED: u8 = 0;
    /// Сервер його має. Стан — той самий.
    pub(super) const WAITING: u8 = 1;
    /// Запросили нас. Стан — число співрозмовника.
    pub(super) const INVITED: u8 = 2;
    /// Ми згодні, а сервер ще не підтвердив. Стан — наше число й протокол.
    pub(super) const JOINING: u8 = 3;
    /// Стан — протокол.
    pub(super) const OPEN: u8 = 4;
    /// Стану немає.
    pub(super) const CLOSED: u8 = 5;
}

/// Текст і його оформлення, як воно лежить у базі.
pub(crate) type Words = (String, Vec<u8>);

/// Чого не зроблено: чат і чому.
pub(crate) type Refused = Vec<(i64, ChatRefusal)>;

/// Чого хоче людина.
pub(crate) enum Wish {
    /// Почати чат із людиною.
    Start(i64),
    Accept(i64),
    Close {
        chat: i64,
        forget: bool,
        for_all: bool,
    },
    Timer {
        chat: i64,
        seconds: u32,
    },
    Send {
        chat: i64,
        reply: i64,
        text: Words,
        random: i64,
        /// Замість цього невдалого.
        instead: Option<i32>,
    },
    /// Поставити в чергу повідомлення з файлами, які вже в сховищі.
    Post {
        chat: i64,
        reply: i64,
        posts: Vec<Post>,
    },
    /// Файл повідомлення вже на сервері; `None` — і не буде.
    Loaded {
        chat: i64,
        id: i32,
        upload: Option<Uploaded>,
    },
    /// Надіслати невдале повідомлення з файлом ще раз.
    Again {
        chat: i64,
        id: i32,
        random: i64,
    },
    Delete {
        chat: i64,
        id: i32,
    },
    /// Стерти всю історію: в обох, як і кожне окреме повідомлення.
    Clear(i64),
    Read {
        chat: i64,
        upto: i32,
    },
    /// Одноразове зараз покажуть.
    Opened {
        chat: i64,
        id: i32,
    },
}

impl Wish {
    pub(crate) const fn chat(&self) -> i64 {
        match self {
            Self::Start(chat)
            | Self::Accept(chat)
            | Self::Clear(chat)
            | Self::Close { chat, .. }
            | Self::Timer { chat, .. }
            | Self::Send { chat, .. }
            | Self::Post { chat, .. }
            | Self::Loaded { chat, .. }
            | Self::Again { chat, .. }
            | Self::Delete { chat, .. }
            | Self::Read { chat, .. }
            | Self::Opened { chat, .. } => *chat,
        }
    }
}

/// Одне повідомлення з файлом.
pub(crate) struct Post {
    pub(crate) letter: Letter,
    pub(crate) stash: Stash,
    pub(crate) text: Words,
    pub(crate) random: i64,
}

/// Що з цього вийшло для мережі й UI.
#[derive(Default)]
pub(crate) struct Outcome {
    pub(crate) works: Vec<Work>,
    pub(crate) tell: Vec<ToUi>,
    /// Файли, які спершу мусять опинитись на сервері.
    pub(crate) loads: Vec<Unloaded>,
    /// Прийшли повідомлення: сервер мусить дізнатись, що вони в базі.
    pub(crate) letters: bool,
    /// Записано, що одноразове відкрито: ключа до нього вже немає.
    pub(crate) opened: bool,
}

impl Outcome {
    fn work(&mut self, work: SecretWork) {
        // Сервер шле й закритим чатам: одного прощання на чат досить.
        let work = Work::Secret(work);
        if !self.works.contains(&work) {
            self.works.push(work);
        }
    }

    fn refuse(&mut self, chat: i64, why: ChatRefusal, wait: u32) {
        self.tell.push(ToUi::ChatRefused {
            chat,
            why,
            wait,
            edit: 0,
        });
    }
}

/// Чому крок не вийшов.
enum Fail {
    /// База чи пам'ять: не записано нічого.
    Store(StoreError),
    /// Протокол порушено: чат закрити.
    Broken,
    /// Людині — відмова.
    No(ChatRefusal),
}

impl From<StoreError> for Fail {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

impl From<ChatError> for Fail {
    fn from(error: ChatError) -> Self {
        match error {
            ChatError::Memory => Self::Store(StoreError::Unexpected),
            ChatError::TooLong => Self::No(ChatRefusal::TooLong),
            ChatError::Unhidden => Self::No(ChatRefusal::Forbidden),
            ChatError::Packet | ChatError::Old | ChatError::Broken => Self::Broken,
        }
    }
}

impl From<E2eError> for Fail {
    fn from(error: E2eError) -> Self {
        Self::from(ChatError::from(error))
    }
}

type Step<T> = Result<T, Fail>;

/// Одна транзакція.
struct Turn<'a, 'w, 't> {
    s: &'a mut Secrets<'w, 't>,
    out: &'a mut Outcome,
    now: i32,
}

/// Звідки взялось те, що каже протокол.
struct Cause {
    date: i32,
    /// Номер повідомлення, яке саме пишемо.
    own: Option<i32>,
    /// Файл, який їде разом: у свого — сирий `InputEncryptedFile`, у чужого — сирий
    /// `EncryptedFile`.
    file: Option<Vec<u8>>,
}

impl Cause {
    const fn at(date: i32) -> Self {
        Self {
            date,
            own: None,
            file: None,
        }
    }
}

/// Чат із ключем, поки над ним працюють.
struct Talk {
    chat: SecretChat,
    protocol: Protocol,
    group: Arc<Group>,
    /// Які таємниці лежать у записаному стані.
    held: Vec<i64>,
}

impl Talk {
    /// Свіжий: у записаному стані — секрет, з якого він виріс, і його треба забути.
    const fn new(chat: SecretChat, protocol: Protocol, group: Arc<Group>) -> Self {
        Self {
            chat,
            protocol,
            group,
            held: Vec::new(),
        }
    }
}

/// Чого чекають від сервера, перш ніж рахувати ключ.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Want {
    Start(i64),
    Accept(i64),
}

impl Want {
    const fn chat(self) -> i64 {
        match self {
            Self::Start(chat) | Self::Accept(chat) => chat,
        }
    }
}

/// Секретні чати одного акаунта.
pub(crate) struct Whisper {
    arena: Arena,
    wants: Vec<Want>,
    /// Скільки з них уже виконано в транзакції, яка ще не закінчилась.
    served: usize,
    /// Остання група, з якою працювали: перевірка нової — десяті частки секунди.
    group: Option<Arc<Group>>,
    /// Повідомлення, чий файл сервер уже раз загубив: удруге спробує лише людина.
    lost: Vec<(i64, i32)>,
}

impl Whisper {
    pub(crate) const fn new(arena: Arena) -> Self {
        Self {
            arena,
            wants: Vec::new(),
            served: 0,
            group: None,
            lost: Vec::new(),
        }
    }

    /// Робить те, чого хоче людина. Друге `Err` — відмова.
    pub(crate) fn grant(
        &mut self,
        db: &mut Chats<'_>,
        wishes: Vec<Wish>,
        now: i32,
    ) -> Result<(Touched, Outcome, Refused), StoreError> {
        let mut out = Outcome::default();
        let (touched, refused) = db.with_secrets(&mut OsEntropy, |s| {
            let mut turn = Turn {
                s,
                out: &mut out,
                now,
            };
            let mut refused = Vec::new();
            for wish in wishes {
                let chat = wish.chat();
                match self.perform(&mut turn, wish) {
                    Ok(()) => {}
                    Err(Fail::No(why)) => refused.push((chat, why)),
                    Err(Fail::Store(error)) => return Err(error),
                    Err(Fail::Broken) => {
                        turn.break_up(chat)?;
                        refused.push((chat, ChatRefusal::Gone));
                    }
                }
            }
            Ok(refused)
        })?;
        Ok((touched, out, refused))
    }

    /// Повідомлення, якого наші ядра самі не пишуть, а чужі застосунки — так: одноразове.
    #[cfg(test)]
    pub(crate) fn forge(
        &mut self,
        db: &mut Chats<'_>,
        chat: i64,
        message: Message,
        file: Vec<u8>,
        now: i32,
    ) -> Outcome {
        let mut out = Outcome::default();
        let written = db.with_secrets(&mut OsEntropy, |s| {
            let mut turn = Turn {
                s,
                out: &mut out,
                now,
            };
            let id = turn.s.add(&SecretMessage {
                chat,
                random: message.random_id,
                date: now,
                out: true,
                timer: message.ttl,
                content: Content::File.code(),
                text: String::new(),
                marks: Vec::new(),
                detail: String::new(),
                reply: None,
                flags: message_flags::PENDING,
                file: None,
            })?;
            let done = turn.at(chat, &[stage::OPEN]).and_then(|found| {
                let mut talk = self.open(&turn, found)?;
                self.write(&mut turn, &mut talk, message, (id, Some(file)))?;
                self.keep(&mut turn, &talk)
            });
            Ok(done.is_ok())
        });
        assert!(written.is_ok_and(|(_, done)| done));
        out
    }

    /// Новина від сервера чи про нього.
    pub(crate) fn hear(
        &mut self,
        s: &mut Secrets<'_, '_>,
        news: &SecretNews,
        now: i32,
        out: &mut Outcome,
    ) -> Result<(), StoreError> {
        let mut turn = Turn { s, out, now };
        let (chat, done) = match news {
            SecretNews::Group {
                version,
                g,
                p,
                random,
            } => return self.group_came(&mut turn, (*version, *g, p), random),
            SecretNews::Chat { tl, .. } => {
                let Ok(told) = enums::EncryptedChat::from_bytes(tl) else {
                    return Ok(());
                };
                let id = match &told {
                    enums::EncryptedChat::Empty(c) => c.id,
                    enums::EncryptedChat::Waiting(c) => c.id,
                    enums::EncryptedChat::Requested(c) => c.id,
                    enums::EncryptedChat::Chat(c) => c.id,
                    enums::EncryptedChat::Discarded(c) => c.id,
                };
                (secret_number(id), self.chat_came(&mut turn, told))
            }
            SecretNews::Letter(tl) => {
                turn.out.letters = true;
                use enums::EncryptedMessage as Letter;
                let (id, date, bytes, file) = match Letter::from_bytes(tl) {
                    Ok(Letter::Message(m)) => (m.chat_id, m.date, m.bytes, Some(m.file)),
                    Ok(Letter::Service(m)) => (m.chat_id, m.date, m.bytes, None),
                    Err(_) => return Ok(()),
                };
                let file = file.filter(|file| matches!(file, enums::EncryptedFile::File(_)));
                let file = file.map(|file| file.to_bytes());
                let chat = secret_number(id);
                let letter = Early { date, bytes, file };
                (chat, self.letter(&mut turn, chat, letter))
            }
            SecretNews::Read { chat, upto, date } => (*chat, turn.read_there(*chat, *upto, *date)),
            SecretNews::Sent {
                chat,
                number,
                date,
                file,
            } => {
                let date = (*date > 0).then_some(*date);
                (*chat, turn.sent(*chat, *number, date, file.as_deref()))
            }
            SecretNews::Refused { chat, number } => {
                (*chat, self.refused(&mut turn, *chat, *number))
            }
            SecretNews::Lost { chat, number } => (*chat, self.lost(&mut turn, *chat, *number)),
            SecretNews::Accepted(chat) => (*chat, self.accepted(&mut turn, *chat)),
            SecretNews::Gone(chat) => (*chat, turn.gone(*chat, false)),
            SecretNews::Left(chat) => (*chat, turn.s.goodbye_said(*chat).map_err(Fail::from)),
        };
        match done {
            Ok(()) | Err(Fail::No(_)) => Ok(()),
            Err(Fail::Broken) => turn.break_up(chat),
            Err(Fail::Store(error)) => Err(error),
        }
    }

    /// Запис не вдався, і групи, на яку чекали, вже не буде.
    pub(crate) fn give_up(&mut self, why: ChatRefusal, wait: u32) -> Vec<ToUi> {
        let mut out = Outcome::default();
        self.served = 0;
        for want in self.wants.drain(..) {
            out.refuse(want.chat(), why, wait);
        }
        out.tell
    }

    /// Записано: виконаного вже не чекають.
    pub(crate) fn settle(&mut self) {
        self.wants.drain(..std::mem::take(&mut self.served));
    }

    /// Чого серверу ще не сказали: після перезапуску синхронізації про це знає лише база. `reads` —
    /// прочитане, про яке він ще не чув.
    pub(crate) fn resume(
        &mut self,
        db: &mut Chats<'_>,
        reads: &[(i64, i32)],
        now: i32,
    ) -> Result<(Vec<Work>, Vec<Unloaded>), StoreError> {
        if !db.has_ring() {
            return Ok(<_>::default());
        }
        let mut out = Outcome::default();
        db.with_secrets(&mut OsEntropy, |s| {
            let mut turn = Turn {
                s,
                out: &mut out,
                now,
            };
            if !self.wants.is_empty() {
                turn.ask_group()?;
            }
            for chat in turn.s.all()? {
                let number = chat.chat;
                match self.remind(&mut turn, chat) {
                    Ok(()) | Err(Fail::No(_)) => {}
                    Err(Fail::Broken) => turn.break_up(number)?,
                    Err(Fail::Store(error)) => return Err(error),
                }
            }
            for &(chat, upto) in reads {
                turn.tell_read(chat, upto)?;
            }
            for (chat, for_all) in turn.s.goodbyes()? {
                turn.out.work(SecretWork::Discard { chat, for_all });
            }
            Ok(())
        })?;
        Ok((out.works, out.loads))
    }

    /// Нагадує серверу про один чат.
    fn remind(&mut self, turn: &mut Turn<'_, '_, '_>, chat: SecretChat) -> Step<()> {
        let number = chat.chat;
        match chat.stage {
            stage::ASKED => {
                let (group, secret) = self.own_secret(turn, number)?;
                let _ = group;
                turn.out.work(SecretWork::Request {
                    chat: number,
                    user: chat.user,
                    g_a: secret.public().to_vec(),
                });
            }
            stage::JOINING => {
                let (g_b, talk) = self.joining(turn, chat)?;
                turn.out.work(SecretWork::Accept {
                    chat: number,
                    g_b,
                    key: talk.protocol.fingerprint(),
                });
            }
            stage::OPEN => {
                let waiting = own_row(turn.s.unsent(number))?;
                if !waiting.is_empty() {
                    let talk = self.open(turn, chat)?;
                    for packet in waiting {
                        self.post(turn, &talk, packet)?;
                    }
                }
                for unsent in turn.s.unloaded(number)? {
                    turn.load(number, unsent.id)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn perform(&mut self, turn: &mut Turn<'_, '_, '_>, wish: Wish) -> Step<()> {
        match wish {
            Wish::Start(user) => {
                if turn.s.all()?.len() >= CHATS_MAX {
                    return Err(Fail::No(ChatRefusal::TooMany));
                }
                self.want(turn, Want::Start(user))
            }
            Wish::Accept(chat) => {
                turn.at(chat, &[stage::INVITED])?;
                self.want(turn, Want::Accept(chat))
            }
            Wish::Close {
                chat,
                forget,
                for_all,
            } => {
                let mut found = turn.find(chat)?;
                let unborn = matches!(found.stage, stage::ASKED | stage::INVITED);
                if found.stage != stage::CLOSED {
                    turn.leave(chat, for_all)?;
                }
                turn.stop_loads(chat)?;
                if forget || unborn {
                    turn.s.forget(chat)?;
                } else if found.stage != stage::CLOSED {
                    found.stage = stage::CLOSED;
                    turn.s.close(&found)?;
                }
                Ok(())
            }
            Wish::Timer { chat, seconds } => {
                if seconds > TIMER_MAX {
                    return Err(Fail::No(ChatRefusal::Failed));
                }
                let timer = i32::try_from(seconds).unwrap_or(0);
                let chat = turn.at(chat, &[stage::OPEN])?;
                if chat.timer == timer {
                    return Ok(());
                }
                let mut talk = self.open(turn, chat)?;
                self.act(turn, &mut talk, Action::Timer(timer))?;
                talk.chat.timer = timer;
                turn.s.update(&talk.chat, true)?;
                turn.note(
                    talk.chat.chat,
                    Content::TimerChanged,
                    &seconds.to_string(),
                    true,
                )?;
                self.keep(turn, &talk)
            }
            Wish::Send {
                chat,
                reply,
                text,
                random,
                instead,
            } => {
                let chat = turn.at(chat, &[stage::OPEN])?;
                if turn.s.count_waiting()? >= WAITING_MAX {
                    return Err(Fail::No(ChatRefusal::TooMany));
                }
                let mut talk = self.open(turn, chat)?;
                self.say(turn, &mut talk, (reply, text, random))?;
                // Відмова записує вже зроблене: прибране раніше зникло б разом із текстом.
                if let Some(id) = instead {
                    let old = turn.s.random(talk.chat.chat, id)?;
                    turn.s.delete(talk.chat.chat, old.as_slice())?;
                }
                self.keep(turn, &talk)
            }
            Wish::Post { chat, reply, posts } => {
                let chat = turn.at(chat, &[stage::OPEN])?;
                let more = u32::try_from(posts.len()).unwrap_or(u32::MAX);
                if turn.s.count_waiting()?.saturating_add(more) > WAITING_MAX {
                    return Err(Fail::No(ChatRefusal::TooMany));
                }
                let reply = turn.origin(chat.chat, reply)?;
                // Відмова записує те, що вже зроблено, тож спершу перевірити всі: інакше людина
                // бачила б невдачу, а половина файлів пішла б.
                let ready = posts.into_iter().map(|post| Ready::new(post, chat.timer));
                let ready = ready.collect::<Step<Vec<_>>>()?;
                // Про підпис теж спершу: інакше відмова прийшла б, коли файл уже вивантажено.
                let talk = self.open(turn, chat)?;
                for ready in ready.iter().filter(|ready| !ready.text.1.is_empty()) {
                    let (text, marks) = &ready.text;
                    talk.protocol.takes(&Message {
                        random_id: ready.random,
                        ttl: talk.chat.timer,
                        spans: whispered(text, marks),
                        text: text.clone(),
                        media: Media::None,
                        reply_to: None,
                    })?;
                }
                let chat = talk.chat;
                for (place, ready) in ready.into_iter().enumerate() {
                    turn.queue(&chat, reply.filter(|_| place == 0), ready)?;
                }
                Ok(())
            }
            Wish::Loaded { chat, id, upload } => self.loaded(turn, chat, id, upload),
            Wish::Again { chat, id, random } => {
                let chat = turn.at(chat, &[stage::OPEN])?;
                if turn.s.count_waiting()? >= WAITING_MAX {
                    return Err(Fail::No(ChatRefusal::TooMany));
                }
                let mut again =
                    own_row(turn.s.message(chat.chat, id))?.ok_or(Fail::No(ChatRefusal::Gone))?;
                let attach = Fail::No(ChatRefusal::Attach);
                // Замок файла лежав під коміркою чату, а вона живе, доки живе чат: стерте таймером
                // з її слідів відновилось би (інваріант 16). Хай людина вкладе файл знову.
                if again.timer == 0 && chat.timer > 0 {
                    return Err(attach);
                }
                let Some(file) = again.file.as_mut() else {
                    return Err(attach);
                };
                if !turn.s.hold_again(file.id)? {
                    return Err(attach);
                }
                file.place = renewed(file)?.ok_or(attach)?;
                turn.s.delete(chat.chat, &[again.random])?;
                (again.random, again.date, again.timer) = (random, turn.now, chat.timer);
                again.flags = message_flags::PENDING | guard(chat.timer);
                let id = turn.s.add(&again)?;
                turn.load(chat.chat, id)
            }
            Wish::Delete { chat, id } => self.delete(turn, chat, id),
            Wish::Clear(chat) => {
                // Номери тих, що ще в черзі, вже зайнято: під ними мусить піти порожнє.
                for id in turn.s.all_waiting(chat)? {
                    self.delete(turn, chat, id)?;
                }
                let found = turn.find(chat)?;
                turn.stop_loads(chat)?;
                turn.s.clear(chat)?;
                if found.stage != stage::OPEN {
                    return Ok(());
                }
                let mut talk = self.open(turn, found)?;
                self.act(turn, &mut talk, Action::Flush)?;
                self.keep(turn, &talk)
            }
            Wish::Read { chat, upto } => {
                let found = turn.find(chat)?;
                let date = turn.s.read(chat, upto, turn.now)?;
                if let Some(date) = date.filter(|_| found.stage == stage::OPEN) {
                    turn.out.work(SecretWork::Read { chat, upto, date });
                }
                Ok(())
            }
            Wish::Opened { chat, id } => {
                let found = turn.find(chat)?;
                let once = own_row(turn.s.message(chat, id))?;
                let seen = once
                    .and_then(|once| once.file)
                    .map_or(0, |file| lasts(&file));
                let seen = turn.now.saturating_add(seen);
                let random = own_row(turn.s.open_once(chat, id, seen))?;
                let random = random.ok_or(Fail::No(ChatRefusal::Gone))?;
                turn.out.opened = true;
                // Ключа вже немає: що б не сталось далі, показати його мусимо.
                match self.tell_opened(turn, found, random) {
                    Err(Fail::Broken) => Ok(turn.break_up(chat)?),
                    Err(Fail::No(_)) | Ok(()) => Ok(()),
                    Err(error @ Fail::Store(_)) => Err(error),
                }
            }
        }
    }

    /// Співрозмовник мусить знати, що його одноразове відкрили: у нього теж іде відлік.
    fn tell_opened(
        &mut self,
        turn: &mut Turn<'_, '_, '_>,
        chat: SecretChat,
        random: i64,
    ) -> Step<()> {
        if chat.stage != stage::OPEN {
            // Чат закрито: сказати вже нікому, а подивитись іще можна.
            return Ok(());
        }
        let mut talk = self.open(turn, chat)?;
        self.act(turn, &mut talk, Action::Read(vec![random]))?;
        self.keep(turn, &talk)
    }

    fn want(&mut self, turn: &mut Turn<'_, '_, '_>, want: Want) -> Step<()> {
        if !self.wants.contains(&want) {
            if self.wants.len() >= WANTS_MAX {
                return Err(Fail::No(ChatRefusal::TooMany));
            }
            self.wants.push(want);
        }
        turn.ask_group()?;
        Ok(())
    }

    /// Сервер назвав групу: тепер можна рахувати ключі.
    fn group_came(
        &mut self,
        turn: &mut Turn<'_, '_, '_>,
        (version, g, p): (i32, i32, &[u8]),
        random: &[u8],
    ) -> Result<(), StoreError> {
        let group = if p.is_empty() {
            self.group(turn, version)?
        } else {
            let group = Group::new(version, p, g).ok().map(Arc::new);
            if group.is_some() {
                turn.s.set_group(version, g, p)?;
                self.group.clone_from(&group);
            }
            group
        };
        // Забути їх можна, лише коли все записано: не вдалось — про кожне треба сказати людині.
        let wants = self.wants.get(self.served..).unwrap_or_default().to_vec();
        self.served = self.wants.len();
        for want in wants {
            let done = match (&group, want) {
                // Сервер дав групу, на якій ключ легко зламати.
                (None, _) => Err(Fail::No(ChatRefusal::Failed)),
                (Some(group), Want::Start(user)) => self.start(turn, group, user, random),
                (Some(group), Want::Accept(chat)) => self.accept(turn, group, chat, random),
            };
            match done {
                Ok(()) => {}
                Err(Fail::No(why)) => turn.out.refuse(want.chat(), why, 0),
                Err(Fail::Broken) => turn.break_up(want.chat())?,
                Err(Fail::Store(error)) => return Err(error),
            }
        }
        Ok(())
    }

    fn group(
        &mut self,
        turn: &Turn<'_, '_, '_>,
        version: i32,
    ) -> Result<Option<Arc<Group>>, StoreError> {
        if let Some(group) = self.group.as_ref().filter(|g| g.version() == version) {
            return Ok(Some(Arc::clone(group)));
        }
        let Some((version, g, p)) = turn.s.group(Some(version))? else {
            return Ok(None);
        };
        self.group = Group::new(version, &p, g).ok().map(Arc::new);
        Ok(self.group.clone())
    }

    fn start(
        &self,
        turn: &mut Turn<'_, '_, '_>,
        group: &Group,
        user: i64,
        random: &[u8],
    ) -> Step<()> {
        let secret = group.secret(&self.arena, &mut OsEntropy, random)?;
        let chat = SecretChat {
            chat: turn.new_number()?,
            hash: 0,
            user,
            own: true,
            stage: stage::ASKED,
            timer: 0,
            date: turn.now,
            print: Vec::new(),
        };
        let state = self.pack(group.version(), &[secret.expose()])?;
        if !turn
            .s
            .create(&chat, ChatKind::Secret.code(), state.expose())?
        {
            return Err(Fail::No(ChatRefusal::TooMany));
        }
        turn.note(chat.chat, Content::SecretInvite, "", true)?;
        turn.out.work(SecretWork::Request {
            chat: chat.chat,
            user,
            g_a: secret.public().to_vec(),
        });
        turn.out.tell.push(ToUi::SecretReady {
            with: user,
            chat: chat.chat,
        });
        Ok(())
    }

    fn accept(
        &self,
        turn: &mut Turn<'_, '_, '_>,
        group: &Arc<Group>,
        chat: i64,
        random: &[u8],
    ) -> Step<()> {
        let mut chat = turn.at(chat, &[stage::INVITED])?;
        let number = chat.chat;
        let state = turn.state(number, &self.arena)?;
        let (_, g_a) = unpack(state.expose())?;
        let secret = group.secret(&self.arena, &mut OsEntropy, random)?;
        let g_b = *secret.public();
        let key = secret.agree(group, &self.arena, g_a)?;
        chat.stage = stage::JOINING;
        chat.print = key_print(&key).to_vec();
        let print = key.fingerprint();
        let protocol = Protocol::new(key, false, turn.now.into());
        let saved = protocol.save(&self.arena)?;
        let state = self.pack(group.version(), &[&g_b, saved.expose()])?;
        turn.s.save(number, state.expose(), false)?;
        turn.s.update(&chat, false)?;
        turn.out.work(SecretWork::Accept {
            chat: number,
            g_b: g_b.to_vec(),
            key: print,
        });
        Ok(())
    }

    /// Що сервер каже про чат.
    fn chat_came(&mut self, turn: &mut Turn<'_, '_, '_>, told: enums::EncryptedChat) -> Step<()> {
        use enums::EncryptedChat as Told;
        match told {
            Told::Empty(_) => Ok(()),
            Told::Waiting(c) => {
                let found = turn.s.find(secret_number(c.id))?;
                if let Some(mut chat) = found.filter(|chat| chat.stage == stage::ASKED) {
                    chat.stage = stage::WAITING;
                    chat.hash = c.access_hash;
                    turn.s.update(&chat, false)?;
                }
                Ok(())
            }
            Told::Requested(c) => {
                let number = secret_number(c.id);
                if turn.s.find(number)?.is_some() {
                    return Ok(());
                }
                let all = turn.s.all()?;
                let invites = all.iter().filter(|chat| chat.stage == stage::INVITED);
                let fits = all.len() < CHATS_MAX
                    && invites.count() < INVITES_MAX
                    && c.g_a.len() <= NUMBER_MAX
                    && c.admin_id > 0;
                let chat = SecretChat {
                    chat: number,
                    hash: c.access_hash,
                    user: c.admin_id,
                    own: false,
                    stage: stage::INVITED,
                    timer: 0,
                    date: c.date,
                    print: Vec::new(),
                };
                let state = self.pack(0, &[c.g_a.get(..NUMBER_MAX).unwrap_or(&c.g_a)])?;
                let kind = ChatKind::Secret.code();
                if !(fits && turn.s.create(&chat, kind, state.expose())?) {
                    turn.discard(number);
                    return Ok(());
                }
                turn.note(number, Content::SecretInvite, "", false)
            }
            Told::Chat(c) => {
                let Some(mut chat) = turn.s.find(secret_number(c.id))? else {
                    // Прийнято на іншому пристрої чи до входу тут: ключа в нас немає.
                    return Ok(());
                };
                chat.hash = c.access_hash;
                match chat.stage {
                    stage::ASKED | stage::WAITING => {
                        let (group, secret) = self.own_secret(turn, chat.chat)?;
                        let key = secret.agree(&group, &self.arena, &c.g_a_or_b)?;
                        if key.fingerprint() != c.key_fingerprint {
                            return Err(Fail::Broken);
                        }
                        chat.print = key_print(&key).to_vec();
                        let protocol = Protocol::new(key, true, turn.now.into());
                        self.begin(turn, Talk::new(chat, protocol, group))
                    }
                    stage::JOINING => {
                        let (_, talk) = self.joining(turn, chat)?;
                        if talk.protocol.fingerprint() != c.key_fingerprint {
                            return Err(Fail::Broken);
                        }
                        self.begin(turn, talk)
                    }
                    _ => Ok(()),
                }
            }
            Told::Discarded(c) => turn.gone(secret_number(c.id), c.history_deleted),
        }
    }

    /// Ключ є в обох: перше слово — що ми вміємо.
    fn begin(&self, turn: &mut Turn<'_, '_, '_>, mut talk: Talk) -> Step<()> {
        talk.chat.stage = stage::OPEN;
        turn.s.update(&talk.chat, true)?;
        let mut rng = OsEntropy;
        let mut context = context(&talk.group, &self.arena, &mut rng, turn.now);
        let effects = talk.protocol.hello(&mut context)?;
        let cause = Cause::at(turn.now);
        self.carry_out(turn, &mut talk, effects, cause)?;
        self.keep(turn, &talk)
    }

    fn accepted(&mut self, turn: &mut Turn<'_, '_, '_>, chat: i64) -> Step<()> {
        let found = turn.s.find(chat)?;
        let Some(chat) = found.filter(|chat| chat.stage == stage::JOINING) else {
            return Ok(());
        };
        let (_, talk) = self.joining(turn, chat)?;
        self.begin(turn, talk)
    }

    fn letter(&mut self, turn: &mut Turn<'_, '_, '_>, number: i64, letter: Early) -> Step<()> {
        let mut chat = turn.s.find(number)?;
        // Лист нашим ключем — теж підтвердження, що згода дійшла.
        if chat.as_ref().is_some_and(|c| c.stage == stage::JOINING) {
            self.accepted(turn, number)?;
            chat = turn.s.find(number)?;
        }
        let Some(chat) = chat.filter(|chat| chat.stage != stage::CLOSED) else {
            // Чату тут немає: співрозмовник мусить це побачити, а не писати в порожнечу.
            turn.discard(number);
            return Ok(());
        };
        if chat.stage != stage::OPEN {
            // Ключа ще немає. Пропущене протокол попросить ще раз, щойно прийде наступне.
            return Ok(());
        }
        let mut talk = self.open(turn, chat)?;
        let mut rng = OsEntropy;
        let mut context = context(&talk.group, &self.arena, &mut rng, turn.now);
        let mut effects = match talk.protocol.receive(&mut context, &letter.bytes) {
            Err(ChatError::Packet | ChatError::Old) => return Ok(()),
            done => done?,
        };
        let Early { date, file, .. } = letter;
        let own = None;
        let mut cause = Cause { date, own, file };
        loop {
            self.carry_out(turn, &mut talk, effects, cause)?;
            let next = turn.s.take_early(number, talk.protocol.expects());
            let Some(Early { date, bytes, file }) = own_row(next)? else {
                break;
            };
            cause = Cause { date, own, file };
            let mut context = self::context(&talk.group, &self.arena, &mut rng, turn.now);
            effects = talk.protocol.resume(&mut context, &bytes)?;
        }
        self.keep(turn, &talk)
    }

    /// Виконує те, що сказав протокол.
    fn carry_out(
        &self,
        turn: &mut Turn<'_, '_, '_>,
        talk: &mut Talk,
        effects: Vec<Effect>,
        cause: Cause,
    ) -> Step<()> {
        let Cause {
            date,
            own,
            mut file,
        } = cause;
        let chat = talk.chat.chat;
        for effect in effects {
            match effect {
                Effect::Send(packet) => {
                    let packet = SecretPacket {
                        chat,
                        number: packet.number,
                        seen: packet.seen,
                        random: packet.random_id,
                        service: packet.service,
                        print: packet.key(),
                        bytes: Some(packet.bytes),
                        file: file.take_if(|_| own.is_some() && !packet.service),
                    };
                    let message = own.filter(|_| !packet.service);
                    turn.s.keep_packet(&packet, message)?;
                    self.post(turn, talk, packet)?;
                }
                Effect::Again(from, to) => {
                    let kept = own_row(turn.s.resend(chat, from, to))?;
                    let count = to.saturating_sub(from).saturating_add(1);
                    if u32::try_from(kept.len()) != Ok(count) {
                        return Err(Fail::Broken);
                    }
                    for packet in kept {
                        self.post(turn, talk, packet)?;
                    }
                }
                Effect::Seen(count) => turn.s.seen(chat, count)?,
                Effect::Early(number, bytes) => {
                    let file = file.take();
                    let early = Early { date, bytes, file };
                    turn.s.keep_early(chat, number, &early)?;
                }
                Effect::Message(message) => turn.came(chat, message, date, file.as_deref())?,
                Effect::Action(_, action) => turn.heard(&mut talk.chat, action, date)?,
            }
        }
        Ok(())
    }

    /// Віддає пакет мережі. Його повідомлення вже видалено — під тим самим номером піде «видали».
    fn post(&self, turn: &mut Turn<'_, '_, '_>, talk: &Talk, packet: SecretPacket) -> Step<()> {
        let mut parcel = Parcel {
            chat: packet.chat,
            number: packet.number,
            random: packet.random,
            service: packet.service,
            bytes: Vec::new(),
            file: None,
        };
        if let Some(bytes) = packet.bytes {
            (parcel.bytes, parcel.file) = (bytes, packet.file);
        } else {
            let bare = Packet {
                number: packet.number,
                seen: packet.seen,
                random_id: packet.random,
                service: packet.service,
                bytes: Vec::new(),
            };
            let mut rng = OsEntropy;
            let mut context = context(&talk.group, &self.arena, &mut rng, turn.now);
            let blank = talk.protocol.blank(&mut context, packet.print, bare)?;
            let blank = blank.ok_or(Fail::Broken)?;
            (parcel.service, parcel.bytes) = (blank.service, blank.bytes);
        }
        turn.out.work(SecretWork::Send(parcel));
        Ok(())
    }

    fn act(&self, turn: &mut Turn<'_, '_, '_>, talk: &mut Talk, action: Action) -> Step<()> {
        let mut rng = OsEntropy;
        let mut context = context(&talk.group, &self.arena, &mut rng, turn.now);
        let effects = talk.protocol.act(&mut context, action)?;
        self.carry_out(turn, talk, effects, Cause::at(turn.now))
    }

    fn say(
        &self,
        turn: &mut Turn<'_, '_, '_>,
        talk: &mut Talk,
        (reply, (text, marks), random): (i64, Words, i64),
    ) -> Step<()> {
        let chat = talk.chat.chat;
        let reply = turn.origin(chat, reply)?;
        let message = Message {
            random_id: random,
            ttl: talk.chat.timer,
            spans: whispered(&text, &marks),
            text: text.clone(),
            media: Media::None,
            reply_to: reply,
        };
        // До запису: інакше невдале лишилось би в чаті, а текст повернувся б ще й у поле.
        talk.protocol.takes(&message)?;
        let id = turn.s.add(&SecretMessage {
            chat,
            random,
            date: turn.now,
            out: true,
            timer: talk.chat.timer,
            content: Content::Text.code(),
            text,
            marks,
            detail: String::new(),
            reply,
            flags: message_flags::PENDING,
            file: None,
        })?;
        self.write(turn, talk, message, (id, None))
    }

    /// Пакує повідомлення `id`; `file` — сирий `InputEncryptedFile`.
    fn write(
        &self,
        turn: &mut Turn<'_, '_, '_>,
        talk: &mut Talk,
        message: Message,
        (id, file): (i32, Option<Vec<u8>>),
    ) -> Step<()> {
        let mut rng = OsEntropy;
        let mut context = context(&talk.group, &self.arena, &mut rng, turn.now);
        let effects = talk.protocol.send(&mut context, message)?;
        let cause = Cause {
            date: turn.now,
            own: Some(id),
            file,
        };
        self.carry_out(turn, talk, effects, cause)
    }

    /// Файл повідомлення `id` вивантажено чи вже не вийде. Лише тепер воно дістає номер у чаті:
    /// раніше зайнятий номер тримав би все написане після нього, доки йде гігабайт.
    fn loaded(
        &mut self,
        turn: &mut Turn<'_, '_, '_>,
        chat: i64,
        id: i32,
        upload: Option<Uploaded>,
    ) -> Step<()> {
        let found = turn.s.find(chat)?;
        let waits = turn.s.unloaded(chat)?.iter().any(|unsent| unsent.id == id);
        let Some(found) = found.filter(|found| waits && found.stage == stage::OPEN) else {
            // Доки файл ішов, повідомлення прибрали чи закрили чат.
            return Ok(());
        };
        let sent = own_row(turn.s.message(chat, id))?;
        let ready = upload.zip(sent).and_then(|(upload, sent)| {
            let file = sent.file.as_ref()?;
            let note = note(
                Remote::decode(file.id, &file.place)?,
                sent.content,
                sent.timer,
            )?;
            let input = input(upload, &note.key);
            Some((sent, note, input))
        });
        let Some((sent, note, input)) = ready else {
            return Ok(turn.s.not_loaded(chat, id)?);
        };
        let message = Message {
            random_id: sent.random,
            ttl: sent.timer,
            spans: whispered(&sent.text, &sent.marks),
            text: sent.text,
            media: Media::File(Box::new(note)),
            reply_to: sent.reply,
        };
        let mut talk = self.open(turn, found)?;
        match self.write(turn, &mut talk, message, (id, Some(input))) {
            // Застосунок співрозмовника такого файла не розуміє: номера ще не зайнято.
            Err(Fail::No(_)) => return Ok(turn.s.not_loaded(chat, id)?),
            done => done?,
        }
        self.keep(turn, &talk)
    }

    /// Видаляє в обох, якщо співрозмовник міг це бачити.
    fn delete(&mut self, turn: &mut Turn<'_, '_, '_>, chat: i64, id: i32) -> Step<()> {
        let found = turn.find(chat)?;
        let random = turn.s.random(chat, id)?;
        let random = random.ok_or(Fail::No(ChatRefusal::Gone))?;
        let theirs = found.stage == stage::OPEN && !turn.s.is_own_note(chat, id)?;
        let waiting = turn.s.waiting(chat, id)?;
        let unloaded = turn.s.unloaded(chat)?;
        turn.s.delete(chat, &[random])?;
        if unloaded.iter().any(|unsent| unsent.id == id) {
            // Файл ще йшов: співрозмовник про це повідомлення не чув.
            turn.out.works.push(Work::Cancel(random));
            return Ok(());
        }
        if !theirs {
            return Ok(());
        }
        let mut talk = self.open(turn, found)?;
        if let Some(packet) = waiting {
            // Ще в черзі: номер уже зайнято, тож під ним піде порожнє. А що встигло дійти, поки
            // губилась відповідь, видалить прохання нижче.
            self.post(turn, &talk, packet)?;
        }
        self.act(turn, &mut talk, Action::Delete(vec![random]))?;
        self.keep(turn, &talk)
    }

    /// Сервер пакета не взяв. Повідомлення стало невдалим, а номер мусить піти однаково.
    fn refused(&mut self, turn: &mut Turn<'_, '_, '_>, chat: i64, number: u32) -> Step<()> {
        let found = turn.s.find(chat)?;
        let Some(chat) = found.filter(|chat| chat.stage == stage::OPEN) else {
            return Ok(());
        };
        // Без службового чат однаково став би: співрозмовник чекав би на цей номер.
        let packet = turn.s.refused(chat.chat, number, None)?;
        let packet = packet.ok_or(Fail::Broken)?;
        let talk = self.open(turn, chat)?;
        self.post(turn, &talk, packet)
    }

    /// Сервер загубив файл пакета, бо зв'язку довго не було. Номер піде порожнім, а файл — знову, під
    /// новим номером; загубиться й тоді — вирішить людина, інакше крутилось би без кінця.
    fn lost(&mut self, turn: &mut Turn<'_, '_, '_>, chat: i64, number: u32) -> Step<()> {
        let Some(id) = turn.s.carried(chat, number)? else {
            // Співрозмовник уже має цей пакет.
            return Ok(());
        };
        let file = own_row(turn.s.message(chat, id))?.and_then(|message| message.file);
        let place = match file {
            Some(file) if !self.lost.contains(&(chat, id)) && turn.s.hold_again(file.id)? => {
                renewed(&file)?
            }
            _ => None,
        };
        let open = turn.s.find(chat)?.filter(|chat| chat.stage == stage::OPEN);
        let Some((place, found)) = place.zip(open) else {
            return self.refused(turn, chat, number);
        };
        self.lost.push((chat, id));
        let packet = turn.s.refused(chat, number, Some(new_random()?))?;
        let packet = packet.ok_or(Fail::Broken)?;
        turn.s.set_place(chat, id, place)?;
        let talk = self.open(turn, found)?;
        self.post(turn, &talk, packet)?;
        turn.load(chat, id)
    }

    /// Наш секрет чату, який ще чекає на згоду.
    fn own_secret(&mut self, turn: &Turn<'_, '_, '_>, chat: i64) -> Step<(Arc<Group>, Secret)> {
        let state = turn.state(chat, &self.arena)?;
        let (version, bytes) = unpack(state.expose())?;
        let group = self.group(turn, version)?.ok_or(Fail::Broken)?;
        let bytes = bytes.first_chunk().ok_or(Fail::Broken)?;
        let secret = Secret::from_bytes(&group, &self.arena, bytes)?;
        Ok((group, secret))
    }

    /// Чат, на який ми згодились: наше число й протокол.
    fn joining(&mut self, turn: &Turn<'_, '_, '_>, chat: SecretChat) -> Step<(Vec<u8>, Talk)> {
        let state = turn.state(chat.chat, &self.arena)?;
        let (version, bytes) = unpack(state.expose())?;
        let split = bytes.split_at_checked(NUMBER_MAX).ok_or(Fail::Broken)?;
        let (g_b, protocol) = split;
        let group = self.group(turn, version)?.ok_or(Fail::Broken)?;
        let protocol = Protocol::load(protocol, &group, &self.arena)?;
        Ok((g_b.to_vec(), Talk::new(chat, protocol, group)))
    }

    /// Відкритий чат.
    fn open(&mut self, turn: &Turn<'_, '_, '_>, chat: SecretChat) -> Step<Talk> {
        let state = turn.state(chat.chat, &self.arena)?;
        let (version, bytes) = unpack(state.expose())?;
        let group = self.group(turn, version)?.ok_or(Fail::Broken)?;
        let protocol = Protocol::load(bytes, &group, &self.arena)?;
        let held = protocol.holds().into_iter().flatten().collect();
        Ok(Talk {
            chat,
            protocol,
            group,
            held,
        })
    }

    /// Записує стан протоколу. Якогось ключа в ньому більше немає — старий запис піде в стирання.
    fn keep(&self, turn: &mut Turn<'_, '_, '_>, talk: &Talk) -> Step<()> {
        let holds = talk.protocol.holds();
        let forget = talk.held.is_empty() || talk.held.iter().any(|k| !holds.contains(&Some(*k)));
        let saved = talk.protocol.save(&self.arena)?;
        let state = self.pack(talk.group.version(), &[saved.expose()])?;
        turn.s.save(talk.chat.chat, state.expose(), forget)?;
        Ok(())
    }

    /// Стан, як він лежить у базі: `версія групи i32 ‖ решта`.
    fn pack(&self, version: i32, parts: &[&[u8]]) -> Result<SecretBuf, StoreError> {
        let mut state = self.arena.buf(STATE_MAX)?;
        state.extend_from_slice(&version.to_le_bytes())?;
        for part in parts {
            state.extend_from_slice(part)?;
        }
        Ok(state)
    }
}

fn unpack(state: &[u8]) -> Step<(i32, &[u8])> {
    let (version, rest) = state.split_first_chunk().ok_or(Fail::Broken)?;
    Ok((i32::from_le_bytes(*version), rest))
}

fn context<'a>(
    group: &'a Group,
    arena: &'a Arena,
    entropy: &'a mut OsEntropy,
    now: i32,
) -> Context<'a, OsEntropy> {
    Context {
        group,
        arena,
        entropy,
        now: now.into(),
    }
}

/// Рядок, що не відкрився, зіпсовано в цьому чаті. Закрити один чат краще, ніж спинити на ньому
/// всю синхронізацію.
fn own_row<T>(read: Result<T, StoreError>) -> Step<T> {
    read.map_err(|error| match error {
        StoreError::Crypto(_) | StoreError::Corrupt => Fail::Broken,
        error => Fail::Store(error),
    })
}

impl Turn<'_, '_, '_> {
    fn find(&self, chat: i64) -> Step<SecretChat> {
        self.s.find(chat)?.ok_or(Fail::No(ChatRefusal::Gone))
    }

    /// Чат, якщо він на одному з цих кроків.
    fn at(&self, chat: i64, stages: &[u8]) -> Step<SecretChat> {
        let found = self.find(chat)?;
        if stages.contains(&found.stage) {
            Ok(found)
        } else {
            Err(Fail::No(ChatRefusal::Forbidden))
        }
    }

    fn state(&self, chat: i64, arena: &Arena) -> Step<kg_store::chats::SecretState> {
        own_row(self.s.state(chat, arena))
    }

    fn ask_group(&mut self) -> Result<(), StoreError> {
        let known = self.s.group(None)?.map_or(0, |(version, ..)| version);
        self.out.work(SecretWork::Group(known));
        Ok(())
    }

    /// Номер нового чату. Його вигадуємо ми, а сервер лише приймає.
    fn new_number(&self) -> Step<i64> {
        for _ in 0..64 {
            let mut bytes = [0; 4];
            OsEntropy.fill(&mut bytes).map_err(StoreError::from)?;
            let id = i32::from_le_bytes(bytes) & i32::MAX;
            let chat = secret_number(id);
            if id != 0 && self.s.find(chat)?.is_none() {
                return Ok(chat);
            }
        }
        Err(Fail::Store(StoreError::Unexpected))
    }

    /// Службовий рядок в історії: його бачимо лише ми.
    fn note(&mut self, chat: i64, content: Content, detail: &str, out: bool) -> Step<()> {
        self.s.add(&SecretMessage {
            chat,
            random: new_random()?,
            date: self.now,
            out,
            timer: 0,
            content: content.code(),
            text: String::new(),
            marks: Vec::new(),
            detail: detail.to_owned(),
            reply: None,
            flags: message_flags::SERVICE,
            file: None,
        })?;
        Ok(())
    }

    /// Прощається з чатом, який тут був.
    fn leave(&mut self, chat: i64, for_all: bool) -> Result<(), StoreError> {
        self.s.say_goodbye(chat, for_all)?;
        self.out.work(SecretWork::Discard { chat, for_all });
        Ok(())
    }

    /// Чату, про який каже сервер, тут немає. Загубиться — скаже наступний його лист.
    fn discard(&mut self, chat: i64) {
        self.out.work(SecretWork::Discard {
            chat,
            for_all: false,
        });
    }

    /// Протокол порушено. Історія лишається, а писати вже нікуди.
    fn break_up(&mut self, chat: i64) -> Result<(), StoreError> {
        let Some(mut found) = self.s.find(chat)? else {
            self.discard(chat);
            return Ok(());
        };
        self.leave(chat, false)?;
        self.stop_loads(chat)?;
        found.stage = stage::CLOSED;
        self.s.close(&found)
    }

    /// Чату на сервері більше немає. `clean` — співрозмовник прибрав історію в обох.
    fn gone(&mut self, chat: i64, clean: bool) -> Step<()> {
        let Some(mut found) = self.s.find(chat)? else {
            return Ok(());
        };
        self.stop_loads(chat)?;
        if clean || matches!(found.stage, stage::ASKED | stage::INVITED) {
            self.s.forget(chat)?;
        } else if found.stage != stage::CLOSED {
            found.stage = stage::CLOSED;
            self.s.close(&found)?;
        }
        Ok(())
    }

    fn tell_read(&mut self, chat: i64, upto: i32) -> Result<(), StoreError> {
        let open = self.s.find(chat)?.is_some_and(|c| c.stage == stage::OPEN);
        if let Some(date) = self.s.date(chat, upto)?.filter(|_| open) {
            self.out.work(SecretWork::Read { chat, upto, date });
        }
        Ok(())
    }

    /// Співрозмовник прочитав усе, написане до `upto`.
    fn read_there(&mut self, chat: i64, upto: i32, date: i32) -> Step<()> {
        if self.s.find(chat)?.is_none() {
            return Ok(());
        }
        // Годинники розходяться, а строк звіряється з нашим: з майбутнього він не почнеться.
        Ok(self.s.read_there(chat, upto, date.min(self.now))?)
    }

    /// Файли, які ще йшли на сервер, більше не потрібні.
    fn stop_loads(&mut self, chat: i64) -> Result<(), StoreError> {
        let unloaded = self.s.unloaded(chat)?.into_iter();
        let stops = unloaded.map(|unsent| Work::Cancel(unsent.random));
        self.out.works.extend(stops);
        Ok(())
    }

    /// Число повідомлення, на яке відповідають: співрозмовник знає лише його.
    fn origin(&self, chat: i64, reply: i64) -> Result<Option<i64>, StoreError> {
        match i32::try_from(reply) {
            Ok(id) if id > 0 => self.s.random(chat, id),
            _ => Ok(None),
        }
    }

    /// Ставить повідомлення з файлом у чергу: пакета в нього ще немає.
    fn queue(&mut self, chat: &SecretChat, reply: Option<i64>, ready: Ready) -> Step<()> {
        let Ready {
            text,
            random,
            content,
            file,
            stored,
        } = ready;
        self.s.hold_file(file.id, stored, self.now)?;
        let id = self.s.add(&SecretMessage {
            chat: chat.chat,
            random,
            date: self.now,
            out: true,
            timer: chat.timer,
            content: content.0.code(),
            text: text.0,
            marks: text.1,
            detail: content.1,
            reply,
            flags: message_flags::PENDING | guard(chat.timer),
            file: Some(file),
        })?;
        self.load(chat.chat, id)
    }

    /// Просить вивантажити файл повідомлення.
    fn load(&mut self, chat: i64, id: i32) -> Step<()> {
        let unloaded = self.s.unloaded(chat)?;
        let Some(unsent) = unloaded.iter().find(|unsent| unsent.id == id) else {
            return Ok(());
        };
        let file = own_row(self.s.message(chat, id))?.and_then(|message| message.file);
        let remote = file.and_then(|file| Remote::decode(file.id, &file.place));
        let Some((size, keys)) = remote.and_then(|remote| Some((remote.size, remote.keys?))) else {
            // Рядок зіпсовано: надіслати нічого.
            return Ok(self.s.not_loaded(chat, id)?);
        };
        self.out.loads.push(Unloaded {
            chat,
            id,
            random: unsent.random,
            size,
            stash: Stash {
                media: unsent.media,
                lock: Some(keys.lock),
            },
            key: Box::new(keys.file),
        });
        Ok(())
    }

    /// Сервер прийняв пакет. `file` — чим він записав файл, який їхав разом: звідти його й брати,
    /// якщо тут для нього забракне місця.
    fn sent(&mut self, chat: i64, number: u32, date: Option<i32>, file: Option<&[u8]>) -> Step<()> {
        let file = file.and_then(server_file);
        let input = file.as_ref().map(|file| {
            let input: enums::InputEncryptedFile = types::InputEncryptedFile {
                id: file.id,
                access_hash: file.access_hash,
            }
            .into();
            input.to_bytes()
        });
        let id = self.s.sent(chat, number, date, input.as_deref())?;
        let Some((id, at)) = id.zip(file) else {
            return Ok(());
        };
        // Рядок міг і зіпсуватись, а повідомлення однаково надіслано.
        let ours = own_row(self.s.message(chat, id)).ok().flatten();
        let Some(ours) = ours.and_then(|message| message.file) else {
            return Ok(());
        };
        if let Some(mut remote) = Remote::decode(ours.id, &ours.place)
            && remote.settle(&at)
            && let Some(place) = remote.encode()
        {
            self.s.set_place(chat, id, place)?;
        }
        Ok(())
    }

    fn came(&mut self, chat: i64, message: Message, date: i32, file: Option<&[u8]>) -> Step<()> {
        if self.s.by_random(chat, message.random_id)?.is_some() {
            return Ok(());
        }
        let timer = message.ttl.max(0);
        let (content, detail) = content(&message.media, timer);
        let text = if content == Content::OneTime {
            String::new()
        } else {
            cut(message.text, SHOWN_MESSAGE_MAX)
        };
        let marks = overheard(&text, message.spans);
        let once = content == Content::OneTime;
        let file = match (message.media, file.and_then(server_file)) {
            (Media::File(note), Some(at)) if once => attached(note.bare(), &at, once)?,
            (Media::File(note), Some(at)) => attached(*note, &at, once)?,
            _ => None,
        };
        let flags = match &file {
            Some(_) if once => guard(timer) | message_flags::ONE_TIME | message_flags::OPENABLE,
            Some(_) => guard(timer),
            None => 0,
        };
        self.s.add(&SecretMessage {
            chat,
            random: message.random_id,
            date,
            out: false,
            timer,
            content: content.code(),
            text,
            marks,
            detail,
            reply: message.reply_to,
            flags,
            file,
        })?;
        Ok(())
    }

    fn heard(&mut self, chat: &mut SecretChat, action: Action, date: i32) -> Step<()> {
        let number = chat.chat;
        match action {
            Action::Timer(seconds) => {
                chat.timer = seconds.max(0);
                self.s.update(chat, true)?;
                let seconds = chat.timer.to_string();
                self.note(number, Content::TimerChanged, &seconds, false)?;
            }
            Action::Read(randoms) => {
                let from = date.min(self.now);
                self.s.start_timers(number, Timers::Named(&randoms), from)?;
            }
            Action::Delete(randoms) => self.s.delete(number, &randoms)?,
            Action::Flush => {
                self.stop_loads(number)?;
                self.s.clear(number)?;
            }
            Action::Screenshot => self.note(number, Content::Screenshot, "", false)?,
            // Решту протокол уже зробив сам, а «набирає» поки не показуємо.
            _ => {}
        }
        Ok(())
    }
}

/// Файл із таймером не зберігають і не копіюють: інакше таймер нічого б не стирав.
const fn guard(timer: i32) -> u32 {
    if timer > 0 {
        message_flags::PROTECTED
    } else {
        0
    }
}

/// Повідомлення з файлом, готове до запису: далі відмовити може лише база.
struct Ready {
    text: Words,
    random: i64,
    content: (Content, String),
    file: File,
    stored: Stored,
}

impl Ready {
    fn new(post: Post, timer: i32) -> Step<Self> {
        let Post {
            letter,
            stash,
            text,
            random,
        } = post;
        let failed = || Fail::No(ChatRefusal::Failed);
        let Stash { media, lock } = stash;
        let key = FileKey::new(&mut OsEntropy).map_err(StoreError::from)?;
        let note = written(letter, timer, key);
        let content = content(&Media::File(Box::new(note.clone())), timer);
        let remote = Remote::secret(note, file_number()?, lock.ok_or_else(failed)?);
        let remote = remote.ok_or_else(failed)?;
        Ok(Self {
            text,
            random,
            content,
            stored: Stored {
                media,
                size: padme(remote.size).unwrap_or(remote.size),
            },
            file: File {
                id: remote.file,
                place: remote.encode().ok_or_else(failed)?,
            },
        })
    }
}

/// Де файл, який піде на сервер ще раз. `None` — запис не прочитати.
fn renewed(file: &File) -> Result<Option<Vec<u8>>, StoreError> {
    let key = FileKey::new(&mut OsEntropy)?;
    let remote = Remote::decode(file.id, &file.place);
    Ok(remote.and_then(|mut remote| {
        remote.renew(key);
        remote.encode()
    }))
}

/// Випадкове число повідомлення.
fn new_random() -> Result<i64, StoreError> {
    let mut bytes = [0; 8];
    OsEntropy.fill(&mut bytes)?;
    Ok(i64::from_le_bytes(bytes))
}

/// Номер файла в базі: випадковий і від'ємний, бо додатні — серверні. Найменшого не буває: з нього
/// немає додатного.
fn file_number() -> Result<i64, StoreError> {
    Ok((new_random()? | i64::MIN).saturating_add(1))
}

fn server_file(tl: &[u8]) -> Option<types::EncryptedFile> {
    match enums::EncryptedFile::from_bytes(tl).ok()? {
        enums::EncryptedFile::File(file) => Some(file),
        enums::EncryptedFile::Empty => None,
    }
}

/// Файл, який прийшов. `None` — ключ не від нього, розмір неможливий чи `once` показати не вийде:
/// повідомлення лишається, а відкрити в ньому нічого.
fn attached(
    note: FileNote,
    at: &types::EncryptedFile,
    once: bool,
) -> Result<Option<File>, StoreError> {
    let mut lock = Lock::default();
    OsEntropy.fill(&mut lock)?;
    let remote = Remote::secret(note, file_number()?, lock);
    Ok(remote.and_then(|mut remote| {
        let ours = remote.settle(at) && (!once || fits_once(&remote));
        let place = remote.encode().filter(|_| ours)?;
        let id = remote.file;
        Some(File { id, place })
    }))
}

/// Скільки секунд одноразове показують, перш ніж піде таймер: рядок, що зник раніше, закрив би й
/// екран. Відео мусить дограти, і починається воно не вмить; фото вистачить округлення.
fn lasts(file: &File) -> i32 {
    const LATE: u32 = 10;
    let remote = Remote::decode(file.id, &file.place);
    let long = remote.filter(|remote| remote.kind != MediaKind::Picture);
    let long = long.map_or(1, |remote| remote.seconds.saturating_add(LATE));
    i32::try_from(long).unwrap_or(i32::MAX)
}

/// Чим файл є на сервері, доки він іще не в повідомленні.
fn input(upload: Uploaded, key: &FileKey) -> Vec<u8> {
    let Uploaded {
        file, parts, big, ..
    } = upload;
    let key_fingerprint = key.fingerprint();
    let input: enums::InputEncryptedFile = if big {
        types::InputEncryptedFileBigUploaded {
            id: file,
            parts,
            key_fingerprint,
        }
        .into()
    } else {
        types::InputEncryptedFileUploaded {
            id: file,
            parts,
            md5_checksum: String::new(),
            key_fingerprint,
        }
        .into()
    };
    input.to_bytes()
}

/// Що про свій файл скаже повідомлення. Фото й відео з таймером до хвилини йдуть файлами: інакше вони
/// були б одноразовими, а таке на диску лежати не може (інваріант 15).
fn described(content: Content, timer: i32, name: String, key: FileKey) -> FileNote {
    let (kind, name, mime) = match content {
        Content::Photo if Kind::Photo.is_once(timer) => {
            (Kind::File, "photo.jpg".to_owned(), "image/jpeg")
        }
        Content::Photo => (Kind::Photo, String::new(), "image/jpeg"),
        // Кружечок і під довгим таймером лишається собою, а відео й кружечок під коротким —
        // одноразові.
        Content::Video | Content::VideoNote if Kind::Video.is_once(timer) => {
            (Kind::File, "video.mp4".to_owned(), "video/mp4")
        }
        Content::Video => (Kind::Video, String::new(), "video/mp4"),
        Content::VideoNote => (Kind::Round, String::new(), "video/mp4"),
        Content::Voice => (Kind::Voice, String::new(), "audio/ogg"),
        _ => {
            let mime = mime(&name);
            (Kind::File, name, mime)
        }
    };
    FileNote {
        kind,
        size: 0,
        key,
        name,
        mime: mime.to_owned(),
        sides: (0, 0),
        seconds: 0,
        wave: Vec::new(),
        thumb: Vec::new(),
    }
}

fn written(letter: Letter, timer: i32, key: FileKey) -> FileNote {
    let whole = |n: u32| i32::try_from(n).unwrap_or(0);
    FileNote {
        size: i64::try_from(letter.size).unwrap_or(0),
        sides: (whole(letter.sides.0), whole(letter.sides.1)),
        seconds: whole(letter.length),
        wave: letter.wave,
        ..described(letter.content, timer, letter.name, key)
    }
}

/// Те саме — із запису в базі.
fn note(remote: Remote, content: u8, timer: i32) -> Option<FileNote> {
    let whole = |n: u32| i32::try_from(n).unwrap_or(0);
    let content = Content::from_code(content)?;
    let key = remote.keys?.file;
    Some(FileNote {
        size: i64::try_from(remote.size).ok()?,
        sides: (whole(remote.sides.0), whole(remote.sides.1)),
        seconds: whole(remote.seconds),
        wave: remote.wave,
        ..described(content, timer, remote.name, key)
    })
}

/// Що показати замість вмісту.
fn content(media: &Media, timer: i32) -> (Content, String) {
    let name = |name: &str| crate::net::line(name);
    match media {
        Media::None => (Content::Text, String::new()),
        Media::File(note) => match note.kind {
            kind if kind.is_once(timer) => (Content::OneTime, String::new()),
            Kind::Photo => (Content::Photo, String::new()),
            Kind::Video => (Content::Video, String::new()),
            Kind::Round => (Content::VideoNote, String::new()),
            Kind::Voice => (Content::Voice, String::new()),
            Kind::Audio => (Content::Audio, name(&note.name)),
            Kind::Animation => (Content::Animation, String::new()),
            Kind::Sticker => (Content::Sticker, String::new()),
            Kind::File => (Content::File, name(&note.name)),
        },
        Media::Place => (Content::Location, String::new()),
        Media::Contact => (Content::Contact, String::new()),
        Media::Foreign | Media::Unknown => (Content::Unsupported, String::new()),
    }
}

/// Чат очима UI.
pub(crate) fn info(chat: SecretChat) -> SecretInfo {
    SecretInfo {
        stage: match chat.stage {
            stage::ASKED | stage::WAITING => SecretStage::Waiting,
            stage::INVITED => SecretStage::Invited,
            stage::JOINING => SecretStage::Joining,
            stage::OPEN => SecretStage::Open,
            _ => SecretStage::Closed,
        },
        timer: u32::try_from(chat.timer).unwrap_or(0),
        print: chat.print,
    }
}

pub(crate) fn is_secret(chat: i64) -> bool {
    secret_id(chat).is_some()
}
