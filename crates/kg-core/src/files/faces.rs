//! Аватари: лише тих, кого видно, і кожен — раз.
//!
//! Дорога та сама, що й у картинок повідомлень: спершу сховище, далі сервер, на екран — раніше, ніж
//! на диск. Окремо вона тому, що фото профілю мале й приходить одним шматком, а повідомлення в нього
//! немає. Місць своїх два: список чатів не має тримати фото, на яке людина дивиться.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use kg_ipc::{FACE_MAX, FileNews, FileTrouble, Need};
use kg_store::chats::{Face, SMALL_MAX};

use super::{Do, Files, OWED_MAX, Shelf, Shelved, TRIES_MAX};
use crate::net::{Passed, Piece};

// Що лягає в базу, те вміщається й у повідомлення до екрана.
const _: () = assert!(SMALL_MAX == FACE_MAX);

/// Стільки чекає в черзі: більше чатів і авторів на екрані водночас не буває.
const WAIT_MAX: usize = 64;
/// Стільки шукаємо в сховищі водночас і стільки ж забираємо.
const AT_ONCE: usize = 2;

/// Чат, чиє фото потрібне.
struct Look {
    chat: i64,
    need: Need,
    /// Що більше, то пізніше просили: воно й ближче до очей.
    turn: u64,
}

/// Фото, якого в сховищі немає.
pub(super) struct Fetch {
    look: Look,
    /// Чиє і яке. Самої картинки тут ще немає.
    face: Box<Face>,
    /// Коли спробувати знову.
    pub(super) again: Option<Instant>,
    tries: u32,
    /// Сховище тим часом очистили: фото вже не лишати.
    pub(super) vain: bool,
}

#[derive(Default)]
pub(super) struct Faces {
    turn: u64,
    looks: Vec<Look>,
    pub(super) fetches: Vec<Fetch>,
    finding: BTreeMap<u32, Look>,
    pub(super) coming: BTreeMap<u32, Fetch>,
}

/// Де в черзі той, у кого `rank` найбільший; `None` — того й не беремо.
fn last<T, R: Ord>(line: &[T], rank: impl Fn(&T) -> Option<R>) -> Option<usize> {
    let ranks = line.iter().enumerate();
    let ranks = ranks.filter_map(|(place, one)| Some((rank(one)?, place)));
    ranks.max().map(|(_, place)| place)
}

impl Faces {
    /// Прохання про чат, хоч би де воно було.
    fn look(&mut self, chat: i64) -> Option<&mut Look> {
        let fetches = self.fetches.iter_mut().chain(self.coming.values_mut());
        self.looks
            .iter_mut()
            .chain(self.finding.values_mut())
            .chain(fetches.map(|fetch| &mut fetch.look))
            .find(|look| look.chat == chat)
    }

    /// Чи є кому чекати на сервер.
    pub(super) fn waits(&self) -> bool {
        !self.fetches.is_empty()
    }

    /// Коли знову спробувати тих, кому не вийшло.
    pub(super) fn deadline(&self) -> Option<Instant> {
        self.fetches.iter().filter_map(|fetch| fetch.again).min()
    }

    /// Чиє чекання скінчилось, той далі чекає лише на вільне місце: інакше минулий строк будив би
    /// головний цикл без упину.
    pub(super) fn wake(&mut self, now: Instant) {
        for fetch in &mut self.fetches {
            fetch.again.take_if(|at| *at <= now);
        }
    }

    pub(super) fn forget_copies(&mut self) {
        let fetches = self.fetches.iter_mut().chain(self.coming.values_mut());
        fetches.for_each(|fetch| fetch.vain = true);
    }
}

impl Files {
    /// Екрану потрібне фото чату. Відповідь — [`FileNews::Face`] чи [`FileNews::NoFace`].
    pub(super) fn ask_face(&mut self, chat: i64, need: Need) {
        self.faces.turn = self.faces.turn.saturating_add(1);
        let turn = self.faces.turn;
        if let Some(look) = self.faces.look(chat) {
            (look.need, look.turn) = (look.need.max(need), turn);
            return;
        }
        self.faces.looks.push(Look { chat, need, turn });
        if self.faces.looks.len() > WAIT_MAX {
            let oldest = last(&self.faces.looks, |look| Some(Reverse(look.turn)));
            if let Some(old) = oldest.map(|at| self.faces.looks.swap_remove(at)) {
                self.no_face(old.chat, FileTrouble::Busy);
            }
        }
    }

