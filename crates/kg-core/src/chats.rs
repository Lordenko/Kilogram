//! Чати очима UI: що з бази показати і що для цього спитати в сервера. Живе в потоці сховища, а
//! кожна відповідь — [`Answer`]: повідомлення для UI й роботи для мережі.
//!
//! UI бачить вікно списку й частину одного відкритого чату без пропусків. Дійшли до діри — ядро
//! питає сервер, а відповідь приходить UI, коли сторінка лягла в базу. Чекаємо по одній сторінці в
//! кожен бік: наступна в той самий бік заступає попередню.
//!
//! Розмова — чат або одна його тема ([`Room`]): у групі з темами історія, межі прочитаного й
//! закріплене в кожної теми свої, і цілою таку групу не показуємо.

use kg_crypto::OsEntropy;
use kg_ipc::{
    CHAT_ROWS_MAX, ChatInfo, ChatKind, ChatList, ChatRefusal, ChatRow, ChatView, Content, Delivery,
    DutyNews, FileTrouble, History, LinkInfo, Mark, Media, MediaKind, Message, Once, Origin, Part,
    Posted, ROW_TAGS_MAX, Reply, ReplyTo, ToUi, cover, pack, unpack,
};
use kg_secmem::Arena;
use kg_store::chats::{
    self, Attached, Change, Chats, Header, Load, Outgoing, Quoted, Room, Shown, Stretch, Touched,
    Unread, message_flags, peer_flags,
};
use kg_store::{MediaId, StoreError};

use self::acts::{Answering, Deeds, answering};
use self::duty::Duties;
use self::held::{Held, forget, forgot, origins};
use self::reach::Reaching;
use self::scene::Scenes;
use self::search::Seeking;
pub(crate) use self::songs::Songs;
use self::stock::Stall;
use self::talk::{Watching, place, room_of, within};
use crate::files::{Envelope, Letter, Stash, Unloaded};
use crate::net::{
    LAYER, Page, Remote, SecretWork, Side, TalkWork, Told, Uploaded, Within, Work, channel_number,
    line,
};
use crate::secret::{self, Outcome, Post, Whisper, Wish, is_secret};

mod acts;
mod duty;
mod extra;
mod held;
mod links;
mod reach;
mod scene;
mod search;
mod songs;
mod stock;
mod talk;

pub(crate) use self::acts::Acting;
pub(crate) use self::duty::Errand;
pub(crate) use self::reach::Wanted;
pub(crate) use self::scene::Dressing;
pub(crate) use self::stock::StockAsk;
pub(crate) use self::talk::Talking;

/// Скільки тексту везе один кадр: менше за найбільший кадр IPC, і UI встигає показати.
const FRAME: usize = 512 * 1024;
/// Повідомлень в одній частині історії.
const PART: u16 = 50;
/// Стільки змінених повідомлень відкритого чату простіше показати заново.
const CHANGED_MAX: usize = 200;
/// Найдовше повідомлення: символів UTF-16, як рахує Telegram.
const TEXT_MAX: usize = 4096;
/// Найдовший підпис до фото чи файла.
const CAPTION_MAX: usize = 1024;
/// Номерів видалених в одному кадрі.
const GONE_MAX: usize = 1000;
/// Скільки своє повідомлення можна редагувати.
const EDITABLE: i64 = 48 * 60 * 60;

/// Чого хоче UI.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Ask {
    List {
        view: ChatView,
        first: u32,
        count: u16,
    },
    Open {
        room: Room,
        at: i64,
        /// Лише подивитись: прочитаним чат від цього не стане.
        peek: bool,
    },
    Close,
    Page {
        chat: i64,
        from: i64,
        newer: bool,
    },
    Send {
        room: Room,
        reply: ReplyTo,
        /// Без звуку в тих, хто одержить.
        quiet: bool,
        text: String,
        marks: Vec<u8>,
    },
    Edit {
        chat: i64,
        id: i64,
        text: String,
        marks: Vec<u8>,
    },
    Delete {
        chat: i64,
        ids: Vec<i64>,
        for_all: bool,
    },
    Retry {
        chat: i64,
        id: i64,
    },
    Read {
        chat: i64,
        id: i64,
    },
    /// Повідомлення з файлами: усі або жодного.
    Post {
        envelope: Envelope,
        parcels: Vec<Parcel>,
    },
    /// Одноразове показано.
    Opened {
        chat: i64,
        id: i64,
    },
    /// Голосове грає.
    Heard {
        chat: i64,
        id: i64,
    },
    /// Музика чату довкола повідомлення. Відповідь — [`Answer::songs`].
    Songs {
        chat: i64,
        id: i64,
    },
    /// Файл секретного повідомлення вже на сервері; `None` — і не буде.
    Loaded {
        chat: i64,
        id: i32,
        upload: Option<Uploaded>,
    },
    /// Почати секретний чат із людиною.
    StartSecret(i64),
    AcceptSecret(i64),
    CloseSecret {
        chat: i64,
        forget: bool,
        for_all: bool,
    },
    SecretTimer {
        chat: i64,
        seconds: u32,
    },
    /// Теми, папки, закріплене, пересилання й чернетки.
    Talk(Talking),
    /// Реакції, опитування, відкладене, реклама, картка чату, боти й посилання.
    Duty(Box<Errand>),
    /// Кілька чатів одразу, переходи, хто прочитав, скарга, запрошення й теги папок.
    Act(Box<Acting>),
    /// Панель стікерів, GIF і емодзі.
    Stock(Box<StockAsk>),
    /// Вигляд чату, порядок закріплених і побачені згадки.
    Scene(Dressing),
    /// Кнопки ботів, inline-боти, картки, коментарі, запрошення й «Збережене».
    Reach(Box<Wanted>),
}

/// Повідомлення з файлом.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Parcel {
    pub(crate) letter: Letter,
    pub(crate) cargo: Cargo,
    /// Число, за яким сервер впізнає повтор.
    pub(crate) random: i64,
}

/// Файл, що надсилається.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Cargo {
    /// Уже в сховищі.
    Stored(Stash),
    /// Одноразове: лише в пам'яті (інваріант 15).
    Once(Vec<u8>),
}

impl Ask {
    /// Про який чат, якщо UI чекає на відповідь саме про нього.
    pub(crate) fn chat(&self) -> Option<i64> {
        match self {
            Self::List { .. } | Self::Close | Self::Heard { .. } | Self::Songs { .. } => None,
            Self::Post { envelope, .. } => Some(envelope.chat),
            Self::Open { room, .. } | Self::Send { room, .. } => Some(room.chat),
            Self::Talk(talking) => Some(talking.chat()),
            Self::Duty(errand) => Some(errand.chat()),
            Self::Act(acting) => Some(acting.chat()),
            Self::Stock(ask) => ask.chat(),
            Self::Scene(dressing) => dressing.chat(),
            Self::Reach(wanted) => wanted.chat(),
            Self::Page { chat, .. }
            | Self::Edit { chat, .. }
            | Self::Delete { chat, .. }
            | Self::Retry { chat, .. }
            | Self::Read { chat, .. }
            | Self::Opened { chat, .. }
            | Self::Loaded { chat, .. }
            | Self::StartSecret(chat)
            | Self::AcceptSecret(chat)
            | Self::CloseSecret { chat, .. }
            | Self::SecretTimer { chat, .. } => Some(*chat),
        }
    }

    /// Яке повідомлення міняють: про відмову UI мусить знати, чий текст повернути людині. 0 — ніяке.
    pub(crate) const fn edit(&self) -> i64 {
        match self {
            Self::Edit { id, .. } => *id,
            _ => 0,
        }
    }

    /// Що сказати екрану, коли прохання не виконано: у нього своя відповідь, а не «чат відмовив».
    pub(crate) fn missed(&self) -> Option<ToUi> {
        match self {
            Self::Reach(wanted) => wanted.missed(),
            _ => None,
        }
    }

    /// Під яким номером UI чекає, чи взяв це сервер.
    pub(crate) fn posting(&self) -> Option<u32> {
        match self {
            Self::Duty(errand) => errand.posting(),
            Self::Reach(wanted) => wanted.posting(),
            _ => None,
        }
    }
}

/// Що сказати UI й мережі.
#[derive(Default)]
pub(crate) struct Answer {
    pub(crate) tell: Vec<ToUi>,
    pub(crate) works: Vec<Work>,
    /// Список чатів змінився: показане вікно застаріло.
    pub(crate) list: bool,
    /// Повідомлення зникли, а їхні файли ще тут.
    pub(crate) litter: bool,
    /// Одноразове, яке щойно стало в чергу: число повідомлення і саме фото.
    pub(crate) once: Option<(i64, Vec<u8>)>,
    /// Записано, що одноразове бачили: лише тепер його можна показати.
    pub(crate) opened: bool,
    /// Файли секретних чатів, які спершу мусять опинитись на сервері.
    pub(crate) loads: Vec<Unloaded>,
    /// Сайт, який треба відкрити в браузері: сказати UI, що відкрито, можна лише після цього.
    pub(crate) open: Option<LinkInfo>,
    /// Про що сповістити людину.
    pub(crate) rings: Vec<Ring>,
    /// Чати, у яких непрочитаного вже немає: і сповіщати ні про що.
    pub(crate) calm: Vec<i64>,
    /// Черга для програвача.
    pub(crate) songs: Option<Songs>,
}

/// Нове в чаті, про яке варто сказати.
pub(crate) struct Ring {
    pub(crate) chat: i64,
    /// `None` — секретний чат: його імені сповіщення не каже ніколи, як і офіційні застосунки.
    pub(crate) title: Option<String>,
    pub(crate) loud: bool,
}

impl Answer {
    /// База не змогла.
    pub(crate) fn failed(chat: i64, edit: i64) -> Self {
        Self::refuse(chat, ChatRefusal::Failed).about(edit)
    }

    /// Додає відповідь на те, що UI просив надіслати під номером `posting`: набране лишилось у нього.
    pub(crate) fn about_post(mut self, posting: Option<u32>) -> Self {
        if let Some(number) = posting {
            let why = self.tell.iter().find_map(|told| match told {
                ToUi::ChatRefused { why, .. } => Some(*why),
                _ => None,
            });
            self.tell
                .push(ToUi::Duty(DutyNews::Posted(Posted { number, why })));
        }
        self
    }

