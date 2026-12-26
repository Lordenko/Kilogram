//! Обкладинка відео, яке людина вибрала надіслати: індекс → перший кадр картинкою
//! (`ARCHITECTURE.md` §1.13).
//!
//! Заодно видно, чи зберемо ми таке відео заново: ні — воно піде звичайним файлом. Те саме — коли
//! FFmpeg не встановлено, коли він не впорався чи коли диск людини мовчить довше за [`LIFE`].

use std::collections::VecDeque;
use std::ops::Range;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::time::{Duration, Instant};

use kg_ipc::{COVER_SIDE, PlayTrouble};
use kg_movie::Movie;
use kg_platform_linux::{Child, Decode, channel, decode, take};

use super::film::{FAILED, Parts, Pipe, Search, UNREADABLE, Want, fit};
use super::{Act, no_decoder};
use crate::files::{Shot, Tape};

/// Довше на картинку людина не чекатиме.
const LIFE: Duration = Duration::from_secs(10);
/// Найбільший PNG: у нестиснутому кадрі разом із доповненням — утричі менше.
const PNG_MAX: usize = 1 << 20;
/// Скільки читаємо за раз.
const BITE: usize = 64 * 1024;
const PNG_START: &[u8] = b"\x89PNG\r\n\x1a\n";
const PNG_END: &[u8] = b"IEND\xae\x42\x60\x82";

struct Drawing {
    film: kg_movie::Outgoing,
    /// Котрі мілісекунди відео тут, якщо не всі.
    part: Option<Range<u32>>,
    decoder: Child,
    pipe: Pipe,
    from: OwnedFd,
    png: Vec<u8>,
}

enum Stage {
    Finding(Search),
    Drawing(Box<Drawing>),
}

pub(super) struct Cover {
    /// Номер для [`Files`](crate::files::Files): з тих самих, що й у відео.
    pub(super) number: u32,
    /// Чия це обкладинка: з цим вона й повернеться.
    pub(super) job: u32,
    pub(super) until: Option<Instant>,
    place: u8,
    size: u64,
    part: Option<Range<u32>>,
    parts: Parts,
    stage: Stage,
}

impl Cover {
    /// `None` — це не відео.
    pub(super) fn new(
        number: u32,
        job: u32,
        place: u8,
        size: u64,
        part: Option<Range<u32>>,
    ) -> Option<Self> {
        Some(Self {
            number,
            job,
            until: Instant::now().checked_add(LIFE),
            place,
            size,
            part,
            parts: Parts::new(size),
            stage: Stage::Finding(Search::new(size).ok()?),
        })
    }

    /// Шматок файла.
    pub(super) fn part(&mut self, from: u64, bytes: Vec<u8>) {
        self.parts.put(from, bytes);
    }

    /// Робить, що може, не чекаючи ні на кого. `Some` — готово.
    pub(super) fn turn(&mut self, todo: &mut VecDeque<Act>) -> Result<Option<Shot>, PlayTrouble> {
        let mut wants: Vec<Want> = Vec::new();
        if let Stage::Finding(search) = &mut self.stage
            && let Some(index) = search.go(&mut self.parts, &mut wants)?
        {
            self.stage = Stage::Drawing(Box::new(Drawing::start(
                index,
                self.size,
                self.part.take(),
            )?));
        }
        let mut shot = None;
        if let Stage::Drawing(drawing) = &mut self.stage {
            wants.extend(drawing.pipe.pump(&mut self.parts));
            shot = drawing.turn()?;
        }
        if shot.is_none() {
            todo.extend(wants.into_iter().map(|(from, len)| Act::Read {
                film: self.number,
                tape: Tape::Outside(self.place),
                from,
                len,
            }));
        }
        Ok(shot)
    }

    /// На що чекати; `true` — доки можна писати.
    pub(super) fn fds(&self) -> impl Iterator<Item = (BorrowedFd<'_>, bool)> {
        let drawing = match &self.stage {
            Stage::Drawing(drawing) => Some(drawing),
            Stage::Finding(_) => None,
        };
        drawing.into_iter().flat_map(|drawing| {
            let to = drawing.pipe.waits().map(|to| (to, true));
            to.into_iter().chain([(drawing.from.as_fd(), false)])
        })
    }

    pub(super) fn into_child(self) -> Option<Child> {
        match self.stage {
            Stage::Drawing(drawing) => Some(drawing.decoder),
            Stage::Finding(_) => None,
        }
    }
}

impl Drawing {
    fn start(index: Vec<u8>, size: u64, part: Option<Range<u32>>) -> Result<Self, PlayTrouble> {
        let movie = Movie::read(index, size).map_err(|_| UNREADABLE)?;
        // Від початку до кінця — це не відрізок: так людина вертає відео цілим.
        let part = part.filter(|part| part.start > 0 || part.end < movie.length());
        let (film, part) = match part {
            Some(part) => movie
                .outgoing_part(&part)
                .map(|(film, part)| (film, Some(part))),
            None => movie.outgoing().map(|film| (film, None)),
        }
        .ok_or(UNREADABLE)?;
        let (width, height) = (film.sides.0.into(), film.sides.1.into());
        let (width, height) = fit((width, height), COVER_SIDE);
        let feed = match part {
            // Перший кадр — того, що піде, а не всього відео.
            Some(_) => film.feed.clone(),
            None => movie.from(0).map_err(|_| UNREADABLE)?,
        };
        let (pipe, input) = Pipe::new(feed)?;
        let (from, to) = channel().map_err(|_| FAILED)?;
        let what = Decode::Cover { width, height };
        Ok(Self {
            film,
            part,
            decoder: decode(what, input, to).map_err(no_decoder)?,
            pipe,
            from,
            png: Vec::new(),
        })
    }

    fn turn(&mut self) -> Result<Option<Shot>, PlayTrouble> {
        while let Some(bytes) = take(&self.from, BITE) {
            if bytes.is_empty() {
                // Чим скінчив декодер, видно з самої картинки: недописану далі не пускаємо.
                let whole = self.png.starts_with(PNG_START) && self.png.ends_with(PNG_END);
                return whole
                    .then(|| Shot {
                        cover: std::mem::take(&mut self.png),
                        film: self.film.clone(),
                        part: self.part.clone(),
                    })
                    .ok_or(UNREADABLE)
                    .map(Some);
            }
            self.png.extend_from_slice(&bytes);
            if self.png.len() > PNG_MAX {
                return Err(UNREADABLE);
            }
        }
        Ok(None)
    }
}
