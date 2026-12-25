//! [`Host`] на Linux: каталог даних `kg-platform-linux`.

use std::fmt;
use std::path::PathBuf;

use kg_crypto::{Entropy, HEADER_LEN, OsEntropy};
use kg_platform::{BootTime, HardwareCells, HardwareKey, NoHardwareCells, NoHardwareKey};
use kg_platform_linux::{DataDir, DataDirError, Replaced, TpmCells, TpmKey, boot_time};
use kg_store::{FileDevice, StoreError};

use crate::{Host, HostError, SmallFile, VaultError};

/// Каталог даних користувача.
pub struct LinuxHost {
    dir: DataDir,
    chip: Option<(TpmKey, TpmCells)>,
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
        let chip = Some((TpmKey::default(), TpmCells::default()));
        Self { dir, chip }
    }

    /// Те саме, але чипа не чіпати: для сховищ, які видалять руками. Місце в чипі лишилось би
    /// зайнятим, а на справжнє сховище його б уже не вистачило (`AUDIT.md` P18).
    #[must_use]
    pub fn without_chip(dir: DataDir) -> Self {
        Self { dir, chip: None }
    }

    /// Те саме з іншим чипом: емулятор у перевірках.
    #[must_use]
    pub fn with_chip_at(dir: DataDir, device: PathBuf) -> Self {
        let chip = Some((TpmKey::at(device.clone()), TpmCells::at(device)));
        Self { dir, chip }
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
        SmallFile::LockLook => kg_platform_linux::SmallFile::LockLook,
    }
}

impl Host for LinuxHost {
    type Device = FileDevice;

    fn hardware_key(&self) -> &dyn HardwareKey {
        match &self.chip {
            Some((key, _)) => key,
            None => &NoHardwareKey,
        }
    }

    fn cells(&self) -> &dyn HardwareCells {
        match &self.chip {
            Some((_, cells)) => cells,
            None => &NoHardwareCells,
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

    fn replace_lock_look(&self, bytes: &[u8]) -> Result<(), HostError> {
        let replaced = self.dir.replace_small(small(SmallFile::LockLook), bytes);
        replaced.map(|_| ()).map_err(error)
    }

    fn remove_lock_look(&self) -> Result<(), HostError> {
        let removed = self.dir.remove_small(small(SmallFile::LockLook));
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
