//! Рухомі стікери: векторні (TGS) малюємо тут, а кадри відеостікерів приходять каналом від декодера,
//! повз ядро. Показує їх `Texture` ([`textures`](crate::textures)): десятки мегабайтів за секунду
//! через купу Dart не пройшли б.
//!
//! Грає один потік: кадр вибирає годинник, тож за браком часу кадри пропускаються, а не
//! відстають. Уже намальоване лежить стиснутим — на другому колі стікер майже нічого не коштує. А
//! те, що від'їхало з екрана, ще трохи лишається ([`KEPT_MAX`]): коли гортають туди й назад, файла
//! вдруге не читаємо.

use std::collections::VecDeque;
use std::fs::File;
use std::io::Read;
use std::os::fd::OwnedFd;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use kg_ipc::{
    CLIP_FRAMES_MAX, CLIP_RATE, FileAsk, FileTrouble, LIBRARY, Need, PictureOf, PlayAsk,
    PlayTrouble, ToCore,
};
use kg_media::{Picture, Vector, pack, unpack};

use crate::client::send;

/// Скільки стікерів рухається водночас. Стільки ж каналів має runner (`bridge_texture.cc`).
pub(crate) const PLACES: usize = 8;
/// Стиснутих кадрів одного стікера. Шум, який не стискається, обірветься раніше.
const PACKED_MAX: usize = 12 << 20;
/// Стільки разом займають стікери, яких на екрані вже немає.
const KEPT_MAX: usize = 16 << 20;
/// У скільки разів розібраний векторний стікер більший за файл: точно не дізнатись, тож із запасом.
const VECTOR_GROWS: usize = 32;
/// Частіше не малюємо: на такому розмірі різниці не видно, а роботи вдвічі менше.
const FASTEST: Duration = Duration::from_millis(25);
/// Найменша й найбільша сторона.
const SIDES: std::ops::RangeInclusive<u16> = 16..=512;

/// Чат і повідомлення.
pub(crate) type Key = (i64, i64);

/// Стікер, якого хоче Dart, і його місце.
struct Wanted {
    key: Key,
    place: usize,
    side: u16,
}

/// Під цим замком і кладуть кадр: інакше кадр зупиненого ліг би на місце вже іншого.
static STAGE: Mutex<Vec<Wanted>> = Mutex::new(Vec::new());
static JOBS: OnceLock<mpsc::Sender<Job>> = OnceLock::new();
static SCREENS: [Screen; PLACES] = [const { Screen::new() }; PLACES];

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Кадр, який зараз видно.
pub(crate) struct Screen {
    last: Mutex<((u32, u32), Vec<u8>)>,
    fresh: AtomicU32,
}

impl Screen {
    pub(crate) const fn new() -> Self {
        Self {
            last: Mutex::new(((0, 0), Vec::new())),
            fresh: AtomicU32::new(0),
        }
    }

    pub(crate) fn fresh(&self) -> u32 {
        self.fresh.load(Ordering::Relaxed)
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        lock(&self.last).0
    }

    pub(crate) fn with<T>(&self, look: impl FnOnce(&[u8]) -> T) -> T {
        look(&lock(&self.last).1)
    }

    pub(crate) fn put(&self, size: (u32, u32), rgba: Vec<u8>) {
        *lock(&self.last) = (size, rgba);
        self.fresh.fetch_add(1, Ordering::Relaxed);
    }
}

pub(crate) fn screen(place: usize) -> Option<&'static Screen> {
    SCREENS.get(place)
}

/// Що сталося зі стікером: розмір кадру, коли пішов перший, або чому не піде.
pub(crate) type News = (Key, Result<(u32, u32), PlayTrouble>);

