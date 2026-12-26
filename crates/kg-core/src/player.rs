//! Те, що триває: голосові, відео, запис із мікрофона й відеостікери (`ARCHITECTURE.md` §1.13; інваріанти 1,
//! 10 і 17).
//!
//! Чужі байти розбирає лише окремий процес у пісочниці ([`kg_platform_linux::decode`]), з PipeWire
//! говорить теж окремий, а ядро тільки з'єднує їх каналами: звуку голосового воно не бачить зовсім, а
//! записане з мікрофона йде через потік [`record`] — він рахує хвилю.
//!
//! Файл сюди приносить [`Files`](crate::files::Files), дії виконує головний потік: що робити, каже
//! [`Player::next`]. Усе, що звучить чи пишеться, живе не довше за відкритий профіль: блокування
//! вбиває процеси й забуває записане ([`Player::hush`]).

mod cover;
mod film;
mod music;
mod record;
mod round;

use std::collections::VecDeque;
use std::ops::Range;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::time::{Duration, Instant};

use kg_ipc::{
    CLIP_FRAMES_MAX, CLIP_RATE, CLIP_SIDE_MAX, FILMS, FileTrouble, MediaKind, Need, OnceFor,
    PlayAsk, PlayNews, PlayTrouble, Speed, StudioNews,
};
use kg_platform_linux::{
    Child, Decode, SongSort, SpawnError, channel, decode, feed, has_bytes, speaker, stereo,
};

use crate::files::{Envelope, Print, Reel, Shot, Tape};
use crate::net::Remote;
use crate::pace::Pace;
use crate::seat::Seat;
use cover::Cover;
use film::{Asked, Film, Turn};
use music::Concert;
use record::{End, Recording};

pub(crate) use record::Recorded;

/// Відеостікерів, які декодуються водночас: кожен — процес із сотнями мегабайтів адрес.
const CLIPS: usize = 2;
/// І тих, що чекають: більше на екрані не буває.
const CLIPS_WAIT: usize = 24;
/// Скільки декодер відеостікера може жити: UI, що не читає кадрів, тримав би його вічно.
const CLIP_LIFE: Duration = Duration::from_secs(10);
/// Не частіше: зламаний UI інакше запускав би декодери без упину (`AUDIT.md` S91).
const CLIP_GAP: Duration = Duration::from_millis(30);
/// Стільки голосове мусить прозвучати, щоб відправник побачив «прослухано»: пристрою звуку може й не
/// бути.
const HEARD: Duration = Duration::from_millis(700);
/// Нових процесів звуку на секунду. Людина стільки не натисне (`AUDIT.md` S91).
const STARTS: u32 = 8;
/// Те саме про відео: перемотує людина частіше.
const FILM_STARTS: u32 = 15;
/// На скільки те, що грає, може спізнитись проти власної довжини: її округлено, а звук має запас.
const LATE: Duration = Duration::from_secs(10);
/// Скільки те, що грає, не дає заблокувати профіль, що б не казав про свою довжину файл: її пише
/// відправник (`AUDIT.md` S151).
const LONGEST: Duration = Duration::from_secs(6 * 60 * 60);
/// Відео спинили, а не воно скінчилось.
const CANCELLED: PlayTrouble = PlayTrouble::File(FileTrouble::Cancelled);

/// Що зробити головному потоку.
pub(crate) enum Act {
    /// Принести файл повідомлення: [`Player::take`] чи [`Player::no_file`].
    Fetch {
        chat: i64,
        id: i64,
        need: Need,
    },
    /// Уже не треба.
    Leave {
        chat: i64,
        id: i64,
    },
    Tell(PlayNews),
    /// Разом із дескриптором каналу кадрів.
    Show(PlayNews, OwnedFd),
    /// Новина про музику.
    Studio(StudioNews),
    /// Спитати базу, яка музика довкола цієї: [`Player::songs`].
    Songs {
        chat: i64,
        id: i64,
    },
    /// Голосове справді звучить.
    Heard {
        chat: i64,
        id: i64,
    },
    /// Знайти відео повідомлення: [`Player::film`] чи [`Player::no_film`].
    Film {
        chat: i64,
        id: i64,
        need: Need,
    },
    /// Уже не треба.
    Unfilm {
        chat: i64,
        id: i64,
    },
    /// Прочитати шматок відео: [`Player::part`].
    Read {
        film: u32,
        tape: Tape,
        from: u64,
        len: usize,
    },
    /// Шматки цього відео вже ні до чого.
    Unread {
        film: u32,
    },
    /// Кільце камери, яка пише кружечок: воно — для вікна.
    Lens(OwnedFd),
    /// Обкладинка вибраного відео готова; `None` — її не буде, і надіслати файл можна лише файлом.
    Covered {
        job: u32,
        shot: Option<Box<Shot>>,
    },
    /// Убити й зібрати процес, який більше не потрібен.
    Bury(Child),
}

