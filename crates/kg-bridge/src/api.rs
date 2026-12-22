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
    /// Зв'язок із Telegram змінився.
    pub link: Option<LinkState>,
    /// Що питає вхід у Telegram.
    pub login: Option<LoginInfo>,
    /// Крок входу чи вихід не вдався.
    pub login_refused: Option<LoginRefusedInfo>,
    /// Вхід є: ім'я власника акаунта.
    pub account: Option<String>,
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
    /// Старе сховище стерто, але на диску міг лишитись його зашифрований слід.
    pub header_left: bool,
}

/// Екран блокування.
#[derive(Clone, Copy)]
pub struct LockInfo {
    /// Скільки чекати до першої спроби, мс.
    pub wait_ms: u32,
    /// Сховище вже ніхто не відкриє: лишається почати спочатку.
    pub dead: bool,
    /// Стирання, про яке просили, не вдалось.
    pub not_erased: bool,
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
    /// Файлова система тримає старі копії змінених файлів.
    pub keeps_old: bool,
}

/// Те саме, що `kg_ipc::Link`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkState {
    /// З'єднання немає, і ядро його не шукає.
    Off,
    /// Шукає.
    Connecting,
    /// Є.
    Online,
}

/// Крок входу в Telegram. Поля, яких крок не має, — нулі й порожнє.
#[derive(Clone)]
pub struct LoginInfo {
    /// Який саме.
    pub step: LoginStepKind,
    /// QR-код: сторона в модулях.
    pub qr_side: u8,
    /// QR-код: модулі рядками, від старшого біта; 1 — темний.
    pub qr_modules: Vec<u8>,
    /// Код: де його шукати.
    pub via: CodeVia,
    /// Код: скільки в ньому знаків; 0 — невідомо.
    pub digits: u8,
    /// Код: через скільки секунд можна просити інший спосіб; `None` — не можна.
    pub resend_after: Option<u32>,
    /// Підказка до коду чи хмарного пароля.
    pub hint: String,
}

/// Різновид [`LoginInfo`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoginStepKind {
    /// Номер телефону чи QR-код.
    Phone,
    /// QR-код для телефону з Telegram.
    Qr,
    /// Код.
    Code,
    /// Хмарний пароль.
    Password,
}

/// Те саме, що `kg_ipc::CodeVia`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeVia {
    /// Повідомлення в Telegram на іншому пристрої.
    App,
    /// SMS.
    Sms,
    /// Дзвінок, код продиктують.
    Call,
    /// Пропущений дзвінок: код — останні цифри номера.
    MissedCall,
    /// Лист.
    Email,
    /// Анонімний номер Fragment.
    Fragment,
    /// Слово чи фраза з SMS.
    Words,
}

/// Відмова під час входу чи виходу.
#[derive(Clone, Copy)]
pub struct LoginRefusedInfo {
    /// Причина.
    pub why: LoginRefusedWhy,
    /// Скільки секунд просить чекати сервер; 0 — нічого не каже.
    pub wait: u32,
}

/// Те саме, що `kg_ipc::LoginRefusal`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoginRefusedWhy {
    /// Номер з помилкою.
    Phone,
    /// Номер заблоковано.
    Banned,
    /// Код не той.
    Code,
    /// Код застарів.
    CodeExpired,
    /// Хмарний пароль не той.
    Password,
    /// Забагато спроб.
    TooMany,
    /// Акаунта з таким номером немає.
    NoAccount,
    /// Цей вхід можливий лише в офіційному застосунку.
    OfficialOnly,
    /// Сервер не відповідає.
    Offline,
    /// Сеанс завершено з іншого пристрою.
    SignedOut,
    /// Збірка без `api_id`.
    NoApiId,
    /// Інше.
    Failed,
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

/// Стерти сховище, якого вже не відкрити, і почати спочатку.
#[frb(sync)]
pub fn start_over() {
    send(&kg_ipc::ToCore::StartOver);
}

/// Увійти в Telegram за номером. `false` — задовгий: ядру нічого не надіслано.
#[frb(sync)]
pub fn login_phone(phone: String) -> bool {
    send(&kg_ipc::ToCore::Phone(&phone))
}

/// Увійти за QR-кодом.
#[frb(sync)]
pub fn login_qr() {
    send(&kg_ipc::ToCore::Qr);
}

/// Код. `false` — як у [`login_phone`].
#[frb(sync)]
pub fn login_code(code: String) -> bool {
    send(&kg_ipc::ToCore::Code(&code))
}

/// Хмарний пароль. `false` — як у [`login_phone`].
#[frb(sync)]
pub fn login_password(password: String) -> bool {
    send(&kg_ipc::ToCore::CloudPassword(&password))
}

/// Надіслати код іншим способом.
#[frb(sync)]
pub fn login_resend() {
    send(&kg_ipc::ToCore::Resend);
}

/// Назад до вибору способу входу.
#[frb(sync)]
pub fn login_back() {
    send(&kg_ipc::ToCore::Back);
}

/// Вийти з акаунта Telegram.
#[frb(sync)]
pub fn log_out() {
    send(&kg_ipc::ToCore::LogOut);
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
