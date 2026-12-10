use core::fmt;

/// Помилка криптографії. Без полів: ні байтів, ні довжин, ні тексту помилок бібліотек
/// (інваріант 8). Помилки `argon2` і `getrandom` не загортаються, а відображаються на ці варіанти.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CryptoError {
    /// Параметри Argon2id поза межами формату — заголовок підроблено чи пошкоджено.
    ParamsOutOfBounds,
    /// Не вистачило пам'яті на Argon2id.
    OutOfMemory,
    /// ОС не дала потоків для доріжок Argon2id (`RLIMIT_NPROC`, пісочниця).
    Threads,
    /// Пароль довший за [`crate::MAX_PASSWORD_LEN`].
    PasswordTooLong,
    /// ОС не дала випадкових байтів.
    Entropy,
    /// Дані не мають форми формату: довжина, поля чи їх узгодженість.
    Malformed,
    /// AEAD відкинув дані: інший ключ, або дані змінено.
    Unauthentic,
    /// Більше за межу формату.
    TooLarge,
    /// Буфер викликача не тієї довжини.
    WrongLength,
    /// Не той порядок викликів: чанк поза файлом чи запис після останнього.
    OutOfOrder,
    /// Версія формату, якої цей код не знає: файл від новішої версії чи пошкоджений.
    UnsupportedVersion,
    /// Перець не відповідає виду з префікса заголовка (`AUDIT.md` S10).
    PepperMismatch,
    /// Жоден слот заголовка не відкрився: пароль не той.
    NoMatchingSlot,
    /// У `keyring.bin` немає місця.
    KeyringFull,
}

impl fmt::Display for CryptoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::ParamsOutOfBounds => "argon2id parameters are out of bounds",
            Self::OutOfMemory => "not enough memory for argon2id",
            Self::Threads => "the os gave no threads for argon2id",
            Self::PasswordTooLong => "password is too long",
            Self::Entropy => "the os gave no random bytes",
            Self::Malformed => "data does not match the format",
            Self::Unauthentic => "authentication failed",
            Self::TooLarge => "data is larger than the format allows",
            Self::WrongLength => "buffer has the wrong length",
            Self::OutOfOrder => "call out of order",
            Self::UnsupportedVersion => "unsupported format version",
            Self::PepperMismatch => "hardware pepper does not match the header",
            Self::NoMatchingSlot => "no slot opened",
            Self::KeyringFull => "keyring is full",
        })
    }
}

impl std::error::Error for CryptoError {}
