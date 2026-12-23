//! Камера через V4L2: кадри YUYV із буферів драйвера, віддані щільним I420.
//!
//! Лише те, що треба одному дзвінку: перша камера, яка дає YUYV принаймні [`FPS_MIN`] кадрів за
//! секунду, без вибору й без налаштувань. Працює в окремому процесі без мережі
//! ([`crate::Sandbox::camera`]); індикатор камери гасне разом із ним.
//!
//! Структури й номери — з `linux/videodev2.h` для 64-бітних систем; розміри звіряє збірка: ядро ОС
//! бере розмір із номера команди.

use std::fmt;
use std::fs::File;
use std::io;
use std::os::fd::{AsFd, AsRawFd};
use std::ptr::NonNull;
use std::time::Duration;

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::fs::{Mode, OFlags, open};
use rustix::io::Errno;

use crate::ring::Picture;

/// Що пробуємо, від найкращого. Вбудовані камери 1280×720 у YUYV часто дають лише 10 кадрів.
const SIZES: [(u32, u32); 3] = [(1280, 720), (960, 540), (640, 480)];
const FPS: u32 = 30;
const FPS_MIN: u32 = 20;
const BUFFERS: u32 = 4;
/// Камера, що стільки мовчить, зникла чи зависла.
const SILENCE: Duration = Duration::from_secs(5);

const CAPTURE: u32 = 1;
const MMAP: u32 = 1;
const FIELD_NONE: u32 = 1;
const CAP_VIDEO_CAPTURE: u32 = 0x0000_0001;
const CAP_STREAMING: u32 = 0x0400_0000;
const CAP_DEVICE_CAPS: u32 = 0x8000_0000;
const YUYV: u32 = u32::from_le_bytes(*b"YUYV");
/// Кадр зіпсовано під час передачі.
const BUF_FLAG_ERROR: u32 = 0x40;

#[repr(C)]
#[derive(Default)]
struct Capability {
    driver: [u8; 16],
    card: [[u8; 16]; 2],
    bus_info: [[u8; 16]; 2],
    version: u32,
    capabilities: u32,
    device_caps: u32,
    reserved: [u32; 3],
}

#[repr(C, align(8))]
struct Format {
    kind: u32,
    /// Об'єднання вирівняне на 8.
    _pad: u32,
    width: u32,
    height: u32,
    pixelformat: u32,
    field: u32,
    bytesperline: u32,
    sizeimage: u32,
    colorspace: u32,
    private: u32,
    flags: u32,
    encoding: u32,
    quantization: u32,
    transfer: u32,
    rest: [u8; 152],
}

#[repr(C)]
struct StreamParm {
    kind: u32,
    capability: u32,
    mode: u32,
    numerator: u32,
    denominator: u32,
    rest: [u8; 184],
}

#[repr(C)]
#[derive(Default)]
struct RequestBuffers {
    count: u32,
    kind: u32,
    memory: u32,
    capabilities: u32,
    flags: u32,
}

#[repr(C)]
#[derive(Default)]
struct Buffer {
    index: u32,
    kind: u32,
    bytesused: u32,
    flags: u32,
    field: u32,
    _pad: u32,
    timestamp: [u64; 2],
    timecode: [u32; 4],
    sequence: u32,
    memory: u32,
    /// Об'єднання; для `MMAP` — зсув у молодших 32 бітах.
    offset: u64,
    length: u32,
    reserved: [u32; 2],
    _tail: u32,
}

const READ: u32 = 2;
const WRITE: u32 = 1;

/// `_IOC(напрям, 'V', номер, розмір)`.
const fn request(direction: u32, number: u32, size: usize) -> libc::Ioctl {
    ((direction << 30) | ((size as u32) << 16) | ((b'V' as u32) << 8) | number) as libc::Ioctl
}

const QUERYCAP: libc::Ioctl = request(READ, 0, size_of::<Capability>());
const S_FMT: libc::Ioctl = request(READ | WRITE, 5, size_of::<Format>());
const REQBUFS: libc::Ioctl = request(READ | WRITE, 8, size_of::<RequestBuffers>());
const QUERYBUF: libc::Ioctl = request(READ | WRITE, 9, size_of::<Buffer>());
const QBUF: libc::Ioctl = request(READ | WRITE, 15, size_of::<Buffer>());
const DQBUF: libc::Ioctl = request(READ | WRITE, 17, size_of::<Buffer>());
const STREAMON: libc::Ioctl = request(WRITE, 18, size_of::<u32>());
const S_PARM: libc::Ioctl = request(READ | WRITE, 22, size_of::<StreamParm>());