    fn refuse(chat: i64, why: ChatRefusal) -> Self {
        let mut answer = Self::default();
        answer.tell.push(ToUi::ChatRefused {
            chat,
            why,
            wait: 0,
            edit: 0,
        });
        answer
    }

    /// Чому повідомлення з файлом не стало в чергу; `None` — стало.
    pub(crate) fn trouble(&self) -> Option<FileTrouble> {
        self.tell.iter().find_map(|told| match told {
            ToUi::ChatRefused { why, .. } => Some(match why {
                ChatRefusal::Gone => FileTrouble::Gone,
                ChatRefusal::Forbidden => FileTrouble::Forbidden,
                ChatRefusal::TooMany => FileTrouble::Busy,
                _ => FileTrouble::Failed,
            }),
            _ => None,
        })
    }

    /// Те саме, але відмову скажуть файли; решту — закритий чат, прощання — треба сказати однаково.
    pub(crate) fn take_trouble(&mut self) -> Option<FileTrouble> {
        let why = self.trouble();
        let refused = |told: &ToUi| matches!(told, ToUi::ChatRefused { .. });
        self.tell.retain(|told| !refused(told));
        why
    }

    fn add(&mut self, out: Outcome) {
        self.works.extend(out.works);
        self.tell.extend(out.tell);
        self.loads.extend(out.loads);
        self.opened |= out.opened;
    }

    /// Номери повідомлень, про які вже сказано.
    fn told(&self) -> Vec<i64> {
        let messages = self.tell.iter().filter_map(|told| match told {
            ToUi::Messages { messages, .. } => Some(messages),
            _ => None,
        });
        messages.flatten().map(|m| m.id).collect()
    }

    /// Відмова — про зміну повідомлення `id`.
    fn about(mut self, id: i64) -> Self {
        for told in &mut self.tell {
            if let ToUi::ChatRefused { edit, .. } = told {
                *edit = id;
            }
        }
        self
    }
}

/// Коли й чим позначати нове: час і випадкове число.
#[derive(Clone, Copy)]
pub(crate) struct Stamp {
    pub(crate) now: i32,
    pub(crate) random: i64,
}

/// Чим стало прохання про секретний чат.
enum Asked {
    Wish(Wish),
    Refused(i64, ChatRefusal),
}

/// Відкритий чат.
struct Open {
    /// Так розмову назвав UI: групу з темами він може відкрити й без теми.
    asked: Room,
    room: Room,
    /// Чи відома тема: щойно відкрита може бути новою, а відома й зникла — її видалили.
    named: bool,
    within: Within,
    /// Те саме, що `first` і `last`, але з минулого разу: доки відповідь дійде, UI показує його.
    before: Option<(i64, i64)>,
    /// Найстаріше й найновіше з показаних. Старіші UI отримує лише частинами історії, а новіші —
    /// підряд за останнім.
    first: i64,
    last: i64,
    /// Чи це кінець чату: наступні нові — просто за ним.
    end: bool,
    /// Сторінка, з якої чат відкриється, або старіші.
    older: Option<Wait>,
    newer: Option<Wait>,
    /// Останнє показане й останнє в чаті, між якими сервер нічого не знайшов: ще раз про те саме
    /// не питати.
    nothing: Option<(i64, i32)>,
    /// Лише дивляться: серверу про прочитане не кажемо.
    peek: bool,
    /// Доки прочитали групу, теми якої показано одним чатом, хоч самих тем ще не знаємо; 0 — усе
    /// сказано. Серверу про прочитане кажуть про кожну тему окремо.
    unsaid: i32,
}

/// Сторінка, якої чекаємо від сервера.
#[derive(Clone, Copy)]
struct Wait {
    page: Page,
    part: Part,
    /// Біля чого відкривали.
    at: i64,
    /// Просив не UI: він досі вважає, що стоїть у кінці чату.
    own: bool,
}

impl Wait {
    /// Чи це та сторінка: від попередньої спроби могла прийти інша.
    fn is(&self, room: Room, lo: i32, next: i32) -> bool {
        let from = self.page.from;
        self.page.room == room && (from == 0 || (lo <= from && next >= from))
    }
}

/// Що саме показано UI одного акаунта.
pub(crate) struct Book {
    open: Option<Open>,
    /// Закриті, які UI ще тримає в пам'яті, від найдавнішої.
    held: Vec<Held>,
    /// Що про них треба сказати.
    owed: Vec<ToUi>,
    whisper: Whisper,
    watching: Watching,
    seeking: Seeking,
    duties: Duties,
    deeds: Deeds,
    stall: Stall,
    scenes: Scenes,
    reaching: Reaching,
    /// Кому відмовити, коли базі знову вдасться записати.
    stumbled: Vec<ToUi>,
}

impl Book {
    /// `arena` — ключам секретного чату, поки над ним працюють.
    pub(crate) fn new(arena: Arena) -> Self {
        Self {
            open: None,
            held: Vec::new(),
            owed: Vec::new(),
            whisper: Whisper::new(arena),
            watching: Watching::default(),
            seeking: Seeking::default(),
            duties: Duties::default(),
            deeds: Deeds::default(),
            stall: Stall::default(),
            scenes: Scenes::default(),
            reaching: Reaching::default(),
            stumbled: Vec::new(),
        }
    }

    pub(crate) fn ask(
        &mut self,
        db: &mut Chats<'_>,
        ask: Ask,
        stamp: Stamp,
    ) -> Result<Answer, StoreError> {
        let ask = match self.wish(db, ask, stamp)? {
            Ok(ask) => ask,
            Err(Asked::Wish(wish)) => return self.grant(db, vec![wish], stamp.now),
            Err(Asked::Refused(chat, why)) => return Ok(Answer::refuse(chat, why)),
        };
        match ask {
            Ask::List { view, first, count } => self.list(db, view, (first, count), stamp.now),
            Ask::Open { room, at, peek } => {
                let before = self.unhold(room);
                let left = self.hold();
                self.owed.extend(left);
                let met = self.meet(db, room.chat, 0)?;
                let calmed = if peek { None } else { calm(db, room.chat)? };
                let mut answer = self.open(db, (room, at), peek, stamp.now)?;
                if let Some(open) = &mut self.open {
                    open.before = before;
                }
                if let Some(touched) = met {
                    self.look_at_held(db, &touched);
                    let more = self.show_open(db, touched, stamp.now)?;
                    answer.works.extend(more.works);
                }
                if let Some(touched) = calmed {
                    join(&mut answer, self.show(db, touched, stamp.now)?);
                }
                answer.tell.append(&mut self.owed);
                Ok(answer)
            }
            Ask::Close => {
                let left = self.hold();
                self.deeds.closed();
                self.closed_reach();
                let mut answer = self.closed_duty();
                answer.tell.extend(left);
                Ok(answer)
            }
            Ask::Page { chat, from, newer } => {
                // Запізніле: чат уже закрито.
                let Some(open) = self.open.as_ref().filter(|open| open.room.chat == chat) else {
                    return Ok(Answer::default());
                };
                // Або відкривається наново, і вікно UI вже не те, від якого він просить.
                if open.older.is_some_and(|wait| wait.part == Part::Opened) {
                    return Ok(Answer::default());
                }
                let part = if newer { Part::Newer } else { Part::Older };
                // Ненадіслані — від'ємні: новіших за них немає, а старіші — весь чат.
                let from = i32::try_from(from).unwrap_or(0).max(0);
                self.part(db, open.room, part, from, false, stamp.now)
            }
            Ask::Send {
                room,
                reply,
                quiet,
                text,
                marks,
            } => match clean(&text, &marks, TEXT_MAX) {
                Ok((text, _)) if text.is_empty() => {
                    Ok(Answer::refuse(room.chat, ChatRefusal::Failed))
                }
                Ok((text, marks)) => {
                    let Answering {
                        reply,
                        quote,
                        excerpt,
                    } = match answering(db, room.chat, reply)? {
                        Ok(to) => to,
                        Err(why) => return Ok(Answer::refuse(room.chat, why)),
                    };
                    let out = Outgoing {
                        num: 0,
                        random: stamp.random,
                        chat: room.chat,
                        topic: room.topic,
                        text,
                        marks,
                        reply,
                        quote,
                        excerpt,
                        edit: 0,
                        load: None,
                        album: None,
                        forward: None,
                        quiet,
                        later: 0,
                    };
                    self.send(db, room, vec![out], stamp.now)
                }
                Err(why) => Ok(Answer::refuse(room.chat, why)),
            },
            Ask::Post { envelope, parcels } if envelope.edit != 0 => {
                self.replace(db, &envelope, parcels, stamp.now)
            }
            Ask::Post { envelope, parcels } => self.post(db, envelope, parcels, stamp),
            Ask::Opened { chat, id } => {
                let Ok(id) = i32::try_from(id) else {
                    return Ok(Answer::refuse(chat, ChatRefusal::Gone));
                };
                let touched = db.apply(LAYER, &[Change::OpenedHere(id)])?;
                let mut answer = self.show(db, touched, stamp.now)?;
                answer.works.push(Work::Opened(id));
                answer.opened = true;
                Ok(answer)
            }
            Ask::Heard { chat, id } => {
                // Своє, ще не надіслане: слухати його можна, а сказати нікому.
                let Some(id) = i32::try_from(id).ok().filter(|id| *id > 0) else {
                    return Ok(Answer::default());
                };
                let touched = db.apply(LAYER, &[Change::HeardHere { chat, id }])?;
                let fresh = touched.messages.contains_key(&(chat, id.into()));
                let mut answer = self.show(db, touched, stamp.now)?;
                answer
                    .works
                    .extend(fresh.then_some(Work::Heard { chat, id }));
                Ok(answer)
            }
            Ask::Songs { chat, id } => songs::songs(db, chat, id),
            Ask::Edit {
                chat,
                id,
                text,
                marks,
            } => edit(db, (chat, id), &text, &marks, stamp.now),
            Ask::Delete { chat, ids, for_all } => self.delete(db, chat, &ids, for_all, stamp.now),
            Ask::Retry { chat, id } => match db.retry(chat, id)? {
                Some((touched, out)) => {
                    let mut answer = self.show(db, touched, stamp.now)?;
                    answer.works.push(Work::Send(out));
                    Ok(answer)
                }
                None => Ok(Answer::refuse(chat, ChatRefusal::Gone)),
            },
            Ask::Read { chat, id } => {
                let open = self.open.as_ref();
                if open.is_some_and(|open| open.peek && open.room.chat == chat) {
                    return Ok(Answer::default());
                }
                let open = open.map(|open| open.room);
                let room = open
                    .filter(|room| room.chat == chat)
                    .unwrap_or_else(|| chat.into());
                // Чиї повідомлення прочитано в групі з темами, без теми не сказати.
                let Some(header) = place(db, room)? else {
                    return Ok(Answer::default());
                };
                // У «Збереженого» непрочитаного не буває, а номер його розмови сервер узяв би за своє
                // повідомлення.
                if room_of(db, &header, room)? != room || db.saved_from(room)? != 0 {
                    return Ok(Answer::default());
                }
                let upto = i32::try_from(id).unwrap_or(header.top).min(header.top);
                let (touched, fresh) = db.read_up_to(room, upto)?;
                let mut answer = self.show(db, touched, stamp.now)?;
                let forum = header.flags & peer_flags::FORUM != 0;
                if forum && room.topic == 0 && !db.has_topics(chat)? {
                    // Тем ще не знаємо: скажемо, щойно сервер їх назве.
                    if let Some(open) = &mut self.open {
                        open.unsaid = open.unsaid.max(upto);
                    }
                } else if forum && room.topic == 0 {
                    // Теми показано одним чатом, а межі прочитаного в кожної свої.
                    for room in db.unread_topics(chat, upto)? {
                        let (touched, fresh) = db.read_up_to(room, upto)?;
                        join(&mut answer, self.show(db, touched, stamp.now)?);
                        let read = Work::Read { room, upto };
                        answer.works.extend(fresh.then_some(read));
                    }
                } else if fresh {
                    answer.works.push(Work::Read { room, upto });
                    join(&mut answer, self.read_comments(db, room, upto, stamp.now)?);
                }
                Ok(answer)
            }
            Ask::Talk(talking) => self.talk(db, talking, stamp),
            Ask::Duty(errand) => self.errand(db, *errand, stamp),
            Ask::Act(acting) => self.act(db, *acting, stamp),
            Ask::Stock(ask) => self.stock(db, *ask, stamp),
            Ask::Scene(dressing) => self.dress(db, dressing, stamp),
            Ask::Reach(wanted) => self.reach_for(db, *wanted, stamp),
            // Ці виконує `grant`.
            Ask::Loaded { .. }
            | Ask::StartSecret(_)
            | Ask::AcceptSecret(_)
            | Ask::CloseSecret { .. }
            | Ask::SecretTimer { .. } => Ok(Answer::default()),
        }
    }

