//! Фото шпалер: по одному й лише в пам'яті.
//!
//! У сховище воно не йде: запис на показ був би новим слідом на диску (інваріант 18), а файл
//! невеликий. Не вийшло — на екрані лишається мініатюра, і помилки нема кому казати: наступне
//! відкриття чату попросить знову.

use std::mem;
use std::time::{Duration, Instant};

use kg_ipc::{SceneNews, WALL_PHOTO_MAX};

use super::{Do, Files, OWED_MAX, Shelf, Shelved, TRIES_MAX};
use crate::net::{Passed, Piece, WallFile};

/// Стільки чекає в черзі: чат відкрито один, а в переліку вибору видно небагато.
const WAIT_MAX: usize = 32;

/// Шпалери, які саме шукають чи забирають.
struct Now {
    /// Робота, на відповідь якої чекаємо.
    job: u32,
    wall: i64,
    /// `None` — книга чатів ще не сказала, де фото лежить.
    file: Option<Box<WallFile>>,
    tries: u32,
    /// Коли спробувати знову.
    again: Option<Instant>,
    /// Час настав, а місця ще немає.
    due: bool,
}

#[derive(Default)]
pub(super) struct Walls {
    asked: Vec<i64>,
    now: Option<Now>,
}

impl Walls {
    pub(super) fn deadline(&self) -> Option<Instant> {
        self.now.as_ref()?.again
    }

    /// Час настав. Забути його треба, навіть коли місця ще немає: минулий строк крутив би головний
    /// цикл без сну.
    pub(super) fn wake(&mut self, now: Instant) {
        if let Some(wall) = &mut self.now
            && wall.again.take_if(|at| *at <= now).is_some()
        {
            wall.due = true;
        }
    }

    /// Чи є кому чекати на сервер.
    pub(super) const fn waits(&self) -> bool {
        !self.asked.is_empty()
    }
}

#[cfg(test)]
impl Walls {
    /// Ніби сервер просив чекати до цієї миті.
    pub(super) fn set_again(&mut self, at: Option<Instant>) {
        self.now.iter_mut().for_each(|now| now.again = at);
    }
}

impl Files {
    pub(crate) fn ask_wall(&mut self, wall: i64) {
        if self.walls.now.as_ref().is_some_and(|now| now.wall == wall) {
            return;
        }
        let asked = &mut self.walls.asked;
        asked.retain(|old| *old != wall);
        asked.push(wall);
        if asked.len() > WAIT_MAX {
            asked.remove(0);
        }
    }

    /// Дає роботу, якщо UI прочитав усе, що йому сказали: фото важить майже як цілий кадр.
    pub(super) fn turn_walls(&mut self, free: bool) {
        if self.auto.is_none() {
            self.walls = Walls::default();
            return;
        }
        if !free || self.calm.is_some() || self.afar.len() >= OWED_MAX {
            return;
        }
        if let Some(now) = &mut self.walls.now {
            if mem::take(&mut now.due) {
                self.pull_wall();
            }
            return;
        }
        if let Some(wall) = self.walls.asked.pop() {
            let job = self.number();
            self.walls.now = Some(Now {
                job,
                wall,
                file: None,
                tries: 0,
                again: None,
                due: false,
            });
            self.todo.push_back(Do::Shelf(job, Shelf::Wall(wall)));
        }
    }

    fn pull_wall(&mut self) {
        let number = self.number();
        let Some(now) = &mut self.walls.now else {
            return;
        };
        match &now.file {
            Some(file) => {
                now.job = number;
                let file = file.clone();
                self.todo
                    .push_back(Do::Net(Piece::Wall { job: number, file }));
            }
            None => self.walls.now = None,
        }
    }

    /// Відповідь книги чатів. `Err` — вона не про шпалери.
    pub(super) fn wall_found(&mut self, number: u32, answer: Shelved) -> Result<(), Shelved> {
        match self.walls.now.as_mut().filter(|now| now.job == number) {
            None => return Err(answer),
            Some(now) => {
                now.file = match answer {
                    Shelved::Wall(file) => file,
                    _ => None,
                }
            }
        }
        self.pull_wall();
        Ok(())
    }

    /// Відповідь сервера. `Err` — вона не про шпалери.
    pub(super) fn wall_came(&mut self, number: u32, passed: Passed) -> Result<(), Passed> {
        let Some(now) = self.walls.now.as_mut().filter(|now| now.job == number) else {
            return Err(passed);
        };
        match passed {
            Passed::Got { bytes: data, .. } if (1..=WALL_PHOTO_MAX).contains(&data.len()) => {
                let wall = now.wall;
                self.todo
                    .push_back(Do::Hang(SceneNews::Photo { wall, data }));
            }
            Passed::Later(pause) if now.tries < TRIES_MAX => {
                now.tries = now.tries.saturating_add(1);
                let backoff = Duration::from_secs(1 << now.tries.min(5));
                now.again = Instant::now().checked_add(pause.max(backoff));
                if !pause.is_zero() {
                    self.calm = self.calm.max(now.again);
                }
                return Ok(());
            }
            _ => {}
        }
        self.walls.now = None;
        Ok(())
    }
}