const _: () = assert!(size_of::<Capability>() == 104);
const _: () = assert!(size_of::<Format>() == 208);
const _: () = assert!(size_of::<StreamParm>() == 204);
const _: () = assert!(size_of::<RequestBuffers>() == 20);
const _: () = assert!(size_of::<Buffer>() == 88);

/// Чому камери немає.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraError {
    /// Жодної придатної: немає зовсім або жодна не дає YUYV достатньо швидко.
    NotFound,
    /// Є, але її вже хтось тримає.
    Busy,
    /// Перестала давати кадри: від'єднали чи зависла.
    Gone,
}

impl fmt::Display for CameraError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotFound => "придатної камери немає",
            Self::Busy => "камеру вже зайнято",
            Self::Gone => "камера перестала давати кадри",
        })
    }
}

impl std::error::Error for CameraError {}

/// Команда драйверу з однією з наших структур.
///
/// # Safety
/// `number` складено [`request`] саме з розміру `T`, а драйвер у відповідь пише лише в `T`.
unsafe fn command<T>(file: &File, number: libc::Ioctl, argument: &mut T) -> Result<(), Errno> {
    loop {
        // SAFETY: дескриптор відкритий, `argument` — дійсна пам'ять розміру, який закодовано в
        // `number` (обіцяє викликач); будь-які байти в полях-числах — дійсне значення.
        let done = unsafe { libc::ioctl(file.as_raw_fd(), number, std::ptr::from_mut(argument)) };
        if done != -1 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        match Errno::from_io_error(&error).unwrap_or(Errno::IO) {
            Errno::INTR => {}
            error => return Err(error),
        }
    }
}

/// Буфер драйвера в нашій пам'яті.
struct Mapped {
    at: NonNull<u8>,
    len: usize,
}

impl Mapped {
    fn new(file: &File, buffer: &Buffer) -> Option<Self> {
        let len = buffer.length as usize;
        let offset = libc::off_t::from(buffer.offset as u32);
        // SAFETY: нове відображення за адресою, яку обирає ядро ОС; розмір і зсув назвав сам драйвер
        // у відповіді на QUERYBUF, а чого він не дозволяє, того `mmap` не зробить.
        let at = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_READ,
                libc::MAP_SHARED,
                file.as_raw_fd(),
                offset,
            )
        };
        if at == libc::MAP_FAILED {
            return None;
        }
        Some(Self {
            at: NonNull::new(at.cast())?,
            len,
        })
    }

    /// Вміст буфера, який драйвер щойно віддав.
    fn bytes(&self) -> &[u8] {
        // SAFETY: відображення на `len` байтів живе, доки живе `self`. Драйвер пише в буфер лише
        // між QBUF і DQBUF, а єдиний викликач читає після DQBUF і до нового QBUF.
        unsafe { std::slice::from_raw_parts(self.at.as_ptr(), self.len) }
    }
}

impl Drop for Mapped {
    fn drop(&mut self) {
        // SAFETY: рівно той діапазон, який повернув `mmap`; позики не переживають `self`.
        unsafe { libc::munmap(self.at.as_ptr().cast(), self.len) };
    }
}

/// Увімкнена камера. `Drop` вимикає її: драйвер зупиняє потік, коли закривають пристрій.
pub struct Camera {
    file: File,
    buffers: Vec<Mapped>,
    picture: Picture,
    /// Байтів у рядку: драйвер може лишати запас.
    stride: usize,
}

impl Camera {
    /// Вмикає першу придатну.
    ///
    /// # Errors
    /// [`CameraError::NotFound`], [`CameraError::Busy`].
    pub fn open() -> Result<Self, CameraError> {
        let mut busy = false;
        for number in 0..64 {
            let flags = OFlags::RDWR | OFlags::NONBLOCK | OFlags::CLOEXEC;
            // Вузлів буває з пропусками, тож зупинятись на першому відсутньому не можна.
            match open(format!("/dev/video{number}"), flags, Mode::empty()) {
                Ok(file) => match Self::start(file.into()) {
                    Ok(camera) => return Ok(camera),
                    Err(error) => busy |= error == Errno::BUSY,
                },
                Err(error) => busy |= error == Errno::BUSY,
            }
        }
        Err(if busy {
            CameraError::Busy
        } else {
            CameraError::NotFound
        })
    }

