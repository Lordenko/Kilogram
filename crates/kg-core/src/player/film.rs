//! Відео на екрані: файл → індекс → два декодери. Кадри йдуть просто в UI, звук — у `pw-cat`; ядро не
//! бачить ні того, ні того, лише подає файл шматками.
//!
//! Цілим файл у пам'ять не бере ніхто: спершу [`Finder`] шукає в ньому індекс, далі [`Movie`] каже,
//! які байти потрібні з місця, від якого дивляться. Обидва декодери читають одні й ті самі байти, але
//! кожен у своєму темпі, тож шматки якийсь час живуть у [`Parts`].
//!
//! Пишемо в канали самі й без очікування, а не окремим потоком, як голосові: декодер бере стільки,
//! скільки встигає показати UI, і потік чекав би тут години.

use std::collections::{BTreeSet, VecDeque};
use std::ops::Range;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::time::{Duration, Instant};

use kg_ipc::{FILM_RATE, FILM_SIDE_MAX, FileTrouble, MediaKind, PlayNews, PlayTrouble};
use kg_movie::{Feed, Finder, Movie, Next};
use kg_platform_linux::{Child, Decode, channel, decode, has_bytes, offer, speaker};

use super::{Act, goes, lasts, no_decoder};
use crate::files::{PART, Print, Tape};
use crate::net::Remote;

/// Шматків одного відео в пам'яті. Звук біжить попереду кадрів секунди на дві: на найтовщому відео
/// це шматків двадцять.
const PARTS: usize = 24;
/// На скільки шматків наперед просимо: сервер відповідає не одразу.
const AHEAD: usize = 2;
/// Коротшу анімацію декодер тримає в пам'яті цілою й повторює сам: інакше на кожному колі
/// запускався б новий процес.
const LOOP: Duration = Duration::from_secs(10);
/// Її кадр: далі в бульбашці різниці не видно, а в пам'яті їх сотні.
const LOOP_SIDE: u32 = 640;
/// Найбільший індекс анімації: грає вона сама, а на сотні кадрів вистачає кілобайтів.
const LOOP_INDEX: usize = 1 << 20;
/// Довга анімація, що скінчилась раніше, бреше про свою тривалість: інакше декодер запускався б без
/// упину, доки відкрито чат.
const LAP_MIN: Duration = Duration::from_secs(1);

pub(super) const FAILED: PlayTrouble = PlayTrouble::File(FileTrouble::Failed);
pub(super) const UNREADABLE: PlayTrouble = PlayTrouble::File(FileTrouble::Unreadable);

/// Що просив UI.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Asked {
    pub(super) take: u32,
    pub(super) chat: i64,
    pub(super) id: i64,
    /// Мілісекунд.
    pub(super) from: u32,
    pub(super) loud: bool,
    pub(super) side: u16,
    /// Як швидко й гучність — у відсотках.
    pub(super) tempo: u16,
    pub(super) volume: u8,
}

/// Шматки файла, які вже тут.
pub(super) struct Parts {
    size: u64,
    have: VecDeque<(u64, Vec<u8>)>,
    asked: BTreeSet<u64>,
}

/// Шматок, про який треба попросити: від якого байта й скільки.
pub(super) type Want = (u64, usize);

const fn part_of(at: u64) -> u64 {
    at.div_euclid(PART as u64).saturating_mul(PART as u64)
}

impl Parts {
    pub(super) const fn new(size: u64) -> Self {
        Self {
            size,
            have: VecDeque::new(),
            asked: BTreeSet::new(),
        }
    }

    /// Байти від місця `at` до кінця його шматка.
    fn at(&self, at: u64) -> Option<&[u8]> {
        let part = part_of(at);
        let (_, bytes) = self.have.iter().find(|(from, _)| *from == part)?;
        bytes.get(usize::try_from(at.checked_sub(part)?).ok()?..)
    }