    /// Чи це про секретний чат: його повідомлень сервер не знає, тож і роблять із ними інше.
    /// `Ok` — ні, звичайне прохання.
    fn wish(
        &mut self,
        db: &Chats<'_>,
        ask: Ask,
        stamp: Stamp,
    ) -> Result<Result<Ask, Asked>, StoreError> {
        let wish = match ask {
            Ask::StartSecret(user) => {
                let person = db.header(user)?.map(|header| kind(&header));
                if person != Some(ChatKind::Person) {
                    return Ok(Err(Asked::Refused(user, ChatRefusal::Forbidden)));
                }
                Wish::Start(user)
            }
            Ask::AcceptSecret(chat) => Wish::Accept(chat),
            Ask::CloseSecret {
                chat,
                forget,
                for_all,
            } => Wish::Close {
                chat,
                forget,
                for_all,
            },
            Ask::SecretTimer { chat, seconds } => Wish::Timer { chat, seconds },
            // Дії самі знають, що для секретного чату інакше.
            Ask::Act(_) => return Ok(Ok(ask)),
            ask if !ask.chat().is_some_and(is_secret) => return Ok(Ok(ask)),
            // «Без звуку» й спойлера секретні чати поки не несуть (`AUDIT.md` D241): краще відмова, ніж
            // не те, що просили.
            Ask::Send {
                room, quiet: true, ..
            } => return Ok(Err(Asked::Refused(room.chat, ChatRefusal::Forbidden))),
            Ask::Send {
                room,
                reply,
                text,
                marks,
                quiet: false,
            } => match clean(&text, &marks, TEXT_MAX) {
                Ok((text, _)) if text.is_empty() => {
                    return Ok(Err(Asked::Refused(room.chat, ChatRefusal::Failed)));
                }
                Ok(text) => {
                    self.whispered(room.chat);
                    Wish::Send {
                        chat: room.chat,
                        reply: reply.id,
                        text,
                        random: stamp.random,
                        instead: None,
                    }
                }
                Err(why) => return Ok(Err(Asked::Refused(room.chat, why))),
            },
            Ask::Retry { chat, id } => {
                let failed = |shown: &Shown| shown.flags & message_flags::FAILED != 0;
                let (Some(shown), Ok(id)) = (db.message(chat, id)?, i32::try_from(id)) else {
                    return Ok(Err(Asked::Refused(chat, ChatRefusal::Gone)));
                };
                if !failed(&shown) {
                    return Ok(Err(Asked::Refused(chat, ChatRefusal::Gone)));
                }
                let random = stamp.random;
                if shown.file.is_some() {
                    return Ok(Err(Asked::Wish(Wish::Again { chat, id, random })));
                }
                Wish::Send {
                    chat,
                    reply: shown.reply.as_ref().map_or(0, |reply| reply.id.into()),
                    text: (shown.text, shown.marks),
                    random: stamp.random,
                    instead: Some(id),
                }
            }
            Ask::Read { chat, id } => {
                let open = self.open.as_ref();
                if open.is_some_and(|open| open.peek && open.room.chat == chat) {
                    return Ok(Ok(ask));
                }
                let top = db.header(chat)?.map_or(0, |header| header.top);
                Wish::Read {
                    chat,
                    upto: i32::try_from(id).unwrap_or(top).min(top),
                }
            }
            Ask::Opened { chat, id } => match i32::try_from(id) {
                Ok(id) => Wish::Opened { chat, id },
                Err(_) => return Ok(Err(Asked::Refused(chat, ChatRefusal::Gone))),
            },
            Ask::Loaded { chat, id, upload } => Wish::Loaded { chat, id, upload },
            Ask::Post { envelope, parcels } => {
                let Envelope {
                    chat,
                    reply,
                    quiet,
                    later,
                    edit,
                    ..
                } = envelope;
                let refuse = |why| Ok(Err(Asked::Refused(chat, why)));
                let hidden = |parcel: &Parcel| parcel.letter.label.spoiler;
                // Надісланого тут не міняють: замість заміни пішов би ще один файл. Відкладених секретні
                // чати не мають: тримав би їх сервер, а він їх не прочитає.
                if edit != 0 || quiet || later != 0 || parcels.iter().any(hidden) {
                    return refuse(ChatRefusal::Forbidden);
                }
                let (groups, captioned) = arrange(parcels);
                let shared = (envelope.text.as_str(), envelope.marks.as_slice());
                let captions = match captions(&groups, captioned, shared) {
                    Ok(captions) => captions,
                    Err(why) => return refuse(why),
                };
                let typed = captions.iter().any(|(text, _)| !text.is_empty());
                let mut posts = Vec::new();
                for (parcel, text) in groups.into_iter().flatten().zip(captions) {
                    // Одноразове в секретному чаті — це таймер самого чату.
                    let Cargo::Stored(stash) = parcel.cargo else {
                        return refuse(ChatRefusal::Forbidden);
                    };
                    posts.push(Post {
                        letter: parcel.letter,
                        stash,
                        text,
                        random: parcel.random,
                    });
                }
                if typed {
                    self.whispered(chat);
                }
                let reply = reply.id;
                Wish::Post { chat, reply, posts }
            }
            ask => return Ok(Ok(ask)),
        };
        Ok(Err(Asked::Wish(wish)))
    }

    /// Скільки б їх не було, запис один: блокування чекає кінця завдання (правило 12).
    fn grant(
        &mut self,
        db: &mut Chats<'_>,
        wishes: Vec<Wish>,
        now: i32,
    ) -> Result<Answer, StoreError> {
        let Some(chat) = wishes.first().map(Wish::chat) else {
            return Ok(Answer::default());
        };
        if !db.has_ring() {
            return Ok(Answer::refuse(chat, ChatRefusal::Failed));
        }
        let (touched, out, refused) = self.whisper.grant(db, wishes, now)?;
        let mut answer = self.show_all(db, touched, now)?;
        answer.add(out);
        for (chat, why) in refused {
            join(&mut answer, Answer::refuse(chat, why));
        }
        Ok(answer)
    }

    /// Показує зміни разом із тим, що додалось у кінці відкритого чату.
    fn show_all(
        &mut self,
        db: &Chats<'_>,
        touched: Touched,
        now: i32,
    ) -> Result<Answer, StoreError> {
        let mut answer = self.show(db, touched, now)?;
        let more = self.catch_up(db, &answer.told(), now)?;
        join(&mut answer, more);
        Ok(answer)
    }

    /// Записує зміни від сервера.
    pub(crate) fn apply(
        &mut self,
        db: &mut Chats<'_>,
        changes: &[Change],
        now: i32,
    ) -> Result<Answer, StoreError> {
        let mut out = Outcome::default();
        let whisper = &mut self.whisper;
        let touched = db.apply_with(LAYER, changes, &mut OsEntropy, &mut |s, news| {
            whisper.hear(s, news, now, &mut out)
        });
        let touched = match touched {
            Ok(touched) => {
                self.whisper.settle();
                touched
            }
            Err(error) => {
                self.stumbled = self.whisper.give_up(ChatRefusal::Failed, 0);
                return Err(error);
            }
        };
        // Повідомлення вже в базі: тепер серверу можна його забути.
        let qts = changes.iter().find_map(|change| match change {
            Change::State(state) if out.letters => Some(state.qts),
            _ => None,
        });
        out.works
            .extend(qts.map(|qts| Work::Secret(SecretWork::Received(qts))));
        let mut answer = self.show(db, touched, now)?;
        answer.add(out);
        answer.tell.append(&mut self.stumbled);
        let own = |change: &Change| matches!(change, Change::Peer(peer) if self.is_me(peer.id));
        if changes.iter().any(own) {
            answer.tell.extend(self.tell_me(db)?);
        }
        let came = |wait: &mut Wait| {
            changes.iter().any(|change| {
                matches!(change, Change::Page { room, lo, next, .. } if wait.is(*room, *lo, *next))
            })
        };
        let open = self.open.as_mut();
        let (older, newer) = open.map_or((None, None), |open| {
            (open.older.take_if(came), open.newer.take_if(came))
        });
        for Wait { page, part, at, .. } in older.into_iter().chain(newer) {
            let more = match part {
                Part::Opened => self.around(db, page.room, at, true, now)?,
                part => self.part(db, page.room, part, page.from, true, now)?,
            };
            join(&mut answer, more);
            let top = place(db, page.room)?.map_or(0, |header| header.top);
            if let Some(open) = &mut self.open
                && part == Part::Newer
                && open.last == page.from.into()
            {
                open.nothing = Some((open.last, top));
            }
        }
        let more = self.read_late(db, now)?;
        join(&mut answer, more);
        let more = self.catch_up(db, &answer.told(), now)?;
        join(&mut answer, more);
        Ok(answer)
    }