const fn need(tapped: bool) -> Need {
    if tapped { Need::Tapped } else { Need::Seen }
}

/// Голосове чи пісня, яку замовили.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Wish {
    chat: i64,
    id: i64,
    from: u32,
    speed: Speed,
    /// Пісня: про неї каже [`music`], а не [`PlayNews`].
    song: bool,
}

/// Голосове чи пісня, яка звучить чи от-от зазвучить.
struct Voice {
    wish: Wish,
    /// Скільки триває, секунд, зі слів відправника.
    length: u32,
    once: bool,
    decoder: Child,
    stage: Stage,
}

enum Stage {
    /// Декодер ще шукає місце: звідси піде звук. Доти не йде й час.
    Quiet(OwnedFd),
    Loud {
        speaker: Child,
        since: Instant,
        heard: bool,
    },
    /// Звуку не було зовсім; чому, скаже вихід декодера.
    Empty,
}

struct Clip {
    decoder: Child,
    until: Option<Instant>,
}

pub(crate) struct Player {
    /// Чекає на файл.
    wish: Option<Wish>,
    voice: Option<Voice>,
    /// Музика, яку людина ввімкнула й ще не закрила.
    music: Option<Concert>,
    clips: Vec<Clip>,
    waiting: VecDeque<Reel>,
    films: Vec<Film>,
    /// Обкладинка вибраного відео, яку саме робимо.
    cover: Option<Cover>,
    /// Номер останнього відео чи обкладинки.
    last_film: u32,
    /// Коли можна запустити наступний відеостікер.
    next_clip: Option<Instant>,
    /// UI прочитав усе, що йому надіслано. Ні — нових відеостікерів не починаємо: канали їхніх кадрів
    /// чекали б у черзі, доки не скінчаться дескриптори.
    free: bool,
    /// Запис і хто пише.
    recording: Option<(Seat, Recording)>,
    /// Записане, яке чекає, доки звільниться дорога в чергу.
    ready: Option<(Seat, Envelope, Recorded)>,
    /// Чиє записане вже дорогою в чергу.
    posting: Option<Seat>,
    /// Хто пише, того на екрані вже немає: про його запис мовчимо.
    away: bool,
    pace: Pace,
    film_pace: Pace,
    /// Убиті, але ще не зібрані: їх забирає викликач.
    killed: Vec<Child>,
    todo: VecDeque<Act>,
}

/// Чому не запустився декодер.
fn no_decoder(error: SpawnError) -> PlayTrouble {
    if error == SpawnError::Os(rustix::io::Errno::NOENT.raw_os_error()) {
        PlayTrouble::NoDecoder
    } else {
        PlayTrouble::File(FileTrouble::Failed)
    }
}

const fn tempo(speed: Speed) -> u16 {
    match speed {
        Speed::Usual => 100,
        Speed::Fast => 150,
        Speed::Double => 200,
    }
}

/// Скільки грає `length` із такою швидкістю.
fn lasts(length: Duration, tempo: u16) -> Duration {
    let length = length.saturating_mul(100);
    length.checked_div(tempo.into()).unwrap_or_default()
}

/// Чи може ще грати те, що почалось `passed` тому й мало лишок `left`.
fn goes(passed: Duration, left: Duration) -> bool {
    passed < left.saturating_add(LATE).min(LONGEST)
}

impl Voice {
    fn start(wish: Wish, reel: Reel) -> Result<Self, PlayTrouble> {
        let failed = PlayTrouble::File(FileTrouble::Failed);
        let unreadable = PlayTrouble::File(FileTrouble::Unreadable);
        // Про голосове кажуть «прослухано», а пісню — ні: переплутати їх UI не може.
        if wish.song != (reel.kind == MediaKind::Music) {
            return Err(unreadable);
        }
        let from = Duration::from_millis(wish.from.into());
        let (what, bytes) = if wish.song {
            let song = kg_movie::song(reel.bytes, wish.from).ok_or(unreadable)?;
            let (sort, jump) = (sort(song.sort), song.jump);
            (Decode::Song { sort, from, jump }, song.bytes)
        } else {
            let tempo = tempo(wish.speed);
            (Decode::Voice { from, tempo }, reel.bytes)
        };
        let input = feed(bytes).map_err(|_| failed)?;
        let (sound, to) = channel().map_err(|_| failed)?;
        Ok(Self {
            wish,
            length: reel.length,
            once: reel.once,
            decoder: decode(what, input, to).map_err(no_decoder)?,
            stage: Stage::Quiet(sound),
        })
    }

