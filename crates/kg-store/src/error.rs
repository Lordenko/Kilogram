//! Помилки сховища — коди без тексту (інваріант 8).

use std::fmt;

use kg_crypto::CryptoError;
use kg_secmem::SecMemError;

use crate::container::DeviceError;

/// Яка перевірка збірки SQLCipher не пройшла ([`crate::check_build`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum BuildCheck {
    /// Не вдалося відкрити пробне з'єднання в пам'яті.
    Probe,
    /// Версія SQLCipher не та, що перевірена.
    CipherVersion,
    /// Криптопровайдер не OpenSSL або не вендорений (версія не та).
    Provider,
    /// Прапорці збірки (`PRAGMA compile_options`) не ті: немає `.cargo/config.toml`.
    CompileOptions,
    /// `cipher_memory_security` не ввімкнувся.
    MemorySecurity,
    /// Журнал SQLCipher не вирізано зі збірки (`SQLCIPHER_OMIT_LOG`).
    Log,
}

/// Помилка контейнера ([`crate::Container`]). Ні смуги, ні номерів блоків тут немає: смуга —
/// це глибина прихованого профілю (`AUDIT.md` S20).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ContainerError {
    /// Файл чи розмір не тієї форми: менше за 1 ГіБ, не ціле число ГіБ.
    Geometry,
    /// Цим ключем у цій смузі не відкрився жоден суперблок.
    NoVolume,
    /// Формат від новішої версії застосунку.
    Newer,
    /// Дані відкрились, але не складаються: пошкодження чи баг, а не обірваний запис.
    Damaged,
    /// Місця якорів нового профілю зайняті: йому потрібен інший MK.
    AnchorsTaken,
    /// Ділянка вже належить іншому об'єкту.
    Overlap,
    /// У смузі немає місця.
    NoSpace,
    /// Місце є, але надто подрібнене для суперблока.
    ExtentLimit,
    /// Зайняте в смузі ще не оголошено повністю ([`crate::Container::allow_alloc`]).
    NotReady,
    /// Розміщення вже дозволено: чуже місце могло стати своїм.
    AlreadyAllocating,
    /// Зсув, довжина чи номер тому поза межами.
    OutOfRange,
    /// Попередній запис не дійшов до диска: контейнер треба закрити й відкрити знову.
    Poisoned,
}

/// Помилка сховища.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum StoreError {
    /// SQLCipher зібрано не так, як треба: база не відкривається.
    Build(BuildCheck),
    /// Ключ не підходить або файл — не наша база.
    Unauthentic,
    /// Схема бази новіша за цей застосунок.
    NewerSchema,
    /// Міграція до версії `step` не вдалася; база лишилась на попередній.
    Migration {
        /// Номер версії, до якої мігрували.
        step: u32,
    },
    /// Відповідь SQLite не та, що чекали (журнал, контрольна точка).
    Unexpected,
    /// База не закрилась: ключ лишився в пам'яті SQLCipher.
    NotClosed,
    /// Помилка SQLite: розширений код результату.
    Sqlite {
        /// `sqlite3_extended_errcode`.
        extended: i32,
    },
    /// Помилка поза SQLite (переповнення, тип значення) — без тексту.
    Other,
    /// Немає місця для ключа в заблокованій пам'яті.
    SecMem(SecMemError),
    /// У keyring немає ключа простору імен.
    NoNamespaceKey,
    /// Кільця ключів секретних чатів не відкрито.
    NoRing,
    /// Криптографія: значення простору імен задовге чи не відкрилось цим ключем у цьому
    /// просторі; ОС не дала випадкових байтів.
    Crypto(CryptoError),
    /// Базу цього тома вже відкрито.
    AlreadyOpen,
    /// База відкрилась, але її вміст пошкоджено.
    Corrupt,
    /// SQLite не прийняла VFS контейнера.
    Vfs,
    /// Такого медіа немає.
    NoMedia,
    /// Контейнер.
    Container(ContainerError),
    /// Пристрій під контейнером.
    Device(DeviceError),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Build(c) => write!(f, "sqlcipher build check failed: {c:?}"),
            Self::Unauthentic => f.write_str("wrong key or not a database"),
            Self::NewerSchema => f.write_str("database schema is newer than this build"),
            Self::Migration { step } => write!(f, "migration to version {step} failed"),
            Self::Unexpected => f.write_str("unexpected sqlite response"),
            Self::NotClosed => f.write_str("database did not close"),
            Self::Sqlite { extended } => write!(f, "sqlite error {extended}"),
            Self::Other => f.write_str("storage error"),
            Self::SecMem(e) => e.fmt(f),
            Self::NoNamespaceKey => f.write_str("no key for the namespace"),
            Self::NoRing => f.write_str("the ring of secret chats is not open"),
            Self::Crypto(e) => write!(f, "cryptography: {e}"),
            Self::AlreadyOpen => f.write_str("database is already open"),
            Self::Corrupt => f.write_str("database is corrupt"),
            Self::Vfs => f.write_str("sqlite refused the container vfs"),
            Self::NoMedia => f.write_str("no such media"),
            Self::Container(e) => write!(f, "container: {e:?}"),
            Self::Device(e) => write!(f, "container device: {:?} failed ({})", e.op, e.code),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<ContainerError> for StoreError {
    fn from(e: ContainerError) -> Self {
        Self::Container(e)
    }
}

impl From<DeviceError> for StoreError {
    fn from(e: DeviceError) -> Self {
        Self::Device(e)
    }
}

impl From<SecMemError> for StoreError {
    fn from(e: SecMemError) -> Self {
        Self::SecMem(e)
    }
}

/// Без тексту: `rusqlite::Error` несе SQL і повідомлення SQLite, а вони лишаються тут.
impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> Self {
        match e.sqlite_error() {
            Some(s) if s.code == rusqlite::ErrorCode::NotADatabase => Self::Unauthentic,
            Some(s) => Self::Sqlite {
                extended: s.extended_code,
            },
            None => Self::Other,
        }
    }
}