    /// Стирає повідомлення, чий строк минув. Другим — коли наступний.
    pub(crate) fn expire(
        &mut self,
        db: &mut Chats<'_>,
        now: i32,
    ) -> Result<(Answer, Option<i32>), StoreError> {
        let (touched, next) = db.expire(now)?;
        Ok((self.show(db, touched, now)?, next))
    }

    /// Чого сервер чи мережа не зробили.
    ///
    /// # Errors
    /// Помилка бази.
    pub(crate) fn told(
        &mut self,
        db: &mut Chats<'_>,
        told: Vec<Told>,
        now: i32,
    ) -> Result<Answer, StoreError> {
        let mut answer = Answer::default();
        for told in told {
            let (chat, why, wait, edit) = match told {
                // Про файли знає головний потік: сюди воно не доходить.
                Told::Again(_) => continue,
                Told::Typing { room, who, act } => {
                    answer.tell.extend(self.overheard(db, (room, who), act)?);
                    continue;
                }
                Told::Notice(notice) => {
                    answer.tell.push(talk::notice(notice));
                    continue;
                }
                Told::Found(found) => {
                    answer.tell.extend(self.found(db, *found)?);
                    continue;
                }
                Told::Contacts => {
                    answer.tell.extend(self.contacts_came(db)?);
                    continue;
                }
                Told::Duty(news) => {
                    let more = self.heard_duty(db, *news, now)?;
                    join(&mut answer, more);
                    continue;
                }
                Told::Act(news) => {
                    let more = self.heard_act(db, *news)?;
                    join(&mut answer, more);
                    continue;
                }
                Told::Stock(news) => {
                    let more = self.heard_stock(db, *news, now)?;
                    join(&mut answer, more);
                    continue;
                }
                Told::Scene(news) => {
                    let more = self.heard_scene(db, *news)?;
                    join(&mut answer, more);
                    continue;
                }
                Told::Reach(news) => {
                    let more = self.heard_reach(db, *news, now)?;
                    join(&mut answer, more);
                    continue;
                }
                Told::NoGroup { why, wait } => {
                    answer.tell.extend(self.whisper.give_up(why, wait));
                    continue;
                }
                Told::Refused {
                    chat,
                    why,
                    wait,
                    edit,
                } => {
                    self.never(chat);
                    (chat, why, wait, edit)
                }
                Told::NoPage { page, why, wait } => {
                    let Some(open) = &mut self.open else {
                        continue;
                    };
                    let same = |wait: &mut Wait| wait.page == page;
                    let older = open.older.take_if(same);
                    match older.or_else(|| open.newer.take_if(same)) {
                        // UI про цю сторінку не знає. Сервер назвав, скільки чекати, — робота
                        // дочекається сама, а решту невдач виправить наступна зміна в чаті:
                        // питати одразу знову було б колом.
                        Some(own) if own.own => {
                            if wait > 0 {
                                open.newer = Some(own);
                                answer.works.push(Work::Page(page));
                            } else {
                                open.end = true;
                            }
                            continue;
                        }
                        Some(_) => (page.room.chat, why, wait, 0),
                        None => continue,
                    }
                }
            };
            answer.tell.push(ToUi::ChatRefused {
                chat,
                why,
                wait,
                edit,
            });
        }
        Ok(answer)
    }

    /// Чого чекали від попередньої синхронізації: нова про це не знає. `reads` — прочитане в
    /// секретних чатах, про яке сервер ще не чув.
    pub(crate) fn unanswered(
        &mut self,
        db: &mut Chats<'_>,
        reads: &[(i64, i32)],
        now: i32,
    ) -> (Vec<Work>, Vec<Unloaded>) {
        let waits = self.open.iter().flat_map(|open| [open.older, open.newer]);
        let mut works: Vec<_> = waits.flatten().map(|wait| Work::Page(wait.page)).collect();
        // Не прочиталось — спробує наступна синхронізація, а звичайні чати чекати не мусять.
        let (more, loads) = self.whisper.resume(db, reads, now).unwrap_or_default();
        works.extend(more);
        works.extend(self.unanswered_talk(db).unwrap_or_default());
        works.extend(self.unanswered_duty());
        works.extend(self.unanswered_stock(db, now).unwrap_or_default());
        works.extend(self.unanswered_scene());
        (works, loads)
    }

    fn open(
        &mut self,
        db: &Chats<'_>,
        (room, at): (Room, i64),
        peek: bool,
        now: i32,
    ) -> Result<Answer, StoreError> {
        self.open = None;
        let (asked, chat) = (room, room.chat);
        let Some(header) = db.header(chat)? else {
            return Ok(Answer::refuse(chat, ChatRefusal::Gone));
        };
        let room = room_of(db, &header, asked)?;
        let within = within(db, &header, room)?;
        self.open = Some(Open {
            asked,
            room,
            named: false,
            within,
            before: None,
            first: 0,
            last: 0,
            end: false,
            older: None,
            newer: None,
            nothing: None,
            peek,
            unsaid: 0,
        });
        let mut answer = Answer::default();
        answer.tell.extend(self.info(db, now)?);
        join(&mut answer, self.opened_scene(db, &header)?);
        // Прочитаним чат із непрочитаними робить показане, а позначку, поставлену руками, — вже
        // те, що його відкрили.
        if header.marked && !peek && !is_secret(chat) {
            answer.works.push(Work::Unmark(chat));
        }
        join(&mut answer, self.opened_talk(db, &header, room, now)?);
        join(&mut answer, self.opened_duty(db, &header, now)?);
        answer.tell.extend(self.opened_reach(db, chat)?);
        let more = self.around(db, room, at, false, now)?;
        join(&mut answer, more);
        Ok(answer)
    }

    /// Що UI знає про відкриту розмову.
    fn info(&mut self, db: &Chats<'_>, now: i32) -> Result<Option<ToUi>, StoreError> {
        let Some(open) = &mut self.open else {
            return Ok(None);
        };
        let Some(header) = place(db, open.room)? else {
            return Ok(None);
        };
        let secret = if is_secret(header.chat) {
            db.secret(header.chat)?.map(secret::info)
        } else {
            None
        };
        let mut topic = match open.room.topic {
            0 => None,
            _ => db.topic(open.room)?,
        };
        open.named = topic.is_some();
        // Розмова «Збереженого» зветься так, як той, звідки воно.
        if let (Within::Saved(from), Some(topic)) = (open.within, &mut topic) {
            topic.title = self.named(db, from)?.1;
        }
        Ok(Some(ToUi::Chat(ChatInfo {
            chat: header.chat,
            kind: kind(&header),
            title: header.title.clone(),
            can_write: header.flags & peer_flags::WRITE != 0,
            protected: header.flags & peer_flags::PROTECTED != 0,
            read_out: header.read_out.into(),
            read_in: header.read_in.into(),
            unread: header.unread,
            secret,
            // Показана одним чатом і відкривається, як чат.
            forum: header.flags & (peer_flags::FORUM | peer_flags::FLAT) == peer_flags::FORUM,
            flat: header.flags & peer_flags::FLAT != 0,
            topic: topic.map(|topic| talk::topic_info(&header, &topic, now)),
            can_pin: header.flags & peer_flags::PIN != 0 && !is_secret(header.chat),
            muted: header.muted > now,
            can_join: talk::can_join(&header),
            can_leave: talk::can_leave(&header),
            trust: extra::trust(header.flags),
            photo: header.face,
            acts: acts::acts(&header),
            mentions: header.stirs.mentions,
            reactions: header.stirs.reactions,
            lives: u32::try_from(header.lives).unwrap_or(0),
        })))
    }

    /// Вікно щойно відкритого чату. `fetched` — сторінка від сервера вже прийшла: удруге за один
    /// раз не питаємо, показуємо що є.
    fn around(
        &mut self,
        db: &Chats<'_>,
        room: Room,
        at: i64,
        fetched: bool,
        now: i32,
    ) -> Result<Answer, StoreError> {
        let chat = room.chat;
        // Секретний чат увесь у базі: сервер про нього нічого не додасть.
        let fetched = fetched || is_secret(chat);
        let Some(header) = place(db, room)? else {
            return Ok(Answer::default());
        };
        let wanted = i32::try_from(at).ok().filter(|at| *at > 0);
        let place = match wanted {
            Some(at) if fetched => db.nearest(room, at)?,
            Some(from) => match stand(db, room, from)? {
                Some(id) => Some(id),
                None => return Ok(self.fetch(room, from, Side::Around, Part::Opened, at)),
            },
            // Ніколи не відкритий чат показуємо з кінця: початок непрочитаного — це весь він.
            None if header.unread > 0 && header.read_in > 0 => {
                match db.first_unread(room, header.read_in)? {
                    Unread::At(id) => Some(id),
                    Unread::Hole if !fetched => {
                        let from = header.read_in;
                        return Ok(self.fetch(room, from, Side::Around, Part::Opened, at));
                    }
                    Unread::Hole | Unread::Nothing => None,
                }
            }
            None => None,
        };
        let row = match place {
            Some(id) => db.message(chat, id.into())?.map(|row| (id, row)),
            None => None,
        };
        let view = View::new(&header, now).within(room.topic);
        let history = if let Some((id, row)) = row {
            // Повна частина в кожен бік: UI замінює цим показане, тож вона мусить накрити й високе
            // вікно коротких повідомлень, хоч би де в ньому стояло `id`.
            let older = db.older(room, Some(id), PART, false)?;
            let newer = db.newer(room, id, PART, false)?;
            // Два боки ділять кадр порівну.
            let (mut messages, start) = view.before(&older, FRAME >> 1);
            messages.push(view.message(&row));
            let (newer, end) = view.after(&newer, FRAME >> 1);
            messages.extend(newer);
            History {
                chat,
                topic: room.topic,
                part: Part::Opened,
                start,
                end,
                at: id.into(),
                messages,
            }
        } else {
            let older = db.older(room, None, PART, fetched)?;
            if older.hole && older.messages.is_empty() && !fetched {
                let mut answer = self.fetch(room, 0, Side::Older, Part::Opened, 0);
                // Своє ненадіслане видно й тоді, коли решту ще вантажимо.
                if let Some(ToUi::History(history)) = answer.tell.pop() {
                    tell_history(&mut answer, &view, history, &db.outbox(room)?);
                }
                return Ok(answer);
            }
            let (messages, start) = view.before(&older, FRAME);
            History {
                chat,
                topic: room.topic,
                part: Part::Opened,
                start,
                end: true,
                at: 0,
                messages,
            }
        };
        self.reached(&history);
        let queued = if history.end {
            db.outbox(room)?
        } else {
            Vec::new()
        };
        let mut answer = Answer::default();
        tell_history(&mut answer, &view, history, &queued);
        Ok(answer)
    }

