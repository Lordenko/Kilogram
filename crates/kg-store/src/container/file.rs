//! Пристрій-файл. Лише `std`: файл відкриває платформа (на Linux — `kg-platform-linux`, через
//! дескриптор каталогу), а сюди він приходить уже перевіреним.

use std::fmt;
use std::fs::File;
use std::io;

use super::{Device, DeviceError, DeviceOp};

/// Контейнер у файлі.
pub struct FileDevice(File);

// `Debug` у `File` друкує шлях, а в ньому — ім'я користувача (інваріант 8).
impl fmt::Debug for FileDevice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("FileDevice(..)")
    }
}

impl FileDevice {
    /// Файл мусить бути відкритий на читання й запис, без дозапису (`O_APPEND`).
    #[must_use]
    pub const fn new(file: File) -> Self {
        Self(file)
    }

    /// Файл назад: після наповнення його перейменовує платформа.
    #[must_use]
    pub fn into_inner(self) -> File {
        self.0
    }
}

impl Device for FileDevice {
    fn size(&self) -> Result<u64, DeviceError> {
        let metadata = self.0.metadata().map_err(error(DeviceOp::Size))?;
        Ok(metadata.len())
    }

    fn read_at(&self, offset: u64, out: &mut [u8]) -> Result<(), DeviceError> {
        read_exact_at(&self.0, offset, out).map_err(error(DeviceOp::Read))
    }

    fn write_at(&mut self, offset: u64, data: &[u8]) -> Result<(), DeviceError> {
        write_all_at(&self.0, offset, data).map_err(error(DeviceOp::Write))
    }

    fn sync(&mut self) -> Result<(), DeviceError> {
        // `fdatasync` фіксує й нову довжину, якщо без неї даних не прочитати.
        self.0.sync_data().map_err(error(DeviceOp::Sync))
    }

    fn set_len(&mut self, len: u64) -> Result<(), DeviceError> {
        self.0.set_len(len).map_err(error(DeviceOp::SetLen))
    }
}

fn error(op: DeviceOp) -> impl FnOnce(io::Error) -> DeviceError {
    move |e| DeviceError {
        op,
        code: e.raw_os_error().unwrap_or(0),
    }
}

#[cfg(unix)]
fn read_exact_at(file: &File, offset: u64, out: &mut [u8]) -> io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(file, out, offset)
}

#[cfg(unix)]
fn write_all_at(file: &File, offset: u64, data: &[u8]) -> io::Result<()> {
    std::os::unix::fs::FileExt::write_all_at(file, data, offset)
}

#[cfg(windows)]
fn read_exact_at(file: &File, mut offset: u64, mut out: &mut [u8]) -> io::Result<()> {
    while !out.is_empty() {
        match std::os::windows::fs::FileExt::seek_read(file, out, offset) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => {
                out = out.get_mut(n..).unwrap_or_default();
                offset = offset.saturating_add(n as u64);
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

#[cfg(windows)]
fn write_all_at(file: &File, mut offset: u64, mut data: &[u8]) -> io::Result<()> {
    while !data.is_empty() {
        match std::os::windows::fs::FileExt::seek_write(file, data, offset) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(n) => {
                data = data.get(n..).unwrap_or_default();
                offset = offset.saturating_add(n as u64);
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}
