//! Кадри відеодзвінка: співрозмовник і своя камера. Ядро дає два кільця спільної пам'яті, тут кадри
//! стають пікселями RGBA, а малює їх `Texture` ([`textures`](crate::textures)): у купу Dart вони не
//! йдуть, а через канал до ядра — тим паче.
//!
//! Кадр співрозмовника вже розкодував рушій, але рушієві не віримо: розміри звіряє
//! [`Picture::read`] (інваріант 10).

use std::os::fd::OwnedFd;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use kg_ipc::{CallInfo, CallStage, Gear};
use kg_platform_linux::{Picture, RingKind, RingReader};

use crate::api::{CallFrameInfo, FromCore};
use crate::client::EMPTY;
use crate::frb_generated::StreamSink;

/// Як часто потік дивиться, чи кадри ще комусь потрібні.
const LOOK: Duration = Duration::from_millis(200);

/// Чиї кадри; число — місце в [`SCREENS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Whose {
    Theirs = 0,
    Ours = 1,
    /// Своя камера, поки пишеться кружечок.
    Round = 2,
}

pub(crate) struct Screen {
    last: Mutex<Last>,
    /// Зростає з кожним кадром і з кожним стиранням: runner малює, лише коли число нове.
    fresh: AtomicU32,
}

/// Останній кадр.
struct Last {
    /// Котрий це дзвінок: потік попереднього мусить замовкнути.
    round: u32,
    /// Чи ввімкнено камеру: кадр, що спізнився, на екран уже не потрапить.
    on: bool,
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl Last {
    /// Пікселі стирає сам розподільник: `ZeroizingAlloc`.
    fn wipe(&mut self) {
        (self.width, self.height) = (0, 0);
        self.rgba = Vec::new();
    }
}

static SCREENS: [Screen; 3] = [const { Screen::new() }; 3];

/// Екран за його номером для runner.
pub(crate) fn screen(whose: Whose) -> &'static Screen {
    let [theirs, ours, round] = &SCREENS;
    match whose {
        Whose::Theirs => theirs,
        Whose::Ours => ours,
        Whose::Round => round,
    }
}

impl Screen {
    const fn new() -> Self {
        Self {
            last: Mutex::new(Last {
                round: 0,
                on: false,
                width: 0,
                height: 0,
                rgba: Vec::new(),
            }),
            fresh: AtomicU32::new(0),
        }
    }

    fn last(&self) -> MutexGuard<'_, Last> {
        self.last.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn fresh(&self) -> u32 {
        self.fresh.load(Ordering::Relaxed)
    }

    /// Ширина й висота; нулі — кадру немає.
    pub(crate) fn size(&self) -> (u32, u32) {
        let last = self.last();
        (last.width, last.height)
    }

    /// Дає пікселі RGBA, поки їх ніхто не змінить.
    pub(crate) fn with<T>(&self, look: impl FnOnce(&[u8]) -> T) -> T {
        look(&self.last().rgba)
    }

