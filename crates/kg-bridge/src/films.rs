//! Відео: кадри приходять каналом від декодера, повз ядро, а показує їх `Texture`
//! ([`textures`](crate::textures)). Звуку тут немає: він грає сам, а ми тримаємось його годинника.
//!
//! Кожне відео — два потоки. Перший лише читає й тримає кілька кадрів наперед: сокет не вміщає й
//! одного, а декодер буває й не рівним. Другий кладе кадр на екран тоді, коли настав його час.

use std::fs::File;
use std::io::Read;
use std::os::fd::OwnedFd;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use kg_ipc::{FILM_RATE, FILM_SIDE_MAX, FILMS, PlayAsk, Speed, ToCore};

use crate::client::send;
use crate::moving::Screen;

/// Кадрів наперед: десята секунди, а важить це не більше п'ятнадцяти мегабайтів.
const AHEAD: usize = 4;
/// Від запуску `pw-cat` до звуку в навушниках: стільки перший кадр чекає на нього.
const SOUND_LATE: Duration = Duration::from_millis(120);
/// Кадру немає так довго — байти не встигають. Звук тим часом біжить далі, тож починати треба разом
/// і з того самого місця.
const STALL: Duration = Duration::from_millis(500);

/// Відео, якого хоче Dart, і його місце.
struct Wanted {
    take: u32,
    chat: i64,
    id: i64,
    place: usize,
    /// Звідки просили і на якому місці зараз, мілісекунд.
    from: u32,
    at: u32,
    speed: Speed,
    /// Людина спинила: останній кадр лишається.
    paused: bool,
    /// Кадри йдуть по колу такої довжини.
    lap: Option<u32>,
    /// Ще є що показувати.
    shows: bool,
    /// Ядро вже скінчило.
    done: bool,
}

/// Що каже сам показ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Word {
    /// Байтів забракло на цьому місці: далі — [`play`] звідти.
    Stalled(u32),
    /// Останній кадр уже на екрані.
    Over,
}

/// Хто дійшов кінця: ядро чи екран.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    Core,
    Screen,
}

struct Stage {
    last: u32,
    wanted: Vec<Wanted>,
}

/// Під цим замком і кладуть кадр: інакше кадр зупиненого ліг би на місце вже іншого.
static STAGE: Mutex<Stage> = Mutex::new(Stage {
    last: 0,
    wanted: Vec::new(),
});
static SCREENS: [Screen; FILMS] = [const { Screen::new() }; FILMS];

fn stage() -> MutexGuard<'static, Stage> {
    STAGE.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn screen(place: usize) -> Option<&'static Screen> {
    SCREENS.get(place)
}

/// Що хоче бачити Dart.
#[derive(Clone, Copy)]
pub(crate) struct Asked {
    pub(crate) chat: i64,
    pub(crate) id: i64,
    pub(crate) from: u32,
    pub(crate) loud: bool,
    pub(crate) side: u16,
    pub(crate) tapped: bool,
    pub(crate) speed: Speed,
    pub(crate) volume: u8,
}

/// Починає відео. `instead` — замість того, що вже на екрані: місце його, і кадр лишається, доки не
/// прийде новий. Повертає номер показу й місце; `None` — усі зайняті.
pub(crate) fn play(asked: Asked, instead: Option<u32>) -> Option<(u32, usize)> {
    let Asked {
        chat,
        id,
        from,
        loud,
        side,
        tapped,
        speed,
        volume,
    } = asked;
    let mut stage = stage();
    let old = stage.wanted.iter().position(|w| Some(w.take) == instead);
    let old = old.map(|at| stage.wanted.swap_remove(at));
    let place = match &old {
        Some(old) => old.place,
        None => {
            let free = |place: &usize| stage.wanted.iter().all(|w| w.place != *place);
            (0..FILMS).find(free)?
        }
    };
    stage.last = stage.last.wrapping_add(1);
    let take = stage.last;
    stage.wanted.push(Wanted {
        take,
        chat,
        id,
        place,
        from,
        at: from,
        speed,
        paused: false,
        lap: None,
        shows: false,
        done: false,
    });
    // Під замком: інше прохання не вклиниться, і ядро побачить їх у тому самому порядку.
    if let Some(old) = old.filter(|old| !old.paused) {
        send(&ToCore::Play(PlayAsk::StopFilm { take: old.take }));
    }
    send(&ToCore::Play(PlayAsk::ShowFilm {
        take,
        chat,
        id,
        from,
        loud,
        side: side.clamp(1, FILM_SIDE_MAX),
        tapped,
        speed,
        volume: volume.min(100),
    }));
    Some((take, place))
}

