//! Що сховищу потрібно від платформи.

use kg_crypto::{Entropy, HEADER_LEN};
use kg_platform::{BootTime, HardwareCells, HardwareKey};
use kg_store::{Device, StoreError};

use crate::{HostError, VaultError};

/// Малі файли каталогу даних (`ARCHITECTURE.md` §5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SmallFile {
    /// Заголовок зі слотами.
    Header,
    /// Лічильник спроб.
    Attempts,
    /// Кольори екрана блокування.
    LockLook,
}

/// Платформа очима сховища: каталог даних, годинник, апаратний ключ. Каталог тримає один процес.
pub trait Host {
    /// Пристрій під контейнером.
    type Device: Device + Send + 'static;

    /// Апаратний ключ.
    fn hardware_key(&self) -> &dyn HardwareKey;

    /// Комірки, що вміють забути: ключі секретних чатів.
    fn cells(&self) -> &dyn HardwareCells;

    /// Час від завантаження системи; `None` — його не дізнатись.
    fn boot_time(&self) -> Option<BootTime>;

    /// Джерело випадкових байтів.
    fn entropy(&self) -> Box<dyn Entropy + Send>;

    /// Читає файл у `out`; `false` — файла **немає**. Будь-яка інша причина — помилка: за «немає
    /// заголовка» сховище вважає контейнер мертвим.
    ///
    /// # Errors
    /// [`HostError`].
    fn read_small(&self, file: SmallFile, out: &mut [u8]) -> Result<bool, HostError>;

    /// Замінює заголовок атомарно: після збою — старий або новий. `false` — новий на місці, але
    /// старий затерти не вдалося.
    ///
    /// # Errors
    /// [`HostError`]: діє старий або новий заголовок.
    fn replace_header(&self, bytes: &[u8; HEADER_LEN]) -> Result<bool, HostError>;

    /// Замінює лічильник спроб атомарно.
    ///
    /// # Errors
    /// [`HostError`].
    fn replace_attempts(&self, bytes: &[u8]) -> Result<(), HostError>;

    /// Затирає й видаляє заголовок; немає його — не помилка. `false` — видалено, але якийсь зі
    /// старих затерти не вдалося.
    ///
    /// # Errors
    /// [`HostError`].
    fn remove_header(&self) -> Result<bool, HostError>;

    /// Видаляє лічильник спроб, якщо він є.
    ///
    /// # Errors
    /// [`HostError`].
    fn remove_attempts(&self) -> Result<(), HostError>;

    /// Замінює кольори екрана блокування атомарно.
    ///
    /// # Errors
    /// [`HostError`].
    fn replace_lock_look(&self, bytes: &[u8]) -> Result<(), HostError>;

    /// Видаляє кольори екрана блокування, якщо вони є.
    ///
    /// # Errors
    /// [`HostError`].
    fn remove_lock_look(&self) -> Result<(), HostError>;

    /// Створює контейнер: `fill` наповнює порожній пристрій, і лише цілий отримує ім'я.
    ///
    /// # Errors
    /// [`HostError::Exists`]; помилка `fill`.
    fn create_container(
        &self,
        fill: &mut dyn FnMut(&mut Self::Device) -> Result<(), StoreError>,
    ) -> Result<(), VaultError>;

    /// Відкриває контейнер; `None` — його немає.
    ///
    /// # Errors
    /// [`HostError`].
    fn open_container(&self) -> Result<Option<Self::Device>, HostError>;

    /// Видаляє контейнер, якщо він є.
    ///
    /// # Errors
    /// [`HostError`].
    fn remove_container(&self) -> Result<(), HostError>;
}
