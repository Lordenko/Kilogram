//! Дзвінок очима мережі: автомат [`Calls`], його запити й оновлення (`ARCHITECTURE.md` §1.10).
//!
//! [`Board`] живе поруч із з'єднаннями, а не в них: слухавку кладуть одразу, хоч зв'язку саме й
//! немає. [`Wire`] — його кінець у з'єднанні одного акаунта: запити дзвінка йдуть разом із запитами
//! чатів, а не після них.
//!
//! Рушій один, тож і розмова одна на всі акаунти. Поки вона триває, дзвінок на інший акаунт — це
//! пропущений: слова його сервера сюди не доходять.
//!
//! Блокування онлайн розмови не обриває. Тоді тут лишається номер співрозмовника, номер дзвінка й
//! числа обміну — ті в арені; ні імені, ні права звертатись до когось іще
//! (`SECURITY.md`, «Режими блокування»).

use std::cell::Cell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use grammers_session::updates::UpdatesLike;
use grammers_tl_types::{Deserializable, RemoteCall, Serializable, enums, functions};
use kg_calls::engine::Link as EngineLink;
use kg_calls::machine::{Ask, Calls, Do, Shown, Stage};
use kg_crypto::OsEntropy;
use tokio::sync::oneshot::error::TryRecvError;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};

use super::link::{Answer, CallError, Link};
use super::sync::Sync;
use super::{Context, News, parse};
use crate::pace::Pace;
use crate::seat::Seat;

/// Запитів, які ще не взяло з'єднання. Сигналів рушія серед них не більше [`SIGNALS`], тож
/// «покласти слухавку» влазить завжди.
const WANTS: usize = 64;
/// Сигналів рушія без відповіді сервера, разом із тими, що чекають на зв'язок.
const SIGNALS: usize = 32;
/// Скільки сигналів рушій може передати за [`SPAN`]. Справжній — десятки на початку розмови й
/// одиниці потім; зламаний сипав би ними від імені людини.
const SIGNALS_MOST: u32 = 200;
const SPAN: Duration = Duration::from_secs(10);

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
    Ask {
        ask: Ask,
        body: Vec<u8>,
        /// Місце серед [`SIGNALS`]: вільне, щойно запиту не стало.
        _place: Option<OwnedSemaphorePermit>,
    },
    /// Право звертатись до людини знає лише синхронізація. Число — котрий дзвінок.
    Seek(u32, i64),
    /// Хто це: ім'я і чи в контактах.
    Who(i64),
}

/// Що почуло з'єднання.
enum Heard {
    Answered(Ask, Vec<u8>),
    Refused(Ask, String),
    Update(enums::PhoneCall),
    Signal(i64, Vec<u8>),
    /// Як звертатись до того, кому дзвонить цей дзвінок; `None` — ми його не знаємо.
    Found(u32, Option<enums::InputUser>),
    Who {
        user: i64,
        name: String,
        contact: bool,
    },
    /// Цього входу вже немає.
    Gone,
}

/// Акаунт очима дзвінків. Місце в нього міняється з кожним розблокуванням, а сам він — той самий.
type Whose = Rc<Cell<Seat>>;

/// Кінець [`Wire`] одного акаунта.
struct End {
    whose: Whose,
    wants: mpsc::Sender<Want>,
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
    lines: mpsc::Receiver<(Seat, Line)>,
    heard: mpsc::UnboundedReceiver<(Whose, Heard)>,
    /// Для нових [`Wire`].
    says: mpsc::UnboundedSender<(Whose, Heard)>,
    ends: Vec<End>,
    /// Чий останній дзвінок.
    owner: Option<Whose>,
    signals: Arc<Semaphore>,
    pace: Pace,
    /// Число дзвінка, який іще триває: [`Wire`] не надсилає запитів скінчених.
    current: Arc<AtomicU32>,
}

pub(super) struct Wire {
    whose: Whose,
    wants: mpsc::Receiver<Want>,
    current: Arc<AtomicU32>,
    heard: mpsc::UnboundedSender<(Whose, Heard)>,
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

impl Board {
    pub(super) fn new(context: &Context, lines: mpsc::Receiver<(Seat, Line)>) -> Self {
        let (says, heard) = mpsc::unbounded_channel();
        Self {
            context: context.clone(),
            // Доки профіль не сказав інакше.
            calls: Calls::new(false),
            tag: 0,
            open: false,
            asked: None,
            lines,
            heard,
            says,
            ends: Vec::new(),
            owner: None,
            signals: Arc::new(Semaphore::new(SIGNALS)),
            pace: Pace::new(SIGNALS_MOST, SPAN),
            current: Arc::new(AtomicU32::new(0)),
        }
    }

    /// Дзвінки ще одного акаунта.
    pub(super) fn wire(&mut self, context: &Context) -> Wire {
        let (wants, wanted) = mpsc::channel(WANTS);
        let whose = Rc::clone(&context.seat);
        self.ends.push(End {
            whose: Rc::clone(&whose),
            wants,
        });
        Wire {
            whose,
            wants: wanted,
            current: Arc::clone(&self.current),
            heard: self.says.clone(),
            waiting: VecDeque::new(),
            flights: Vec::new(),
        }
    }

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
            Some((seat, line)) = self.lines.recv() => self.line(seat, line),
            Some((whose, heard)) = self.heard.recv() => self.hear(&whose, heard),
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
        self.flush();
    }

