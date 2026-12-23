//! Секретні чати: протокол (`kg-e2e`), база (`kg-store`) і бажання людини. Живе в потоці сховища.
//!
//! **Усе одним записом.** Номер повідомлення, стан протоколу й готовий пакет лягають у базу
//! транзакцією, і лише тоді пакет іде в мережу: номер, використаний двічі, співрозмовник сприйме
//! як підробку й обірве чат. Тож у пам'яті тут — лише те, що не шкода загубити.
//!
//! **Кому вірити.** Сервер переставить, загубить чи підкине що завгодно, а співрозмовник може бути
//! зловмисником. Незрозумілий пакет — у смітник; порушений протокол закриває чат, але не ядро.

use std::sync::Arc;

use grammers_tl_types::{Deserializable, enums};
use kg_crypto::{Entropy, OsEntropy};
use kg_e2e::chat::{
    Action, Chat as Protocol, ChatError, Context, Effect, Kind, Media, Message, ONCE_MAX, Packet,
    key_print,
};
use kg_e2e::{E2eError, Group, Secret};
use kg_ipc::{ChatKind, ChatRefusal, Content, SHOWN_MESSAGE_MAX, SecretInfo, SecretStage, ToUi};
use kg_secmem::{Arena, SecretBuf};
use kg_store::StoreError;
use kg_store::chats::{
    Chats, SecretChat, SecretMessage, SecretNews, SecretPacket, Secrets, Timers, Touched,
    message_flags, secret_id, secret_number,
};

use crate::net::{Parcel, SecretWork, Work, cut};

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
        text: String,
        random: i64,
        /// Замість цього невдалого.
        instead: Option<i32>,
    },
    Delete {
        chat: i64,
        id: i32,
    },
    Read {
        chat: i64,
        upto: i32,
    },
}

impl Wish {
    pub(crate) const fn chat(&self) -> i64 {
        match self {
            Self::Start(chat)
            | Self::Accept(chat)
            | Self::Close { chat, .. }
            | Self::Timer { chat, .. }
            | Self::Send { chat, .. }
            | Self::Delete { chat, .. }
            | Self::Read { chat, .. } => *chat,
        }
    }
}

/// Що з цього вийшло для мережі й UI.
#[derive(Default)]
pub(crate) struct Outcome {
    pub(crate) works: Vec<Work>,
    pub(crate) tell: Vec<ToUi>,
    /// Прийшли повідомлення: сервер мусить дізнатись, що вони в базі.
    pub(crate) letters: bool,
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
}

impl Whisper {
    pub(crate) const fn new(arena: Arena) -> Self {
        Self {
            arena,
            wants: Vec::new(),
            served: 0,
            group: None,
        }
    }

