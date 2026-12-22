//! Дзвінок очима мережі: автомат [`Calls`], його запити й оновлення (`ARCHITECTURE.md` §1.10).
//!
//! [`Board`] живе поруч із з'єднанням, а не в ньому: слухавку кладуть одразу, хоч зв'язку саме й
//! немає. [`Wire`] — його кінець у з'єднанні: запити дзвінка йдуть разом із запитами чатів, а не
//! після них.
//!
//! Блокування онлайн розмови не обриває. Тоді тут лишається номер співрозмовника, номер дзвінка й
//! числа обміну — ті в арені; ні імені, ні права звертатись до когось іще
//! (`SECURITY.md`, «Режими блокування»).

use std::collections::VecDeque;
use std::time::Instant;

use grammers_session::updates::UpdatesLike;
use grammers_tl_types::{Deserializable, RemoteCall, Serializable, enums, functions};
use kg_calls::engine::Link as EngineLink;
use kg_calls::machine::{Ask, Calls, Do, Shown, Stage};
use kg_crypto::OsEntropy;
use tokio::sync::mpsc;
use tokio::sync::oneshot::error::TryRecvError;

use super::link::{Answer, CallError, Link};
use super::sync::Sync;
use super::{Context, News, parse};

/// Запитів дзвінка в дорозі: зламаний рушій просив би передавати без кінця.
const WANTS: usize = 64;

/// Що каже головний потік.
pub(crate) enum Line {
    Dial {
        user: i64,
        video: bool,
    },
    Answer,
    HangUp,
    /// Рушій просить передати співрозмовнику.
    Signal(Vec<u8>),
    Link(EngineLink),
    EngineLost,
    /// Чи можна напряму з контактами.
    Direct(bool),
}

/// Чого автомат хоче від з'єднання.
enum Want {
    Ask(Ask, Vec<u8>),
    /// Право звертатись до людини знає лише синхронізація.
    Dial {
        user: i64,
        video: bool,
    },
    /// Хто це: ім'я і чи в контактах.
    Who(i64),
}

/// Що почуло з'єднання.
enum Heard {
    Answered(Ask, Vec<u8>),
    Refused(Ask, String),
    Update(enums::PhoneCall),
    Signal(i64, Vec<u8>),
    Dial {
        to: enums::InputUser,
        user: i64,
        video: bool,
    },
    /// Подзвонити цій людині не можна: ми її не знаємо.
    Nobody,
    Who {
        user: i64,
        name: String,
        contact: bool,
    },
}

pub(super) struct Board {
    context: Context,
    calls: Calls,
    /// Мітка новин: дзвінки, які головний потік уже кинув, мають стару.
    tag: u32,
    /// Чи відкрито профіль: заблокованому ядру імен не треба.
    open: bool,
    /// Про кого вже спитали.
    asked: Option<i64>,
    lines: mpsc::Receiver<Line>,
    heard: mpsc::UnboundedReceiver<Heard>,
    wants: mpsc::Sender<Want>,
}

pub(super) struct Wire {
    wants: mpsc::Receiver<Want>,
    heard: mpsc::UnboundedSender<Heard>,
    /// Поряд — чи вже надсилали.
    waiting: VecDeque<(Want, bool)>,
    flights: Vec<Flight>,
}

/// Запит без відповіді. Обрив чи новий ключ — не привід губити дзвінок: запит піде знову.
struct Flight {
    want: Want,
    /// Чи це вже не вперше.
    again: bool,
    answer: Answer,
}

pub(super) fn board(context: &Context, lines: mpsc::Receiver<Line>) -> (Board, Wire) {
    let (wants, wanted) = mpsc::channel(WANTS);
    let (says, heard) = mpsc::unbounded_channel();
    let board = Board {
        context: context.clone(),
        // Доки профіль не сказав інакше.
        calls: Calls::new(false),
        tag: 0,
        open: false,
        asked: None,
        lines,
        heard,
        wants,
    };
    let wire = Wire {
        wants: wanted,
        heard: says,
        waiting: VecDeque::new(),
        flights: Vec::new(),
    };
    (board, wire)
}