    fn line(&mut self, seat: Seat, line: Line) {
        let now = Instant::now();
        match line {
            Line::Dial { user, video } => {
                let end = self.ends.iter().find(|end| end.whose.get() == seat);
                let whose = end.map(|end| Rc::clone(&end.whose));
                if whose.is_some() && self.calls.dial(user, video, now) {
                    self.owner = whose;
                    self.want(Want::Seek(self.calls.number(), user));
                }
            }
            Line::Answer => self.calls.answer(now),
            Line::HangUp => self.calls.hang_up(now),
            Line::Signal(data) if self.pace.allows(now) => self.calls.engine_signal(data),
            // Стільки не каже жоден справжній рушій.
            Line::Signal(_) => self.calls.engine_lost(now),
            Line::Link(link) => self.calls.engine_link(link, now),
            Line::EngineLost => self.calls.engine_lost(now),
            Line::Direct(direct) => self.calls.set_direct(direct),
        }
    }

    fn hear(&mut self, whose: &Whose, heard: Heard) {
        let now = Instant::now();
        let mut ours = self.is_owner(whose);
        if let Heard::Update(enums::PhoneCall::Requested(_)) = &heard
            && !self.calls.is_active()
        {
            self.owner = Some(Rc::clone(whose));
            ours = true;
        }
        if let Heard::Gone = &heard {
            self.ends.retain(|end| !Rc::ptr_eq(&end.whose, whose));
        }
        if !ours {
            return;
        }
        match heard {
            Heard::Gone => {
                self.calls.engine_lost(now);
                self.owner = None;
            }
            Heard::Answered(ask, body) => {
                let arena = &self.context.arena;
                self.calls.answered(ask, &body, arena, &mut OsEntropy, now);
            }
            Heard::Refused(ask, why) => self.calls.refused(ask, &why, now),
            Heard::Update(call) => self.calls.update(call, &self.context.arena, now),
            Heard::Signal(id, data) => self.calls.signal(id, data),
            Heard::Found(number, to) => self.calls.reach(number, to, now),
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

    fn is_owner(&self, whose: &Whose) -> bool {
        self.owner
            .as_ref()
            .is_some_and(|own| Rc::ptr_eq(own, whose))
    }

    fn flush(&mut self) {
        while let Some(what) = self.calls.pop() {
            match what {
                Do::Ask(ask @ Ask::Signal(_), body) => {
                    // Немає місця — сервер не встигає або зв'язку немає: рушій повторить сам.
                    if let Ok(place) = Arc::clone(&self.signals).try_acquire_owned() {
                        self.want(Want::Ask {
                            ask,
                            body,
                            _place: Some(place),
                        });
                    }
                }
                Do::Ask(ask, body) => self.want(Want::Ask {
                    ask,
                    body,
                    _place: None,
                }),
                what => {
                    if let Do::Show(shown) = &what {
                        self.meet(shown);
                    }
                    self.context.tell(News::Call(self.tag, Box::new(what)));
                }
            }
        }
        self.current.store(self.calls.number(), Ordering::Relaxed);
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
        let end = self.ends.iter().find(|end| self.is_owner(&end.whose));
        // Не вліз — зв'язку немає давно: дзвінок скінчить його ж строк.
        let _ = end.map(|end| end.wants.try_send(want));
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
            if self.is_stale(&want) {
                continue;
            }
            let body = match &want {
                Want::Ask { body, .. } => body.clone(),
                Want::Seek(number, user) => {
                    let to = sync.and_then(|sync| sync.user(*user));
                    self.say(Heard::Found(*number, to));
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
                    if let Want::Ask { ask, .. } = want {
                        self.say(Heard::Refused(ask, String::new()));
                    }
                }
            }
        }
        self.waiting.extend(unknown);
    }

    /// Чи це запит дзвінка, якого людина вже не хоче: після обриву він подзвонив би знову
    /// (`AUDIT.md` S90). Прощання ([`Ask::Tell`]) іде завжди.
    fn is_stale(&self, want: &Want) -> bool {
        match want {
            Want::Ask {
                ask: Ask::Group(number) | Ask::Step(number) | Ask::Signal(number),
                ..
            }
            | Want::Seek(number, _) => *number != self.current.load(Ordering::Relaxed),
            Want::Ask { .. } | Want::Who(_) => false,
        }
    }

    /// Дивиться все нове у з'єднанні. Самі оновлення лишаються в ньому: вони ще й для чатів, а цей
    /// оберт можуть обірвати будь-де (`AUDIT.md` C30).
    pub(super) fn look(&mut self, link: &mut Link) {
        for update in link.unseen() {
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
    }

    /// Розбирає відповіді, що прийшли.
    fn land(&mut self) {
        for mut flight in std::mem::take(&mut self.flights) {
            let answer = flight.answer.try_recv();
            match answer.map(|answer| answer.map_err(CallError::from)) {
                Ok(Ok(body)) => self.answered(flight.want, body),
                Ok(Err(CallError::Rpc(error))) => match flight.want {
                    // Перша спроба дійшла, загубилась лише відповідь: далі скаже оновлення.
                    Want::Ask { .. } if flight.again && error.name == "CALL_ALREADY_ACCEPTED" => {}
                    Want::Ask { ask, .. } => self.say(Heard::Refused(ask, error.name)),
                    Want::Seek(..) | Want::Who(_) => {}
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

    /// Цього входу вже немає. Сказати про це двічі не шкодить.
    pub(super) fn cut_off(&mut self) {
        while self.wants.try_recv().is_ok() {}
        self.waiting.clear();
        self.flights.clear();
        self.say(Heard::Gone);
    }

    fn answered(&self, want: Want, body: Vec<u8>) {
        match want {
            Want::Ask { ask, .. } => self.say(Heard::Answered(ask, body)),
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
            Want::Seek(..) => {}
        }
    }

    fn say(&self, heard: Heard) {
        // Не дійде, лише коли потік уже закінчується.
        let _ = self.heard.send((Rc::clone(&self.whose), heard));
    }
}