    /// Що скаже, коли на нього подивитись.
    fn ready(&self) -> BorrowedFd<'_> {
        match &self.stage {
            Stage::Quiet(sound) => sound.as_fd(),
            // Не декодер: він завершується раніше за звук, і цикл крутився б.
            Stage::Loud { speaker, .. } => speaker.pidfd(),
            Stage::Empty => self.decoder.pidfd(),
        }
    }

    /// Чи звучить і мало б звучати досі.
    fn plays(&self) -> bool {
        let Stage::Loud { since, .. } = &self.stage else {
            return false;
        };
        let left = u64::from(self.length).saturating_mul(1000);
        let left = left.saturating_sub(self.wish.from.into());
        let left = lasts(Duration::from_millis(left), tempo(self.wish.speed));
        self.length > 0 && goes(since.elapsed(), left)
    }

    /// На якому ми місці: декодер прискорює звук сам, тож рахуємо за годинником.
    fn at(&self) -> u32 {
        let Stage::Loud { since, .. } = &self.stage else {
            return self.wish.from;
        };
        let passed = since.elapsed().as_millis();
        let passed = passed.saturating_mul(tempo(self.wish.speed).into()) / 100;
        let passed = u32::try_from(passed).unwrap_or(u32::MAX);
        self.wish.from.saturating_add(passed)
    }
}

impl Player {
    pub(crate) const fn new() -> Self {
        Self {
            wish: None,
            voice: None,
            music: None,
            clips: Vec::new(),
            waiting: VecDeque::new(),
            films: Vec::new(),
            cover: None,
            last_film: 0,
            next_clip: None,
            free: false,
            recording: None,
            ready: None,
            posting: None,
            away: false,
            pace: Pace::new(STARTS, Duration::from_secs(1)),
            film_pace: Pace::new(FILM_STARTS, Duration::from_secs(1)),
            killed: Vec::new(),
            todo: VecDeque::new(),
        }
    }

    /// Профіль закривають: тиша, а записане забуто. На смерть процесів не чекає.
    pub(crate) fn hush(&mut self) {
        self.quiet();
        self.drop_recording();
        (self.ready, self.posting) = (None, None);
    }

    /// На екрані інший акаунт або інше вікно: тиша, і мікрофон ніхто не слухає. Голосове, яке
    /// людина вже надіслала, дописується й іде в чергу того, хто його записав.
    pub(crate) fn leave(&mut self) {
        self.quiet();
        if self.recording.as_ref().is_some_and(|(_, r)| r.is_sent()) {
            self.away = true;
        } else {
            self.drop_recording();
        }
    }

    /// Акаунта більше немає: надсилати записане нікому.
    pub(crate) fn forget(&mut self, seat: Seat) {
        if self.recording.as_ref().is_some_and(|(own, _)| *own == seat) {
            self.drop_recording();
        }
        self.ready.take_if(|(own, ..)| *own == seat);
        self.posting.take_if(|own| *own == seat);
    }

    fn quiet(&mut self) {
        (self.wish, self.music) = (None, None);
        if let Some(voice) = self.voice.take() {
            self.kill_voice(voice);
        }
        for clip in std::mem::take(&mut self.clips) {
            self.kill(clip.decoder);
        }
        self.waiting.clear();
        for film in std::mem::take(&mut self.films) {
            for child in film.into_children() {
                self.kill(child);
            }
        }
        if let Some(child) = self.cover.take().and_then(Cover::into_child) {
            self.kill(child);
        }
        // `Drop` для процесу чекав би на його смерть.
        for act in std::mem::take(&mut self.todo) {
            if let Act::Bury(child) = act {
                self.kill(child);
            }
        }
    }

    /// Чи грає те, що людина ввімкнула сама й на що дивиться чи слухає. Анімації й стікери грають і
    /// без неї, а музика — фоном: вона профілю відкритим не тримає. Довше, ніж файл
    /// триває, не вірить і собі: звук, що застряг у чужій програмі, скінчитись не може, а профіль
    /// через нього лишався б відкритим.
    pub(crate) fn plays(&self) -> bool {
        let voice = self.voice.as_ref().filter(|voice| !voice.wish.song);
        voice.is_some_and(Voice::plays) || self.films.iter().any(Film::plays)
    }

    pub(crate) fn take_killed(&mut self) -> Vec<Child> {
        std::mem::take(&mut self.killed)
    }

    fn kill(&mut self, child: Child) {
        // Помилка тут — лише «такого pidfd немає», а він наш; `Drop` для `Child` спробує ще раз.
        let _ = child.signal_kill();
        self.killed.push(child);
    }

    fn kill_voice(&mut self, voice: Voice) {
        self.kill(voice.decoder);
        if let Stage::Loud { speaker, .. } = voice.stage {
            self.kill(speaker);
        }
    }

    pub(crate) fn next(&mut self) -> Option<Act> {
        loop {
            match self.todo.pop_front()? {
                Act::Bury(child) => self.kill(child),
                act => return Some(act),
            }
        }
    }