/// Спиняє, але кадр лишає. Повертає місце, з якого грати далі.
pub(crate) fn pause(take: u32) -> Option<u32> {
    let mut stage = stage();
    let wanted = stage.wanted.iter_mut().find(|w| w.take == take)?;
    if !std::mem::replace(&mut wanted.paused, true) {
        send(&ToCore::Play(PlayAsk::StopFilm { take }));
    }
    Some(wanted.at)
}

/// Відео більше не видно.
pub(crate) fn stop(take: u32) {
    leave(|wanted| wanted.take == take);
}

/// Одноразове закрито: його кадру тут бути вже не може, хоч би що ще казав Dart.
pub(crate) fn stop_of(chat: i64, id: i64) {
    leave(|wanted| (wanted.chat, wanted.id) == (chat, id));
}

fn leave(which: impl Fn(&Wanted) -> bool) {
    let mut stage = stage();
    while let Some(at) = stage.wanted.iter().position(&which) {
        let wanted = stage.wanted.swap_remove(at);
        if let Some(screen) = screen(wanted.place) {
            screen.put((0, 0), Vec::new());
        }
        if !wanted.paused {
            let take = wanted.take;
            send(&ToCore::Play(PlayAsk::StopFilm { take }));
        }
    }
}

/// На якому місці відео зараз.
pub(crate) fn at(take: u32) -> Option<u32> {
    let stage = stage();
    let wanted = stage.wanted.iter().find(|w| w.take == take);
    wanted.map(|wanted| wanted.at)
}

/// Чи ще грає: спинене й закрите — вже не новина.
pub(crate) fn plays(take: u32) -> bool {
    let stage = stage();
    stage.wanted.iter().any(|w| w.take == take && !w.paused)
}

/// Дограло саме: `true` — і в ядрі, і тут. Декодер скінчує раніше, ніж на екрані з'явиться останній
/// кадр: кілька ще чекають свого часу.
pub(crate) fn finished(take: u32, side: Side) -> bool {
    let mut stage = stage();
    let wanted = stage.wanted.iter_mut();
    let Some(wanted) = wanted.into_iter().find(|w| w.take == take && !w.paused) else {
        return false;
    };
    match side {
        Side::Core => wanted.done = true,
        Side::Screen => wanted.shows = false,
    }
    wanted.paused = wanted.done && !wanted.shows;
    wanted.paused
}

/// Ядро обірвало показ: кадр лишається, а спиняти вже нема чого. `false` — як у [`plays`].
pub(crate) fn ended(take: u32) -> bool {
    let mut stage = stage();
    let wanted = stage.wanted.iter_mut().find(|w| w.take == take);
    wanted.is_some_and(|wanted| !std::mem::replace(&mut wanted.paused, true))
}

/// Кладе кадр; `false` — його вже ніхто не чекає.
fn put(take: u32, number: u32, size: (u32, u32), frame: Vec<u8>) -> bool {
    let mut stage = stage();
    let wanted = stage.wanted.iter_mut();
    let Some(wanted) = wanted.into_iter().find(|w| w.take == take && !w.paused) else {
        return false;
    };
    // Кадри йдуть своїм кроком, а в самому відео минає більше.
    let passed = match wanted.speed {
        Speed::Usual => time_of(number),
        Speed::Fast => time_of(number.saturating_mul(3)).div_f32(2.0),
        Speed::Double => time_of(number.saturating_mul(2)),
    };
    let passed = u32::try_from(passed.as_millis()).unwrap_or(u32::MAX);
    let lap = wanted.lap.and_then(|lap| passed.checked_rem(lap));
    let passed = lap.unwrap_or(passed);
    wanted.at = wanted.from.saturating_add(passed);
    if let Some(screen) = screen(wanted.place) {
        screen.put(size, frame);
    }
    true
}

/// Скільки мине до кадру `number`.
fn time_of(number: u32) -> Duration {
    let micros = u64::from(number).saturating_mul(1_000_000);
    Duration::from_micros(micros.div_euclid(FILM_RATE.into()))
}

