//! [`Host`] на Linux: каталог даних `kg-platform-linux`.

use std::fmt;

use kg_crypto::{Entropy, HEADER_LEN, OsEntropy};
use kg_platform::{BootTime, HardwareCells, HardwareKey, NoHardwareCells, NoHardwareKey};
use kg_platform_linux::{DataDir, DataDirError, Replaced, TpmCells, boot_time, hardware_key};
use kg_store::{FileDevice, StoreError};

use crate::{Host, HostError, SmallFile, VaultError};

/// Каталог даних користувача.
pub struct LinuxHost {
    dir: DataDir,
    hardware_key: NoHardwareKey,
    chip: bool,
}

impl fmt::Debug for LinuxHost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("LinuxHost(..)")
    }
}

impl LinuxHost {
    /// Бере відкритий каталог: його замок тримається, доки живе це значення.
    #[must_use]
    pub fn new(dir: DataDir) -> Self {
        Self {
            dir,
            hardware_key: hardware_key(),
            chip: true,
        }
    }

    /// Те саме, але чипа не чіпати: для сховищ, які видалять руками. Місце в чипі лишилось би
    /// зайнятим, а на справжнє сховище його б уже не вистачило (`AUDIT.md` P18).
    #[must_use]
    pub fn without_chip(dir: DataDir) -> Self {
        Self {
            chip: false,
            ..Self::new(dir)
        }
    }

    /// Каталог — для статусів у налаштуваннях.
    #[must_use]
    pub const fn dir(&self) -> &DataDir {
        &self.dir
    }
}

fn error(e: DataDirError) -> HostError {
    match e {
        DataDirError::WrongLength => HostError::WrongLength,
        DataDirError::NotADirectory => HostError::NotAFile,
        DataDirError::Exists => HostError::Exists,
        DataDirError::Os(code) => HostError::Os(code),
        // Решта — лише від відкриття каталогу, а він уже відкритий.
        _ => HostError::Os(0),
    }
}

const fn small(file: SmallFile) -> kg_platform_linux::SmallFile {
    match file {
        SmallFile::Header => kg_platform_linux::SmallFile::Header,
        SmallFile::Attempts => kg_platform_linux::SmallFile::Attempts,
    }
}

impl Host for LinuxHost {
    type Device = FileDevice;

    fn hardware_key(&self) -> &dyn HardwareKey {
        &self.hardware_key
    }

    fn cells(&self) -> &dyn HardwareCells {
        if self.chip {
            &TpmCells
        } else {
            &NoHardwareCells
        }
    }

    fn boot_time(&self) -> Option<BootTime> {
        boot_time()
    }

    fn entropy(&self) -> Box<dyn Entropy + Send> {
        Box::new(OsEntropy)
    }

    fn read_small(&self, file: SmallFile, out: &mut [u8]) -> Result<bool, HostError> {
        self.dir.read_small(small(file), out).map_err(error)
    }

    fn replace_header(&self, bytes: &[u8; HEADER_LEN]) -> Result<bool, HostError> {
        let replaced = self.dir.replace_small(small(SmallFile::Header), bytes);
        Ok(replaced.map_err(error)? == Replaced::OldWiped)
    }

    fn replace_attempts(&self, bytes: &[u8]) -> Result<(), HostError> {
        let replaced = self.dir.replace_small(small(SmallFile::Attempts), bytes);
        replaced.map(|_| ()).map_err(error)
    }

    fn remove_header(&self) -> Result<bool, HostError> {
        let removed = self.dir.remove_small(small(SmallFile::Header));
        Ok(removed.map_err(error)? == Replaced::OldWiped)
    }

    fn remove_attempts(&self) -> Result<(), HostError> {
        let removed = self.dir.remove_small(small(SmallFile::Attempts));
        removed.map(|_| ()).map_err(error)
    }

    fn create_container(
        &self,
        fill: &mut dyn FnMut(&mut FileDevice) -> Result<(), StoreError>,
    ) -> Result<(), VaultError> {
        let new = self.dir.new_container().map_err(error)?;
        let file = new.file().try_clone();
        let file = file.map_err(|e| HostError::Os(e.raw_os_error().unwrap_or(0)))?;
        fill(&mut FileDevice::new(file))?;
        new.publish().map_err(error)?;
        Ok(())
    }

    fn open_container(&self) -> Result<Option<FileDevice>, HostError> {
        Ok(self
            .dir
            .open_container()
            .map_err(error)?
            .map(FileDevice::new))
    }

    fn remove_container(&self) -> Result<(), HostError> {
        self.dir.remove_container().map_err(error)
    }
}