    /// На що чекати; `true` — доки можна писати.
    pub(crate) fn fds(&self) -> impl Iterator<Item = (BorrowedFd<'_>, bool)> {
        let voice = self.voice.iter().map(Voice::ready);
        let clips = self.clips.iter().map(|clip| clip.decoder.pidfd());
        let recording = self
            .recording
            .iter()
            .flat_map(|(_, recording)| recording.ready());
        let read = voice.chain(clips).chain(recording).map(|fd| (fd, false));
        read.chain(self.films.iter().flat_map(Film::fds))
            .chain(self.cover.iter().flat_map(Cover::fds))
    }

    /// Коли прокинутись, навіть якщо ніщо не станеться.
    pub(crate) fn deadline(&self) -> Option<Instant> {
        let heard = match self.voice.as_ref().map(|voice| &voice.stage) {
            Some(Stage::Loud { since, heard, .. }) if !heard => since.checked_add(HEARD),
            _ => None,
        };
        let starts = !self.waiting.is_empty() && self.clips.len() < CLIPS && self.free;
        let next = self.next_clip.filter(|_| starts);
        let clips = self.clips.iter().filter_map(|clip| clip.until);
        let cover = self.cover.as_ref().and_then(|cover| cover.until);
        clips.chain(heard).chain(next).chain(cover).min()
    }

    /// `topic` — тема, яку показано: у ній і стоятиме голосове.
    pub(crate) fn ask(&mut self, seat: Seat, ask: PlayAsk, topic: i32) {
        match ask {
            PlayAsk::ShowClip { chat, id, tapped } => {
                let need = need(tapped);
                self.todo.push_back(Act::Fetch { chat, id, need });
            }
            PlayAsk::Voice {
                chat,
                id,
                from,
                speed,
            } => {
                let wish = Wish {
                    chat,
                    id,
                    from,
                    speed,
                    song: false,
                };
                self.stop();
                self.stop_films(|film| film.asked.loud);
                if self.recording.is_some() || !self.pace.allows(Instant::now()) {
                    let busy = PlayTrouble::File(FileTrouble::Busy);
                    return self.silent(wish, from, Some(busy));
                }
                self.wish = Some(wish);
                let need = Need::Tapped;
                self.todo.push_back(Act::Fetch { chat, id, need });
            }
            PlayAsk::Stop => self.stop(),
            PlayAsk::Record => self.record(seat, false),
            PlayAsk::SendRecord { chat, reply, once } => {
                let envelope = Envelope {
                    chat,
                    topic,
                    reply,
                    edit: 0,
                    text: String::new(),
                    once: once.then_some(OnceFor::View),
                    quiet: false,
                    later: 0,
                    marks: Vec::new(),
                };
                // Немає — мікрофон зник раніше, ніж людина натиснула: про це вже сказано.
                if let Some((_, recording)) = &mut self.recording {
                    recording.send(envelope);
                }
            }
            PlayAsk::DropRecord => {
                if !self.away && self.drop_recording() {
                    self.not_recording(None);
                }
            }
            PlayAsk::ShowFilm {
                take,
                chat,
                id,
                from,
                loud,
                side,
                tapped,
                speed,
                volume,
            } => {
                let asked = Asked {
                    take,
                    chat,
                    id,
                    from,
                    loud,
                    side,
                    tempo: tempo(speed),
                    volume,
                };
                // Зі звуком саме не починається нічого.
                self.show_film(asked, need(loud || tapped));
            }
            PlayAsk::StopFilm { take } => self.stop_films(|film| film.asked.take == take),
        }
    }

    fn show_film(&mut self, asked: Asked, need: Need) {
        self.stop_films(|film| film.asked.take == asked.take);
        if asked.loud {
            // Звучить завжди щось одне.
            self.stop();
            self.stop_films(|film| film.asked.loud);
        }
        let deaf = asked.loud && self.recording.is_some();
        if deaf || self.films.len() >= FILMS || !self.film_pace.allows(Instant::now()) {
            let busy = PlayTrouble::File(FileTrouble::Busy);
            return self.film_over(asked.take, Some(busy));
        }
        self.last_film = self.last_film.wrapping_add(1);
        self.films.push(Film::new(asked, self.last_film));
        let Asked { chat, id, .. } = asked;
        self.todo.push_back(Act::Film { chat, id, need });
    }

    fn film_over(&mut self, take: u32, trouble: Option<PlayTrouble>) {
        let news = PlayNews::FilmOver { take, trouble };
        self.todo.push_back(Act::Tell(news));
    }

    /// Спиняє відео: їхні процеси — у `killed`, а те, що ще в дорозі, — забути.
    fn stop_films(&mut self, which: impl Fn(&Film) -> bool) {
        while let Some(place) = self.films.iter().position(&which) {
            let film = self.films.swap_remove(place);
            self.end_film(film, Some(CANCELLED));
        }
    }