impl Board {
    /// Один крок. Обірвати можна будь-де.
    pub(super) async fn turn(&mut self) {
        let deadline = self.calls.deadline().map(tokio::time::Instant::from_std);
        let late = async {
            match deadline {
                Some(at) => tokio::time::sleep_until(at).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            Some(line) = self.lines.recv() => self.line(line),
            Some(heard) = self.heard.recv() => self.hear(heard),
            () = late => self.calls.tick(Instant::now()),
        }
        self.flush();
    }

    /// Профіль відкрито: спитати, хто співрозмовник, якщо розмова вже триває.
    pub(super) fn open(&mut self) {
        self.open = true;
        self.asked = None;
        self.calls.show_again();
        self.flush();
    }

    pub(super) const fn hold(&mut self) {
        self.open = false;
    }

    /// Дзвінків більше немає, і прощатись ніколи: головний потік уже вбив рушій.
    pub(super) fn hush(&mut self, tag: u32) {
        self.calls.forget();
        self.tag = tag;
    }

    /// Входу, з якого дзвонили, більше немає.
    pub(super) fn cut_off(&mut self) {
        self.calls.engine_lost(Instant::now());
        self.flush();
    }

    fn line(&mut self, line: Line) {
        let now = Instant::now();
        match line {
            Line::Dial { user, video } if !self.calls.is_active() => {
                self.want(Want::Dial { user, video });
            }
            Line::Dial { .. } => {}
            Line::Answer => self.calls.answer(now),
            Line::HangUp => self.calls.hang_up(now),
            Line::Signal(data) => self.calls.engine_signal(data),
            Line::Link(link) => self.calls.engine_link(link, now),
            Line::EngineLost => self.calls.engine_lost(now),
            Line::Direct(direct) => self.calls.set_direct(direct),
        }
    }

    fn hear(&mut self, heard: Heard) {
        let now = Instant::now();
        match heard {
            Heard::Answered(ask, body) => {
                let arena = &self.context.arena;
                self.calls.answered(ask, &body, arena, &mut OsEntropy, now);
            }
            Heard::Refused(ask, why) => self.calls.refused(ask, &why, now),
            Heard::Update(call) => self.calls.update(call, &self.context.arena, now),
            Heard::Signal(id, data) => self.calls.signal(id, data),
            Heard::Dial { to, user, video } => {
                self.calls.dial(to, user, video, now);
            }
            Heard::Nobody => self.context.tell(News::NoCall(self.tag)),
            Heard::Who {
                user,
                name,
                contact,
            } => {
                self.calls.known(user, contact);
                if self.open {
                    let tag = self.tag;
                    self.context.tell(News::Caller { tag, user, name });
                }
            }
        }
    }

    fn flush(&mut self) {
        while let Some(what) = self.calls.pop() {
            match what {
                Do::Ask(ask, body) => self.want(Want::Ask(ask, body)),
                what => {
                    if let Do::Show(shown) = &what {
                        self.meet(shown);
                    }
                    self.context.tell(News::Call(self.tag, Box::new(what)));
                }
            }
        }
    }

    /// Питає про співрозмовника раз на дзвінок.
    fn meet(&mut self, shown: &Shown) {
        let user = shown.peer.user;
        if matches!(shown.stage, Stage::Ended(_)) {
            self.asked = None;
        } else if self.open && self.asked != Some(user) {
            self.asked = Some(user);
            self.want(Want::Who(user));
        }
    }

    fn want(&self, want: Want) {
        // Не вліз — рушій сипле без міри або зв'язку немає давно: дзвінок скінчить його ж строк.
        let _ = self.wants.try_send(want);
    }
}

impl Wire {
    /// Чекає, доки автомат чогось захоче. Обірвати можна будь-де.
    pub(super) async fn asked(&mut self) {
        match self.wants.recv().await {
            Some(want) => self.waiting.push_back((want, false)),
            None => std::future::pending().await,
        }
    }

