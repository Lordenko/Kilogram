//! Помилки — коди без тексту, шляхів і номерів слотів (інваріант 8, `AUDIT.md` S20).

use std::fmt;
use std::time::Duration;

use kg_crypto::CryptoError;
use kg_platform::{CellsError, HardwareKeyError};
use kg_secmem::SecMemError;
use kg_store::StoreError;

/// Файли сховища.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum HostError {
    /// Файл не тієї довжини.
    WrongLength,
    /// На місці файла — посилання чи щось інше.
    NotAFile,
    /// Контейнер уже є.
    Exists,
    /// Інша помилка ОС.
    Os(i32),
}

/// Чому пароль не підходить, ще до перевірки.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PasswordError {
    /// Порожній.
    Empty,
    /// Довший за межу Argon2id у нашому форматі.
    TooLong,
    /// Новий пароль коротший, ніж треба.
    TooShort {
        /// Скільки символів треба.
        min: usize,
    },
    /// У новому паролі — керівний, приватний чи ще не призначений символ: його не ввести на іншій
    /// клавіатурі, а нормалізація непризначеного може змінитись.
    Forbidden,
    /// Немає місця в заблокованій пам'яті.
    SecMem(SecMemError),
}

/// Помилка сховища ключів.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum VaultError {
    /// Сховища немає: перший запуск або стерто.
    NoVault,
    /// Сховище вже є.
    Exists,
    /// Надто багато невдач поспіль: наступна спроба — не раніше.
    Wait(Duration),
    /// Пароль не відкрив нічого.
    WrongPassword {
        /// Невдач стільки, що налаштування велить стерти все.
        erase: bool,
    },
    /// Новий пароль уже відкриває профіль, про який відкритий знає.
    PasswordInUse,
    /// Резервного профілю немає.
    NoReserve,
    /// Резервний профіль уже є: він один на встановлення (рішення власника 15/12/2026).
    ReserveExists,
    /// Спершу треба прибрати паролі-примуси: вони не знають про резервний профіль і стерли б і
    /// його.
    DuressExists,
    /// Так уміє лише основний профіль.
    NotMain,
    /// Більше слотів для паролів-примусів чи прихованих профілів немає.
    NoFreeSlot,
    /// Дію спинило блокування ([`crate::Halt`]): нічого не змінилось.
    Interrupted,
    /// Профіль цього сховища ще відкритий: друге відкриття зіпсувало б контейнер.
    AlreadyOpen,
    /// Пароль не підходить за формою.
    Password(PasswordError),
    /// Записане новішою версією застосунку.
    Newer,
    /// Заголовок чи вміст не складається: пошкодження.
    Damaged,
    /// База профілю, який уже працював, порожня: файли підмінено старішими (`AUDIT.md` S26).
    RolledBack,
    /// Розмір контейнера не з [`crate::GIB_LEVELS`].
    Size,
    /// Апаратний ключ.
    HardwareKey(HardwareKeyError),
    /// Комірки чипа з ключами секретних чатів.
    Chip(CellsError),
    /// Файли.
    Host(HostError),
    /// База й контейнер.
    Store(StoreError),
    /// Криптографія: пам'ять на Argon2id, потоки, ентропія.
    Crypto(CryptoError),
    /// Заблокована пам'ять.
    SecMem(SecMemError),
}

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongLength => f.write_str("a vault file has the wrong length"),
            Self::NotAFile => f.write_str("a vault file is not a regular file"),
            Self::Exists => f.write_str("a container already exists"),
            Self::Os(code) => write!(f, "vault files: errno {code}"),
        }
    }
}

impl fmt::Display for PasswordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("the password is empty"),
            Self::TooLong => f.write_str("the password is too long"),
            Self::TooShort { min } => write!(f, "the password needs at least {min} characters"),
            Self::Forbidden => f.write_str("the password has a character that cannot be used"),
            Self::SecMem(e) => e.fmt(f),
        }
    }
}

impl fmt::Display for VaultError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoVault => f.write_str("there is no vault"),
            Self::Exists => f.write_str("a vault already exists"),
            Self::Wait(_) => f.write_str("too many attempts"),
            Self::WrongPassword { .. } => f.write_str("wrong password"),
            Self::NoReserve => f.write_str("there is no reserve profile"),
            Self::ReserveExists => f.write_str("the reserve profile already exists"),
            Self::DuressExists => f.write_str("remove the duress passwords first"),
            Self::NotMain => f.write_str("not available in this profile"),
            Self::NoFreeSlot => f.write_str("no free slot is left"),
            Self::Interrupted => f.write_str("interrupted by a lock"),
            Self::AlreadyOpen => f.write_str("a profile is still open"),
            Self::PasswordInUse => f.write_str("the password is already in use"),
            Self::Password(e) => e.fmt(f),
            Self::Newer => f.write_str("the vault was written by a newer version"),
            Self::Damaged => f.write_str("the vault is damaged"),
            Self::RolledBack => f.write_str("the vault files were replaced with older ones"),
            Self::Size => f.write_str("unsupported container size"),
            Self::HardwareKey(e) => e.fmt(f),
            Self::Chip(e) => e.fmt(f),
            Self::Host(e) => e.fmt(f),
            Self::Store(e) => e.fmt(f),
            Self::Crypto(e) => e.fmt(f),
            Self::SecMem(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for HostError {}
impl std::error::Error for PasswordError {}
impl std::error::Error for VaultError {}

impl From<HostError> for VaultError {
    fn from(e: HostError) -> Self {
        Self::Host(e)
    }
}

impl From<PasswordError> for VaultError {
    fn from(e: PasswordError) -> Self {
        Self::Password(e)
    }
}

impl From<HardwareKeyError> for VaultError {
    fn from(e: HardwareKeyError) -> Self {
        Self::HardwareKey(e)
    }
}

impl From<StoreError> for VaultError {
    fn from(e: StoreError) -> Self {
        Self::Store(e)
    }
}

impl From<SecMemError> for VaultError {
    fn from(e: SecMemError) -> Self {
        Self::SecMem(e)
    }
}

impl From<SecMemError> for PasswordError {
    fn from(e: SecMemError) -> Self {
        Self::SecMem(e)
    }
}

/// Помилки розбору — не «криптографія»: заголовок чи keyring або новіші, або зіпсовані.
impl From<CryptoError> for VaultError {
    fn from(e: CryptoError) -> Self {
        match e {
            CryptoError::UnsupportedVersion => Self::Newer,
            CryptoError::Malformed | CryptoError::ParamsOutOfBounds | CryptoError::Unauthentic => {
                Self::Damaged
            }
            e => Self::Crypto(e),
        }
    }
}