/// Кадри пішли; `lap` — якої довжини коло, якщо вони йдуть по колу. Що далі, каже `say`.
pub(crate) fn start(
    take: u32,
    (width, height): (u16, u16),
    loud: bool,
    lap: Option<u32>,
    frames: OwnedFd,
    say: impl Fn(Word) + Send + 'static,
) {
    if let Some(wanted) = stage().wanted.iter_mut().find(|w| w.take == take) {
        (wanted.lap, wanted.shows) = (lap, true);
    }
    let (give, take_frame) = sync_channel(AHEAD);
    let size = usize::from(width)
        .saturating_mul(height.into())
        .saturating_mul(4);
    let thread = |name: &str| std::thread::Builder::new().name(name.into());
    // Не запустився потік — канал закриється, і декодер скінчить сам.
    let read = thread("kg-frames").spawn(move || read(File::from(frames), size, &give));
    let show = read.and_then(|_| {
        let size = (width.into(), height.into());
        thread("kg-film").spawn(move || match show(take, size, loud, &take_frame) {
            Some(at) => say(Word::Stalled(at)),
            None if finished(take, Side::Screen) => say(Word::Over),
            None => {}
        })
    });
    if show.is_err() {
        finished(take, Side::Screen);
    }
}

fn read(mut from: File, size: usize, give: &SyncSender<Vec<u8>>) {
    loop {
        let mut frame = vec![0; size];
        if from.read_exact(&mut frame).is_err() || give.send(frame).is_err() {
            return;
        }
    }
}

/// Кладе кадри на екран вчасно. Повертає місце, на якому їх забракло.
fn show(take: u32, size: (u32, u32), loud: bool, frames: &Receiver<Vec<u8>>) -> Option<u32> {
    if !put(take, 0, size, frames.recv().ok()?) {
        return None;
    }
    let mut start = Instant::now();
    if loud {
        start = start.checked_add(SOUND_LATE)?;
    }
    let mut number = 1;
    let mut next = None;
    loop {
        let due = start.checked_add(time_of(number))?;
        let patience = due.checked_add(STALL)?;
        let frame = match next.take() {
            Some(frame) => frame,
            None => match frames.recv_timeout(patience.saturating_duration_since(Instant::now())) {
                Ok(frame) => frame,
                Err(RecvTimeoutError::Disconnected) => return None,
                // Без звуку поспішати нема за чим: підемо далі від цього кадру.
                Err(RecvTimeoutError::Timeout) if !loud => {
                    let frame = frames.recv().ok()?;
                    start = Instant::now().checked_sub(time_of(number))?;
                    frame
                }
                Err(RecvTimeoutError::Timeout) => {
                    return plays(take).then(|| at(take)).flatten();
                }
            },
        };
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
        // Спізнились на цілий кадр, а наступний уже тут — цього не показуємо.
        let late = due.elapsed() > time_of(1);
        next = late.then(|| frames.try_recv().ok()).flatten();
        if next.is_none() && !put(take, number, size, frame) {
            return None;
        }
        number = number.checked_add(1)?;
    }
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects)]
mod tests {
    use std::io::Write;

    use kg_platform_linux::channel;

    use super::*;

    /// Екрани — спільні на процес, тож перевірки йдуть по одній.
    static ALONE: Mutex<()> = Mutex::new(());