    /// Шматок із місцем `at`, якщо його ще немає й про нього не просили.
    fn want(&mut self, at: u64) -> Option<Want> {
        let from = part_of(at);
        let len = self.size.checked_sub(from)?.min(PART as u64);
        let new = len > 0 && self.have.iter().all(|(have, _)| *have != from);
        let len = usize::try_from(len).ok()?;
        (new && self.asked.insert(from)).then_some((from, len))
    }

    pub(super) fn put(&mut self, from: u64, bytes: Vec<u8>) {
        if self.asked.remove(&from) {
            self.have.push_back((from, bytes));
            if self.have.len() > PARTS {
                self.have.pop_front();
            }
        }
    }
}

/// Канал у декодер і те, що в нього ще піде.
pub(super) struct Pipe {
    to: Option<OwnedFd>,
    head: Vec<u8>,
    sent: usize,
    ranges: VecDeque<Range<u64>>,
    /// Декодер ще не прочитав попереднього.
    full: bool,
}

impl Pipe {
    pub(super) fn new(feed: Feed) -> Result<(Self, OwnedFd), PlayTrouble> {
        let (from, to) = channel().map_err(|_| FAILED)?;
        let pipe = Self {
            to: Some(to),
            head: feed.head,
            sent: 0,
            ranges: feed.ranges.into(),
            full: false,
        };
        Ok((pipe, from))
    }

    /// Пише, скільки візьмуть. Повертає шматки, яких бракує.
    pub(super) fn pump(&mut self, parts: &mut Parts) -> Vec<Want> {
        self.full = false;
        while let Some(to) = &self.to {
            let head = self.head.get(self.sent..).filter(|rest| !rest.is_empty());
            let bytes = match (head, self.ranges.front()) {
                (Some(rest), _) => rest,
                (None, Some(range)) => {
                    let Some(bytes) = parts.at(range.start) else {
                        break;
                    };
                    let left = range.end.saturating_sub(range.start);
                    let left = usize::try_from(left).unwrap_or(usize::MAX);
                    bytes.get(..left).unwrap_or(bytes)
                }
                // Усе: декодер побачить кінець файла.
                (None, None) => {
                    self.to = None;
                    break;
                }
            };
            match offer(to, bytes) {
                Some(0) => {
                    self.full = true;
                    break;
                }
                Some(taken) => self.took(taken),
                // Декодер уже скінчив; чим саме, скаже його вихід.
                None => {
                    self.to = None;
                    self.ranges.clear();
                }
            }
        }
        let next = self.next_parts();
        next.into_iter().filter_map(|at| parts.want(at)).collect()
    }

    fn took(&mut self, taken: usize) {
        if self.sent < self.head.len() {
            self.sent = self.sent.saturating_add(taken);
            if self.sent >= self.head.len() {
                (self.head, self.sent) = (Vec::new(), 0);
            }
        } else if let Some(range) = self.ranges.front_mut() {
            range.start = range.start.saturating_add(taken as u64);
            if range.start >= range.end {
                self.ranges.pop_front();
            }
        }
    }

    /// Шматки, які підуть найближчими.
    fn next_parts(&self) -> Vec<u64> {
        let mut next: Vec<u64> = Vec::new();
        for range in &self.ranges {
            let mut at = range.start;
            while at < range.end {
                let part = part_of(at);
                if next.last() != Some(&part) {
                    if next.len() > AHEAD {
                        return next;
                    }
                    next.push(part);
                }
                at = part.saturating_add(PART as u64);
            }
        }
        next
    }

    pub(super) fn waits(&self) -> Option<BorrowedFd<'_>> {
        let to = self.to.as_ref().filter(|_| self.full)?;
        Some(to.as_fd())
    }
}

struct Sound {
    decoder: Child,
    pipe: Pipe,
    stage: Hearing,
}

enum Hearing {
    /// Чекає на перший кадр, щоб піти разом із ним; чи є тут що грати, може бути ще не відомо.
    Quiet(OwnedFd, Option<bool>),
    Loud(Child),
}