    /// Наступна частина в один бік. `from` 0 — від кінця.
    fn part(
        &mut self,
        db: &Chats<'_>,
        room: Room,
        part: Part,
        from: i32,
        fetched: bool,
        now: i32,
    ) -> Result<Answer, StoreError> {
        let fetched = fetched || is_secret(room.chat);
        let Some(header) = place(db, room)? else {
            return Ok(Answer::default());
        };
        let view = View::new(&header, now).within(room.topic);
        let mut history = History {
            chat: room.chat,
            topic: room.topic,
            part,
            start: false,
            end: false,
            at: 0,
            messages: Vec::new(),
        };
        let stuck = |s: &Stretch| s.hole && s.messages.is_empty();
        if part == Part::Newer {
            let newer = if from == 0 {
                Stretch {
                    done: true,
                    ..Stretch::default()
                }
            } else {
                db.newer(room, from, PART, fetched)?
            };
            if stuck(&newer) && !fetched {
                return Ok(self.fetch(room, from, Side::Newer, part, 0));
            }
            (history.messages, history.end) = view.after(&newer, FRAME);
            // Сервер каже, що новіших немає: решту принесе потік оновлень.
            history.end |= stuck(&newer);
        } else {
            let older = db.older(room, (from != 0).then_some(from), PART, fetched)?;
            if stuck(&older) && !fetched {
                return Ok(self.fetch(room, from, Side::Older, part, 0));
            }
            (history.messages, history.start) = view.before(&older, FRAME);
            history.start |= stuck(&older);
        }
        self.reached(&history);
        let queued = if history.end {
            db.outbox(room)?
        } else {
            Vec::new()
        };
        let mut answer = Answer::default();
        tell_history(&mut answer, &view, history, &queued);
        Ok(answer)
    }

    /// Питає сервер. Щойно відкритому чату одразу каже, що вантажить.
    fn fetch(&mut self, room: Room, from: i32, side: Side, part: Part, at: i64) -> Answer {
        let page = Page {
            room,
            from,
            side,
            within: self.open.as_ref().map_or(Within::Topic, |open| open.within),
        };
        let wait = Wait {
            page,
            part,
            at,
            own: false,
        };
        if let Some(open) = &mut self.open {
            open.end &= part == Part::Older;
            if part == Part::Newer {
                open.newer = Some(wait);
            } else {
                open.older = Some(wait);
            }
            if part == Part::Opened {
                open.newer = None;
            }
        }
        let mut answer = Answer::default();
        answer.works.push(Work::Page(page));
        if part == Part::Opened {
            answer.tell.push(ToUi::History(History {
                chat: room.chat,
                topic: room.topic,
                part,
                start: false,
                end: false,
                at: 0,
                messages: Vec::new(),
            }));
        }
        answer
    }

    /// Запам'ятовує, що побачить UI.
    fn reached(&mut self, history: &History) {
        let Some(open) = &mut self.open else {
            return;
        };
        let mut ids = history.messages.iter().map(|m| m.id).filter(|id| *id > 0);
        let first = ids.next();
        let last = ids.next_back().or(first);
        if history.part != Part::Newer {
            open.first = first.unwrap_or(open.first);
        }
        if history.part != Part::Older {
            open.last = last.unwrap_or(open.last);
            open.end = history.end;
        }
    }

    /// Показує, що змінилось.
    fn show(&mut self, db: &Chats<'_>, touched: Touched, now: i32) -> Result<Answer, StoreError> {
        self.look_at_held(db, &touched);
        let mut answer = self.show_open(db, touched, now)?;
        answer.tell.append(&mut self.owed);
        Ok(answer)
    }

    /// Те саме, крім закритих розмов.
    fn show_open(
        &mut self,
        db: &Chats<'_>,
        touched: Touched,
        now: i32,
    ) -> Result<Answer, StoreError> {
        let mut answer = Answer {
            list: touched.list,
            litter: !touched.gone.is_empty() || !touched.forgotten.is_empty(),
            ..Answer::default()
        };
        if !touched.unsure.is_empty() {
            let chats = touched.unsure.iter().copied().collect();
            answer.works.push(Work::Peek(chats));
        }
        for chat in touched.forgotten.iter().flatten() {
            self.whispered(*chat);
        }
        let more = self.show_talk(db, &touched, now)?;
        join(&mut answer, more);
        answer.tell.extend(self.show_duty(db, &touched, now)?);
        let stock = self.show_stock(db, &touched)?;
        join(&mut answer, stock);
        answer.tell.extend(self.show_reach(db, &touched)?);
        let rung = touched.rings.keys().map(|room| &room.chat);
        for chat in touched.headers.iter().chain(rung) {
            if db.header(*chat)?.is_none_or(|header| header.unread == 0) {
                answer.calm.push(*chat);
            }
        }
        answer.rings = rings(db, &touched, now)?;
        let Some(open) = &self.open else {
            return Ok(answer);
        };
        let (asked, room, named, peek) = (open.asked, open.room, open.named, open.peek);
        let (chat, shown) = (room.chat, open.first..=open.last);
        let mine = |place: &(i64, i64)| place.0 == chat;
        // Відомої теми вже немає, хоч список тем і є: її видалили.
        let erased = named
            && touched.topics.contains(&chat)
            && db.topic(room)?.is_none()
            && db.has_topics(chat)?;
        let Some(header) = place(db, room)?.filter(|_| !erased) else {
            // Чату вже немає в списку: вийшли чи видалили. UI міг його саме закрити й залишити собі.
            self.open = None;
            answer.tell.push(forget(asked));
            answer.tell.push(ToUi::ChatRefused {
                chat,
                why: ChatRefusal::Gone,
                wait: 0,
                edit: 0,
            });
            return Ok(answer);
        };
        // Нові — лише підряд за показаними (`catch_up`), старіші — лише частиною історії.
        let seen = |id: i64, was: i64| was != 0 || id < 0 || shown.contains(&id);
        let mut changed: Vec<(i64, i64)> = touched
            .messages
            .iter()
            .filter(|((c, id), was)| *c == chat && seen(*id, **was))
            .map(|((_, id), was)| (*id, *was))
            .collect();
        // Як у чаті: ненадіслані — після решти, і що менший номер, то новіше.
        changed.sort_unstable_by_key(|(id, _)| (*id < 0, id.unsigned_abs()));
        if forgot(&touched, chat) || changed.len() > CHANGED_MAX {
            answer.tell.push(forget(asked));
            let more = self.open(db, (asked, 0), peek, now)?;
            join(&mut answer, more);
            return Ok(answer);
        }
        // Уривок стертого чи зміненого стоїть і у відповідях на нього.
        for id in db.answers(chat, &shown, &origins(&touched, chat, *shown.end()))? {
            if !changed.iter().any(|(known, _)| *known == id) {
                changed.push((id, 0));
            }
        }
        if touched.headers.contains(&chat) || (room.topic != 0 && touched.topics.contains(&chat)) {
            answer.tell.extend(self.info(db, now)?);
        }
        let ids: Vec<i64> = touched
            .gone
            .iter()
            .filter(|p| mine(p))
            .map(|p| p.1)
            .collect();
        for ids in ids.chunks(GONE_MAX) {
            let ids = ids.to_vec();
            answer.tell.push(ToUi::Gone { chat, ids });
        }
        let view = View::new(&header, now).within(room.topic);
        let ids: Vec<i64> = changed.iter().map(|(id, _)| *id).collect();
        let all = db.messages(chat, &ids)?;
        let mut messages = Vec::new();
        for (id, was) in changed {
            if let Some(shown) = all.iter().find(|m| m.id == id && holds(room, m)) {
                let mut message = view.message(shown);
                message.was = was;
                messages.push(message);
            }
        }
        tell_messages(&mut answer, room, messages);
        Ok(answer)
    }

    /// Доповнює вікно, що стоїть у кінці чату, новими повідомленнями — без пропусків. `told` —
    /// про які вже сказано: своє, що дійшло, має ще й попередній номер.
    fn catch_up(&mut self, db: &Chats<'_>, told: &[i64], now: i32) -> Result<Answer, StoreError> {
        let ready = |open: &&Open| open.end && open.newer.is_none();
        let Some(open) = self.open.as_ref().filter(ready) else {
            return Ok(Answer::default());
        };
        let (room, last, nothing) = (open.room, open.last, open.nothing);
        let fresh =
            |header: &Header| i64::from(header.top) > last && nothing != Some((last, header.top));
        let Some(header) = place(db, room)?.filter(fresh) else {
            return Ok(Answer::default());
        };
        let from = i32::try_from(last).unwrap_or(0);
        let newer = db.newer(room, from, PART, false)?;
        let view = View::new(&header, now).within(room.topic);
        let (mut messages, done) = view.after(&newer, FRAME);
        let Some(last) = messages.last().map(|m| m.id) else {
            if is_secret(room.chat) {
                return Ok(Answer::default());
            }
            // Між показаним і новим пропуск.
            let answer = self.fetch(room, from, Side::Newer, Part::Newer, 0);
            if let Some(wait) = self.open.as_mut().and_then(|open| open.newer.as_mut()) {
                wait.own = true;
            }
            return Ok(answer);
        };
        if let Some(open) = &mut self.open {
            (open.last, open.end) = (last, done);
        }
        let mut answer = Answer::default();
        if done {
            messages.retain(|m| !told.contains(&m.id));
            tell_messages(&mut answer, room, messages);
        } else {
            // Нового забагато: далі UI попросить сам, коли догорне.
            answer.tell.push(ToUi::History(History {
                chat: room.chat,
                topic: room.topic,
                part: Part::Newer,
                start: false,
                end: false,
                at: 0,
                messages,
            }));
        }
        Ok(answer)
    }