    fn end_film(&mut self, film: Film, trouble: Option<PlayTrouble>) {
        let Asked { take, chat, id, .. } = film.asked;
        let same = |other: &Film| (other.asked.chat, other.asked.id) == (chat, id);
        if !film.is_waiting() {
            self.todo.push_back(Act::Unread { film: film.number });
        } else if !self
            .films
            .iter()
            .any(|other| other.is_waiting() && same(other))
        {
            self.todo.push_back(Act::Unfilm { chat, id });
        }
        for child in film.into_children() {
            self.kill(child);
        }
        self.film_over(take, trouble);
    }

    /// Одноразове `once` закрито: те, що грає, і те, що лише чекало на файл.
    pub(crate) fn close_once(&mut self, once: Option<(i64, i64)>) {
        let waited = |wish: &Wish| Some((wish.chat, wish.id)) == once;
        let plays = self.voice.as_ref().is_some_and(|voice| voice.once);
        if plays || self.wish.as_ref().is_some_and(waited) {
            self.stop();
        }
        self.stop_films(|film| {
            film.is_once() || film.is_waiting() && Some((film.asked.chat, film.asked.id)) == once
        });
    }

    /// Відео є звідки читати. Його можуть показувати й двічі: у чаті й на все вікно.
    pub(crate) fn film(&mut self, print: &Print) {
        let mine = |film: &Film| {
            film.is_waiting() && (film.asked.chat, film.asked.id) == (print.chat, print.id)
        };
        while let Some(place) = self.films.iter().position(mine) {
            let mut film = self.films.swap_remove(place);
            match film.open(print.clone()) {
                Ok(()) => self.films.push(film),
                Err(why) => self.end_film(film, Some(why)),
            }
        }
        self.turn_films();
    }

    /// Відео не буде.
    pub(crate) fn no_film(&mut self, chat: i64, id: i64, why: FileTrouble) {
        let mine =
            |film: &Film| film.is_waiting() && (film.asked.chat, film.asked.id) == (chat, id);
        while let Some(place) = self.films.iter().position(mine) {
            let film = self.films.swap_remove(place);
            self.film_over(film.asked.take, Some(PlayTrouble::File(why)));
        }
    }

    /// Шматок відео прочитано.
    pub(crate) fn part(
        &mut self,
        number: u32,
        from: u64,
        part: Result<Vec<u8>, FileTrouble>,
        fresh: Option<Box<Remote>>,
    ) {
        if let Some(cover) = self.cover.as_mut().filter(|cover| cover.number == number) {
            // Невдачу скаже сам автомат файлів: без файла й обкладинка ні до чого.
            if let Ok(bytes) = part {
                cover.part(from, bytes);
            }
            return self.turn_cover();
        }
        let Some(place) = self.films.iter().position(|film| film.number == number) else {
            return;
        };
        let mut film = self.films.swap_remove(place);
        match film.part(from, part, fresh) {
            Ok(()) => self.films.push(film),
            Err(why) => self.end_film(film, Some(why)),
        }
        self.turn_films();
    }

    fn turn_films(&mut self) {
        for mut film in std::mem::take(&mut self.films) {
            match film.turn(self.free, &mut self.todo) {
                Ok(Turn::Goes) => self.films.push(film),
                Ok(Turn::Over) => self.end_film(film, None),
                Err(why) => self.end_film(film, Some(why)),
            }
        }
    }

    /// Робить обкладинку вибраного відео чи його відрізка `part` для роботи `job`. Відповідь —
    /// [`Act::Covered`].
    pub(crate) fn cover(&mut self, job: u32, place: u8, size: u64, part: Option<Range<u32>>) {
        self.uncover();
        self.last_film = self.last_film.wrapping_add(1);
        match Cover::new(self.last_film, job, place, size, part) {
            Some(cover) => self.cover = Some(cover),
            None => self.todo.push_back(Act::Covered { job, shot: None }),
        }
        self.turn_cover();
    }

    /// Вибраного відео вже не надсилають.
    pub(crate) fn uncover(&mut self) {
        if let Some(cover) = self.cover.take() {
            self.end_cover(cover);
        }
    }

    fn end_cover(&mut self, cover: Cover) {
        self.todo.push_back(Act::Unread { film: cover.number });
        if let Some(child) = cover.into_child() {
            self.kill(child);
        }
    }

    fn turn_cover(&mut self) {
        let Some(mut cover) = self.cover.take() else {
            return;
        };
        let late = cover.until.is_none_or(|until| until <= Instant::now());
        let shot = match cover.turn(&mut self.todo) {
            Ok(None) if !late => {
                self.cover = Some(cover);
                return;
            }
            done => done.ok().flatten().map(Box::new),
        };
        let job = cover.job;
        self.end_cover(cover);
        self.todo.push_back(Act::Covered { job, shot });
    }