    fn turn(&self, on: bool) {
        let mut last = self.last();
        if last.on != on {
            last.on = on;
            last.wipe();
            self.fresh.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Новий дзвінок чи кінець старого: повертає його число.
    fn next(&self) -> u32 {
        let mut last = self.last();
        last.round = last.round.wrapping_add(1);
        last.on = false;
        last.wipe();
        self.fresh.fetch_add(1, Ordering::Relaxed);
        last.round
    }

    /// Кладе кадр. `Err` — дзвінок уже інший; `true` — розмір новий, і про нього треба сказати.
    fn put(&self, round: u32, size: (u32, u32), rgba: &mut Vec<u8>) -> Result<bool, Over> {
        let mut last = self.last();
        if last.round != round {
            return Err(Over);
        }
        if !last.on {
            return Ok(false);
        }
        let other = (last.width, last.height) != size;
        (last.width, last.height) = size;
        // Обмін, а не копія: попередній буфер піде під наступний кадр.
        std::mem::swap(&mut last.rgba, rgba);
        self.fresh.fetch_add(1, Ordering::Relaxed);
        Ok(other)
    }
}

/// Дзвінок, чиї це кадри, закінчився.
struct Over;

/// Кільця нового дзвінка: спершу співрозмовник, тоді своя камера.
pub(crate) fn watch(rings: [OwnedFd; 2], sink: &StreamSink<FromCore>) {
    for (whose, ring) in [Whose::Theirs, Whose::Ours].into_iter().zip(rings) {
        begin(whose, ring, sink);
    }
}

/// Кільце камери, яка почала писати кружечок. На відміну від дзвінка, показувати її можна одразу.
pub(crate) fn lens(ring: OwnedFd, sink: &StreamSink<FromCore>) {
    begin(Whose::Round, ring, sink);
    screen(Whose::Round).turn(true);
}

/// Кружечка вже не пишуть: останній кадр стерто.
pub(crate) fn lens_off() {
    screen(Whose::Round).next();
}

fn begin(whose: Whose, ring: OwnedFd, sink: &StreamSink<FromCore>) {
    let round = screen(whose).next();
    let Ok(ring) = RingReader::attach(ring, RingKind::Video) else {
        return;
    };
    let sink = sink.clone();
    let thread = std::thread::Builder::new().name("kg-screen".into());
    // Не запустився — буде без картинки.
    let _ = thread.spawn(move || follow(whose, round, ring, &sink));
}

/// Дзвінок змінився: чиї кадри ще показувати.
pub(crate) fn heed(info: &CallInfo) {
    if matches!(info.stage, CallStage::Ended(_)) {
        forget();
        return;
    }
    screen(Whose::Theirs).turn(info.their_camera);
    screen(Whose::Ours).turn(info.camera == Gear::On);
}

fn forget() {
    for whose in [Whose::Theirs, Whose::Ours] {
        screen(whose).next();
    }
}

fn follow(whose: Whose, round: u32, mut ring: RingReader, sink: &StreamSink<FromCore>) {
    let screen = screen(whose);
    let mut cell = vec![0; RingKind::Video.slot()];
    let mut rgba = Vec::new();
    loop {
        ring.wait(LOOK);
        // Показувати старе, коли є нове, нема чого.
        ring.skip_to_last(1);
        if !ring.pop(&mut cell) {
            if screen.last().round != round {
                return;
            }
            continue;
        }
        let Some((picture, planes)) = Picture::read(&cell) else {
            continue;
        };
        let size = to_rgba(picture, planes, &mut rgba);
        match screen.put(round, size, &mut rgba) {
            Err(Over) => return,
            Ok(false) => {}
            Ok(true) => {
                let mut event = EMPTY;
                let (width, height) = size;
                if whose == Whose::Round {
                    event.studio = Some(crate::studio::lens(width, height));
                } else {
                    event.call_frame = Some(CallFrameInfo {
                        ours: whose == Whose::Ours,
                        width,
                        height,
                    });
                }
                if sink.add(event).is_err() {
                    return;
                }
            }
        }
    }
}

/// I420 (BT.601, вузький діапазон, як у WebRTC) → RGBA, уже повернуте як слід. Повертає розміри.
fn to_rgba(picture: Picture, planes: [&[u8]; 3], rgba: &mut Vec<u8>) -> (u32, u32) {
    let (width, height) = (picture.width as usize, picture.height as usize);
    let half = width.div_ceil(2);
    let [luma, blue, red] = planes;
    let sideways = matches!(picture.turn, 90 | 270);
    let (columns, rows) = if sideways {
        (height, width)
    } else {
        (width, height)
    };
    let at = |plane: &[u8], place: usize| i32::from(plane.get(place).copied().unwrap_or(0));
    rgba.resize(columns * rows * 4, 0);
    let mut out = rgba.as_chunks_mut::<4>().0.iter_mut();
    for row in 0..rows {
        for (column, to) in (0..columns).zip(&mut out) {
            // Звідки точка в неповернутому кадрі.
            let (x, y) = match picture.turn {
                90 => (row, height - 1 - column),
                180 => (width - 1 - column, height - 1 - row),
                270 => (width - 1 - row, column),
                _ => (column, row),
            };
            let tint = y / 2 * half + x / 2;
            let light = 298 * (at(luma, y * width + x) - 16) + 128;
            let (u, v) = (at(blue, tint) - 128, at(red, tint) - 128);
            let byte = |sum: i32| (sum >> 8).clamp(0, 255) as u8;
            *to = [
                byte(light + 409 * v),
                byte(light - 100 * u - 208 * v),
                byte(light + 516 * u),
                255,
            ];
        }
    }
    (columns as u32, rows as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 4x2: ліва половина червона, права синя; верхній рядок світліший.
    fn picture(turn: u32) -> (Picture, Vec<u8>) {
        let picture = Picture {
            width: 4,
            height: 2,
            turn,
        };
        let mut cell = picture.head().to_vec();
        cell.extend([120, 120, 70, 70, 81, 81, 41, 41]);
        cell.extend([90, 240]);
        cell.extend([240, 110]);
        (picture, cell)
    }

    fn shown(turn: u32) -> ((u32, u32), Vec<[u8; 4]>) {
        let (_, cell) = picture(turn);
        let (picture, planes) = Picture::read(&cell).unwrap();
        // Буфер від більшого кадру мусить стати рівно таким, як треба.
        let mut rgba = vec![9; 400];
        let size = to_rgba(picture, planes, &mut rgba);
        (size, rgba.as_chunks::<4>().0.to_vec())
    }

    #[test]
    fn colours_are_those_of_the_frame() {
        let (size, pixels) = shown(0);
        assert_eq!((size, pixels.len()), ((4, 2), 8));
        let near = |a: [u8; 4], b: [u8; 4]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 3);
        assert!(near(pixels[4], [255, 0, 0, 255]), "{:?}", pixels[4]);
        assert!(near(pixels[7], [0, 0, 255, 255]), "{:?}", pixels[7]);
        // Верхній рядок світліший.
        assert!(pixels[0][1] > pixels[4][1] && pixels[3][1] > pixels[7][1]);
    }

    #[test]
    fn a_turned_frame_stands_straight() {
        let (_, straight) = shown(0);
        // За годинниковою стрілкою: лівий нижній кут стає лівим верхнім.
        let (size, right) = shown(90);
        assert_eq!(size, (2, 4));
        assert_eq!(
            (right[0], right[1], right[7]),
            (straight[4], straight[0], straight[3])
        );
        let (_, over) = shown(180);
        assert!(over.iter().eq(straight.iter().rev()));
        let (size, left) = shown(270);
        assert_eq!(size, (2, 4));
        assert_eq!((left[0], left[7]), (straight[3], straight[4]));
    }

    #[test]
    fn late_frames_never_reach_the_screen() {
        let screen = Screen::new();
        let round = screen.next();
        let frame = || vec![7; 16];
        // Камера вимкнена: кадр нікуди не йде.
        assert!(matches!(screen.put(round, (2, 2), &mut frame()), Ok(false)));
        assert_eq!(screen.size(), (0, 0));
        screen.turn(true);
        assert!(matches!(screen.put(round, (2, 2), &mut frame()), Ok(true)));
        assert!(matches!(screen.put(round, (2, 2), &mut frame()), Ok(false)));
        let fresh = screen.fresh();
        screen.turn(true);
        assert_eq!((screen.size(), screen.fresh()), ((2, 2), fresh));
        screen.turn(false);
        assert_eq!((screen.size(), screen.with(<[u8]>::len)), ((0, 0), 0));
        assert_ne!(screen.fresh(), fresh);
        screen.turn(true);
        // Після вимкнення про розмір треба сказати знову.
        assert!(matches!(screen.put(round, (2, 2), &mut frame()), Ok(true)));
        screen.next();
        assert!(screen.put(round, (2, 2), &mut frame()).is_err());
        assert_eq!(screen.size(), (0, 0));
    }
}
