//! Трейти платформного шару Kilogram: що ядро чекає від ОС, без жодної ОС усередині.
//! Реалізації — у `kg-platform-linux`, `kg-platform-android` і `kg-platform-windows`
//! (`ARCHITECTURE.md` §3, §11).

#![forbid(unsafe_code)]

use std::fmt;

/// Довжина перцю `H_hw`: HMAC-SHA256.
pub const PEPPER_LEN: usize = 32;

/// Довжина `P` — результату Argon2id, з якого залізо рахує перець.
pub const PASSWORD_HASH_LEN: usize = 32;

/// Звідки апаратний перець `H_hw` (`ARCHITECTURE.md` §4).
///
/// Код виду лежить у відкритому префіксі заголовка v1 (`ARCHITECTURE.md` §4.1) і
/// фіксується при створенні сховища (`AUDIT.md` S5). Тому числа не змінюються ніколи:
/// новий вид отримує новий код, а старий код не перевикористовується.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PepperKind {
    /// Апаратного ключа немає: `H_hw` порожній, параметри Argon2id вищі.
    None,
    /// TPM 2.0 на Linux; доступ дає група `tss`.
    Tpm2,
    /// Android Keystore: StrongBox, інакше TEE.
    AndroidKeystore,
    /// Windows: TPM через Platform Crypto Provider.
    WindowsPcp,
}

impl PepperKind {
    /// Код для префікса заголовка.
    pub const fn code(self) -> u8 {
        match self {
            Self::None => 0,
            Self::Tpm2 => 1,
            Self::AndroidKeystore => 2,
            Self::WindowsPcp => 3,
        }
    }

    /// Вид за кодом із префікса. Невідомий код — `None` у сенсі `Option`: заголовок
    /// від новішої версії чи пошкоджений, і вгадувати тут не можна.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::None),
            1 => Some(Self::Tpm2),
            2 => Some(Self::AndroidKeystore),
            3 => Some(Self::WindowsPcp),
            _ => None,
        }
    }
}

/// Помилка апаратного ключа. Подробиць від ОС тут немає навмисно: помилка може
/// потрапити в журнал, а журнал не повинен описувати пристрій (інваріант 8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HardwareKeyError {
    /// Ключа немає або до нього немає доступу (наприклад, користувач не в групі `tss`).
    Unavailable,
    /// Залізо відмовило в операції.
    Failed,
}

impl fmt::Display for HardwareKeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unavailable => "hardware key unavailable",
            Self::Failed => "hardware key operation failed",
        })
    }
}

impl std::error::Error for HardwareKeyError {}

/// Апаратний ключ `K_hw`: перець `H_hw = HMAC(K_hw, P)` рахує залізо, і `K_hw`
/// назовні не виходить ніколи (`ARCHITECTURE.md` §4, інваріант 2).
///
/// Один `K_hw` служить усім слотам заголовка, тож ротувати його не можна, поки є слоти,
/// яких основний профіль не знає: прихованих без їхніх паролів не переобгорнути
/// (`AUDIT.md` S5).
///
/// Реалізація не тримає копій `p` чи перцю і не має `Debug` чи `Clone` на полях із
/// секретами (дескриптор TPM з auth value, розгорнутий `s_hw` на Windows): `p` — уже
/// похідне пароля (інваріант 3).
pub trait HardwareKey {
    /// Вид ключа. Сховище звіряє його з видом у префіксі заголовка, і розбіжність —
    /// помилка, а не спроба без перцю.
    fn kind(&self) -> PepperKind;

    /// Пише в `out` перець для `p`. Викликають лише для сховища, вид якого не
    /// [`PepperKind::None`]: «перцю немає» — властивість сховища, записана при створенні,
    /// а не відповідь заліза. Тому збій — лише `Err`, і розблокування на ньому
    /// зупиняється; тихо дати «без перцю» реалізація не може (`AUDIT.md` S10).
    fn pepper(
        &self,
        p: &[u8; PASSWORD_HASH_LEN],
        out: &mut [u8; PEPPER_LEN],
    ) -> Result<(), HardwareKeyError>;