    fn silent(&mut self, wish: Wish, at: u32, trouble: Option<PlayTrouble>) {
        if wish.song {
            return self.song_stopped(at, trouble);
        }
        let Wish { chat, id, .. } = wish;
        self.todo.push_back(Act::Tell(PlayNews::Silent {
            chat,
            id,
            at,
            trouble,
        }));
    }

    fn stop(&mut self) {
        if let Some(wish) = self.wish.take() {
            let Wish { chat, id, from, .. } = wish;
            self.todo.push_back(Act::Leave { chat, id });
            self.silent(wish, from, None);
        }
        if let Some(voice) = self.voice.take() {
            let (wish, at) = (voice.wish, voice.at());
            self.kill_voice(voice);
            self.silent(wish, at, None);
        }
        self.stay();
    }

    /// Файл тут.
    pub(crate) fn take(&mut self, reel: Reel) {
        if reel.kind == MediaKind::Clip {
            if self.waiting.len() < CLIPS_WAIT {
                self.waiting.push_back(reel);
                self.start_clips();
            } else {
                self.no_clip(reel.chat, reel.id, PlayTrouble::File(FileTrouble::Busy));
            }
            return;
        }
        let mine = |wish: &mut Wish| (wish.chat, wish.id) == (reel.chat, reel.id);
        let Some(wish) = self.wish.take_if(mine) else {
            return;
        };
        match Voice::start(wish, reel) {
            Ok(voice) => self.voice = Some(voice),
            Err(why) => self.silent(wish, wish.from, Some(why)),
        }
    }

    /// Файла не буде.
    pub(crate) fn no_file(&mut self, chat: i64, id: i64, why: FileTrouble) {
        let why = PlayTrouble::File(why);
        let mine = |wish: &mut Wish| (wish.chat, wish.id) == (chat, id);
        match self.wish.take_if(mine) {
            Some(wish) => self.silent(wish, wish.from, Some(why)),
            None => self.no_clip(chat, id, why),
        }
    }

    fn no_clip(&mut self, chat: i64, id: i64, why: PlayTrouble) {
        let news = PlayNews::NoClip { chat, id, why };
        self.todo.push_back(Act::Tell(news));
    }

    fn start_clips(&mut self) {
        let now = Instant::now();
        while self.free
            && self.clips.len() < CLIPS
            && self.next_clip.is_none_or(|next| next <= now)
            && let Some(reel) = self.waiting.pop_front()
        {
            let (chat, id) = (reel.chat, reel.id);
            self.next_clip = now.checked_add(CLIP_GAP);
            match clip(reel) {
                Ok((decoder, frames, (width, height))) => {
                    self.clips.push(Clip {
                        decoder,
                        until: Instant::now().checked_add(CLIP_LIFE),
                    });
                    let news = PlayNews::Clip {
                        chat,
                        id,
                        width,
                        height,
                    };
                    self.todo.push_back(Act::Show(news, frames));
                }
                Err(why) => self.no_clip(chat, id, why),
            }
        }
    }

    /// Дивиться, що сталося з процесами. `free` — UI прочитав усе надіслане.
    pub(crate) fn turn(&mut self, free: bool) {
        self.free = free;
        self.turn_voice();
        let now = Instant::now();
        for mut clip in std::mem::take(&mut self.clips) {
            // Чим скінчилось, видно й UI: кадрів у каналі не стільки, скільки мало б бути.
            if !matches!(clip.decoder.try_wait(), Ok(None)) {
                continue;
            }
            if clip.until.is_some_and(|until| until <= now) {
                self.kill(clip.decoder);
            } else {
                self.clips.push(clip);
            }
        }
        self.start_clips();
        self.turn_films();
        self.turn_cover();
        self.turn_recording();
    }