/// Декодери запущено.
struct Show {
    length: u32,
    /// Кадри йдуть по колу.
    again: bool,
    sides: (u16, u16),
    decoder: Child,
    pipe: Pipe,
    /// Кадри, доки їх не віддано UI, і чи є вже перший.
    frames: Option<OwnedFd>,
    ready: bool,
    /// Коли віддано.
    since: Option<Instant>,
    /// Чим скінчив декодер кадрів.
    ended: Option<bool>,
    sound: Option<Sound>,
}

/// Пошук індексу в файлі, який приходить шматками.
pub(super) struct Search {
    finder: Finder,
    need: Range<u64>,
    got: Vec<u8>,
}

impl Search {
    pub(super) fn new(size: u64) -> Result<Self, PlayTrouble> {
        let finder = Finder::new(size);
        Ok(Self {
            need: finder.first().map_err(|_| UNREADABLE)?,
            finder,
            got: Vec::new(),
        })
    }

    /// `Some` — ось він. Чого бракує, дописує в `wants`.
    pub(super) fn go(
        &mut self,
        parts: &mut Parts,
        wants: &mut Vec<Want>,
    ) -> Result<Option<Vec<u8>>, PlayTrouble> {
        let Self { finder, need, got } = self;
        loop {
            while need.start < need.end {
                let Some(bytes) = parts.at(need.start) else {
                    wants.extend(parts.want(need.start));
                    return Ok(None);
                };
                let left = need.end.saturating_sub(need.start);
                let left = usize::try_from(left).unwrap_or(usize::MAX);
                let bytes = bytes.get(..left).unwrap_or(bytes);
                got.extend_from_slice(bytes);
                need.start = need.start.saturating_add(bytes.len() as u64);
            }
            match finder.take(std::mem::take(got)) {
                Ok(Next::Read(next)) => *need = next,
                Ok(Next::Found(index)) => return Ok(Some(index)),
                Err(_) => return Err(UNREADABLE),
            }
        }
    }
}

enum Stage {
    /// Де в файлі індекс.
    Finding(Search),
    Showing(Box<Show>),
    /// Просили місце за самим кінцем.
    Over,
}

struct Reel {
    print: Print,
    parts: Parts,
    stage: Stage,
}

/// Одне відео на екрані.
pub(super) struct Film {
    pub(super) asked: Asked,
    /// Номер для [`Files`](crate::files::Files). `take` для цього не годиться: його вигадує UI.
    pub(super) number: u32,
    /// `None` — ще шукаємо файл.
    reel: Option<Reel>,
}

/// Що далі.
pub(super) enum Turn {
    Goes,
    Over,
}

/// Уміщає кадр у `most`: збільшувати його нема чого.
pub(super) fn fit((width, height): (u32, u32), most: u32) -> (u16, u16) {
    let long = width.max(height).max(1);
    let scale = |side: u32| {
        let side = if long > most {
            let side = u64::from(side).saturating_mul(most.into());
            u32::try_from(side.div_euclid(long.into())).unwrap_or(most)
        } else {
            side
        };
        u16::try_from(side.clamp(1, FILM_SIDE_MAX.into())).unwrap_or(FILM_SIDE_MAX)
    };
    (scale(width), scale(height))
}

impl Film {
    pub(super) const fn new(asked: Asked, number: u32) -> Self {
        Self {
            asked,
            number,
            reel: None,
        }
    }

    /// Чи йдуть кадри, які ввімкнула людина, і чи мали б іти досі.
    pub(super) fn plays(&self) -> bool {
        let Some(Reel {
            print,
            stage: Stage::Showing(show),
            ..
        }) = &self.reel
        else {
            return false;
        };
        let left = show.length.saturating_sub(self.asked.from);
        let left = lasts(Duration::from_millis(left.into()), self.asked.tempo);
        // Анімація йде по колу без кінця, навіть на все вікно.
        // Вибраний файл перед надсиланням — не те, що дивляться: винятку для нього немає.
        self.asked.loud
            && print.kind != MediaKind::Gif
            && !matches!(print.tape, Tape::Outside(_))
            && show.since.is_some_and(|since| goes(since.elapsed(), left))
    }