    /// Ставить у чергу повідомлення одного чату, усі або жодного.
    fn send(
        &mut self,
        db: &mut Chats<'_>,
        room: Room,
        mut all: Vec<Outgoing>,
        now: i32,
    ) -> Result<Answer, StoreError> {
        let chat = room.chat;
        let room = match db.header(chat)? {
            Some(header) => Some(room_of(db, &header, room)?),
            None => None,
        };
        let header = match room {
            Some(room) => place(db, room)?,
            None => None,
        };
        let (Some(header), Some(room)) = (header, room) else {
            return Ok(Answer::refuse(chat, ChatRefusal::Gone));
        };
        if header.flags & peer_flags::WRITE == 0 {
            return Ok(Answer::refuse(chat, ChatRefusal::Forbidden));
        }
        for out in &mut all {
            out.topic = room.topic;
        }
        // «Щойно буде в мережі» сервер знає лише про людину.
        let online = all.iter().any(|out| out.later == kg_ipc::WHEN_ONLINE);
        if online && kind(&header) != ChatKind::Person {
            return Ok(Answer::refuse(chat, ChatRefusal::Failed));
        }
        // Самознищення фото Telegram має лише в чатах удвох; «збережене» — не співрозмовник.
        let once = |out: &Outgoing| {
            let load = out.load.as_ref();
            load.is_some_and(|load| load.content == Content::OneTime.code())
        };
        // Відкласти одноразове сервер не дасть, а в нас воно жило б лише до блокування.
        let kept = |out: &Outgoing| once(out) && out.later != 0;
        if all.iter().any(once) && kind(&header) != ChatKind::Person || all.iter().any(kept) {
            return Ok(Answer::refuse(chat, ChatRefusal::Forbidden));
        }
        // Підпис до одноразового, хвиля голосового й кадр кружечка — теж його вміст: у базі порожньо,
        // а справжні їдуть далі пам'яттю (інваріант 15, `AUDIT.md` S73, S149, S242).
        let hidden: Vec<_> = all
            .iter_mut()
            .map(|out| {
                let seen = |load: &mut Load| {
                    let wave = std::mem::take(&mut load.wave);
                    (wave, std::mem::take(&mut load.cover))
                };
                once(out).then(|| {
                    let seen = out.load.as_mut().map(seen).unwrap_or_default();
                    let text = std::mem::take(&mut out.text);
                    (text, std::mem::take(&mut out.marks), seen)
                })
            })
            .collect();
        let Some(queued) = db.enqueue(all, now)? else {
            return Ok(Answer::refuse(chat, ChatRefusal::TooMany));
        };
        self.spoke(chat);
        let mut answer = self.show(db, queued.touched, now)?;
        answer
            .tell
            .extend(self.answered_board(db, room, &queued.all)?);
        for (mut out, hidden) in queued.all.into_iter().zip(hidden) {
            if let Some((text, marks, seen)) = hidden {
                (out.text, out.marks) = (text, marks);
                if let Some(load) = &mut out.load {
                    (load.wave, load.cover) = seen;
                }
            }
            answer.works.push(Work::Send(out));
        }
        // Після самого повідомлення: воно забирає з черги чернетки, давніші за себе.
        let empty = queued.draft.map(TalkWork::Draft);
        answer.works.extend(empty.map(Work::Talk));
        Ok(answer)
    }

    /// Надсилає вибране. Фото йдуть одним альбомом, файли — іншим: разом Telegram їх не показує.
    fn post(
        &mut self,
        db: &mut Chats<'_>,
        envelope: Envelope,
        parcels: Vec<Parcel>,
        stamp: Stamp,
    ) -> Result<Answer, StoreError> {
        let Envelope {
            chat,
            topic,
            reply,
            quiet,
            later,
            text,
            marks,
            ..
        } = envelope;
        // Доки великий файл лягав у сховище, час міг і минути: тоді — просто зараз.
        let later = if later > stamp.now { later } else { 0 };
        let (groups, captioned) = arrange(parcels);
        let mut captions = match captions(&groups, captioned, (&text, &marks)) {
            Ok(captions) => captions.into_iter(),
            Err(why) => return Ok(Answer::refuse(chat, why)),
        };
        let mut to = match answering(db, chat, reply)? {
            Ok(to) => to,
            Err(why) => return Ok(Answer::refuse(chat, why)),
        };
        let mut once = None;
        let mut all = Vec::new();
        for group in groups.into_iter().filter(|group| !group.is_empty()) {
            // Число першого — своє в кожного альбому, а від'ємним його не сплутати з серверним.
            let album = group.first().filter(|_| group.len() > 1);
            let album = album.map(|first| first.random | i64::MIN);
            for parcel in group {
                let (letter, random) = (parcel.letter, parcel.random);
                let media = match parcel.cargo {
                    Cargo::Stored(stash) => Some(stash.media),
                    Cargo::Once(bytes) => {
                        once = Some((random, bytes));
                        None
                    }
                };
                let (text, marks) = captions.next().unwrap_or_default();
                all.push(Outgoing {
                    num: 0,
                    random,
                    chat,
                    topic,
                    text,
                    marks,
                    reply: to.reply,
                    quote: to.quote.clone(),
                    excerpt: to.excerpt.clone(),
                    edit: 0,
                    load: Some(load(letter, media)),
                    album,
                    forward: None,
                    quiet,
                    later,
                });
            }
            // Відповідь — одна, хай навіть груп дві.
            to = Answering::default();
        }
        let mut answer = self.send(db, Room { chat, topic }, all, stamp.now)?;
        answer.once = once.filter(|_| answer.trouble().is_none());
        Ok(answer)
    }

    /// Видаляє вибране: надіслане — одним запитом, ненадіслане — з черги. Або все, або нічого:
    /// половина видаленого — не те, про що питали людину.
    fn delete(
        &mut self,
        db: &mut Chats<'_>,
        chat: i64,
        ids: &[i64],
        for_all: bool,
        now: i32,
    ) -> Result<Answer, StoreError> {
        let Some(header) = db.header(chat)? else {
            return Ok(Answer::refuse(chat, ChatRefusal::Gone));
        };
        let view = View::new(&header, now);
        let (mut sent, mut queued) = (Vec::new(), Vec::new());
        for id in ids {
            // Чого вже немає, того й видаляти не треба.
            let Some(shown) = db.message(chat, *id)? else {
                continue;
            };
            let message = view.message(&shown);
            let may = if for_all {
                message.can_revoke
            } else {
                message.can_delete
            };
            match i32::try_from(*id) {
                Ok(id) if id > 0 && (may || is_secret(chat)) => sent.push(id),
                Ok(id) if id > 0 => return Ok(Answer::refuse(chat, ChatRefusal::Forbidden)),
                _ => queued.push(*id),
            }
        }
        if sent.is_empty() && queued.is_empty() {
            return Ok(Answer::refuse(chat, ChatRefusal::Gone));
        }
        let mut answer = Answer::default();
        if !queued.is_empty() {
            let (touched, randoms) = db.cancel(chat, &queued)?;
            if sent.is_empty() && randoms.is_empty() {
                return Ok(Answer::refuse(chat, ChatRefusal::Gone));
            }
            answer = self.show(db, touched, now)?;
            answer.works.extend(randoms.into_iter().map(Work::Cancel));
        }
        if is_secret(chat) {
            let wishes = sent.into_iter().map(|id| Wish::Delete { chat, id });
            join(&mut answer, self.grant(db, wishes.collect(), now)?);
        } else if !sent.is_empty() {
            answer.works.push(Work::Delete {
                chat,
                ids: sent,
                for_all,
            });
        }
        Ok(answer)
    }

    fn list(
        &mut self,
        db: &Chats<'_>,
        view: ChatView,
        (first, count): (u32, u16),
        now: i32,
    ) -> Result<Answer, StoreError> {
        let (total, rows) = db.list(talk::shelf(view), first, count.min(CHAT_ROWS_MAX), now)?;
        let mut rows: Vec<ChatRow> = rows.iter().map(|chat| row(chat, now)).collect();
        if db.has_tags()? {
            let chats: Vec<i64> = rows.iter().map(|row| row.chat).collect();
            // Тег папки, у якій і так стоїмо, нічого не каже.
            let here = |folder| view == ChatView::Folder(folder);
            for (chat, folder) in db.tagged(&chats, now)? {
                let row = rows.iter_mut().find(|row| row.chat == chat);
                if let Some(row) = row.filter(|row| row.tags.len() < ROW_TAGS_MAX && !here(folder))
                {
                    row.tags.push(folder);
                }
            }
        }
        for row in rows.iter_mut().filter(|row| is_secret(row.chat)) {
            row.draft = self.secret_draft(row.chat);
            self.know_whose(db, row.chat)?;
        }
        let mut answer = Answer::default();
        answer.tell.extend(self.tell_me(db)?);
        answer.tell.push(ToUi::Chats(ChatList {
            view,
            first,
            total,
            loading: !db.is_listed()?,
            rows,
        }));
        Ok(answer)
    }
}

/// Чи з цієї розмови повідомлення: чат без тем — весь.
const fn holds(room: Room, shown: &Shown) -> bool {
    room.topic == 0 || shown.topic == room.topic
}

/// Де відкрити чат біля `at`, не питаючи сервер: саме повідомлення, а коли його видалено й пропуску
/// на тому місці немає — наступне за ним. `None` — знає лише сервер. Новіше за все, що тут є, — теж
/// його справа: ми могли ще не почути про нове.
fn stand(db: &Chats<'_>, room: Room, at: i32) -> Result<Option<i32>, StoreError> {
    let Some(near) = db.nearest(room, at)?.filter(|near| *near >= at) else {
        return Ok(None);
    };
    if near == at {
        return Ok(Some(near));
    }
    let older = db.older(room, Some(near), 1, false)?;
    let hole = older.hole && older.messages.is_empty();
    Ok((!hole).then_some(near))
}

