//! Загартування процесу ядра: без core dump і без `ptrace` від процесів того самого
//! користувача (інваріант 3).

use std::fmt;

use rustix::process::{
    DumpableBehavior, Resource, Rlimit, dumpable_behavior, getrlimit, set_dumpable_behavior,
    setrlimit,
};

/// Чому загартування не вдалося. Ядро з ключами без нього не стартує: дамп після `abort`
/// чи `ptrace` сусіднього процесу дали б ключі на диск чи чужому коду.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum HardenError {
    /// `setrlimit(RLIMIT_CORE)` відмовив; код `errno`.
    CoreLimit(i32),
    /// `prctl(PR_SET_DUMPABLE)` відмовив; код `errno`.
    Dumpable(i32),
    /// Виклики пройшли, але перечитане значення інше: щось у процесі (бібліотека, LSM)
    /// скасувало заборону.
    NotApplied,
}

impl fmt::Display for HardenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CoreLimit(code) => write!(f, "cannot disable core dumps (errno {code})"),
            Self::Dumpable(code) => write!(f, "cannot clear the dumpable flag (errno {code})"),
            Self::NotApplied => f.write_str("process hardening did not take effect"),
        }
    }
}

impl std::error::Error for HardenError {}

/// Межа, за якої дампа не буде ні у файл, ні в програму з `core_pattern`. Де дампи вже заборонено
/// жорсткою межею 0 (`limits.conf`, `LimitCORE=0`), підняти її не можна, тож лишається 0: це слабше
/// лише проти `core_pattern` із `|`, а відмовлятись від запуску через чужу обережність не варто.
/// Лише syscall: кличе це й дочірній між `fork` і `execve`.
pub(crate) fn no_core() -> u64 {
    getrlimit(Resource::Core).maximum.unwrap_or(1).min(1)
}

/// Забороняє core dump і `ptrace` від інших процесів користувача. Кликати першим рядком
/// `main` ядра, до будь-якого ключа й до інших потоків.
///
/// Два засоби, бо кожен закриває не все (`AUDIT.md` S13):
/// - `RLIMIT_CORE` = 1/1 — без дампа у файл: байта на нього замало; підняти жорстку межу назад не
///   може й код у процесі. Саме 1, а не 0: з `core_pattern` через `|` (systemd-coredump) ядро ОС
///   на межу не зважає, крім цього одного числа (`AUDIT.md` P141). Дочірні її успадковують.
/// - `PR_SET_DUMPABLE(0)` — без дампа й через `core_pattern` з `|`; `/proc/<pid>/mem` і
///   `ptrace` лише для `CAP_SYS_PTRACE`. Але `execve` скидає прапорець, тож UI-процес
///   ставить його сам (`ARCHITECTURE.md` §1.5), а в чужих програм (FFmpeg, `pw-cat`) лишається
///   сама межа.
///
/// Обидва значення перечитуються: повернути `Ok` можна, лише якщо вони справді діють.
/// Повторний виклик безпечний.
pub fn harden_process() -> Result<(), HardenError> {
    let most = no_core();
    let none = Rlimit {
        current: Some(most),
        maximum: Some(most),
    };
    setrlimit(Resource::Core, none).map_err(|e| HardenError::CoreLimit(crate::os_code(e)))?;
    set_dumpable_behavior(DumpableBehavior::NotDumpable)
        .map_err(|e| HardenError::Dumpable(crate::os_code(e)))?;

    let limit = getrlimit(Resource::Core);
    let dumpable = dumpable_behavior().map_err(|e| HardenError::Dumpable(crate::os_code(e)))?;
    if limit.current != Some(most)
        || limit.maximum != Some(most)
        || dumpable != DumpableBehavior::NotDumpable
    {
        return Err(HardenError::NotApplied);
    }
    Ok(())
}

/// Чи трасують цей процес. `PR_SET_DUMPABLE(0)` не пускає нових, а того, хто встиг у вікні після
/// `execve`, не проганяє, тож питати — після [`harden_process`]. Не прочиталось — `true`.
#[must_use]
pub fn is_traced() -> bool {
    status_field("TracerPid:").as_deref() != Some("0")
}

/// Поле `/proc/self/status`; `None` — не прочитати, тобто й не підтвердити.
pub(crate) fn status_field(name: &str) -> Option<String> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let value = status.lines().find_map(|line| line.strip_prefix(name))?;
    Some(value.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hardening_takes_effect_and_is_idempotent() {
        // Тест міняє власний процес тестів: core dump і ptrace стануть недоступні решті
        // тестів цього бінаря — їм вони й не потрібні.
        harden_process().unwrap();
        harden_process().unwrap();
        let limit = getrlimit(Resource::Core);
        assert_eq!((limit.current, limit.maximum), (Some(1), Some(1)));
        assert_eq!(dumpable_behavior().unwrap(), DumpableBehavior::NotDumpable);
        // Дампи вимкнено ззовні жорсткою межею 0: підняти її не можна, і це не привід не стартувати.
        let zero = Rlimit {
            current: Some(0),
            maximum: Some(0),
        };
        setrlimit(Resource::Core, zero).unwrap();
        harden_process().unwrap();
        assert_eq!(getrlimit(Resource::Core).maximum, Some(0));
    }
}