    pub(super) const fn is_waiting(&self) -> bool {
        self.reel.is_none()
    }

    pub(super) fn is_once(&self) -> bool {
        let reel = self.reel.as_ref();
        reel.is_some_and(|reel| matches!(reel.print.tape, Tape::Memory(_)))
    }

    /// Файл є.
    pub(super) fn open(&mut self, print: Print) -> Result<(), PlayTrouble> {
        self.reel = Some(Reel {
            parts: Parts::new(print.size),
            stage: Stage::Finding(Search::new(print.size)?),
            print,
        });
        Ok(())
    }

    /// Шматок файла.
    pub(super) fn part(
        &mut self,
        from: u64,
        part: Result<Vec<u8>, FileTrouble>,
        fresh: Option<Box<Remote>>,
    ) -> Result<(), PlayTrouble> {
        let Some(reel) = &mut self.reel else {
            return Ok(());
        };
        reel.parts.put(from, part.map_err(PlayTrouble::File)?);
        if let (Tape::Net(spot, ..), Some(fresh)) = (&mut reel.print.tape, fresh) {
            spot.remote = Some(*fresh);
        }
        Ok(())
    }

    /// Робить, що може, не чекаючи ні на кого. `free` — UI прочитав усе надіслане, тож новий
    /// дескриптор йому можна дати.
    pub(super) fn turn(
        &mut self,
        free: bool,
        todo: &mut VecDeque<Act>,
    ) -> Result<Turn, PlayTrouble> {
        let Some(reel) = &mut self.reel else {
            return Ok(Turn::Goes);
        };
        let mut wants = Vec::new();
        if let Some(index) = reel.find(&mut wants)? {
            reel.start(&self.asked, index)?;
        }
        let turn = match &mut reel.stage {
            Stage::Finding(_) => Ok(Turn::Goes),
            Stage::Showing(show) => {
                let kind = reel.print.kind;
                wants.extend(show.pump(&mut reel.parts));
                // Із сервера кожен шматок іде частку секунди: починати варто з тим, що прошено
                // наперед, інакше відео спинилось би, щойно пішло.
                let ahead =
                    !matches!(reel.print.tape, Tape::Net(..)) || reel.parts.asked.is_empty();
                let lap = kind == MediaKind::Gif && self.asked.from == 0;
                match show.turn(&self.asked, kind, free && ahead, todo) {
                    Ok(Turn::Over) if lap && show.is_hasty() => Err(UNREADABLE),
                    turn => turn,
                }
            }
            Stage::Over => Ok(Turn::Over),
        };
        for (from, len) in wants {
            todo.push_back(Act::Read {
                film: self.number,
                tape: reel.print.tape.clone(),
                from,
                len,
            });
        }
        turn
    }

    /// На що чекати; `true` — доки можна писати.
    pub(super) fn fds(&self) -> impl Iterator<Item = (BorrowedFd<'_>, bool)> {
        let show = self.reel.iter().filter_map(|reel| match &reel.stage {
            Stage::Showing(show) => Some(show),
            Stage::Finding(_) | Stage::Over => None,
        });
        show.flat_map(|show| show.fds())
    }

    pub(super) fn into_children(self) -> Vec<Child> {
        let mut all = Vec::new();
        if let Some(reel) = self.reel
            && let Stage::Showing(show) = reel.stage
        {
            all.push(show.decoder);
            all.extend(show.sound.into_iter().flat_map(Sound::into_children));
        }
        all
    }
}

impl Reel {
    /// Шукає індекс; `Some` — ось він.
    fn find(&mut self, wants: &mut Vec<Want>) -> Result<Option<Vec<u8>>, PlayTrouble> {
        let Stage::Finding(search) = &mut self.stage else {
            return Ok(None);
        };
        let index = search.go(&mut self.parts, wants)?;
        let long = |index: &Vec<u8>| index.len() > LOOP_INDEX;
        if self.print.kind == MediaKind::Gif && index.as_ref().is_some_and(long) {
            return Err(UNREADABLE);
        }
        Ok(index)
    }