    /// Ставить усе бажане в чергу з'єднання. `sync` — `None`, коли профіль заблоковано чи чати ще
    /// не прочитано.
    pub(super) fn post(&mut self, link: &mut Link, sync: Option<&Sync>) {
        // Те, що загубило попереднє з'єднання.
        self.land();
        while let Ok(want) = self.wants.try_recv() {
            self.waiting.push_back((want, false));
        }
        let mut unknown = None;
        while let Some((want, again)) = self.waiting.pop_front() {
            let body = match &want {
                Want::Ask(_, body) => body.clone(),
                Want::Dial { user, video } => {
                    let (user, video) = (*user, *video);
                    let to = sync.and_then(|sync| sync.user(user));
                    self.say(to.map_or(Heard::Nobody, |to| Heard::Dial { to, user, video }));
                    continue;
                }
                Want::Who(user) => {
                    let Some(user) = sync.and_then(|sync| sync.user(*user)) else {
                        // Хто це, синхронізація може дізнатись за мить.
                        unknown = Some((want, again));
                        continue;
                    };
                    functions::users::GetUsers { id: vec![user] }.to_bytes()
                }
            };
            match link.post(body) {
                Ok(answer) => self.flights.push(Flight {
                    want,
                    again,
                    answer,
                }),
                // Завеликий: такого сервер не візьме ніколи.
                Err(_) => {
                    if let Want::Ask(ask, _) = want {
                        self.say(Heard::Refused(ask, String::new()));
                    }
                }
            }
        }
        self.waiting.extend(unknown);
    }

    /// Забирає зі з'єднання все нове; оновлення лишаються викликачеві.
    pub(super) fn take(&mut self, link: &mut Link) -> Vec<UpdatesLike> {
        let updates = link.take_updates();
        for update in &updates {
            let UpdatesLike::Updates(update) = update else {
                continue;
            };
            let parts = match update {
                enums::Updates::Updates(all) => all.updates.as_slice(),
                enums::Updates::Combined(all) => all.updates.as_slice(),
                enums::Updates::UpdateShort(one) => std::slice::from_ref(&one.update),
                _ => continue,
            };
            self.hear(parts);
        }
        self.land();
        updates
    }

    /// Розбирає відповіді, що прийшли.
    fn land(&mut self) {
        for mut flight in std::mem::take(&mut self.flights) {
            let answer = flight.answer.try_recv();
            match answer.map(|answer| answer.map_err(CallError::from)) {
                Ok(Ok(body)) => self.answered(flight.want, body),
                Ok(Err(CallError::Rpc(error))) => match flight.want {
                    // Перша спроба дійшла, загубилась лише відповідь: далі скаже оновлення.
                    Want::Ask(..) if flight.again && error.name == "CALL_ALREADY_ACCEPTED" => {}
                    Want::Ask(ask, _) => self.say(Heard::Refused(ask, error.name)),
                    Want::Dial { .. } | Want::Who(_) => {}
                },
                Err(TryRecvError::Empty) => self.flights.push(flight),
                Ok(Err(_)) | Err(TryRecvError::Closed) => {
                    self.waiting.push_back((flight.want, true));
                }
            }
        }
    }

    /// Оновлення про дзвінки серед інших.
    pub(super) fn hear(&self, updates: &[enums::Update]) {
        for update in updates {
            match update {
                enums::Update::PhoneCall(u) => self.say(Heard::Update(u.phone_call.clone())),
                enums::Update::PhoneCallSignalingData(u) => {
                    self.say(Heard::Signal(u.phone_call_id, u.data.clone()));
                }
                _ => {}
            }
        }
    }

    /// Кидає все: цього входу вже немає.
    pub(super) fn forget(&mut self) {
        while self.wants.try_recv().is_ok() {}
        self.waiting.clear();
        self.flights.clear();
    }

    fn answered(&self, want: Want, body: Vec<u8>) {
        match want {
            Want::Ask(ask, _) => self.say(Heard::Answered(ask, body)),
            Want::Who(user) => {
                let users = <functions::users::GetUsers as RemoteCall>::Return::from_bytes(&body);
                let found = users.ok().and_then(|users| users.into_iter().next());
                if let Some(enums::User::User(found)) = &found
                    && found.id == user
                {
                    let contact = found.contact;
                    let peer = parse::user(&enums::User::User(found.clone()));
                    let name = peer.map(|peer| peer.title).unwrap_or_default();
                    self.say(Heard::Who {
                        user,
                        name,
                        contact,
                    });
                }
            }
            Want::Dial { .. } => {}
        }
    }

    fn say(&self, heard: Heard) {
        // Не дійде, лише коли потік уже закінчується.
        let _ = self.heard.send(heard);
    }
}