enum Job {
    /// Показати: з того, що лишилось, а ні — спитати ядро.
    Play {
        key: Key,
        side: u16,
        ask: Ask,
    },
    Vector {
        key: Key,
        bytes: Vec<u8>,
    },
    Clip {
        key: Key,
        movie: Movie,
    },
    /// `keep` — до стікера ще можуть погортати.
    Stop {
        key: Key,
        keep: bool,
    },
    /// Чат закрито чи почато спочатку: гортати назад нема до чого.
    Rest,
    /// Повідомлень уже немає; порожнє — забути все.
    Forget(Option<(i64, Vec<i64>)>),
}

/// Чим просити стікер у ядра.
#[derive(Clone, Copy)]
struct Ask {
    clip: bool,
    tapped: bool,
}

impl Ask {
    fn send(self, (chat, id): Key) {
        let Self { clip, tapped } = self;
        send(&if clip {
            ToCore::Play(PlayAsk::ShowClip { chat, id, tapped })
        } else {
            ToCore::File(FileAsk::Show {
                chat,
                id,
                full: comes_as(chat) == PictureOf::Full,
                need: if tapped { Need::Tapped } else { Need::Seen },
            })
        });
    }
}

/// Якою картинкою приходить сам векторний стікер: у панелі дрібна — це його мініатюра.
pub(crate) const fn comes_as(chat: i64) -> PictureOf {
    if chat == LIBRARY {
        PictureOf::Full
    } else {
        PictureOf::Message
    }
}

/// Хоче бачити стікер у русі. Повертає місце; `None` — усі зайняті.
pub(crate) fn play(key: Key, clip: bool, side: u16, tapped: bool) -> Option<usize> {
    let mut stage = lock(&STAGE);
    if let Some(wanted) = stage.iter().find(|wanted| wanted.key == key) {
        return Some(wanted.place);
    }
    let free = |place: &usize| stage.iter().all(|wanted| wanted.place != *place);
    let place = (0..PLACES).find(free)?;
    let side = side.clamp(*SIDES.start(), *SIDES.end());
    stage.push(Wanted { key, place, side });
    drop(stage);
    let ask = Ask { clip, tapped };
    job(Job::Play { key, side, ask });
    Some(place)
}

/// Повідомлень `ids` уже немає: їхніх стікерів у пам'яті — теж.
pub(crate) fn gone(chat: i64, ids: &[i64]) {
    job(Job::Forget(Some((chat, ids.to_vec()))));
}

/// Інший акаунт: номери чатів і повідомлень у нього бувають ті самі.
pub(crate) fn forget() {
    job(Job::Forget(None));
}

/// Показаного ще недавно вже не берегти: чат закрито, відмовлено в ньому або почато спочатку, і про
/// стерте в ньому ядро могло не сказати номерами.
pub(crate) fn rest() {
    job(Job::Rest);
}

/// Стікера більше не видно. `keep` — лише від'їхав з екрана; від секретного чату не лишаємо й
/// такого (інваріант 16, `AUDIT.md` S261).
pub(crate) fn stop(chat: i64, id: i64, keep: bool) {
    let key = (chat, id);
    if let Some(place) = leave(key) {
        if let Some(screen) = screen(place) {
            screen.put((0, 0), Vec::new());
        }
        job(Job::Stop { key, keep });
    }
}

/// Звільняє місце; `None` — стікера вже ніхто не чекав.
pub(crate) fn leave(key: Key) -> Option<usize> {
    let mut stage = lock(&STAGE);
    let at = stage.iter().position(|wanted| wanted.key == key)?;
    Some(stage.swap_remove(at).place)
}

/// Сторона, у якій стікер показують; `None` — уже не показують.
pub(crate) fn side(key: Key) -> Option<u16> {
    let stage = lock(&STAGE);
    let wanted = stage.iter().find(|wanted| wanted.key == key);
    wanted.map(|wanted| wanted.side)
}

fn job(job: Job) {
    if let Some(jobs) = JOBS.get() {
        let _ = jobs.send(job);
    }
}

/// Файл векторного стікера вже тут.
pub(crate) fn vector(key: Key, bytes: Vec<u8>) {
    job(Job::Vector { key, bytes });
}