    fn start(&mut self, asked: &Asked, index: Vec<u8>) -> Result<(), PlayTrouble> {
        let movie = Movie::read(index, self.print.size).map_err(|_| UNREADABLE)?;
        if !movie.has_video() {
            return Err(UNREADABLE);
        }
        let alone = self.print.kind == MediaKind::Gif;
        let whole = if alone {
            movie.picture_length()
        } else {
            movie.length()
        };
        if asked.from > 0 && asked.from >= whole {
            self.stage = Stage::Over;
            return Ok(());
        }
        let from = Duration::from_millis(asked.from.into());
        let length = Duration::from_millis(whole.into());
        let repeats = alone && asked.from == 0 && length <= LOOP;
        let side = u32::from(asked.side);
        let side = if repeats { side.min(LOOP_SIDE) } else { side };
        let sides = fit(self.print.sides, side);
        // Складати його — пройти весь індекс, тож один на обидва декодери.
        let feed = movie.from(asked.from).map_err(|_| UNREADABLE)?;
        let jump = feed.jump;
        let other = (asked.loud && movie.has_sound()).then(|| feed.clone());
        let (pipe, input) = Pipe::new(feed)?;
        let (frames, to) = channel().map_err(|_| FAILED)?;
        let frames_max = LOOP.as_secs().saturating_mul(FILM_RATE.into());
        // Анімація — завжди як є: коло в неї лічить показ.
        let tempo = if alone { 100 } else { asked.tempo };
        let what = Decode::Film {
            tempo,
            from,
            jump,
            length,
            width: sides.0,
            height: sides.1,
            rate: FILM_RATE,
            again: repeats.then(|| u32::try_from(frames_max).unwrap_or(FILM_RATE)),
            alone,
        };
        let decoder = decode(what, input, to).map_err(no_decoder)?;
        // Звук не пішов — відео йде без нього: далі помилкою виходити не можна, бо декодер кадрів
        // уже живий.
        let track = Decode::Track {
            from,
            jump,
            length,
            tempo,
            volume: asked.volume,
        };
        let sound = other.map(|feed| Sound::start(feed, track));
        self.stage = Stage::Showing(Box::new(Show {
            length: whole,
            again: repeats,
            sides,
            decoder,
            pipe,
            frames: Some(frames),
            ready: false,
            since: None,
            ended: None,
            sound: sound.and_then(Result::ok),
        }));
        Ok(())
    }
}

impl Sound {
    fn start(feed: Feed, what: Decode) -> Result<Self, PlayTrouble> {
        let (pipe, input) = Pipe::new(feed)?;
        let (sound, to) = channel().map_err(|_| FAILED)?;
        Ok(Self {
            decoder: decode(what, input, to).map_err(no_decoder)?,
            pipe,
            stage: Hearing::Quiet(sound, None),
        })
    }

    fn into_children(self) -> impl Iterator<Item = Child> {
        let speaker = match self.stage {
            Hearing::Loud(speaker) => Some(speaker),
            Hearing::Quiet(..) => None,
        };
        std::iter::once(self.decoder).chain(speaker)
    }
}

impl Show {
    /// Дає декодерам прочитане. Повертає шматки, яких бракує.
    fn pump(&mut self, parts: &mut Parts) -> Vec<Want> {
        let mut wants = self.pipe.pump(parts);
        if let Some(sound) = &mut self.sound {
            wants.extend(sound.pipe.pump(parts));
        }
        wants
    }

