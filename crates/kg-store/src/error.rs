//! Помилки сховища — коди без тексту (інваріант 8).

use std::fmt;

use kg_crypto::CryptoError;
use kg_secmem::SecMemError;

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
    /// Файла бази немає ([`crate::Database::open`]).
    Missing,
    /// Файл на місці нової бази вже є ([`crate::Database::create`]).
    Exists,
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
    /// Значення простору імен: задовге, чи блоб не відкрився цим ключем у цьому просторі.
    Crypto(CryptoError),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Build(c) => write!(f, "sqlcipher build check failed: {c:?}"),
            Self::Unauthentic => f.write_str("wrong key or not a database"),
            Self::NewerSchema => f.write_str("database schema is newer than this build"),
            Self::Migration { step } => write!(f, "migration to version {step} failed"),
            Self::Missing => f.write_str("database file is missing"),
            Self::Exists => f.write_str("database file already exists"),
            Self::Unexpected => f.write_str("unexpected sqlite response"),
            Self::NotClosed => f.write_str("database did not close"),
            Self::Sqlite { extended } => write!(f, "sqlite error {extended}"),
            Self::Other => f.write_str("storage error"),
            Self::SecMem(e) => e.fmt(f),
            Self::NoNamespaceKey => f.write_str("no key for the namespace"),
            Self::Crypto(e) => write!(f, "namespace value: {e}"),
        }
    }
}

impl std::error::Error for StoreError {}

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
