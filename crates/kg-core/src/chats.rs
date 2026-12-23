//! Чати очима UI: що з бази показати і що для цього спитати в сервера. Живе в потоці сховища, а
//! кожна відповідь — [`Answer`]: повідомлення для UI й роботи для мережі.
//!
//! UI бачить вікно списку й частину одного відкритого чату без пропусків. Дійшли до діри — ядро
//! питає сервер, а відповідь приходить UI, коли сторінка лягла в базу. Чекаємо по одній сторінці в
//! кожен бік: наступна в той самий бік заступає попередню.

use kg_crypto::OsEntropy;
use kg_ipc::{
    CHAT_ROWS_MAX, ChatInfo, ChatKind, ChatList, ChatRefusal, ChatRow, Content, Delivery,
    FileTrouble, History, Media, MediaKind, Message, Once, Part, Reply, ToUi,
};
use kg_secmem::Arena;
use kg_store::StoreError;
use kg_store::chats::{
    self, Attached, Change, Chats, Header, Hush, Load, Outgoing, Shown, Stretch, Touched, Unread,
    message_flags, peer_flags,
};

use crate::files::{Envelope, Letter, Stash, Unloaded};
use crate::net::{
    LAYER, Page, Remote, SecretWork, Side, Told, Uploaded, Work, channel_number, line,
};
use crate::secret::{self, Outcome, Post, Whisper, Wish, is_secret};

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
        first: u32,
        count: u16,
    },
    Open {
        chat: i64,
        at: i64,
    },
    Close,
    Page {
        chat: i64,
        from: i64,
        newer: bool,
    },
    Send {
        chat: i64,
        reply: i64,
        text: String,
    },
    Edit {
        chat: i64,
        id: i64,
        text: String,
    },
    Delete {
        chat: i64,
        id: i64,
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
    pub(crate) const fn chat(&self) -> Option<i64> {
        match self {
            Self::List { .. } | Self::Close | Self::Opened { .. } | Self::Heard { .. } => None,
            Self::Post { envelope, .. } => Some(envelope.chat),
            Self::Open { chat, .. }
            | Self::Page { chat, .. }
            | Self::Send { chat, .. }
            | Self::Edit { chat, .. }
            | Self::Delete { chat, .. }
            | Self::Retry { chat, .. }
            | Self::Read { chat, .. }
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
    /// Файли секретних чатів, які спершу мусять опинитись на сервері.
    pub(crate) loads: Vec<Unloaded>,
    /// Про що сповістити людину.
    pub(crate) rings: Vec<Ring>,
    /// Чати, у яких непрочитаного вже немає: і сповіщати ні про що.
    pub(crate) calm: Vec<i64>,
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
pub(crate) struct Mark {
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
    chat: i64,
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
    const fn is(&self, chat: i64, lo: i32, next: i32) -> bool {
        let from = self.page.from;
        self.page.chat == chat && (from == 0 || (lo <= from && next >= from))
    }
}

/// Що саме показано UI одного акаунта.
pub(crate) struct Book {
    open: Option<Open>,
    whisper: Whisper,
    /// Кому відмовити, коли базі знову вдасться записати.
    stumbled: Vec<ToUi>,
}

impl Book {
    /// `arena` — ключам секретного чату, поки над ним працюють.
    pub(crate) const fn new(arena: Arena) -> Self {
        Self {
            open: None,
            whisper: Whisper::new(arena),
            stumbled: Vec::new(),
        }
    }

    pub(crate) fn ask(
        &mut self,
        db: &mut Chats<'_>,
        ask: Ask,
        mark: Mark,
    ) -> Result<Answer, StoreError> {
        let ask = match self.wish(db, ask, mark)? {
            Ok(ask) => ask,
            Err(Asked::Wish(wish)) => return self.grant(db, wish, mark.now),
            Err(Asked::Refused(chat, why)) => return Ok(Answer::refuse(chat, why)),
        };
        match ask {
            Ask::List { first, count } => list(db, first, count),
            Ask::Open { chat, at } => self.open(db, chat, at, mark.now),
            Ask::Close => {
                self.open = None;
                Ok(Answer::default())
            }
            Ask::Page { chat, from, newer } => {
                // Запізніле: чат уже закрито.
                let Some(open) = self.open.as_ref().filter(|open| open.chat == chat) else {
                    return Ok(Answer::default());
                };
                // Або відкривається наново, і вікно UI вже не те, від якого він просить.
                if open.older.is_some_and(|wait| wait.part == Part::Opened) {
                    return Ok(Answer::default());
                }
                let part = if newer { Part::Newer } else { Part::Older };
                // Ненадіслані — від'ємні: новіших за них немає, а старіші — весь чат.
                let from = i32::try_from(from).unwrap_or(0).max(0);
                self.part(db, chat, part, from, false, mark.now)
            }
            Ask::Send { chat, reply, text } => match clean(&text, TEXT_MAX) {
                Ok(text) if text.is_empty() => Ok(Answer::refuse(chat, ChatRefusal::Failed)),
                Ok(text) => {
                    let one = Outgoing {
                        num: 0,
                        random: mark.random,
                        chat,
                        text,
                        reply: reply_to(reply),
                        load: None,
                        album: None,
                    };
                    self.send(db, chat, vec![one], mark.now)
                }
                Err(why) => Ok(Answer::refuse(chat, why)),
            },
            Ask::Post { envelope, parcels } => self.post(db, envelope, parcels, mark),
            Ask::Opened { chat, id } => {
                let Ok(id) = i32::try_from(id) else {
                    return Ok(Answer::refuse(chat, ChatRefusal::Gone));
                };
                let touched = db.apply(LAYER, &[Change::OpenedHere(id)])?;
                let mut answer = self.show(db, touched, mark.now)?;
                answer.works.push(Work::Opened(id));
                Ok(answer)
            }
            Ask::Heard { chat, id } => {
                // Своє, ще не надіслане: слухати його можна, а сказати нікому.
                let Some(id) = i32::try_from(id).ok().filter(|id| *id > 0) else {
                    return Ok(Answer::default());
                };
                let touched = db.apply(LAYER, &[Change::HeardHere { chat, id }])?;
                let fresh = touched.messages.contains_key(&(chat, id.into()));
                let mut answer = self.show(db, touched, mark.now)?;
                answer
                    .works
                    .extend(fresh.then_some(Work::Heard { chat, id }));
                Ok(answer)
            }
            Ask::Edit { chat, id, text } => edit(db, chat, id, &text, mark.now),
            Ask::Delete { chat, id, for_all } => self.delete(db, chat, id, for_all, mark.now),
            Ask::Retry { chat, id } => match db.retry(chat, id)? {
                Some((touched, out)) => {
                    let mut answer = self.show(db, touched, mark.now)?;
                    answer.works.push(Work::Send(out));
                    Ok(answer)
                }
                None => Ok(Answer::refuse(chat, ChatRefusal::Gone)),
            },
            Ask::Read { chat, id } => {
                let top = db.header(chat)?.map_or(0, |header| header.top);
                let upto = i32::try_from(id).unwrap_or(top).min(top);
                let (touched, fresh) = db.read_up_to(chat, upto)?;
                let mut answer = self.show(db, touched, mark.now)?;
                if fresh {
                    answer.works.push(Work::Read { chat, upto });
                }
                Ok(answer)
            }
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
    fn wish(&self, db: &Chats<'_>, ask: Ask, mark: Mark) -> Result<Result<Ask, Asked>, StoreError> {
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
            ask if !ask.chat().is_some_and(is_secret) => return Ok(Ok(ask)),
            Ask::Send { chat, reply, text } => match clean(&text, TEXT_MAX) {
                Ok(text) if text.is_empty() => {
                    return Ok(Err(Asked::Refused(chat, ChatRefusal::Failed)));
                }
                Ok(text) => Wish::Send {
                    chat,
                    reply,
                    text,
                    random: mark.random,
                    instead: None,
                },
                Err(why) => return Ok(Err(Asked::Refused(chat, why))),
            },
            Ask::Delete { chat, id, .. } => match i32::try_from(id) {
                Ok(id) => Wish::Delete { chat, id },
                Err(_) => return Ok(Err(Asked::Refused(chat, ChatRefusal::Gone))),
            },
            Ask::Retry { chat, id } => {
                let failed = |shown: &Shown| shown.flags & message_flags::FAILED != 0;
                let (Some(shown), Ok(id)) = (db.message(chat, id)?, i32::try_from(id)) else {
                    return Ok(Err(Asked::Refused(chat, ChatRefusal::Gone)));
                };
                if !failed(&shown) {
                    return Ok(Err(Asked::Refused(chat, ChatRefusal::Gone)));
                }
                let random = mark.random;
                if shown.file.is_some() {
                    return Ok(Err(Asked::Wish(Wish::Again { chat, id, random })));
                }
                Wish::Send {
                    chat,
                    reply: shown.reply.as_ref().map_or(0, |reply| reply.id.into()),
                    text: shown.text,
                    random: mark.random,
                    instead: Some(id),
                }
            }
            Ask::Read { chat, id } => {
                let top = db.header(chat)?.map_or(0, |header| header.top);
                Wish::Read {
                    chat,
                    upto: i32::try_from(id).unwrap_or(top).min(top),
                }
            }
            Ask::Loaded { chat, id, upload } => Wish::Loaded { chat, id, upload },
            Ask::Post { envelope, parcels } => {
                let Envelope {
                    chat, reply, text, ..
                } = envelope;
                let mut text = match clean(&text, CAPTION_MAX) {
                    Ok(text) => text,
                    Err(why) => return Ok(Err(Asked::Refused(chat, why))),
                };
                let (groups, captioned) = arrange(parcels);
                let mut posts = Vec::new();
                for parcel in groups.into_iter().flatten() {
                    // Одноразове в секретному чаті — це таймер самого чату.
                    let Cargo::Stored(stash) = parcel.cargo else {
                        return Ok(Err(Asked::Refused(chat, ChatRefusal::Forbidden)));
                    };
                    posts.push(Post {
                        letter: parcel.letter,
                        stash,
                        text: if posts.len() == captioned {
                            std::mem::take(&mut text)
                        } else {
                            String::new()
                        },
                        random: parcel.random,
                    });
                }
                Wish::Post { chat, reply, posts }
            }
            ask => return Ok(Ok(ask)),
        };
        Ok(Err(Asked::Wish(wish)))
    }

    fn grant(&mut self, db: &mut Chats<'_>, wish: Wish, now: i32) -> Result<Answer, StoreError> {
        let chat = wish.chat();
        if !db.has_ring() {
            return Ok(Answer::refuse(chat, ChatRefusal::Failed));
        }
        let (touched, out, done) = self.whisper.grant(db, wish, now)?;
        let mut answer = self.show_all(db, touched, now)?;
        answer.add(out);
        if let Err(why) = done {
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
        let came = |wait: &mut Wait| {
            changes.iter().any(|change| {
                matches!(change, Change::Page { chat, lo, next, .. } if wait.is(*chat, *lo, *next))
            })
        };
        let open = self.open.as_mut();
        let (older, newer) = open.map_or((None, None), |open| {
            (open.older.take_if(came), open.newer.take_if(came))
        });
        for Wait { page, part, at, .. } in older.into_iter().chain(newer) {
            let more = match part {
                Part::Opened => self.around(db, page.chat, at, true, now)?,
                part => self.part(db, page.chat, part, page.from, true, now)?,
            };
            join(&mut answer, more);
            let top = db.header(page.chat)?.map_or(0, |header| header.top);
            if let Some(open) = &mut self.open
                && part == Part::Newer
                && open.last == page.from.into()
            {
                open.nothing = Some((open.last, top));
            }
        }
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
    pub(crate) fn told(&mut self, told: Vec<Told>) -> Answer {
        let mut answer = Answer::default();
        for told in told {
            let (chat, why, wait, edit) = match told {
                // Про файли знає головний потік: сюди воно не доходить.
                Told::Again(_) => continue,
                Told::NoGroup { why, wait } => {
                    answer.tell.extend(self.whisper.give_up(why, wait));
                    continue;
                }
                Told::Refused {
                    chat,
                    why,
                    wait,
                    edit,
                } => (chat, why, wait, edit),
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
                        Some(_) => (page.chat, why, wait, 0),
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
        answer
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
        (works, loads)
    }

    fn open(&mut self, db: &Chats<'_>, chat: i64, at: i64, now: i32) -> Result<Answer, StoreError> {
        self.open = None;
        let Some(header) = db.header(chat)? else {
            return Ok(Answer::refuse(chat, ChatRefusal::Gone));
        };
        self.open = Some(Open {
            chat,
            first: 0,
            last: 0,
            end: false,
            older: None,
            newer: None,
            nothing: None,
        });
        let mut answer = Answer::default();
        answer.tell.push(ToUi::Chat(info(db, &header)?));
        // Прочитаним чат із непрочитаними робить показане, а позначку, поставлену руками, — вже
        // те, що його відкрили.
        if header.marked && !is_secret(chat) {
            answer.works.push(Work::Unmark(chat));
        }
        let more = self.around(db, chat, at, false, now)?;
        join(&mut answer, more);
        Ok(answer)
    }

    /// Вікно щойно відкритого чату. `fetched` — сторінка від сервера вже прийшла: удруге за один
    /// раз не питаємо, показуємо що є.
    fn around(
        &mut self,
        db: &Chats<'_>,
        chat: i64,
        at: i64,
        fetched: bool,
        now: i32,
    ) -> Result<Answer, StoreError> {
        // Секретний чат увесь у базі: сервер про нього нічого не додасть.
        let fetched = fetched || is_secret(chat);
        let Some(header) = db.header(chat)? else {
            return Ok(Answer::default());
        };
        let wanted = i32::try_from(at).ok().filter(|at| *at > 0);
        let place = match wanted {
            Some(at) if fetched => db.nearest(chat, at)?,
            Some(at) if db.message(chat, at.into())?.is_some() => Some(at),
            Some(from) => return Ok(self.fetch(chat, from, Side::Around, Part::Opened, at)),
            // Ніколи не відкритий чат показуємо з кінця: початок непрочитаного — це весь він.
            None if header.unread > 0 && header.read_in > 0 => {
                match db.first_unread(chat, header.read_in)? {
                    Unread::At(id) => Some(id),
                    Unread::Hole if !fetched => {
                        let from = header.read_in;
                        return Ok(self.fetch(chat, from, Side::Around, Part::Opened, at));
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
        let view = View::new(&header, now);
        let history = if let Some((id, row)) = row {
            let half = PART >> 1;
            let older = db.older(chat, Some(id), half, false)?;
            let newer = db.newer(chat, id, half, false)?;
            // Два боки ділять кадр порівну.
            let (mut messages, start) = view.before(&older, FRAME >> 1);
            messages.push(view.message(&row));
            let (newer, end) = view.after(&newer, FRAME >> 1);
            messages.extend(newer);
            History {
                chat,
                part: Part::Opened,
                start,
                end,
                at: id.into(),
                messages,
            }
        } else {
            let older = db.older(chat, None, PART, fetched)?;
            if older.hole && older.messages.is_empty() && !fetched {
                let mut answer = self.fetch(chat, 0, Side::Older, Part::Opened, 0);
                // Своє ненадіслане видно й тоді, коли решту ще вантажимо.
                if let Some(ToUi::History(history)) = answer.tell.pop() {
                    tell_history(&mut answer, &view, history, &db.outbox(chat)?);
                }
                return Ok(answer);
            }
            let (messages, start) = view.before(&older, FRAME);
            History {
                chat,
                part: Part::Opened,
                start,
                end: true,
                at: 0,
                messages,
            }
        };
        self.reached(&history);
        let queued = if history.end {
            db.outbox(chat)?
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
        chat: i64,
        part: Part,
        from: i32,
        fetched: bool,
        now: i32,
    ) -> Result<Answer, StoreError> {
        let fetched = fetched || is_secret(chat);
        let Some(header) = db.header(chat)? else {
            return Ok(Answer::default());
        };
        let view = View::new(&header, now);
        let mut history = History {
            chat,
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
                db.newer(chat, from, PART, fetched)?
            };
            if stuck(&newer) && !fetched {
                return Ok(self.fetch(chat, from, Side::Newer, part, 0));
            }
            (history.messages, history.end) = view.after(&newer, FRAME);
            // Сервер каже, що новіших немає: решту принесе потік оновлень.
            history.end |= stuck(&newer);
        } else {
            let older = db.older(chat, (from != 0).then_some(from), PART, fetched)?;
            if stuck(&older) && !fetched {
                return Ok(self.fetch(chat, from, Side::Older, part, 0));
            }
            (history.messages, history.start) = view.before(&older, FRAME);
            history.start |= stuck(&older);
        }
        self.reached(&history);
        let queued = if history.end {
            db.outbox(chat)?
        } else {
            Vec::new()
        };
        let mut answer = Answer::default();
        tell_history(&mut answer, &view, history, &queued);
        Ok(answer)
    }

    /// Питає сервер. Щойно відкритому чату одразу каже, що вантажить.
    fn fetch(&mut self, chat: i64, from: i32, side: Side, part: Part, at: i64) -> Answer {
        let page = Page { chat, from, side };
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
                chat,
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
        let mut answer = Answer {
            list: touched.list,
            litter: !touched.gone.is_empty() || !touched.forgotten.is_empty(),
            ..Answer::default()
        };
        if !touched.unsure.is_empty() {
            let chats = touched.unsure.iter().copied().collect();
            answer.works.push(Work::Peek(chats));
        }
        for chat in touched.headers.iter().chain(touched.rings.keys()) {
            if db.header(*chat)?.is_none_or(|header| header.unread == 0) {
                answer.calm.push(*chat);
            }
        }
        answer.rings = rings(db, &touched, now)?;
        let Some(open) = &self.open else {
            return Ok(answer);
        };
        let (chat, shown) = (open.chat, open.first..=open.last);
        let mine = |place: &(i64, i64)| place.0 == chat;
        let common = channel_number(1).is_none_or(|first| chat > first);
        let forgotten = touched.forgotten.contains(&Some(chat))
            || (common && touched.forgotten.contains(&None));
        let Some(header) = db.header(chat)? else {
            // Чату вже немає в списку: вийшли чи видалили.
            self.open = None;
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
        if forgotten || changed.len() > CHANGED_MAX {
            let more = self.open(db, chat, 0, now)?;
            join(&mut answer, more);
            return Ok(answer);
        }
        if touched.headers.contains(&chat) {
            answer.tell.push(ToUi::Chat(info(db, &header)?));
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
        let view = View::new(&header, now);
        let mut messages = Vec::new();
        for (id, was) in changed {
            if let Some(shown) = db.message(chat, id)? {
                let mut message = view.message(&shown);
                message.was = was;
                messages.push(message);
            }
        }
        tell_messages(&mut answer, chat, messages);
        Ok(answer)
    }

    /// Доповнює вікно, що стоїть у кінці чату, новими повідомленнями — без пропусків. `told` —
    /// про які вже сказано: своє, що дійшло, має ще й попередній номер.
    fn catch_up(&mut self, db: &Chats<'_>, told: &[i64], now: i32) -> Result<Answer, StoreError> {
        let ready = |open: &&Open| open.end && open.newer.is_none();
        let Some(open) = self.open.as_ref().filter(ready) else {
            return Ok(Answer::default());
        };
        let (chat, last, nothing) = (open.chat, open.last, open.nothing);
        let fresh =
            |header: &Header| i64::from(header.top) > last && nothing != Some((last, header.top));
        let Some(header) = db.header(chat)?.filter(fresh) else {
            return Ok(Answer::default());
        };
        let from = i32::try_from(last).unwrap_or(0);
        let newer = db.newer(chat, from, PART, false)?;
        let (mut messages, done) = View::new(&header, now).after(&newer, FRAME);
        let Some(last) = messages.last().map(|m| m.id) else {
            if is_secret(chat) {
                return Ok(Answer::default());
            }
            // Між показаним і новим пропуск.
            let answer = self.fetch(chat, from, Side::Newer, Part::Newer, 0);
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
            tell_messages(&mut answer, chat, messages);
        } else {
            // Нового забагато: далі UI попросить сам, коли догорне.
            answer.tell.push(ToUi::History(History {
                chat,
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
        chat: i64,
        mut all: Vec<Outgoing>,
        now: i32,
    ) -> Result<Answer, StoreError> {
        let Some(header) = db.header(chat)? else {
            return Ok(Answer::refuse(chat, ChatRefusal::Gone));
        };
        if header.flags & peer_flags::WRITE == 0 {
            return Ok(Answer::refuse(chat, ChatRefusal::Forbidden));
        }
        // Самознищення фото Telegram має лише в чатах удвох; «збережене» — не співрозмовник.
        let once = |out: &Outgoing| {
            let load = out.load.as_ref();
            load.is_some_and(|load| load.content == Content::OneTime.code())
        };
        if all.iter().any(once) && kind(&header) != ChatKind::Person {
            return Ok(Answer::refuse(chat, ChatRefusal::Forbidden));
        }
        // Підпис до одноразового і хвиля голосового — теж його вміст: у базі порожньо, а справжні їдуть
        // далі пам'яттю (інваріант 15, `AUDIT.md` S73, S149).
        let hidden: Vec<_> = all
            .iter_mut()
            .map(|out| {
                let wave = |load: &mut Load| std::mem::take(&mut load.wave);
                once(out).then(|| {
                    let wave = out.load.as_mut().map(wave);
                    (std::mem::take(&mut out.text), wave.unwrap_or_default())
                })
            })
            .collect();
        let Some((touched, nums)) = db.enqueue(&all, now)? else {
            return Ok(Answer::refuse(chat, ChatRefusal::TooMany));
        };
        let mut answer = self.show(db, touched, now)?;
        for ((mut out, num), hidden) in all.into_iter().zip(nums).zip(hidden) {
            out.num = num;
            if let Some((text, wave)) = hidden {
                out.text = text;
                if let Some(load) = &mut out.load {
                    load.wave = wave;
                }
            }
            answer.works.push(Work::Send(out));
        }
        Ok(answer)
    }

    /// Надсилає вибране. Фото йдуть одним альбомом, файли — іншим: разом Telegram їх не показує.
    fn post(
        &mut self,
        db: &mut Chats<'_>,
        envelope: Envelope,
        parcels: Vec<Parcel>,
        mark: Mark,
    ) -> Result<Answer, StoreError> {
        let Envelope {
            chat, reply, text, ..
        } = envelope;
        let mut text = match clean(&text, CAPTION_MAX) {
            Ok(text) => text,
            Err(why) => return Ok(Answer::refuse(chat, why)),
        };
        let (groups, captioned) = arrange(parcels);
        let mut reply = reply_to(reply);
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
                let text = if all.len() == captioned {
                    std::mem::take(&mut text)
                } else {
                    String::new()
                };
                all.push(Outgoing {
                    num: 0,
                    random,
                    chat,
                    text,
                    reply,
                    load: Some(Load {
                        content: letter.content.code(),
                        name: letter.name,
                        media,
                        size: letter.size,
                        sides: letter.sides,
                        seconds: letter.seconds,
                        length: letter.length,
                        wave: letter.wave,
                        cover: letter.cover,
                    }),
                    album,
                });
            }
            // Відповідь — одна, хай навіть груп дві.
            reply = 0;
        }
        let mut answer = self.send(db, chat, all, mark.now)?;
        answer.once = once.filter(|_| answer.trouble().is_none());
        Ok(answer)
    }

    fn delete(
        &mut self,
        db: &mut Chats<'_>,
        chat: i64,
        id: i64,
        for_all: bool,
        now: i32,
    ) -> Result<Answer, StoreError> {
        if id < 0 {
            let Some((touched, random)) = db.cancel(chat, id)? else {
                return Ok(Answer::refuse(chat, ChatRefusal::Gone));
            };
            let mut answer = self.show(db, touched, now)?;
            answer.works.push(Work::Cancel(random));
            return Ok(answer);
        }
        let (Some(header), Some(shown)) = (db.header(chat)?, db.message(chat, id)?) else {
            return Ok(Answer::refuse(chat, ChatRefusal::Gone));
        };
        let message = View::new(&header, now).message(&shown);
        let may = if for_all {
            message.can_revoke
        } else {
            message.can_delete
        };
        let Some(id) = i32::try_from(id).ok().filter(|_| may) else {
            return Ok(Answer::refuse(chat, ChatRefusal::Forbidden));
        };
        let mut answer = Answer::default();
        answer.works.push(Work::Delete { chat, id, for_all });
        Ok(answer)
    }
}

fn join(answer: &mut Answer, more: Answer) {
    answer.tell.extend(more.tell);
    answer.works.extend(more.works);
    answer.loads.extend(more.loads);
    answer.list |= more.list;
    answer.litter |= more.litter;
    answer.rings.extend(more.rings);
    answer.calm.extend(more.calm);
}

/// Про які з нових повідомлень сказати: не про прочитані й не про вимкнені чати, хіба що там
/// звертаються до самої людини.
fn rings(db: &Chats<'_>, touched: &Touched, now: i32) -> Result<Vec<Ring>, StoreError> {
    let mut found = Vec::new();
    for (&chat, how) in &touched.rings {
        let Some(header) = db.header(chat)?.filter(|header| header.unread > 0) else {
            continue;
        };
        let kind = kind(&header);
        let common = match kind {
            ChatKind::Group => Hush::Groups,
            ChatKind::Channel => Hush::Channels,
            _ => Hush::People,
        };
        // Сервер про секретний чат не знає: він мовчить разом із людиною.
        let whom = match kind {
            ChatKind::Secret => db.secret(chat)?.map_or(chat, |secret| secret.user),
            _ => chat,
        };
        if db.hushed(whom, common)? > now && !how.mentioned {
            continue;
        }
        found.push(Ring {
            chat,
            title: (kind != ChatKind::Secret).then_some(header.title),
            loud: how.loud,
        });
    }
    Ok(found)
}

/// Частина історії, а за нею — ненадіслане `queued`: у кадрі — скільки влізе, решта — услід.
fn tell_history(answer: &mut Answer, view: &View, mut history: History, queued: &[Shown]) {
    let chat = history.chat;
    let lens = history.messages.iter().map(Message::wire_len);
    let mut size = lens.fold(0, usize::saturating_add);
    let (mut rest, mut full) = (Vec::new(), false);
    for message in queued.iter().map(|m| view.message(m)) {
        full = full || !fits(&message, &mut size, FRAME);
        if full {
            rest.push(message);
        } else {
            history.messages.push(message);
        }
    }
    answer.tell.push(ToUi::History(history));
    tell_messages(answer, chat, rest);
}

/// Кілька кадрів, якщо в один не влазить.
fn tell_messages(answer: &mut Answer, chat: i64, messages: Vec<Message>) {
    let (mut frame, mut size) = (Vec::new(), 0_usize);
    for message in messages {
        let len = message.wire_len();
        if size.saturating_add(len) > FRAME {
            let messages = std::mem::take(&mut frame);
            answer.tell.push(ToUi::Messages { chat, messages });
            size = 0;
        }
        size = size.saturating_add(len);
        frame.push(message);
    }
    if !frame.is_empty() {
        let messages = frame;
        answer.tell.push(ToUi::Messages { chat, messages });
    }
}

/// Текст, який приймає Telegram. Порожній — теж: у файла підпису може й не бути.
fn clean(text: &str, max: usize) -> Result<String, ChatRefusal> {
    let text = text.trim();
    if text.encode_utf16().count() > max {
        return Err(ChatRefusal::TooLong);
    }
    Ok(text.to_owned())
}

fn edit(db: &Chats<'_>, chat: i64, id: i64, text: &str, now: i32) -> Result<Answer, StoreError> {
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
    let text = match clean(text, max) {
        Ok(text) if empty || !text.is_empty() => text,
        Ok(_) => return refuse(ChatRefusal::Failed),
        Err(why) => return refuse(why),
    };
    let may = View::new(&header, now).message(&shown).can_edit;
    let Some(id) = i32::try_from(id).ok().filter(|_| may) else {
        return refuse(ChatRefusal::Forbidden);
    };
    let mut answer = Answer::default();
    answer.works.push(Work::Edit { chat, id, text });
    Ok(answer)
}

fn list(db: &Chats<'_>, first: u32, count: u16) -> Result<Answer, StoreError> {
    let (total, rows) = db.list(first, count.min(CHAT_ROWS_MAX))?;
    let mut answer = Answer::default();
    answer.tell.push(ToUi::Chats(ChatList {
        first,
        total,
        loading: !db.is_listed()?,
        rows: rows.iter().map(row).collect(),
    }));
    Ok(answer)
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
    } else if shown.id > 0 {
        Delivery::Sent
    } else if shown.failed {
        Delivery::Failed
    } else {
        Delivery::Pending
    }
}

fn info(db: &Chats<'_>, header: &Header) -> Result<ChatInfo, StoreError> {
    let secret = if is_secret(header.chat) {
        db.secret(header.chat)?.map(secret::info)
    } else {
        None
    };
    Ok(ChatInfo {
        chat: header.chat,
        kind: kind(header),
        title: header.title.clone(),
        can_write: header.flags & peer_flags::WRITE != 0,
        protected: header.flags & peer_flags::PROTECTED != 0,
        read_out: header.read_out.into(),
        read_in: header.read_in.into(),
        unread: header.unread,
        secret,
    })
}

fn row(row: &chats::ChatRow) -> ChatRow {
    let header = &row.header;
    let mut shown = ChatRow {
        chat: header.chat,
        kind: kind(header),
        title: header.title.clone(),
        author: String::new(),
        out: false,
        read: false,
        delivery: Delivery::Sent,
        content: Content::Text,
        text: String::new(),
        date: 0,
        unread: header.unread,
        marked: header.marked,
        pinned: header.pinned,
        archived: header.archived,
    };
    if let Some(last) = &row.last {
        if kind(header) == ChatKind::Group && !last.out {
            shown.author.clone_from(&last.author);
        }
        shown.out = last.out;
        shown.read = last.id > 0 && last.id <= header.read_out.into();
        shown.delivery = delivery(last);
        shown.content = content_of(last);
        shown.text = match shown.content {
            // Подробиця тут — час, коли його відкрили: у списку це не текст.
            Content::OneTime => String::new(),
            _ if last.text.is_empty() => line(&last.detail),
            _ => line(&last.text),
        };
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
}

impl View {
    fn new(header: &Header, now: i32) -> Self {
        Self {
            kind: kind(header),
            flags: header.flags,
            shared: channel_number(1).is_some_and(|first| header.chat <= first)
                && !is_secret(header.chat),
            now,
        }
    }

    /// Старіші, що влазять у кадр, і чи це вже початок чату.
    fn before(&self, older: &Stretch, limit: usize) -> (Vec<Message>, bool) {
        let mut size = 0;
        let newest_first = older.messages.iter().rev().map(|m| self.message(m));
        let mut messages: Vec<_> = newest_first
            .take_while(|m| fits(m, &mut size, limit))
            .collect();
        messages.reverse();
        let whole = messages.len() == older.messages.len();
        (messages, older.done && whole)
    }

    /// Новіші, що влазять у кадр, і чи це вже кінець.
    fn after(&self, newer: &Stretch, limit: usize) -> (Vec<Message>, bool) {
        let mut size = 0;
        let messages = newer.messages.iter().map(|m| self.message(m));
        let messages: Vec<_> = messages.take_while(|m| fits(m, &mut size, limit)).collect();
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
            content,
            text: shown.text.clone(),
            detail: shown.detail.clone(),
            reply: shown.reply.as_ref().map(|reply| {
                let content = reply.content.map(self::content);
                Reply {
                    id: reply.id.into(),
                    author: reply.author.clone(),
                    content,
                    // Цитату підпису одноразового сервер кладе в саму відповідь (інваріант 15), а
                    // чого в чаті немає, того UI не показує.
                    text: match content {
                        None | Some(Content::OneTime) => String::new(),
                        Some(_) => line(&reply.text),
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
            media: shown
                .file
                .as_ref()
                .and_then(|file| media(file, protected, shown.flags)),
            album: shown.album.unwrap_or(0),
            once: once(content, secret, shown.out, shown.flags),
        }
    }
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
        // Одноразового секретного чату ця версія не відкриває (D144), а прапорця там немає навмисно.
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
        }),
    }
}

/// Рахує кадр; `false` — далі не влазить. Одне повідомлення влазить завжди.
fn fits(message: &Message, size: &mut usize, limit: usize) -> bool {
    *size = size.saturating_add(message.wire_len());
    *size <= limit
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, clippy::arithmetic_side_effects)]
mod tests;