    fn turn(
        &mut self,
        asked: &Asked,
        kind: MediaKind,
        free: bool,
        todo: &mut VecDeque<Act>,
    ) -> Result<Turn, PlayTrouble> {
        if self.frames.is_some() {
            return self.begin(asked, kind, free, todo);
        }
        let ended = |child: &mut Child| match child.try_wait() {
            Ok(status) => status.map(|status| status.success()),
            Err(_) => Some(false),
        };
        if let Some(Sound {
            stage: Hearing::Loud(speaker),
            ..
        }) = &mut self.sound
            && let Some(fine) = ended(speaker)
        {
            self.silence(todo);
            if !fine {
                let take = asked.take;
                todo.push_back(Act::Tell(PlayNews::FilmMute { take }));
            }
        }
        if self.ended.is_none() {
            self.ended = ended(&mut self.decoder);
        }
        match self.ended {
            Some(false) => Err(UNREADABLE),
            Some(true) if self.sound.is_none() => Ok(Turn::Over),
            _ => Ok(Turn::Goes),
        }
    }

    /// Кадри ще тут: віддає їх, щойно є перший, а разом із ним пускає й звук.
    fn begin(
        &mut self,
        asked: &Asked,
        kind: MediaKind,
        free: bool,
        todo: &mut VecDeque<Act>,
    ) -> Result<Turn, PlayTrouble> {
        if !self.ready
            && let Some(frames) = &self.frames
        {
            match has_bytes(frames) {
                None => {}
                Some(true) => self.ready = true,
                // Просили останню мить: кадру після неї вже немає.
                Some(false) if asked.from > 0 => return Ok(Turn::Over),
                Some(false) => return Err(UNREADABLE),
            }
        }
        if let Some(Sound {
            stage: Hearing::Quiet(sound, heard),
            ..
        }) = &mut self.sound
        {
            if heard.is_none() {
                *heard = has_bytes(sound);
            }
            if heard.is_none() {
                return Ok(Turn::Goes);
            }
        }
        if !self.ready || !free {
            return Ok(Turn::Goes);
        }
        let Some(frames) = self.frames.take() else {
            return Ok(Turn::Goes);
        };
        self.since = Some(Instant::now());
        let mut mute = false;
        self.sound = match self.sound.take() {
            Some(Sound {
                decoder,
                pipe,
                stage: Hearing::Quiet(sound, Some(true)),
            }) => match speaker(sound) {
                Ok(speaker) => Some(Sound {
                    decoder,
                    pipe,
                    stage: Hearing::Loud(speaker),
                }),
                Err(_) => {
                    mute = true;
                    todo.push_back(Act::Bury(decoder));
                    None
                }
            },
            Some(sound) => {
                todo.extend(sound.into_children().map(Act::Bury));
                None
            }
            None => None,
        };
        let Asked { take, chat, id, .. } = *asked;
        let (width, height) = self.sides;
        let news = PlayNews::Film {
            take,
            width,
            height,
            length: self.length,
            loud: self.sound.is_some(),
            again: self.again,
        };
        todo.push_back(Act::Show(news, frames));
        if mute {
            todo.push_back(Act::Tell(PlayNews::FilmMute { take }));
        }
        if kind == MediaKind::Round && asked.loud {
            todo.push_back(Act::Heard { chat, id });
        }
        Ok(Turn::Goes)
    }

    /// Скінчилось підозріло швидко.
    fn is_hasty(&self) -> bool {
        self.since.is_none_or(|since| since.elapsed() < LAP_MIN)
    }

    fn silence(&mut self, todo: &mut VecDeque<Act>) {
        let children = self.sound.take().into_iter().flat_map(Sound::into_children);
        todo.extend(children.map(Act::Bury));
    }