    fn start(file: File) -> Result<Self, Errno> {
        let mut about = Capability::default();
        // SAFETY: номер складено з розміру `Capability`.
        unsafe { command(&file, QUERYCAP, &mut about) }?;
        let can = if about.capabilities & CAP_DEVICE_CAPS == 0 {
            about.capabilities
        } else {
            about.device_caps
        };
        if can & CAP_VIDEO_CAPTURE == 0 || can & CAP_STREAMING == 0 {
            return Err(Errno::NODEV);
        }
        let mut chosen = Err(Errno::NODEV);
        for size in SIZES {
            chosen = shape(&file, size);
            if chosen.is_ok() || chosen == Err(Errno::BUSY) {
                break;
            }
        }
        let (picture, stride) = chosen?;
        let mut wanted = RequestBuffers {
            count: BUFFERS,
            kind: CAPTURE,
            memory: MMAP,
            ..RequestBuffers::default()
        };
        // SAFETY: номер складено з розміру `RequestBuffers`.
        unsafe { command(&file, REQBUFS, &mut wanted) }?;
        let mut buffers = Vec::new();
        for index in 0..wanted.count {
            let mut buffer = Buffer::at(index);
            // SAFETY: номер складено з розміру `Buffer`.
            unsafe { command(&file, QUERYBUF, &mut buffer) }?;
            buffers.push(Mapped::new(&file, &buffer).ok_or(Errno::NOMEM)?);
            // SAFETY: те саме.
            unsafe { command(&file, QBUF, &mut buffer) }?;
        }
        let mut kind = CAPTURE;
        // SAFETY: номер складено з розміру `u32`; драйвер лише читає його.
        unsafe { command(&file, STREAMON, &mut kind) }?;
        Ok(Self {
            file,
            buffers,
            picture,
            stride,
        })
    }

    /// Чекає на наступний кадр і кладе в `cell` комірку кільця: заголовок [`Picture`] і I420.
    /// `Ok(false)` — кадр зіпсовано, його пропущено.
    ///
    /// # Errors
    /// [`CameraError::Gone`].
    pub fn frame(&mut self, cell: &mut Vec<u8>) -> Result<bool, CameraError> {
        let gone = |_| CameraError::Gone;
        let mut buffer = Buffer::at(0);
        loop {
            // SAFETY: номер складено з розміру `Buffer`.
            match unsafe { command(&self.file, DQBUF, &mut buffer) } {
                Ok(()) => break,
                Err(Errno::AGAIN) => self.wait()?,
                Err(_) => return Err(CameraError::Gone),
            }
        }
        let mapped = self.buffers.get(buffer.index as usize);
        let bytes = mapped.ok_or(CameraError::Gone)?.bytes();
        let used = bytes.get(..buffer.bytesused as usize).unwrap_or(bytes);
        cell.clear();
        cell.extend(self.picture.head());
        let whole = buffer.flags & BUF_FLAG_ERROR == 0
            && to_i420(used, self.stride, self.picture, cell).is_some();
        // SAFETY: номер складено з розміру `Buffer`; `bytes` далі не вживаємо.
        unsafe { command(&self.file, QBUF, &mut buffer) }.map_err(gone)?;
        Ok(whole)
    }

    fn wait(&self) -> Result<(), CameraError> {
        let mut fds = [PollFd::from_borrowed_fd(self.file.as_fd(), PollFlags::IN)];
        let timeout = Timespec {
            tv_sec: SILENCE.as_secs().try_into().unwrap_or(5),
            tv_nsec: 0,
        };
        match poll(&mut fds, Some(&timeout)) {
            Ok(0) => Err(CameraError::Gone),
            Ok(_) | Err(Errno::INTR) => Ok(()),
            Err(_) => Err(CameraError::Gone),
        }
    }
}

impl Buffer {
    fn at(index: u32) -> Self {
        Self {
            index,
            kind: CAPTURE,
            memory: MMAP,
            ..Self::default()
        }
    }
}

