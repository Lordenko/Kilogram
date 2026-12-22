//! Процес камери: кадри з V4L2 у кільце рушія і в кільце вікна — себе людина теж бачить.
//!
//! Живе, лише поки камеру ввімкнено: вимкнули — ядро його вбиває, і індикатор камери гасне. Ядру —
//! один байт: [`WORKS`], коли пішли кадри; кінець без нього чи після нього — камери немає.

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::process::ExitCode;

use kg_platform_linux::{Camera, RingKind, RingWriter, enter_child_with};

use super::{CAMERA_FD, MIRROR_FD};

/// Аргумент, за яким бінарник стає цим процесом.
pub(crate) const ARGUMENT: &str = "--call-camera";
/// Кадри пішли.
pub(crate) const WORKS: u8 = 1;

/// Процес камери. Запущений не ядром — мовчки код 2.
pub(crate) fn serve() -> ExitCode {
    let Ok((core, [Some(call), Some(mirror)])) = enter_child_with([CAMERA_FD, MIRROR_FD]) else {
        return ExitCode::from(2);
    };
    let _ = rustix::thread::set_name(c"kilogram-camera");
    let mut core = UnixStream::from(core);
    let rings = [call, mirror].map(|fd| RingWriter::attach(fd, RingKind::Video));
    let ([Ok(call), Ok(mirror)], Ok(mut camera)) = (rings, Camera::open()) else {
        return ExitCode::FAILURE;
    };
    let mut rings = [call, mirror];
    let (mut cell, mut said) = (Vec::new(), false);
    // Помилка — камеру від'єднали: ядро побачить кінець каналу.
    while let Ok(whole) = camera.frame(&mut cell) {
        if !whole {
            continue;
        }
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