/// Секретний чат, позначений непрочитаним, відкрили: про його позначку сервер не знає, тож
/// знімає її не він.
fn calm(db: &mut Chats<'_>, chat: i64) -> Result<Option<Touched>, StoreError> {
    if !is_secret(chat) || !db.header(chat)?.is_some_and(|header| header.marked) {
        return Ok(None);
    }
    Ok(Some(
        db.apply(LAYER, &[Change::Marked { chat, on: false }])?,
    ))
}

fn join(answer: &mut Answer, more: Answer) {
    answer.tell.extend(more.tell);
    answer.works.extend(more.works);
    answer.loads.extend(more.loads);
    answer.list |= more.list;
    answer.litter |= more.litter;
    if more.open.is_some() {
        answer.open = more.open;
    }
    answer.rings.extend(more.rings);
    answer.calm.extend(more.calm);
}

/// Про які з нових повідомлень сказати: не про прочитані й не про вимкнені чати, хіба що там
/// звертаються до самої людини.
fn rings(db: &Chats<'_>, touched: &Touched, now: i32) -> Result<Vec<Ring>, StoreError> {
    let mut found: Vec<Ring> = Vec::new();
    for (&room, how) in &touched.rings {
        let chat = room.chat;
        let Some(header) = db.header(chat)?.filter(|header| header.unread > 0) else {
            continue;
        };
        // Сказане про тему важить більше за сказане про всю групу.
        let topic = match room.topic {
            0 => None,
            _ => db.topic(room)?.and_then(|topic| topic.muted),
        };
        if topic.unwrap_or(header.muted) > now && !how.mentioned {
            continue;
        }
        // Сповіщення — одне на чат, скільки б тем не озвалось.
        if let Some(last) = found.last_mut().filter(|last| last.chat == chat) {
            last.loud |= how.loud;
            continue;
        }
        found.push(Ring {
            chat,
            title: (kind(&header) != ChatKind::Secret).then_some(header.title),
            loud: how.loud,
        });
    }
    Ok(found)
}

/// Частина історії, а за нею — ненадіслане `queued`: у кадрі — скільки влізе, решта — услід.
fn tell_history(answer: &mut Answer, view: &View, mut history: History, queued: &[Shown]) {
    let room = Room {
        chat: history.chat,
        topic: history.topic,
    };
    let lens = history.messages.iter().map(Message::wire_len);
    let mut size = lens.fold(0, usize::saturating_add);
    let (mut rest, mut full) = (Vec::new(), false);
    for message in queued.iter().map(|m| view.message(m)) {
        full = full || !fits(message.wire_len(), &mut size, FRAME);
        if full {
            rest.push(message);
        } else {
            history.messages.push(message);
        }
    }
    answer.tell.push(ToUi::History(history));
    tell_messages(answer, room, rest);
}

/// Кілька кадрів, якщо в один не влазить.
fn tell_messages(answer: &mut Answer, room: Room, messages: Vec<Message>) {
    let Room { chat, topic } = room;
    let mut tell = |messages: Vec<Message>| {
        answer.tell.push(ToUi::Messages {
            chat,
            topic,
            messages,
        });
    };
    let (mut frame, mut size) = (Vec::new(), 0_usize);
    for message in messages {
        let len = message.wire_len();
        if size.saturating_add(len) > FRAME {
            tell(std::mem::take(&mut frame));
            size = 0;
        }
        size = size.saturating_add(len);
        frame.push(message);
    }
    if !frame.is_empty() {
        tell(frame);
    }
}

/// Текст, який приймає Telegram, і його оформлення. Порожній — теж: у файла підпису може й не бути.
fn clean(text: &str, marks: &[u8], max: usize) -> Result<(String, Vec<u8>), ChatRefusal> {
    let trimmed = text.trim();
    if trimmed.encode_utf16().count() > max {
        return Err(ChatRefusal::TooLong);
    }
    Ok((trimmed.to_owned(), own_marks(text, marks, trimmed)))
}

/// Мітки людини для `part` — шматка `text` без пробілів по краях. Посилання й згадки сервер знайде
/// сам, і в новому тексті вони можуть бути вже не там.
fn own_marks(text: &str, marks: &[u8], part: &str) -> Vec<u8> {
    let units = |text: &str| u16::try_from(text.encode_utf16().count()).unwrap_or(u16::MAX);
    let before = text.len().saturating_sub(text.trim_start().len());
    let skipped = if part.len() == text.len() {
        0
    } else {
        units(text.get(..before).unwrap_or_default())
    };
    let whole = units(part);
    let marks = unpack(text, marks).unwrap_or_default().into_iter();
    let moved = marks.filter(|mark| !mark.kind.is_found()).map(|mark| {
        let end = mark.start.saturating_add(mark.len).saturating_sub(skipped);
        let start = mark.start.saturating_sub(skipped).min(whole);
        Mark {
            start,
            len: end.min(whole).saturating_sub(start),
            ..mark
        }
    });
    pack(part, moved.collect()).0
}

fn edit(
    db: &Chats<'_>,
    (chat, id): (i64, i64),
    text: &str,
    marks: &[u8],
    now: i32,
) -> Result<Answer, StoreError> {
    let refuse = |why| Ok(Answer::refuse(chat, why).about(id));
    let (Some(header), Some(shown)) = (db.header(chat)?, db.message(chat, id)?) else {
        return refuse(ChatRefusal::Gone);
    };
    // Без підпису фото лишається фото, а повідомлення без тексту — ніщо.
    let (max, empty) = if shown.content == Content::Text.code() {
        (TEXT_MAX, false)
    } else {
        (CAPTION_MAX, true)
    };
    let (text, marks) = match clean(text, marks, max) {
        Ok((text, marks)) if empty || !text.is_empty() => (text, marks),
        Ok(_) => return refuse(ChatRefusal::Failed),
        Err(why) => return refuse(why),
    };
    let may = View::new(&header, now).message(&shown).can_edit;
    let Some(id) = i32::try_from(id).ok().filter(|_| may) else {
        return refuse(ChatRefusal::Forbidden);
    };
    let mut answer = Answer::default();
    answer.works.push(Work::Edit {
        chat,
        id,
        text,
        marks,
    });
    Ok(answer)
}

/// Файл із черги, як він лежить у базі.
fn load(letter: Letter, media: Option<MediaId>) -> Load {
    Load {
        content: letter.content.code(),
        name: letter.name,
        media,
        size: letter.size,
        sides: letter.sides,
        seconds: letter.seconds,
        length: letter.length,
        wave: letter.wave,
        cover: letter.cover,
        doc: None,
        // Одноразове й так сховане, доки його не відкриють.
        spoiler: letter.label.spoiler && letter.content != Content::OneTime,
    }
}

fn kind(header: &Header) -> ChatKind {
    ChatKind::from_code(header.kind).unwrap_or(ChatKind::Person)
}

fn content(code: u8) -> Content {
    Content::from_code(code).unwrap_or(Content::Unsupported)
}

/// Вміст повідомлення; запечатаного без кільця не прочитати.
fn content_of(shown: &Shown) -> Content {
    if shown.flags & message_flags::SEALED != 0 {
        Content::Unsupported
    } else {
        content(shown.content)
    }
}

fn delivery(shown: &Shown) -> Delivery {
    // У секретному чаті номер є одразу, а дійшло воно чи ні, кажуть прапорці.
    if shown.flags & message_flags::PENDING != 0 {
        Delivery::Pending
    } else if shown.flags & message_flags::FAILED != 0 {
        Delivery::Failed
    } else if shown.replacing {
        // Новий файл ще в дорозі.
        Delivery::Pending
    } else if shown.id > 0 {
        Delivery::Sent
    } else if shown.failed {
        Delivery::Failed
    } else {
        Delivery::Pending
    }
}

/// Вид і один рядок тексту для списку: схованого спойлером у ньому не видно.
fn excerpt(last: &Shown) -> (Content, String) {
    let content = content_of(last);
    let text = match content {
        // Подробиця тут — час, коли його відкрили: у списку це не текст.
        Content::OneTime => String::new(),
        _ if last.text.is_empty() => line(&last.detail),
        _ => line(&cover(&last.text, &last.marks)),
    };
    (content, text)
}

fn row(row: &chats::ChatRow, now: i32) -> ChatRow {
    let header = &row.header;
    let mut shown = ChatRow {
        chat: header.chat,
        kind: kind(header),
        trust: extra::trust(header.flags),
        photo: header.face,
        title: header.title.clone(),
        author: String::new(),
        out: false,
        read: false,
        delivery: Delivery::Sent,
        content: Content::Text,
        text: String::new(),
        date: 0,
        unread: header.unread,
        mentions: header.stirs.mentions,
        reactions: header.stirs.reactions,
        marked: header.marked,
        pinned: header.pinned,
        archived: header.archived,
        forum: header.flags & peer_flags::FORUM != 0,
        muted: header.muted > now,
        draft: row
            .draft
            .as_ref()
            .map_or_else(String::new, talk::draft_line),
        acts: acts::acts(header),
        tags: Vec::new(),
        deed: row.last.as_ref().and_then(reach::deed),
    };
    if let Some(last) = &row.last {
        if kind(header) == ChatKind::Group && !last.out {
            shown.author.clone_from(&last.author);
        }
        shown.out = last.out;
        shown.read = last.id > 0 && last.id <= header.read_out.into();
        shown.delivery = delivery(last);
        (shown.content, shown.text) = excerpt(last);
        shown.date = last.date;
    }
    shown
}

/// Чат, у якому показують повідомлення: від нього залежить, що з ними можна.
struct View {
    kind: ChatKind,
    flags: u32,
    /// Канал чи велика група: повідомлення в них одне на всіх.
    shared: bool,
    now: i32,
    /// Тема чи допис, про які вся розмова; 0 — показуємо весь чат.
    topic: i32,
}

impl View {
    fn new(header: &Header, now: i32) -> Self {
        Self {
            kind: kind(header),
            flags: header.flags,
            shared: channel_number(1).is_some_and(|first| header.chat <= first)
                && !is_secret(header.chat),
            now,
            topic: 0,
        }
    }

    /// Те саме, але для однієї теми чи коментарів до допису.
    const fn within(self, topic: i32) -> Self {
        Self { topic, ..self }
    }