    /// Знищує `K_hw`: стирання починається саме з цього (інваріант 5). Збій тут не
    /// зупиняє стирання слотів і файлів — викликач іде далі й лише повідомляє про нього.
    fn destroy(&self) -> Result<(), HardwareKeyError>;
}

/// Час від завантаження системи: затримка спроб пароля не залежить від переведення годинника.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BootTime {
    /// Яке це завантаження: після перезавантаження — інше.
    pub boot: [u8; 16],
    /// Мілісекунди від нього, разом зі сном.
    pub millis: u64,
}

/// Чому ядро блокується (інваріант 4). Платформний шар лише повідомляє тригер, а
/// вирішує й виконує блокування `kg-vault` і ядро (`ARCHITECTURE.md` §1.5).
///
/// Тригери ведуть лише в бік «заблокувати»: подія «розблоковано» від ОС чи «прокинувся» ядро
/// не розблоковує — розблоковує лише пароль.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum LockTrigger {
    /// Бездіяльність: таймер ядра без пінгів активності від UI.
    Idle,
    /// ОС заблокувала сесію (logind `Lock`, екран блокування Android і Windows).
    SessionLocked,
    /// Система засинає (logind `PrepareForSleep`).
    Sleep,
    /// Вимкнено екран.
    ScreenOff,
    /// Вікно згорнуте чи застосунок пішов у фон.
    Backgrounded,
    /// Користувач заблокував сам чи закрив вікно.
    User,
    /// UI-процес зник, завис чи порушив протокол: показувати дані вже нікому, а чому він зник —
    /// невідомо.
    UiLost,
    /// Паніка: `kilogram --panic`, сигнал під `bind` Hyprland.
    Panic,
    /// Обірвалось стеження за ОС (розрив з'єднання з logind посеред сесії): поки воно не
    /// відновиться, блокування ОС і сон не помітити, тож — блокування одразу (рішення
    /// власника 10/12/2026).
    MonitorLost,
}

/// Пристрій без апаратного ключа: Linux без TPM чи без доступу до нього
/// (`ARCHITECTURE.md` §1.5). Перцю немає, тож [`HardwareKey::pepper`] — завжди
/// `Unavailable`; стирати нічого.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoHardwareKey;

impl HardwareKey for NoHardwareKey {
    fn kind(&self) -> PepperKind {
        PepperKind::None
    }

    fn pepper(
        &self,
        _p: &[u8; PASSWORD_HASH_LEN],
        _out: &mut [u8; PEPPER_LEN],
    ) -> Result<(), HardwareKeyError> {
        Err(HardwareKeyError::Unavailable)
    }

    fn destroy(&self) -> Result<(), HardwareKeyError> {
        Ok(())
    }
}

/// Довжина однієї комірки [`HardwareCells`].
pub const CELL_LEN: usize = 32;

/// Скільки комірок на встановлення: 0 — основний профіль, 1–8 — приховані за глибиною. Решта — про
/// запас: інша кількість — це нове місце в чипі.
pub const CELLS: usize = 16;

/// Усі комірки разом.
pub const CELLS_LEN: usize = CELLS * CELL_LEN;

/// Чиї комірки.
#[derive(Clone, Copy)]
pub struct CellsKey<'a> {
    /// Звідки береться місце. Не секрет: стерти комірки треба вміти й заблокованим.
    pub place: &'a [u8; 32],
    /// Пароль до них — випадковий, ніколи не похідний від пароля людини (`AUDIT.md` S61).
    pub auth: &'a [u8; CELL_LEN],
}

/// Чому комірок не прочитати чи не записати.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellsError {
    /// Немає чипа або доступу до нього. Чи цілі самі комірки, невідомо.
    Unavailable,
    /// Чип є, а комірок немає: їх стерто — тут, чужою програмою чи скиданням чипа.
    Gone,
    /// На їхньому місці чуже: його не чіпати.
    Foreign,
    /// Чип є, а вільного місця в ньому немає.
    Full,
    /// Чип відмовив; наступна спроба може вдатись.
    Failed,
}

