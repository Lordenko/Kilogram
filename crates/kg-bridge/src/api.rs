//! Що бачить Dart. Команди синхронні: кадр уже в сокеті, коли виклик повернувся, тож «вікно
//! закрито» встигає до виходу з процесу.
//!
//! Типи — без enum із даними: їх `flutter_rust_bridge` генерує лише разом із `freezed`. Функції —
//! лише `#[frb(sync)]`: решті потрібен пул потоків, якого в мосту немає (і `derive(Default)` теж).

use flutter_rust_bridge::frb;

use crate::frb_generated::StreamSink;

/// Одне повідомлення ядра: заповнене рівно одне поле.
#[derive(Clone)]
pub struct FromCore {
    /// Сховища немає.
    pub setup: Option<SetupInfo>,
    /// Екран блокування.
    pub lock: Option<LockInfo>,
    /// Профіль відкрито.
    pub session: Option<SessionInfo>,
    /// Створення триває.
    pub progress: Option<ProgressInfo>,
    /// Ядро відмовило.
    pub refused: Option<RefusedInfo>,
    /// Налаштування блокування, які діють тепер.
    pub lock_settings: Option<LockSettingsInfo>,
    /// Попередження змінились.
    pub warnings: Option<WarningsInfo>,
    /// Нотатка живої перевірки: лише збірка розробника.
    pub note: Option<String>,
}

/// Екран створення.
#[derive(Clone)]
pub struct SetupInfo {
    /// Найменша довжина нового пароля.
    pub min_chars: u32,
    /// Рекомендований розмір, ГіБ; 0 — не влазить жоден.
    pub suggested: u32,
    /// Розміри на вибір, ГіБ.
    pub sizes: Vec<u32>,
}

/// Екран блокування.
#[derive(Clone, Copy)]
pub struct LockInfo {
    /// Скільки чекати до першої спроби, мс.
    pub wait_ms: u32,
}

/// Відкритий профіль.
#[derive(Clone, Copy)]
pub struct SessionInfo {
    /// Невдалих спроб до цього входу.
    pub failed_before: u32,
    /// Налаштування «стерти після N» могло зникнути.
    pub erase_after_lost: bool,
    /// Налаштування блокування.
    pub lock: LockSettingsInfo,
    /// Попередження.
    pub warnings: WarningsInfo,
}

/// Те саме, що `kg_ipc::LockPrefs`.
#[derive(Clone, Copy)]
pub struct LockSettingsInfo {
    /// Суворий режим замість онлайн.
    pub strict: bool,
    /// Паніка стирає все.
    pub panic_erases: bool,
    /// Блокувати, щойно вікно втратило фокус.
    pub on_blur: bool,
    /// Хвилин без дій до блокування.
    pub idle_minutes: u8,
}

/// Те саме, що `kg_ipc::Status`: що на цьому пристрої слабше, ніж мало б бути.
#[derive(Clone, Copy)]
pub struct WarningsInfo {
    /// Файли застосунку може підмінити користувач без прав адміністратора.
    pub replaceable: bool,
    /// Ключі — у слабше захищеній пам'яті.
    pub weaker_memory: bool,
    /// У каталоги над даними може писати група.
    pub shared_parent: bool,
    /// Ядро ОС обмежує цей процес менше, ніж мало б.
    pub weaker_sandbox: bool,
    /// Про блокування екрана ніхто не скаже.
    pub lock_unseen: bool,
    /// Сон не чекає на блокування.
    pub sleep_unheld: bool,
}

/// Скільки сховища створено.
#[derive(Clone, Copy)]
pub struct ProgressInfo {
    /// Готово.
    pub done: u32,
    /// Усього.
    pub total: u32,
}

/// Відмова.
#[derive(Clone, Copy)]
pub struct RefusedInfo {
    /// Причина.
    pub why: RefusedWhy,
    /// Скільки чекати до наступної спроби, мс.
    pub wait_ms: u32,
}

/// Те саме, що `kg_ipc::Refusal`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefusedWhy {
    /// Пароль нічого не відкрив.
    WrongPassword,
    /// Зарано.
    TooEarly,
    /// Закороткий.
    TooShort,
    /// Задовгий.
    TooLong,
    /// Недозволений символ.
    Forbidden,
    /// Сховище пошкоджене.
    Damaged,
    /// Сховище новішої версії.
    Newer,
    /// Файли замінено старішими.
    RolledBack,
    /// Немає місця.
    NoSpace,
    /// Інше.
    Failed,
}

/// Забирає канал до ядра й починає читати. Кликати раз на процес: удруге потік одразу
/// закінчиться, як і тоді, коли `fd` — не канал до ядра. Кінець потоку — ядра більше немає.
#[frb(sync)]
pub fn connect(fd: i32, sink: StreamSink<FromCore>) {
    #[cfg(target_os = "linux")]
    crate::client::connect(fd, sink);
    // На Android і Windows каналу ще немає (фази 4 і 5).
    #[cfg(not(target_os = "linux"))]
    drop((fd, sink));
}

/// Створити сховище. `false` — пароль задовгий: ядру нічого не надіслано, відповіді не буде.
#[frb(sync)]
pub fn create(gib: u32, password: String) -> bool {
    send(&kg_ipc::ToCore::Create {
        gib,
        password: &password,
    })
}

/// Перевірити пароль. `false` — як у [`create`].
#[frb(sync)]
pub fn unlock(password: String) -> bool {
    send(&kg_ipc::ToCore::Unlock {
        password: &password,
    })
}

/// Власникові показано, скільки спроб не вдалося: наступний вхід про них уже не скаже.
#[frb(sync)]
pub fn seen() {
    send(&kg_ipc::ToCore::Seen);
}

/// Змінити налаштування блокування. Відповідь — `lock_settings`.
#[frb(sync)]
pub fn set_lock(settings: LockSettingsInfo) {
    send(&kg_ipc::ToCore::SetLock(kg_ipc::LockPrefs {
        strict: settings.strict,
        panic_erases: settings.panic_erases,
        on_blur: settings.on_blur,
        idle_minutes: settings.idle_minutes,
    }));
}

/// Користувач щось зробив у вікні.
#[frb(sync)]
pub fn active() {
    send(&kg_ipc::ToCore::Active);
}

/// Вікно втратило фокус чи згорнуте.
#[frb(sync)]
pub fn blurred() {
    send(&kg_ipc::ToCore::Blurred);
}

/// Заблокувати зараз.
#[frb(sync)]
pub fn lock() {
    send(&kg_ipc::ToCore::Lock);
}

/// Вікно закрито.
#[frb(sync)]
pub fn bye() {
    send(&kg_ipc::ToCore::Bye);
}

/// Записати нотатку живої перевірки. У збірці без `dev` — нічого.
#[frb(sync)]
pub fn put_note(text: String) {
    #[cfg(feature = "dev")]
    send(&kg_ipc::ToCore::PutNote(&text));
    #[cfg(not(feature = "dev"))]
    drop(text);
}

fn send(message: &kg_ipc::ToCore<'_>) -> bool {
    #[cfg(target_os = "linux")]
    return crate::client::send(message);
    #[cfg(not(target_os = "linux"))]
    message.frame().is_ok()
}