    fn turn_voice(&mut self) {
        let Some(mut voice) = self.voice.take() else {
            return;
        };
        let wish = voice.wish;
        let (chat, id) = (wish.chat, wish.id);
        if let Stage::Quiet(sound) = voice.stage {
            voice.stage = match has_bytes(&sound) {
                None => Stage::Quiet(sound),
                Some(false) => Stage::Empty,
                Some(true) => match if wish.song { stereo } else { speaker }(sound) {
                    Ok(speaker) => {
                        if wish.song {
                            self.song_plays(wish.from);
                        } else {
                            self.todo.push_back(Act::Tell(PlayNews::Playing {
                                chat,
                                id,
                                at: wish.from,
                                speed: wish.speed,
                            }));
                        }
                        Stage::Loud {
                            speaker,
                            since: Instant::now(),
                            // Про пісню не кажуть, що її чули.
                            heard: wish.song,
                        }
                    }
                    Err(_) => {
                        self.kill(voice.decoder);
                        return self.silent(wish, wish.from, Some(PlayTrouble::NoDevice));
                    }
                },
            };
        }
        // `None` — ще живий, `Some(false)` — скінчив погано.
        let ended = |child: &mut Child| match child.try_wait() {
            Ok(status) => status.map(|status| status.success()),
            Err(_) => Some(false),
        };
        let unreadable = Some(PlayTrouble::File(FileTrouble::Unreadable));
        let (at, trouble) = match &mut voice.stage {
            Stage::Quiet(_) => {
                self.voice = Some(voice);
                return;
            }
            Stage::Empty => match ended(&mut voice.decoder) {
                None => {
                    self.voice = Some(voice);
                    return;
                }
                // Просили місце за самим кінцем: слухати там нічого.
                Some(true) if wish.from > 0 => (0, None),
                Some(_) => (wish.from, unreadable),
            },
            Stage::Loud {
                speaker,
                since,
                heard,
            } => {
                let over = ended(speaker);
                // Звук урвався на зіпсованому місці.
                let spoiled = over == Some(true) && ended(&mut voice.decoder) == Some(false);
                let played = over.unwrap_or_else(|| since.elapsed() >= HEARD);
                if played && !spoiled && !*heard {
                    *heard = true;
                    self.todo.push_back(Act::Heard { chat, id });
                }
                match over {
                    None => {
                        self.voice = Some(voice);
                        return;
                    }
                    Some(_) if spoiled => (wish.from, unreadable),
                    Some(true) => (0, None),
                    Some(false) => (voice.at(), Some(PlayTrouble::NoDevice)),
                }
            }
        };
        self.kill(voice.decoder);
        if wish.song && trouble.is_none() {
            return self.song_over();
        }
        self.silent(wish, at, trouble);
    }

    fn not_recording(&mut self, why: Option<PlayTrouble>) {
        self.todo.push_back(Act::Tell(PlayNews::NotRecording(why)));
    }

    /// `false` — нічого й не писалось.
    fn drop_recording(&mut self) -> bool {
        let recording = self.recording.take();
        let was = recording.is_some();
        self.away = false;
        for child in recording.into_iter().flat_map(|(_, r)| r.into_children()) {
            self.kill(child);
        }
        was
    }

    /// Писати кружечок. `busy` — камера й мікрофон зайняті дзвінком.
    pub(crate) fn round(&mut self, seat: Seat, busy: bool) {
        if busy {
            return self.not_recording(Some(PlayTrouble::NoCamera));
        }
        self.record(seat, true);
    }

    /// Камера потрібна дзвінкові: кружечок, якого ще не надіслано, забуто.
    pub(crate) fn drop_round(&mut self) {
        let round = |(_, r): &(Seat, Recording)| r.is_round() && !r.is_sent();
        if self.recording.as_ref().is_some_and(round) {
            let shown = !self.away;
            self.drop_recording();
            if shown {
                self.not_recording(Some(PlayTrouble::NoCamera));
            }
        }
    }

    fn record(&mut self, seat: Seat, round: bool) {
        let busy = self.recording.is_some() || self.ready.is_some() || self.posting.is_some();
        if busy || !self.pace.allows(Instant::now()) {
            // Те, що пишеться, пишеться й далі: сказати «ні» — означало б, що воно зникло. А про
            // надіслане, яке ще дописується, екран уже не питає: просить новий, і йому — «ні».
            let sent = self.recording.as_ref().is_none_or(|(_, r)| r.is_sent());
            if sent {
                self.not_recording(Some(PlayTrouble::File(FileTrouble::Busy)));
            }
            return;
        }
        // Динамік у мікрофоні нікому не потрібен.
        self.stop();
        self.stop_films(|film| film.asked.loud);
        let begun = if round {
            round::start().map(|(recording, mirror)| (recording, Some(mirror)))
        } else {
            Recording::start().map(|recording| (recording, None))
        };
        match begun {
            Ok((recording, mirror)) => {
                self.recording = Some((seat, recording));
                self.todo.extend(mirror.map(Act::Lens));
            }
            Err((why, started)) => {
                for child in started {
                    self.kill(child);
                }
                self.not_recording(Some(why));
            }
        }
    }

    fn turn_recording(&mut self) {
        let Some((seat, recording)) = &mut self.recording else {
            return;
        };
        let (seat, away) = (*seat, self.away);
        let (heard, end) = recording.turn();
        self.killed.extend(recording.take_dead());
        let news = match end {
            None => heard.map(|(at, level)| PlayNews::Recording { at, level }),
            Some(End::Stopped { at }) => Some(PlayNews::Recorded { at }),
            Some(End::Ready(envelope, voice)) => {
                self.drop_recording();
                self.ready = Some((seat, envelope, voice));
                None
            }
            Some(End::Failed(why)) => {
                self.drop_recording();
                Some(PlayNews::NotRecording(Some(why)))
            }
        };
        self.todo.extend(news.filter(|_| !away).map(Act::Tell));
    }