    /// Робить те, чого хоче людина. Друге `Err` — відмова.
    pub(crate) fn grant(
        &mut self,
        db: &mut Chats<'_>,
        wish: Wish,
        now: i32,
    ) -> Result<(Touched, Outcome, Result<(), ChatRefusal>), StoreError> {
        let mut out = Outcome::default();
        let (touched, done) = db.with_secrets(&mut OsEntropy, |s| {
            let chat = wish.chat();
            let mut turn = Turn {
                s,
                out: &mut out,
                now,
            };
            match self.perform(&mut turn, wish) {
                Ok(()) => Ok(Ok(())),
                Err(Fail::No(why)) => Ok(Err(why)),
                Err(Fail::Store(error)) => Err(error),
                Err(Fail::Broken) => {
                    turn.break_up(chat)?;
                    Ok(Err(ChatRefusal::Gone))
                }
            }
        })?;
        Ok((touched, out, done))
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
                let (id, date, bytes) = match Letter::from_bytes(tl) {
                    Ok(Letter::Message(m)) => (m.chat_id, m.date, m.bytes),
                    Ok(Letter::Service(m)) => (m.chat_id, m.date, m.bytes),
                    Err(_) => return Ok(()),
                };
                let chat = secret_number(id);
                (chat, self.letter(&mut turn, chat, date, &bytes))
            }
            SecretNews::Read { chat, upto, date } => (*chat, turn.read_there(*chat, *upto, *date)),
            SecretNews::Sent { chat, number, date } => {
                let date = (*date > 0).then_some(*date);
                (*chat, turn.s.sent(*chat, *number, date).map_err(Fail::from))
            }
            SecretNews::Refused { chat, number } => {
                (*chat, self.refused(&mut turn, *chat, *number))
            }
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
    ) -> Result<Vec<Work>, StoreError> {
        if !db.has_ring() {
            return Ok(Vec::new());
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
        Ok(out.works)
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
                if let Some(id) = instead {
                    let old = turn.s.random(chat.chat, id)?;
                    turn.s.delete(chat.chat, old.as_slice())?;
                }
                let mut talk = self.open(turn, chat)?;
                self.say(turn, &mut talk, (reply, text, random))?;
                self.keep(turn, &talk)
            }
            Wish::Delete { chat, id } => self.delete(turn, chat, id),
            Wish::Read { chat, upto } => {
                let found = turn.find(chat)?;
                let date = turn.s.read(chat, upto, turn.now)?;
                if let Some(date) = date.filter(|_| found.stage == stage::OPEN) {
                    turn.out.work(SecretWork::Read { chat, upto, date });
                }
                Ok(())
            }
        }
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
        self.carry_out(turn, &mut talk, effects, turn.now, None)?;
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

    fn letter(
        &mut self,
        turn: &mut Turn<'_, '_, '_>,
        number: i64,
        date: i32,
        bytes: &[u8],
    ) -> Step<()> {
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
        let mut effects = match talk.protocol.receive(&mut context, bytes) {
            Err(ChatError::Packet | ChatError::Old) => return Ok(()),
            done => done?,
        };
        let mut date = date;
        loop {
            self.carry_out(turn, &mut talk, effects, date, None)?;
            let next = turn.s.take_early(number, talk.protocol.expects());
            let Some((came, early)) = own_row(next)? else {
                break;
            };
            date = came;
            let mut context = self::context(&talk.group, &self.arena, &mut rng, turn.now);
            effects = talk.protocol.resume(&mut context, &early)?;
        }
        self.keep(turn, &talk)
    }

    /// Виконує те, що сказав протокол. `own` — номер повідомлення, яке саме пишемо.
    fn carry_out(
        &self,
        turn: &mut Turn<'_, '_, '_>,
        talk: &mut Talk,
        effects: Vec<Effect>,
        date: i32,
        own: Option<i32>,
    ) -> Step<()> {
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
                Effect::Early(number, bytes) => turn.s.keep_early(chat, number, date, &bytes)?,
                Effect::Message(message) => turn.came(chat, message, date)?,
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
        };
        if let Some(bytes) = packet.bytes {
            parcel.bytes = bytes;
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
        self.carry_out(turn, talk, effects, turn.now, None)
    }

    fn say(
        &self,
        turn: &mut Turn<'_, '_, '_>,
        talk: &mut Talk,
        (reply, text, random): (i64, String, i64),
    ) -> Step<()> {
        let chat = talk.chat.chat;
        let reply = match i32::try_from(reply) {
            Ok(id) if id > 0 => turn.s.random(chat, id)?,
            _ => None,
        };
        let id = turn.s.add(&SecretMessage {
            chat,
            random,
            date: turn.now,
            out: true,
            timer: talk.chat.timer,
            content: Content::Text.code(),
            text: text.clone(),
            detail: String::new(),
            reply,
            flags: message_flags::PENDING,
        })?;
        let mut rng = OsEntropy;
        let mut context = context(&talk.group, &self.arena, &mut rng, turn.now);
        let message = Message {
            random_id: random,
            ttl: talk.chat.timer,
            text,
            media: Media::None,
            reply_to: reply,
        };
        let effects = talk.protocol.send(&mut context, message)?;
        self.carry_out(turn, talk, effects, turn.now, Some(id))
    }

    /// Видаляє в обох, якщо співрозмовник міг це бачити.
    fn delete(&mut self, turn: &mut Turn<'_, '_, '_>, chat: i64, id: i32) -> Step<()> {
        let found = turn.find(chat)?;
        let random = turn.s.random(chat, id)?;
        let random = random.ok_or(Fail::No(ChatRefusal::Gone))?;
        let theirs = found.stage == stage::OPEN && !turn.s.is_own_note(chat, id)?;
        let waiting = turn.s.waiting(chat, id)?;
        turn.s.delete(chat, &[random])?;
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
        let packet = turn.s.refused(chat.chat, number)?.ok_or(Fail::Broken)?;
        let talk = self.open(turn, chat)?;
        self.post(turn, &talk, packet)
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
        let mut random = [0; 8];
        OsEntropy.fill(&mut random).map_err(StoreError::from)?;
        self.s.add(&SecretMessage {
            chat,
            random: i64::from_le_bytes(random),
            date: self.now,
            out,
            timer: 0,
            content: content.code(),
            text: String::new(),
            detail: detail.to_owned(),
            reply: None,
            flags: message_flags::SERVICE,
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
        found.stage = stage::CLOSED;
        self.s.close(&found)
    }

    /// Чату на сервері більше немає. `clean` — співрозмовник прибрав історію в обох.
    fn gone(&mut self, chat: i64, clean: bool) -> Step<()> {
        let Some(mut found) = self.s.find(chat)? else {
            return Ok(());
        };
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

    fn came(&mut self, chat: i64, message: Message, date: i32) -> Step<()> {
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
        self.s.add(&SecretMessage {
            chat,
            random: message.random_id,
            date,
            out: false,
            timer,
            content: content.code(),
            text,
            detail,
            reply: message.reply_to,
            // Файлів секретного чату ця версія не бере, а відкрити його більше нема де.
            flags: if content == Content::OneTime {
                message_flags::ONE_TIME | message_flags::FOREIGN
            } else {
                0
            },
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
            Action::Flush => self.s.clear(number)?,
            Action::Screenshot => self.note(number, Content::Screenshot, "", false)?,
            // Решту протокол уже зробив сам, а «набирає» поки не показуємо.
            _ => {}
        }
        Ok(())
    }
}

/// Що показати замість вмісту. Файлів секретного чату ця версія не бере (`AUDIT.md` D70).
fn content(media: &Media, timer: i32) -> (Content, String) {
    let name = |name: &str| crate::net::line(name);
    match media {
        Media::None => (Content::Text, String::new()),
        Media::File(note) => match note.kind {
            Kind::Photo | Kind::Video if (1..=ONCE_MAX).contains(&timer) => {
                (Content::OneTime, String::new())
            }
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
