//! Процес камери: кадри з V4L2 у кільце рушія і в кільце вікна — себе людина теж бачить.
//!
//! Живе, лише поки камеру ввімкнено: вимкнули — ядро його вбиває, і індикатор камери гасне. Ядру —
//! один байт: [`WORKS`], коли пішли кадри; кінець без нього чи після нього — камери немає.

use std::ffi::OsString;
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use kg_platform_linux::{Camera, RingKind, RingWriter, enter_child_with};

use super::{CAMERA_FD, MIRROR_FD};
#[cfg(feature = "dev")]
use crate::process::dev::{CAMERA, DRAWN_CAMERA};

/// Аргумент, за яким бінарник стає цим процесом.
pub(crate) const ARGUMENT: &str = "--call-camera";
/// Кадри пішли.
pub(crate) const WORKS: u8 = 1;
/// Камера, що стільки дає лише зіпсовані кадри, — те саме, що й камера, яка мовчить.
const SPOILT: Duration = Duration::from_secs(5);

/// Середовище цього процесу: у збірці розробника — дозвіл на камеру, якщо його дала людина, або
/// намальована камера.
#[cfg(feature = "dev")]
pub(crate) fn permission() -> Vec<(OsString, OsString)> {
    [CAMERA, DRAWN_CAMERA]
        .into_iter()
        .filter_map(|name| Some((name.into(), std::env::var_os(name)?)))
        .collect()
}

#[cfg(not(feature = "dev"))]
pub(crate) const fn permission() -> Vec<(OsString, OsString)> {
    Vec::new()
}

/// Процес камери. Запущений не ядром — мовчки код 2.
pub(crate) fn serve() -> ExitCode {
    let Ok((core, [Some(call), Some(mirror)])) = enter_child_with([CAMERA_FD, MIRROR_FD]) else {
        return ExitCode::from(2);
    };
    let _ = rustix::thread::set_name(c"kilogram-camera");
    let mut core = UnixStream::from(core);
    let rings = [call, mirror].map(|fd| RingWriter::attach(fd, RingKind::Video));
    let [Ok(call), Ok(mirror)] = rings else {
        return ExitCode::FAILURE;
    };
    let mut rings = [call, mirror];
    #[cfg(feature = "dev")]
    if std::env::var_os(DRAWN_CAMERA).is_some() {
        return draw(&mut core, &mut rings);
    }
    // Для ядра це те саме, що й комп'ютер без камери.
    #[cfg(feature = "dev")]
    if std::env::var_os(CAMERA).is_none() {
        return ExitCode::FAILURE;
    }
    let Ok(mut camera) = Camera::open() else {
        return ExitCode::FAILURE;
    };
    let (mut cell, mut said, mut seen) = (Vec::new(), false, Instant::now());
    // Помилка — камеру від'єднали: ядро побачить кінець каналу.
    while let Ok(whole) = camera.frame(&mut cell) {
        if !whole {
            if seen.elapsed() > SPOILT {
                break;
            }
            continue;
        }
        seen = Instant::now();
        if !said {
            said = true;
            if core.write_all(&[WORKS]).is_err() {
                break;
            }
        }
        for ring in &mut rings {
            // Хто не встигає, той кадр губить.
            ring.push(&cell);
        }
    }
    ExitCode::FAILURE
}

/// Рівний сірий кадр 25 разів на секунду, доки ядро не вб'є.
#[cfg(feature = "dev")]
fn draw(core: &mut UnixStream, rings: &mut [RingWriter; 2]) -> ExitCode {
    // I420: на кожні чотири точки — шість байтів.
    const BODY: usize = 320 * 240 * 3 / 2;
    let picture = kg_platform_linux::Picture {
        width: 320,
        height: 240,
        turn: 0,
    };
    let mut cell = picture.head().to_vec();
    cell.extend(std::iter::repeat_n(128, BODY));
    if core.write_all(&[WORKS]).is_err() {
        return ExitCode::FAILURE;
    }
    loop {
        for ring in rings.iter_mut() {
            ring.push(&cell);
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}