/// Кадри відеостікера: читає їх окремий потік, доки канал не скінчиться. `size` — слово ядра, а сам
/// канал пише декодер, якому не віримо: звідти беремо лише цілі кадри й не більше за межу.
pub(crate) fn clip(key: Key, (width, height): (u16, u16), frames: OwnedFd) {
    // Кинутий канал зупиняє й декодер: писати йому більше нікуди.
    let Some(side) = side(key) else {
        return;
    };
    let read = move || {
        let mut from = File::from(frames);
        let len = usize::from(width) * usize::from(height) * 4;
        let mut movie = Movie {
            side,
            size: (0, 0),
            pace: Duration::from_secs(1) / CLIP_RATE,
            frames: Vec::new(),
            source: None,
        };
        let mut packed = 0;
        for _ in 0..CLIP_FRAMES_MAX {
            let mut rgba = vec![0; len];
            if self::side(key).is_none() {
                return;
            }
            if from.read_exact(&mut rgba).is_err() {
                break;
            }
            let Some(frame) = Picture::from_frame(width, height, rgba) else {
                break;
            };
            let frame = frame.fit(side.into());
            let one = pack(frame.rgba());
            packed += one.len();
            if packed > PACKED_MAX {
                break;
            }
            movie.size = (frame.width(), frame.height());
            movie.frames.push(Some(one));
        }
        job(Job::Clip { key, movie });
    };
    let thread = std::thread::Builder::new().name("kg-clip".into());
    // Не запустився — стікер лишиться нерухомим.
    let _ = thread.spawn(read);
}

/// Кадри стікера; `None` — ще не намальований.
struct Movie {
    /// Для якої сторони намальовано.
    side: u16,
    size: (u32, u32),
    pace: Duration,
    frames: Vec<Option<Vec<u8>>>,
    source: Option<Source>,
}

struct Source {
    vector: Vector,
    /// Через скільки кадрів файла беремо один.
    step: u16,
    packed: usize,
    /// Скільки приблизно займає сам розібраний файл.
    weight: usize,
}

impl Movie {
    fn of(vector: Vector, side: u16, weight: usize) -> Self {
        let mut step = 1_u16;
        while vector.pace() * u32::from(step) < FASTEST {
            step += 1;
        }
        let count = vector.frames().div_ceil(step);
        Self {
            side,
            size: (side.into(), side.into()),
            pace: vector.pace() * u32::from(step),
            frames: vec![None; count.into()],
            source: Some(Source {
                vector,
                step,
                packed: 0,
                weight,
            }),
        }
    }

    fn weight(&self) -> usize {
        let frames = self.frames.iter().flatten().map(Vec::len).sum::<usize>();
        frames + self.source.as_ref().map_or(0, |source| source.weight)
    }

    /// Пікселі кадру: зі стиснутого або щойно намальовані.
    fn pixels(&mut self, number: usize) -> Option<Vec<u8>> {
        let frame = self.frames.get_mut(number)?;
        if let Some(packed) = frame {
            let (width, height) = self.size;
            let len = usize::try_from(width * height * 4).ok()?;
            let mut out = vec![0; len];
            return unpack(packed, &mut out).then_some(out);
        }
        let source = self.source.as_mut()?;
        let at = u16::try_from(number).ok()?.checked_mul(source.step)?;
        // Паніка растеризатора — це стікер, якого не видно, а не зниклий застосунок.
        let drawn = catch_unwind(AssertUnwindSafe(|| source.vector.draw(at, self.side)));
        let pixels = drawn.ok()?.ok()?.into_rgba();
        if source.packed < PACKED_MAX {
            let packed = pack(&pixels);
            source.packed += packed.len();
            *frame = Some(packed);
        }
        Some(pixels)
    }
}

struct Actor {
    key: Key,
    movie: Movie,
    begin: Instant,
    shown: Option<usize>,
}