    fn fds(&self) -> impl Iterator<Item = (BorrowedFd<'_>, bool)> {
        let mut all: Vec<(BorrowedFd<'_>, bool)> = Vec::new();
        all.extend(self.pipe.waits().map(|to| (to, true)));
        match &self.frames {
            Some(frames) if !self.ready => all.push((frames.as_fd(), false)),
            Some(_) => {}
            // Доти його кінець видно й так: у каналі кадрів буде порожньо.
            None if self.ended.is_none() => all.push((self.decoder.pidfd(), false)),
            None => {}
        }
        if let Some(sound) = &self.sound {
            all.extend(sound.pipe.waits().map(|to| (to, true)));
            match &sound.stage {
                Hearing::Quiet(from, None) => all.push((from.as_fd(), false)),
                Hearing::Quiet(..) => {}
                Hearing::Loud(speaker) => all.push((speaker.pidfd(), false)),
            }
        }
        all.into_iter()
    }
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects, clippy::indexing_slicing)]
mod tests {
    use std::fs::File;
    use std::io::Read;

    use super::*;

    #[test]
    fn a_frame_fits_and_keeps_its_shape() {
        assert_eq!(fit((1920, 1080), 1280), (1280, 720));
        assert_eq!(fit((720, 1280), 640), (360, 640));
        assert_eq!(fit((320, 240), 1280), (320, 240));
        // Чужі числа: смужка чи нічого.
        assert_eq!(fit((8192, 1), 1280), (1280, 1));
        assert_eq!(fit((0, 0), 1280), (1, 1));
        assert_eq!(fit((u32::MAX, u32::MAX), u32::MAX), (1280, 1280));
    }

    fn byte(at: u64) -> u8 {
        (at % 251) as u8
    }

    /// Декодер дістає рівно ті байти, які назвав індекс, хоч би як вони лягли на шматки, і просимо їх
    /// по одному разу.
    #[test]
    fn a_pipe_brings_the_ranges_in_order() {
        let size = PART as u64 * 5 + 777;
        let part = PART as u64;
        let feed = Feed {
            head: vec![7; 300_000],
            ranges: vec![0..10, part - 5..part + 5, part * 3..size],
            jump: false,
        };
        let mut expected = feed.head.clone();
        for range in &feed.ranges {
            expected.extend(range.clone().map(byte));
        }
        let (mut pipe, from) = Pipe::new(feed).unwrap();
        let reader = std::thread::spawn(move || {
            let mut all = Vec::new();
            File::from(from).read_to_end(&mut all).unwrap();
            all
        });
        let mut parts = Parts::new(size);
        let mut asked = Vec::new();
        while pipe.to.is_some() {
            let wants = pipe.pump(&mut parts);
            assert!(parts.asked.len() <= AHEAD + 1);
            // Відповіді приходять і не по порядку.
            for (from, len) in wants.into_iter().rev() {
                asked.push(from);
                parts.put(from, (from..from + len as u64).map(byte).collect());
            }
            std::thread::yield_now();
        }
        assert!(reader.join().unwrap() == expected);
        asked.sort_unstable();
        assert_eq!(asked, [0, 1, 3, 4, 5].map(|n| n * part));
    }

    #[test]
    fn parts_do_not_pile_up() {
        let mut parts = Parts::new(u64::MAX);
        for n in 0..100 {
            let (from, len) = parts.want(n * PART as u64 + 3).unwrap();
            assert!(parts.want(from).is_none());
            parts.put(from, vec![0; len.min(10)]);
        }
        assert_eq!(parts.have.len(), PARTS);
        // Непроханого не беремо: відповідь попередньому відео сюди не дійде, але й зайвої не треба.
        parts.put(5, vec![1]);
        assert_eq!(parts.have.len(), PARTS);
        assert!(parts.at(0).is_none() && parts.at(99 * PART as u64 + 9).is_some());
        assert!(Parts::new(10).want(PART as u64).is_none());
    }

    /// Декодер пішов: писати більше нікуди й просити нема чого.
    #[test]
    fn a_closed_pipe_asks_for_nothing() {
        let feed = Feed {
            head: vec![1; 10],
            ranges: vec![0..10, 10..1 << 30],
            jump: false,
        };
        let (mut pipe, from) = Pipe::new(feed).unwrap();
        drop(from);
        assert!(pipe.pump(&mut Parts::new(1 << 30)).is_empty());
        assert!(pipe.to.is_none() && pipe.waits().is_none());
    }
}