    fn alone() -> MutexGuard<'static, ()> {
        let alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
        leave(|_| true);
        alone
    }

    const FILM: Asked = Asked {
        chat: 5,
        id: 7,
        from: 1000,
        loud: false,
        side: 640,
        tapped: false,
        speed: Speed::Usual,
        volume: 100,
    };

    fn shade(place: usize) -> Option<u8> {
        screen(place)?.with(|pixels| pixels.first().copied())
    }

    fn within(what: &str, done: impl Fn() -> bool) {
        let begin = Instant::now();
        while !done() {
            assert!(begin.elapsed() < Duration::from_secs(5), "{what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn there_is_a_place_for_three() {
        let _alone = alone();
        let mut takes = Vec::new();
        for place in 0..FILMS {
            let (take, at) = play(FILM, None).unwrap();
            assert_eq!(at, place);
            takes.push(take);
        }
        assert!(play(FILM, None).is_none());
        // Замість свого — будь ласка, і на тому самому місці.
        let (again, place) = play(FILM, takes.get(1).copied()).unwrap();
        assert_eq!(place, 1);
        assert!(!plays(takes[1]) && plays(again));
        stop_of(5, 7);
        assert!(at(again).is_none());
        assert_eq!(play(FILM, None).unwrap().1, 0);
    }

    /// Кадр вибирає годинник: він іде стільки, скільки мусить, і після паузи лишається останній.
    #[test]
    fn frames_keep_their_time() {
        let _alone = alone();
        let (take, place) = play(FILM, None).unwrap();
        let (from, to) = channel().unwrap();
        start(take, (2, 1), false, None, from, |word| {
            panic!("a silent film cannot stall: {word:?}")
        });
        let mut to = File::from(to);
        let begin = Instant::now();
        let writer = std::thread::spawn(move || {
            for shade in 1..=40_u8 {
                let _ = to.write_all(&[shade; 8]);
            }
            to
        });
        within("nothing is shown", || shade(place) == Some(40));
        let passed = begin.elapsed();
        assert!(passed >= Duration::from_millis(1250), "{passed:?}");
        assert!(passed < Duration::from_millis(2000), "{passed:?}");
        assert_eq!(at(take), Some(1000 + 1300));
        // Байтів забракло: без звуку просто чекаємо.
        let mut to = writer.join().unwrap();
        std::thread::sleep(STALL + Duration::from_millis(100));
        to.write_all(&[41; 8]).unwrap();
        within("a late frame is lost", || shade(place) == Some(41));
        assert_eq!(pause(take), Some(1000 + 1333));
        to.write_all(&[42; 8]).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!((shade(place), plays(take)), (Some(41), false));
        stop(take);
        assert_eq!(shade(place), None);
    }

    /// Кадри йдуть так само, а місце у відео — швидше.
    #[test]
    fn a_fast_film_counts_its_own_time() {
        let _alone = alone();
        for (speed, expected) in [(Speed::Fast, 1050), (Speed::Double, 1066)] {
            let (take, place) = play(Asked { speed, ..FILM }, None).unwrap();
            let (from, to) = channel().unwrap();
            start(take, (1, 1), false, None, from, |_| {});
            File::from(to.try_clone().unwrap())
                .write_all(&[7, 0, 0, 0, 8, 0, 0, 0])
                .unwrap();
            within("nothing is shown", || shade(place) == Some(8));
            assert_eq!(at(take), Some(expected));
            stop(take);
        }
    }

    #[test]
    fn a_loud_film_says_it_has_stalled() {
        let _alone = alone();
        let (take, _) = play(FILM, None).unwrap();
        let (from, to) = channel().unwrap();
        let (say, heard) = std::sync::mpsc::channel();
        start(take, (1, 1), true, None, from, move |word| {
            say.send(word).unwrap();
        });
        File::from(to.try_clone().unwrap())
            .write_all(&[9; 8])
            .unwrap();
        let word = heard.recv_timeout(Duration::from_secs(5));
        assert_eq!(word, Ok(Word::Stalled(1033)));
        // Канал закрили — це кінець, а не затримка.
        let (take, _) = play(FILM, Some(take)).unwrap();
        let (from, to) = channel().unwrap();
        let (say, heard) = std::sync::mpsc::channel();
        start(take, (1, 1), true, None, from, move |word| {
            say.send(word).unwrap();
        });
        File::from(to).write_all(&[9; 8]).unwrap();
        assert!(heard.recv_timeout(Duration::from_secs(5)).is_err());
    }

    /// Декодер скінчив раніше, ніж показано останній кадр: решту однаково видно, а «дограло» — після
    /// неї.
    #[test]
    fn the_last_frames_are_not_lost() {
        let _alone = alone();
        let (take, place) = play(FILM, None).unwrap();
        let (from, to) = channel().unwrap();
        let (say, heard) = std::sync::mpsc::channel();
        start(take, (1, 1), false, None, from, move |word| {
            say.send(word).unwrap();
        });
        let mut to = File::from(to);
        for shade in 1..=5_u8 {
            to.write_all(&[shade; 4]).unwrap();
        }
        drop(to);
        within("nothing is shown", || shade(place).is_some());
        assert!(!finished(take, Side::Core));
        let word = heard.recv_timeout(Duration::from_secs(5));
        assert_eq!((word, shade(place)), (Ok(Word::Over), Some(5)));
        assert!(!plays(take) && !finished(take, Side::Core));

        // А де показувати вже нема чого, слова ядра досить.
        let (take, _) = play(FILM, Some(take)).unwrap();
        assert!(finished(take, Side::Core));
    }

    /// Анімацію повторює декодер, а місце — завжди в межах кола.
    #[test]
    fn a_lap_starts_the_time_again() {
        let _alone = alone();
        let (take, place) = play(Asked { from: 0, ..FILM }, None).unwrap();
        let (from, to) = channel().unwrap();
        start(take, (1, 1), false, Some(100), from, |_| {});
        let mut to = File::from(to);
        for shade in 1..=5_u8 {
            to.write_all(&[shade; 4]).unwrap();
        }
        within("nothing is shown", || shade(place) == Some(5));
        assert_eq!(at(take), Some(33));
    }
}