    /// Записане акаунтом `seat`, яке час надсилати. Не вийшло зараз — [`Self::keep`].
    pub(crate) fn ready(&mut self, seat: Seat) -> Option<(Envelope, Recorded)> {
        let (_, envelope, voice) = self.ready.take_if(|(own, ..)| *own == seat)?;
        self.posting = Some(seat);
        Some((envelope, voice))
    }

    pub(crate) fn keep(&mut self, seat: Seat, envelope: Envelope, voice: Recorded) {
        (self.ready, self.posting) = (Some((seat, envelope, voice)), None);
    }

    /// Записане акаунтом `seat` у черзі або, з причиною, — ні. `shown` — чи він на екрані.
    pub(crate) fn sent(&mut self, seat: Seat, shown: bool, trouble: Option<FileTrouble>) {
        if self.posting.take_if(|own| *own == seat).is_some() && shown {
            self.not_recording(trouble.map(PlayTrouble::File));
        }
    }
}

const fn sort(sort: kg_movie::Sort) -> SongSort {
    match sort {
        kg_movie::Sort::Mp3 => SongSort::Mp3,
        kg_movie::Sort::Aac => SongSort::Aac,
        kg_movie::Sort::Mp4 => SongSort::Mp4,
        kg_movie::Sort::Flac => SongSort::Flac,
        kg_movie::Sort::Ogg => SongSort::Ogg,
        kg_movie::Sort::Wav => SongSort::Wav,
    }
}

/// Декодер, канал його кадрів і їхні сторони.
type Frames = (Child, OwnedFd, (u16, u16));

fn clip(reel: Reel) -> Result<Frames, PlayTrouble> {
    let side = |side: u32| {
        let side = u16::try_from(side).ok();
        side.filter(|side| (1..=CLIP_SIDE_MAX).contains(side))
            .ok_or(PlayTrouble::File(FileTrouble::Unreadable))
    };
    let (width, height) = (side(reel.sides.0)?, side(reel.sides.1)?);
    let failed = PlayTrouble::File(FileTrouble::Failed);
    let input = feed(reel.bytes).map_err(|_| failed)?;
    let (frames, to) = channel().map_err(|_| failed)?;
    let what = Decode::Clip {
        width,
        height,
        rate: CLIP_RATE,
        frames: CLIP_FRAMES_MAX,
    };
    let decoder = decode(what, input, to).map_err(no_decoder)?;
    Ok((decoder, frames, (width, height)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kg_ipc::ReplyTo;

    use crate::seat::Seats;

    fn recorded(player: &mut Player, seat: Seat) {
        let envelope = Envelope {
            chat: 1,
            topic: 0,
            reply: ReplyTo::default(),
            edit: 0,
            text: String::new(),
            once: None,
            quiet: false,
            later: 0,
            marks: Vec::new(),
        };
        let voice = Recorded {
            bytes: vec![1],
            ms: 1000,
            wave: Vec::new(),
            round: None,
        };
        player.keep(seat, envelope, voice);
    }

    /// Довжину каже відправник: ні застряглий звук, ні вигадана довжина профілю вічно не тримають.
    #[test]
    fn what_is_stuck_stops_counting() {
        let minute = Duration::from_secs(60);
        assert!(goes(minute, minute));
        assert!(!goes(minute + LATE, minute));
        assert!(goes(LONGEST - minute, Duration::MAX));
        assert!(!goes(LONGEST, Duration::MAX));
    }

    /// Надіслане голосове — того, хто його записав, навіть коли на екрані вже інший акаунт.
    #[test]
    fn a_voice_stays_with_its_account() {
        let seats = Seats::default();
        let (own, other) = (seats.next(), seats.next());
        let mut player = Player::new();
        recorded(&mut player, own);
        player.leave();
        assert!(player.ready(other).is_none());
        assert!(player.ready(own).is_some());
        // Доки воно в дорозі, нового не пишемо — і кажемо про це, а не мовчимо.
        player.ask(other, PlayAsk::Record, 0);
        let busy = Some(PlayTrouble::File(FileTrouble::Busy));
        assert!(matches!(
            player.next(),
            Some(Act::Tell(PlayNews::NotRecording(why))) if why == busy
        ));
        // Чуже «надіслано» — не про нього, а своє не для чужого екрана.
        player.sent(other, true, None);
        assert_eq!(player.posting, Some(own));
        player.sent(own, false, None);
        assert!(player.posting.is_none() && player.next().is_none());

        recorded(&mut player, own);
        player.forget(other);
        assert!(player.ready.is_some());
        player.forget(own);
        assert!(player.ready(own).is_none());
        recorded(&mut player, own);
        player.hush();
        assert!(player.ready(own).is_none());
    }
}