    /// Дає роботу вільним місцям. `free` — UI прочитав усе, що йому сказали: інакше фото, роздуті
    /// до межі, переповнили б чергу до нього.
    pub(super) fn turn_faces(&mut self, free: bool) {
        if !free {
            return;
        }
        while self.faces.finding.len() < AT_ONCE && !self.is_swamped() {
            let newest = last(&self.faces.looks, |look| Some(look.turn));
            let Some(look) = newest.map(|at| self.faces.looks.swap_remove(at)) else {
                break;
            };
            let (number, chat) = (self.number(), look.chat);
            self.faces.finding.insert(number, look);
            self.todo.push_back(Do::Shelf(number, Shelf::Face { chat }));
        }
        while self.faces.coming.len() < AT_ONCE && self.afar.len() < OWED_MAX {
            if self.calm.is_some() {
                break;
            }
            let newest = last(&self.faces.fetches, |fetch| {
                fetch.again.is_none().then_some(fetch.look.turn)
            });
            let Some(fetch) = newest.map(|at| self.faces.fetches.swap_remove(at)) else {
                break;
            };
            let job = self.number();
            let face = fetch.face.clone();
            self.faces.coming.insert(job, fetch);
            self.todo.push_back(Do::Net(Piece::Face { job, face }));
        }
    }

    /// Автозавантаження вимкнули: чого людина не просила сама, те не йде (F450). Одне фото — один
    /// шматок, тож спиняти посеред дороги нема чого: те, що вже їде, доїде лише до екрана.
    pub(super) fn drop_faces(&mut self) {
        let fetches = std::mem::take(&mut self.faces.fetches);
        for fetch in fetches {
            if fetch.look.need == Need::Tapped {
                self.faces.fetches.push(fetch);
            } else {
                self.no_face(fetch.look.chat, FileTrouble::Off);
            }
        }
    }

    /// Відповідь сховища. `Err` — вона не про аватар.
    pub(super) fn face_found(&mut self, number: u32, answer: Shelved) -> Result<(), Shelved> {
        let Some(look) = self.faces.finding.remove(&number) else {
            return Err(answer);
        };
        match answer {
            Shelved::Face(Some(face)) if !face.data.is_empty() => {
                let (chat, photo, data) = (look.chat, face.photo, face.data);
                self.tell(FileNews::Face { chat, photo, data });
            }
            Shelved::Face(Some(_)) if self.auto.is_none() && look.need != Need::Tapped => {
                self.no_face(look.chat, FileTrouble::Off);
            }
            Shelved::Face(Some(face)) => self.wait(Fetch {
                look,
                face,
                again: None,
                tries: 0,
                vain: false,
            }),
            Shelved::Failed(why) => self.no_face(look.chat, why),
            _ => self.no_face(look.chat, FileTrouble::Gone),
        }
        Ok(())
    }

    /// Відповідь сервера. `Err` — вона не про аватар.
    pub(super) fn face_came(&mut self, number: u32, passed: Passed) -> Result<(), Passed> {
        let Some(mut fetch) = self.faces.coming.remove(&number) else {
            return Err(passed);
        };
        let chat = fetch.look.chat;
        match passed {
            Passed::Got { bytes, .. } if (1..=SMALL_MAX).contains(&bytes.len()) => {
                let (peer, photo) = (fetch.face.peer, fetch.face.photo);
                let data = bytes.clone();
                self.tell(FileNews::Face { chat, photo, data });
                if !fetch.vain {
                    let keep = Shelf::KeepFace { peer, photo, bytes };
                    let number = self.number();
                    self.todo.push_back(Do::Shelf(number, keep));
                }
            }
            Passed::Later(pause) if fetch.tries < TRIES_MAX => {
                fetch.tries = fetch.tries.saturating_add(1);
                let backoff = Duration::from_secs(1 << fetch.tries.min(5));
                fetch.again = Instant::now().checked_add(pause.max(backoff));
                if !pause.is_zero() {
                    self.calm = self.calm.max(fetch.again);
                }
                if self.auto.is_some() || fetch.look.need == Need::Tapped {
                    self.wait(fetch);
                } else {
                    self.no_face(chat, FileTrouble::Off);
                }
            }
            Passed::Failed(why) => self.no_face(chat, why),
            Passed::Got { .. } => self.no_face(chat, FileTrouble::Unreadable),
            Passed::Later(_) | Passed::Taken => self.no_face(chat, FileTrouble::Failed),
        }
        Ok(())
    }

    fn wait(&mut self, fetch: Fetch) {
        self.faces.fetches.push(fetch);
        if self.faces.fetches.len() > WAIT_MAX {
            let oldest = last(&self.faces.fetches, |fetch| Some(Reverse(fetch.look.turn)));
            if let Some(old) = oldest.map(|at| self.faces.fetches.swap_remove(at)) {
                self.no_face(old.look.chat, FileTrouble::Busy);
            }
        }
    }

    fn no_face(&mut self, chat: i64, why: FileTrouble) {
        self.tell(FileNews::NoFace { chat, why });
    }
}