struct Theatre<T> {
    actors: Vec<Actor>,
    /// Ті, що від'їхали з екрана, від найдавнішого.
    kept: VecDeque<(Key, Movie)>,
    tell: T,
}

/// Запускає потік. `tell` каже про кожен стікер раз: грає чи не гратиме.
pub(crate) fn start(tell: impl Fn(News) + Send + 'static) {
    let (jobs, inbox) = mpsc::channel();
    let mut theatre = Theatre {
        actors: Vec::new(),
        kept: VecDeque::new(),
        tell,
    };
    let thread = std::thread::Builder::new().name("kg-stickers".into());
    if thread.spawn(move || theatre.run(&inbox)).is_ok() {
        let _ = JOBS.set(jobs);
    }
}

impl<T: Fn(News)> Theatre<T> {
    fn run(&mut self, jobs: &mpsc::Receiver<Job>) {
        loop {
            let job = match self.turn(Instant::now()) {
                None => jobs.recv().map_err(|_| RecvTimeoutError::Disconnected),
                Some(at) => jobs.recv_timeout(at.saturating_duration_since(Instant::now())),
            };
            match job {
                Ok(job) => self.perform(job),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn perform(&mut self, job: Job) {
        let (key, movie) = match job {
            Job::Stop { key, keep } => return self.stop(key, keep),
            Job::Rest => return self.kept.clear(),
            Job::Forget(whose) => {
                // І ті, що ще на сцені: інакше вони лягли б у запас, щойно їх зупинять.
                let stays = |(chat, id): Key| {
                    let mine = |(of, ids): &(i64, Vec<i64>)| *of == chat && ids.contains(&id);
                    whose.as_ref().is_some_and(|whose| !mine(whose))
                };
                self.kept.retain(|(key, _)| stays(*key));
                return self.actors.retain(|actor| stays(actor.key));
            }
            Job::Play { key, side, ask } => {
                let kept = self.kept.iter().position(|(old, _)| *old == key);
                let kept = kept.and_then(|place| self.kept.remove(place));
                match kept.filter(|(_, movie)| movie.side == side) {
                    Some((_, movie)) if self::side(key).is_some() => (key, Some(movie)),
                    _ => return ask.send(key),
                }
            }
            Job::Clip { key, movie } => (key, (!movie.frames.is_empty()).then_some(movie)),
            Job::Vector { key, bytes } => {
                let Some(side) = side(key) else {
                    return;
                };
                let read = catch_unwind(AssertUnwindSafe(|| Vector::read(&bytes)));
                let vector = read.ok().and_then(Result::ok);
                let weight = bytes.len().saturating_mul(VECTOR_GROWS);
                (key, vector.map(|vector| Movie::of(vector, side, weight)))
            }
        };
        self.actors.retain(|actor| actor.key != key);
        match movie {
            None => self.fail(key),
            Some(movie) => self.actors.push(Actor {
                key,
                movie,
                begin: Instant::now(),
                shown: None,
            }),
        }
    }

    /// Стікера не видно, але, може, до нього ще повернуться.
    fn stop(&mut self, key: Key, keep: bool) {
        if !keep {
            self.kept.retain(|(old, _)| *old != key);
            return self.actors.retain(|actor| actor.key != key);
        }
        let Some(place) = self.actors.iter().position(|actor| actor.key == key) else {
            return;
        };
        self.kept.push_back((key, self.actors.remove(place).movie));
        let mut weight: usize = self.kept.iter().map(|(_, movie)| movie.weight()).sum();
        while weight > KEPT_MAX
            && let Some((_, old)) = self.kept.pop_front()
        {
            weight -= old.weight();
        }
    }

    fn fail(&self, key: Key) {
        if leave(key).is_some() {
            (self.tell)((key, Err(PlayTrouble::File(FileTrouble::Unreadable))));
        }
    }

    /// Показує кадри, яким настав час, і каже, коли прийти знову.
    fn turn(&mut self, now: Instant) -> Option<Instant> {
        let mut failed = Vec::new();
        for actor in &mut self.actors {
            let count = actor.movie.frames.len();
            let number = actor.passed(now) % count;
            if actor.shown == Some(number) {
                continue;
            }
            let Some(pixels) = actor.movie.pixels(number) else {
                failed.push(actor.key);
                continue;
            };
            let stage = lock(&STAGE);
            let Some(wanted) = stage.iter().find(|wanted| wanted.key == actor.key) else {
                continue;
            };
            if let Some(screen) = screen(wanted.place) {
                screen.put(actor.movie.size, pixels);
            }
            drop(stage);
            if actor.shown.is_none() {
                // Час іде від першого показаного кадру.
                actor.begin = Instant::now();
                (self.tell)((actor.key, Ok(actor.movie.size)));
            }
            actor.shown = Some(number);
        }
        self.actors.retain(|actor| !failed.contains(&actor.key));
        for key in failed {
            self.fail(key);
        }
        // Один кадр на все — рухати нічого.
        let moving = self.actors.iter().filter(|a| a.movie.frames.len() > 1);
        moving.map(Actor::next).min()
    }
}

impl Actor {
    /// Скільки кадрів уже минуло.
    fn passed(&self, now: Instant) -> usize {
        let passed = now.saturating_duration_since(self.begin).as_nanos();
        let passed = passed / self.movie.pace.as_nanos().max(1);
        usize::try_from(passed).unwrap_or(0)
    }

    fn next(&self) -> Instant {
        let pace = self.movie.pace;
        let passed = u32::try_from(self.passed(Instant::now())).unwrap_or(0);
        self.begin + pace.saturating_mul(passed.saturating_add(1))
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::sync::Arc;

    use flate2::Compression;
    use flate2::write::GzEncoder;

    use super::*;

    /// Сцена — одна на процес, а тести йдуть разом.
    static ALONE: Mutex<()> = Mutex::new(());

    type Heard = Arc<Mutex<Vec<News>>>;

    fn theatre() -> (Theatre<impl Fn(News)>, Heard) {
        let heard = Heard::default();
        let tell = Arc::clone(&heard);
        let tell = move |news| lock(&tell).push(news);
        let actors = Vec::new();
        let kept = VecDeque::new();
        (Theatre { actors, kept, tell }, heard)
    }

    /// Ставить стікер на сцену, не питаючи ядра.
    fn wanted(key: Key, side: u16) -> usize {
        let place = play(key, false, side, false).unwrap();
        assert_eq!(play(key, false, side, false), Some(place));
        place
    }

    /// Стікер із кадрів, кожен — одного кольору.
    fn clip_of(shades: &[u8]) -> Movie {
        let frame = |shade: &u8| Some(pack(&[*shade; 16]));
        Movie {
            side: 100,
            size: (2, 2),
            pace: Duration::from_millis(40),
            frames: shades.iter().map(frame).collect(),
            source: None,
        }
    }

    fn seen(place: usize) -> Vec<u8> {
        screen(place).unwrap().with(<[u8]>::to_vec)
    }

    #[test]
    fn the_clock_chooses_the_frame() {
        let _alone = lock(&ALONE);
        let (mut theatre, heard) = theatre();
        let key = (1, 10);
        let place = wanted(key, 100);
        let movie = clip_of(&[10, 20, 30]);
        theatre.perform(Job::Clip { key, movie });
        theatre.turn(Instant::now());
        assert_eq!((seen(place), lock(&heard).len()), (vec![10; 16], 1));
        assert_eq!(lock(&heard)[0], (key, Ok((2, 2))));
        let begin = theatre.actors[0].begin;
        let fresh = screen(place).unwrap().fresh();
        let after = |ms| begin + Duration::from_millis(ms);
        // Той самий кадр двічі не кладеться.
        theatre.turn(after(39));
        assert_eq!(screen(place).unwrap().fresh(), fresh);
        for (ms, shade) in [(41, 20), (85, 30), (125, 10), (205, 30)] {
            assert!(theatre.turn(after(ms)).is_some());
            assert_eq!(seen(place), vec![shade; 16], "{ms} ms");
        }
        stop(key.0, key.1, true);
        assert_eq!(
            (seen(place), screen(place).unwrap().size()),
            (vec![], (0, 0))
        );
        // Кадр зупиненого вже нікуди не ляже, хоч потік іще й не знає.
        theatre.turn(after(245));
        assert_eq!(seen(place), vec![]);
        theatre.perform(Job::Stop { key, keep: true });
        assert!(theatre.turn(after(300)).is_none());
        assert_eq!(lock(&heard).len(), 1);
    }

    /// Погортали назад: стікер грає одразу, з того, що лишилось, і лише доки він той самий.
    #[test]
    fn a_sticker_that_left_the_screen_comes_back() {
        let _alone = lock(&ALONE);
        let (mut theatre, heard) = theatre();
        let ask = Ask {
            clip: false,
            tapped: false,
        };
        let show = |theatre: &mut Theatre<_>, key: Key, side| {
            wanted(key, side);
            theatre.perform(Job::Play { key, side, ask });
            theatre.turn(Instant::now());
            let shown = theatre.actors.iter().any(|actor| actor.key == key);
            stop(key.0, key.1, true);
            theatre.perform(Job::Stop { key, keep: true });
            shown
        };
        let begin = |theatre: &mut Theatre<_>, key: Key, movie| {
            wanted(key, 100);
            theatre.perform(Job::Clip { key, movie });
            stop(key.0, key.1, true);
            theatre.perform(Job::Stop { key, keep: true });
        };
        let key = (3, 10);
        assert!(!show(&mut theatre, key, 100));
        begin(&mut theatre, key, clip_of(&[10, 20]));
        assert!(show(&mut theatre, key, 100) && show(&mut theatre, key, 100));
        assert_eq!(lock(&heard).len(), 2);
        // Вікно на іншому моніторі: сторона інша, тож і кадри інші.
        assert!(!show(&mut theatre, key, 200));
        // Повідомлення видалено — від стікера нічого не лишається; так само в іншому акаунті.
        begin(&mut theatre, key, clip_of(&[10]));
        theatre.perform(Job::Forget(Some((3, vec![9]))));
        assert_eq!(theatre.kept.len(), 1);
        theatre.perform(Job::Forget(Some((3, vec![10]))));
        assert!(theatre.kept.is_empty());
        begin(&mut theatre, key, clip_of(&[10]));
        theatre.perform(Job::Forget(None));
        assert!(theatre.kept.is_empty());
        // Чат закрито; стерте само чи видалене, поки стікер був на екрані.
        begin(&mut theatre, key, clip_of(&[10]));
        theatre.perform(Job::Rest);
        assert!(theatre.kept.is_empty());
        wanted(key, 100);
        theatre.perform(Job::Clip {
            key,
            movie: clip_of(&[10]),
        });
        stop(key.0, key.1, false);
        theatre.perform(Job::Stop { key, keep: false });
        assert!(theatre.kept.is_empty() && theatre.actors.is_empty());
        // Найдавніше забувається першим.
        let heavy = || Movie {
            frames: vec![Some(vec![0; KEPT_MAX / 2])],
            ..clip_of(&[])
        };
        for id in 1..=3 {
            begin(&mut theatre, (3, id), heavy());
        }
        let left: Vec<_> = theatre.kept.iter().map(|((_, id), _)| *id).collect();
        assert_eq!(left, [2, 3]);
        assert!(lock(&STAGE).is_empty());
    }

    #[test]
    fn there_is_a_place_for_eight() {
        let _alone = lock(&ALONE);
        let mut places: Vec<usize> = (0..8).map(|id| wanted((2, id), 64)).collect();
        assert_eq!(play((2, 100), false, 64, false), None);
        stop(2, 3, true);
        assert_eq!(play((2, 100), false, 64, false), Some(places[3]));
        places.sort_unstable();
        places.dedup();
        assert_eq!(places.len(), PLACES);
        for id in (0..8).chain([100]) {
            stop(2, id, false);
        }
        assert!(lock(&STAGE).is_empty());
    }

    #[test]
    fn a_vector_is_drawn_once_and_kept() {
        let _alone = lock(&ALONE);
        let (mut theatre, heard) = theatre();
        let key = (3, 1);
        let place = wanted(key, 40);
        let json = include_bytes!("../../../fuzz/seeds/vectors/shapes.json");
        let bytes = gzip(json);
        theatre.perform(Job::Vector { key, bytes });
        theatre.turn(Instant::now());
        assert_eq!(lock(&heard)[..], [(key, Ok((40, 40)))]);
        let first = seen(place);
        assert_eq!(first.len(), 40 * 40 * 4);
        let movie = &mut theatre.actors[0].movie;
        // 60 кадрів за секунду — це вже 30.
        assert_eq!((movie.frames.len(), movie.pace.as_millis()), (30, 33));
        assert!(movie.frames[0].is_some() && movie.frames[1].is_none());
        assert_eq!(movie.pixels(0).unwrap(), first);
        let other = movie.pixels(15).unwrap();
        assert!(movie.frames[15].is_some() && other != first);
        assert_eq!(movie.pixels(15).unwrap(), other);
        stop(key.0, key.1, true);

        wanted(key, 40);
        theatre.perform(Job::Vector {
            key,
            bytes: b"\x1f\x8b\x08nothing".to_vec(),
        });
        let failed = PlayTrouble::File(FileTrouble::Unreadable);
        assert_eq!(lock(&heard)[1..], [(key, Err(failed))]);
        // Місце звільнено.
        assert_eq!(side(key), None);
    }

    fn gzip(bytes: &[u8]) -> Vec<u8> {
        let mut out = GzEncoder::new(Vec::new(), Compression::fast());
        out.write_all(bytes).unwrap();
        out.finish().unwrap()
    }

    #[test]
    fn frames_come_through_a_pipe() {
        let _alone = lock(&ALONE);
        let key = (4, 1);
        let (jobs, inbox) = mpsc::channel();
        // Перший і єдиний, хто слухає: інші тести потоку не запускають.
        JOBS.set(jobs).unwrap();
        let taken = || inbox.recv_timeout(Duration::from_secs(5)).unwrap();
        let asked = |job| assert!(matches!(job, Job::Play { side: 100, .. }));
        let pipe = |bytes: &[u8]| {
            let (from, mut to) = std::io::pipe().unwrap();
            to.write_all(bytes).unwrap();
            OwnedFd::from(from)
        };
        wanted(key, 100);
        asked(taken());
        // Два цілі кадри й шматок третього.
        let bytes = [vec![200; 16], vec![100; 16], vec![1; 7]].concat();
        clip(key, (2, 2), pipe(&bytes));
        let Job::Clip {
            key: whose,
            mut movie,
        } = taken()
        else {
            panic!("not a clip");
        };
        assert_eq!((whose, movie.frames.len(), movie.size), (key, 2, (2, 2)));
        // Помножено на прозорість: 200 × 200 / 255.
        let first = [157, 157, 157, 200].repeat(4);
        assert_eq!(movie.pixels(0).unwrap(), first);
        // Порожній канал — стікер, якого не прочитати.
        clip(key, (2, 2), pipe(&[]));
        let (mut theatre, heard) = theatre();
        theatre.perform(taken());
        assert!(matches!(lock(&heard)[..], [(_, Err(_))]));
        // Зупинений свого каналу не читає.
        clip(key, (2, 2), pipe(&bytes));
        assert!(inbox.recv_timeout(Duration::from_millis(100)).is_err());
    }
}