/// Просить у драйвера YUYV цього розміру. Драйвер має право дати інше, тож дивимось, що вийшло.
fn shape(file: &File, (width, height): (u32, u32)) -> Result<(Picture, usize), Errno> {
    let mut format = Format {
        kind: CAPTURE,
        _pad: 0,
        width,
        height,
        pixelformat: YUYV,
        field: FIELD_NONE,
        bytesperline: 0,
        sizeimage: 0,
        colorspace: 0,
        private: 0,
        flags: 0,
        encoding: 0,
        quantization: 0,
        transfer: 0,
        rest: [0; 152],
    };
    // SAFETY: номер складено з розміру `Format`.
    unsafe { command(file, S_FMT, &mut format) }?;
    if format.pixelformat != YUYV || (format.width, format.height) != (width, height) {
        return Err(Errno::NODEV);
    }
    let mut parm = StreamParm {
        kind: CAPTURE,
        capability: 0,
        mode: 0,
        numerator: 1,
        denominator: FPS,
        rest: [0; 184],
    };
    // SAFETY: номер складено з розміру `StreamParm`.
    unsafe { command(file, S_PARM, &mut parm) }?;
    if parm.numerator == 0 || parm.denominator / parm.numerator < FPS_MIN {
        return Err(Errno::NODEV);
    }
    let picture = Picture {
        width,
        height,
        turn: 0,
    };
    let row = width as usize * 2;
    Ok((picture, (format.bytesperline as usize).max(row)))
}

/// YUYV (4:2:2) → I420: кольори двох сусідніх рядків усереднюються. Сторони парні ([`SIZES`]).
/// `None` — кадр коротший, ніж обіцяно.
fn to_i420(from: &[u8], stride: usize, picture: Picture, to: &mut Vec<u8>) -> Option<()> {
    let (width, height) = (picture.width as usize, picture.height as usize);
    let row = |y: usize| {
        let start = y.checked_mul(stride)?;
        from.get(start..)?.get(..width * 2)
    };
    for y in 0..height {
        to.extend(row(y)?.iter().step_by(2));
    }
    for color in [1, 3] {
        for y in (0..height).step_by(2) {
            let pairs = row(y)?.iter().zip(row(y + 1)?);
            to.extend(pairs.skip(color).step_by(4).map(|(a, b)| a.midpoint(*b)));
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_and_padding_end_up_in_their_planes() {
        let picture = Picture {
            width: 4,
            height: 2,
            turn: 0,
        };
        // Два рядки по два пікселі-пари: Y U Y V; у кінці рядка — запас драйвера.
        let from = [
            [1, 10, 2, 20, 3, 30, 4, 40, 99, 99],
            [5, 20, 6, 40, 7, 50, 8, 60, 99, 99],
        ];
        let mut to = Vec::new();
        to_i420(from.as_flattened(), 10, picture, &mut to).unwrap();
        assert_eq!(to, [1, 2, 3, 4, 5, 6, 7, 8, 15, 40, 30, 50]);
        assert!(to_i420(&from.as_flattened()[..17], 10, picture, &mut to).is_none());
        assert!(to_i420(&[], 10, picture, &mut to).is_none());
    }

    /// Номери — як у `videodev2.h` (x86-64): помилка в розмірі структури тихо дала б інший номер.
    #[test]
    fn requests_match_the_kernel_header() {
        let known = [
            (QUERYCAP, 0x8068_5600_u32),
            (S_FMT, 0xc0d0_5605),
            (REQBUFS, 0xc014_5608),
            (QUERYBUF, 0xc058_5609),
            (QBUF, 0xc058_560f),
            (DQBUF, 0xc058_5611),
            (STREAMON, 0x4004_5612),
            (S_PARM, 0xc0cc_5616),
        ];
        for (ours, theirs) in known {
            assert_eq!(ours as u32, theirs);
        }
    }

    /// Наживо — лише коли попросили: вмикає камеру. `KG_CAMERA=1 cargo test … -- --ignored`.
    #[test]
    #[ignore = "needs a camera and turns it on"]
    fn real_camera_gives_frames() {
        let mut camera = Camera::open().unwrap();
        let (mut cell, mut whole) = (Vec::new(), 0);
        let started = std::time::Instant::now();
        while started.elapsed() < Duration::from_secs(2) {
            whole += u32::from(camera.frame(&mut cell).unwrap());
        }
        let (picture, [luma, ..]) = Picture::read(&cell).unwrap();
        let (low, high) = (luma.iter().min(), luma.iter().max());
        println!("{picture:?}: {whole} frames in 2 s, luma {low:?}..{high:?}");
        assert!(whole >= 30, "{whole}");
    }
}