    /// Старіші, що влазять у кадр, і чи це вже початок чату.
    fn before(&self, older: &Stretch, limit: usize) -> (Vec<Message>, bool) {
        let mut size = 0;
        let newest_first = older.messages.iter().rev().map(|m| self.message(m));
        let mut messages: Vec<_> = newest_first
            .take_while(|m| fits(m.wire_len(), &mut size, limit))
            .collect();
        messages.reverse();
        let whole = messages.len() == older.messages.len();
        (messages, older.done && whole)
    }

    /// Новіші, що влазять у кадр, і чи це вже кінець.
    fn after(&self, newer: &Stretch, limit: usize) -> (Vec<Message>, bool) {
        let mut size = 0;
        let messages = newer.messages.iter().map(|m| self.message(m));
        let messages: Vec<_> = messages
            .take_while(|m| fits(m.wire_len(), &mut size, limit))
            .collect();
        let whole = messages.len() == newer.messages.len();
        (messages, newer.done && whole)
    }

    fn message(&self, shown: &Shown) -> Message {
        let content = content_of(shown);
        let service = shown.flags & message_flags::SERVICE != 0;
        let may = |flag| self.flags & flag != 0;
        let sent = shown.id > 0;
        let named = self.kind == ChatKind::Group || service;
        let texts = matches!(
            content,
            Content::Text
                | Content::Photo
                | Content::Video
                | Content::Voice
                | Content::Audio
                | Content::Animation
                | Content::File
        );
        let age = i64::from(self.now).saturating_sub(shown.date.into());
        let fresh = age < EDITABLE || self.kind == ChatKind::Saved;
        let protected = shown.flags & message_flags::PROTECTED != 0 || may(peer_flags::PROTECTED);
        let whole = shown.flags & (message_flags::FORWARDED | message_flags::FORMATTED) == 0;
        let delivery = delivery(shown);
        let secret = self.kind == ChatKind::Secret;
        let can_revoke = match self.kind {
            // Видалене в секретному чаті зникає в обох: інакше навіщо він.
            ChatKind::Secret => delivery == Delivery::Sent && !service && may(peer_flags::WRITE),
            ChatKind::Person | ChatKind::Bot => true,
            ChatKind::Saved => false,
            ChatKind::Group | ChatKind::Channel => shown.out || may(peer_flags::DELETE),
        };
        // У розмові про допис кожен коментар відповідає на нього, і цитата була б під кожним
        // (`AUDIT.md` U223). Уривок, який автор вибрав сам, — інша річ.
        let answers = |reply: &&Quoted| self.topic == 0 || reply.id != self.topic || reply.chosen;
        // В уривка мітки — від цілого тексту: тоді без них, але й без схованого.
        let (text, marks) = match unpack(&shown.text, &shown.marks) {
            Ok(marks) => (shown.text.clone(), marks),
            Err(_) => (cover(&shown.text, &shown.marks), Vec::new()),
        };
        Message {
            id: shown.id,
            was: 0,
            date: shown.date,
            edited: shown.edited,
            out: shown.out,
            delivery,
            author: if named {
                shown.author.clone()
            } else {
                String::new()
            },
            author_id: shown.sender,
            author_photo: shown.face,
            content,
            text,
            detail: shown.detail.clone(),
            reply: shown.reply.as_ref().filter(answers).map(|reply| {
                let content = reply.content.map(self::content);
                Reply {
                    id: reply.id.into(),
                    author: reply.author.clone(),
                    content,
                    // Цитату підпису одноразового сервер кладе в саму відповідь (інваріант 15), а
                    // чого в чаті немає, того UI не показує.
                    text: match content {
                        None | Some(Content::OneTime) => String::new(),
                        Some(_) => line(&cover(&reply.text, &reply.marks)),
                    },
                }
            }),
            can_edit: sent
                && !secret
                && !service
                && texts
                && whole
                && ((shown.out && fresh) || may(peer_flags::EDIT)),
            can_revoke: sent && can_revoke,
            // У каналі й великій групі повідомлення одне на всіх: видалити його лише в себе не
            // можна, сервер видалив би в усіх.
            can_delete: !(sent && self.shared || secret && can_revoke),
            protected,
            // Про одноразове, доки його не відкрили, екран знає лише те, що воно є.
            media: shown
                .file
                .as_ref()
                .filter(|_| shown.flags & message_flags::ONE_TIME == 0)
                .and_then(|file| media(file, protected, shown.flags)),
            album: shown.album.unwrap_or(0),
            once: once(content, secret, shown.out, shown.flags),
            topic: shown.topic,
            marks,
            origin: shown.origin.as_ref().map(|origin| Origin {
                name: origin.name.clone(),
                chat: origin.peer,
            }),
            pinned: shown.flags & message_flags::PINNED != 0,
            can_forward: sent && !secret && !service && !protected && content != Content::OneTime,
            can_pin: sent && !secret && !service && may(peer_flags::PIN),
            stirs: stirs(shown.flags),
            extra: extra::extra(&shown.extra, self.now),
        }
    }
}

/// Чи є тут згадка чи реакція, якої людина ще не бачила. Згадку в голосовому «бачать», лише
/// прослухавши: обидва прапорці сервер знімає разом.
const fn stirs(flags: u32) -> bool {
    let mentioned = flags & message_flags::MENTION != 0 && flags & message_flags::UNHEARD == 0;
    mentioned || flags & message_flags::STIRRED != 0
}

/// Фото окремо від файлів: разом Telegram їх не показує. Друге — котре з усіх несе підпис.
fn arrange(parcels: Vec<Parcel>) -> ([Vec<Parcel>; 2], usize) {
    let is_file = |parcel: &Parcel| parcel.letter.content == Content::File;
    let (files, photos): (Vec<_>, Vec<_>) = parcels.into_iter().partition(is_file);
    // Під фото підпис видно при першому, а під стосом файлів — при останньому.
    let captioned = if photos.is_empty() {
        files.len().saturating_sub(1)
    } else {
        0
    };
    ([photos, files], captioned)
}

/// Підписи за порядком. Свій — у кожного, а спільний — там, де його видно під усіма; там уже свій —
/// у першого, хто без нього.
fn captions(
    groups: &[Vec<Parcel>],
    captioned: usize,
    (text, marks): (&str, &[u8]),
) -> Result<Vec<(String, Vec<u8>)>, ChatRefusal> {
    let own = groups.iter().flatten().map(|parcel| {
        let label = &parcel.letter.label;
        clean(&label.text, &label.marks, CAPTION_MAX)
    });
    let mut all = own.collect::<Result<Vec<_>, _>>()?;
    let shared = clean(text, marks, CAPTION_MAX)?;
    if shared.0.is_empty() {
        return Ok(all);
    }
    let free = |place: &usize| all.get(*place).is_some_and(|(text, _)| text.is_empty());
    let place = std::iter::once(captioned).chain(0..all.len()).find(free);
    // Місця немає: мовчки загубити набране не можна.
    let place = place.and_then(|place| all.get_mut(place));
    *place.ok_or(ChatRefusal::Failed)? = shared;
    Ok(all)
}

/// На яке повідомлення відповідь; 0 — ні на яке.
fn reply_to(id: i64) -> i32 {
    i32::try_from(id).unwrap_or(0).max(0)
}

/// Чи відкривали одноразове. Своє «відкрито» — лише за словом сервера (`AUDIT.md` U28).
const fn once(content: Content, secret: bool, out: bool, flags: u32) -> Once {
    if !matches!(content, Content::OneTime) {
        Once::No
    } else if flags & message_flags::SPENT != 0 {
        if out { Once::Seen } else { Once::Viewed }
    } else if flags & message_flags::OPENABLE != 0 {
        Once::Fresh
    } else if out && flags & message_flags::WHOLE != 0 {
        Once::Waiting
    } else if !out && (secret || flags & message_flags::WHOLE != 0) {
        // У секретному чаті прапорця немає, коли немає й ключа: файл не наш чи показати не вміємо.
        Once::Foreign
    } else {
        Once::No
    }
}

/// Чим для екрана є власний файл, який ще не дійшов.
pub(crate) fn queued_kind(content: u8) -> MediaKind {
    match Content::from_code(content) {
        Some(Content::Photo) => MediaKind::Picture,
        Some(Content::Voice) => MediaKind::Voice,
        Some(Content::Video) => MediaKind::Video,
        Some(Content::VideoNote) => MediaKind::Round,
        _ => MediaKind::File,
    }
}

/// Файл повідомлення очима UI: лише те, що треба, щоб намалювати місце під нього.
fn media(file: &Attached, protected: bool, flags: u32) -> Option<Media> {
    match file {
        Attached::There { file, .. } => {
            let remote = Remote::decode(file.id, &file.place)?;
            Some(Media {
                width: remote.sides.0,
                height: remote.sides.1,
                size: remote.size,
                kind: remote.kind,
                seconds: remote.seconds,
                wave: remote.wave,
                unheard: flags & message_flags::UNHEARD != 0,
                save: !protected,
                tiny: remote.tiny,
                spoiler: flags & message_flags::SPOILER != 0,
            })
        }
        // Стікер із панелі: сервер його вже має, а файл просять так само, як і в надісланого.
        Attached::Queued(Load { doc: Some(doc), .. }) => {
            let remote = Remote::decode(doc.id, &doc.place)?;
            Some(Media {
                width: remote.sides.0,
                height: remote.sides.1,
                size: remote.size,
                kind: remote.kind,
                seconds: remote.seconds,
                wave: Vec::new(),
                unheard: false,
                save: false,
                tiny: remote.tiny,
                spoiler: false,
            })
        }
        // Одноразового немає й тут: своє людина вже бачила.
        Attached::Queued(load) => load.media.is_some().then(|| Media {
            width: load.sides.0,
            height: load.sides.1,
            size: load.size,
            kind: queued_kind(load.content),
            seconds: load.length,
            wave: load.wave.clone(),
            unheard: false,
            save: false,
            tiny: Vec::new(),
            spoiler: load.spoiler,
        }),
    }
}

/// Рахує кадр; `false` — далі не влазить. Одне повідомлення влазить завжди.
fn fits(len: usize, size: &mut usize, limit: usize) -> bool {
    *size = size.saturating_add(len);
    *size <= limit
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, clippy::arithmetic_side_effects)]
mod tests;