impl fmt::Display for CellsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unavailable => "hardware cells unavailable",
            Self::Gone => "hardware cells gone",
            Self::Foreign => "hardware cells taken",
            Self::Full => "no room for hardware cells",
            Self::Failed => "hardware cells operation failed",
        })
    }
}

impl std::error::Error for CellsError {}

/// Комірки поза диском, які вміють забути: перезаписаного значення вже не прочитати, хоч би скільки
/// старих копій диска лишилось (інваріант 16б).
///
/// Одне місце на все встановлення, а не по одному на профіль: інакше їхня кількість видала б
/// прихований.
pub trait HardwareCells {
    /// Займає місце під усі комірки й записує в них `noise`.
    ///
    /// # Errors
    /// [`CellsError::Foreign`] — воно зайняте, [`CellsError::Full`] — чип заповнено.
    fn create(&self, key: CellsKey<'_>, noise: &[u8; CELLS_LEN]) -> Result<(), CellsError>;

    /// Читає комірку.
    ///
    /// # Errors
    /// [`CellsError`].
    fn read(&self, key: CellsKey<'_>, cell: u8, out: &mut [u8; CELL_LEN])
    -> Result<(), CellsError>;

    /// Замінює значення комірки: попереднього більше немає.
    ///
    /// # Errors
    /// [`CellsError`]; після [`CellsError::Failed`] діє старе або нове.
    fn write(&self, key: CellsKey<'_>, cell: u8, value: &[u8; CELL_LEN]) -> Result<(), CellsError>;

    /// Стирає всі комірки цього місця. Немає їх чи самого чипа — не помилка. Чужого не чіпає.
    ///
    /// # Errors
    /// [`CellsError`].
    fn destroy(&self, place: &[u8; 32]) -> Result<(), CellsError>;
}

/// Пристрій без таких комірок.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoHardwareCells;

impl HardwareCells for NoHardwareCells {
    fn create(&self, _: CellsKey<'_>, _: &[u8; CELLS_LEN]) -> Result<(), CellsError> {
        Err(CellsError::Unavailable)
    }

    fn read(&self, _: CellsKey<'_>, _: u8, _: &mut [u8; CELL_LEN]) -> Result<(), CellsError> {
        Err(CellsError::Unavailable)
    }

    fn write(&self, _: CellsKey<'_>, _: u8, _: &[u8; CELL_LEN]) -> Result<(), CellsError> {
        Err(CellsError::Unavailable)
    }

    fn destroy(&self, _: &[u8; 32]) -> Result<(), CellsError> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [PepperKind; 4] = [
        PepperKind::None,
        PepperKind::Tpm2,
        PepperKind::AndroidKeystore,
        PepperKind::WindowsPcp,
    ];

    #[test]
    fn codes_are_frozen() {
        // Коди лежать у заголовках на пристроях: зміна числа робить сховище нечитабельним.
        let codes: Vec<u8> = ALL.iter().map(|k| k.code()).collect();
        assert_eq!(codes, [0, 1, 2, 3]);
    }

    #[test]
    fn code_round_trips() {
        for kind in ALL {
            assert_eq!(PepperKind::from_code(kind.code()), Some(kind));
        }
    }

    #[test]
    fn unknown_code_is_rejected() {
        for code in 4..=u8::MAX {
            assert_eq!(PepperKind::from_code(code), None);
        }
    }

    #[test]
    fn no_hardware_key_never_produces_a_pepper() {
        // «Без перцю» не може прийти як успіх: інакше сховище з перцем тихо
        // розблокувалося б без нього (AUDIT.md S10).
        let key = NoHardwareKey;
        let mut out = [0xA5; PEPPER_LEN];
        assert_eq!(key.kind(), PepperKind::None);
        assert_eq!(
            key.pepper(&[7; PASSWORD_HASH_LEN], &mut out),
            Err(HardwareKeyError::Unavailable)
        );
        assert_eq!(out, [0xA5; PEPPER_LEN]);
        assert_eq!(key.destroy(), Ok(()));
    }
}
