/// Ядро очима UI-процесу: події від нього й команди до нього (`ARCHITECTURE.md` §2).
///
/// Екран задає ядро, а не навігація Dart: за межами цих подій UI про сховище нічого не знає
/// (інваріант 17). Тут немає й не може з'явитись нічого, що відрізняло б примус, прихований чи
/// основний профіль (інваріант 6): усе, що потрапило в UI, видно на екрані й у його пам'яті.
abstract interface class CoreClient {
  /// Події по порядку. Слухає один — корінь застосунку. Подія до підписки не губиться: першою
  /// приходить [CoreScreen], і до неї UI не показує нічого. Кінець потоку чи помилка — ядра
  /// більше немає.
  Stream<CoreEvent> get events;

  /// Створити сховище. Далі — [SetupProgress], потім екран від ядра або [SetupFailed].
  void createVault({required String password, required int gib});

  /// Перевірити пароль. Невдача — [UnlockFailed]; успіх окремої події не має: ядро вбиває
  /// процес екрана блокування й запускає новий.
  void unlock({required String password});

  /// Власник побачив [SessionScreen.failedAttempts]: наступний вхід про них уже не скаже.
  void failedAttemptsShown();

  /// Змінити налаштування блокування. Відповідь — [LockPrefsChanged]: екран показує лише її.
  void setLockPrefs(LockPrefs prefs);

  /// Користувач щось робить у вікні. Без цього ядро блокує профіль саме (інваріант 4).
  void userActive();

  /// Вікно втратило фокус або згорнуте. Чи блокувати — вирішує ядро.
  void windowBlurred();

  /// Записати нотатку живої перевірки; відповідь — [NoteChanged]. У release ядро й міст цього не
  /// вміють.
  void putNote(String text);

  /// Заблокувати зараз. Відповіді UI не дочекається: ядро його вб'є.
  void lock();

  /// Користувач закрив вікно: ядро теж завершується (рішення власника 22/12/2026, до фази 2).
  void close();
}

sealed class CoreEvent {
  const CoreEvent();
}

/// Який екран показувати. Замінює попередній разом з усім його станом.
sealed class CoreScreen extends CoreEvent {
  const CoreScreen();
}

/// Сховища немає: перший запуск або все стерто.
final class SetupScreen extends CoreScreen {
  const SetupScreen({
    required this.gibLevels,
    required this.suggestedGib,
    required this.minPasswordChars,
  });

  /// Розміри, які влазять на диск, від меншого (`GIB_LEVELS` у `kg-vault`). Порожньо — не
  /// влазить жоден.
  final List<int> gibLevels;

  /// Рекомендований із [gibLevels] (`suggested_gib`); `null`, лише коли той порожній.
  final int? suggestedGib;

  /// Найменша довжина нового пароля: залежить від апаратного ключа, а про нього знає ядро
  /// (`MIN_CHARS_WITHOUT_PEPPER` або `MIN_CHARS` у `kg-vault`).
  final int minPasswordChars;
}

/// Потрібен пароль.
final class LockScreen extends CoreScreen {
  const LockScreen({this.wait = Duration.zero});

  /// Скільки ще чекати до першої спроби: затримка переживає перезапуск процесу.
  final Duration wait;
}

/// Профіль відкрито.
final class SessionScreen extends CoreScreen {
  const SessionScreen({
    this.failedAttempts = 0,
    this.eraseAfterLost = false,
    this.lock = const LockPrefs(),
    this.warnings = const <SecurityWarning>{},
  });

  /// Скільки спроб не вдалося, відколи власник бачив це число востаннє
  /// (`Opened::failed_before`).
  final int failedAttempts;

  /// Налаштування «стерти після N невдач» могло зникнути (`Vault::erase_after_lost`).
  final bool eraseAfterLost;

  final LockPrefs lock;
  final Set<SecurityWarning> warnings;
}

/// Налаштування блокування, які тепер діють: власна зміна чи відмова ядра її записати.
final class LockPrefsChanged extends CoreEvent {
  const LockPrefsChanged(this.prefs);

  final LockPrefs prefs;
}

/// Попередження змінились, поки профіль відкрито.
final class WarningsChanged extends CoreEvent {
  const WarningsChanged(this.warnings);

  final Set<SecurityWarning> warnings;
}

/// Налаштування блокування профілю. Типові — ті самі, що в `LockSettings` (`kg-vault`).
final class LockPrefs {
  const LockPrefs({
    this.strict = false,
    this.panicErases = false,
    this.onBlur = false,
    this.idleMinutes = 5,
  });

  /// Після блокування не лишається нічого, навіть мережі.
  final bool strict;

  /// Паніка стирає сховище.
  final bool panicErases;

  /// Блокувати, щойно вікно втратило фокус.
  final bool onBlur;

  /// Хвилин без дій до блокування, від 1 до 60.
  final int idleMinutes;

  LockPrefs copyWith({
    bool? strict,
    bool? panicErases,
    bool? onBlur,
    int? idleMinutes,
  }) => LockPrefs(
    strict: strict ?? this.strict,
    panicErases: panicErases ?? this.panicErases,
    onBlur: onBlur ?? this.onBlur,
    idleMinutes: idleMinutes ?? this.idleMinutes,
  );
}

/// Що на цьому пристрої слабше, ніж мало б бути (`kg_ipc::Status`).
enum SecurityWarning {
  /// Файли застосунку може підмінити користувач без прав адміністратора (інваріант 12).
  replaceable,

  /// Ключі — без `memfd_secret`.
  weakerMemory,

  /// У каталоги над даними може писати група.
  sharedParent,

  /// Цей процес обмежено менше, ніж мало б (AUDIT.md S50).
  weakerSandbox,

  /// Про блокування екрана ядру ніхто не скаже.
  lockUnseen,

  /// Система не чекає з засинанням, доки ядро заблокується.
  sleepUnheld,
}

/// Нотатка живої перевірки, як її віддало ядро (`dev/note_panel.dart`).
final class NoteChanged extends CoreEvent {
  const NoteChanged(this.text);

  final String text;
}

/// Скільки сховища вже створено.
final class SetupProgress extends CoreEvent {
  const SetupProgress(this.fraction);

  /// Від 0 до 1.
  final double fraction;
}

/// Сховище не створено; екран той самий.
final class SetupFailed extends CoreEvent {
  const SetupFailed(this.reason);

  final SetupFailure reason;
}

enum SetupFailure {
  /// Ядро рахує символи після нормалізації, тож може не погодитися з підрахунком у полі.
  passwordTooShort,
  passwordTooLong,

  /// Символ, якого не ввести на іншій клавіатурі (`PasswordError::Forbidden`).
  passwordForbidden,
  noSpace,

  /// Решта — без подробиць (інваріант 8).
  other,
}

/// Спроба входу не вдалася; екран той самий.
final class UnlockFailed extends CoreEvent {
  const UnlockFailed(this.reason, {this.wait = Duration.zero});

  final UnlockFailure reason;

  /// Скільки чекати до наступної спроби; нуль — можна одразу. Відлік у UI — лише показ:
  /// затримку тримає ядро.
  final Duration wait;
}

enum UnlockFailure {
  wrongPassword,

  /// Зарано: пароля ядро не перевіряло.
  tooEarly,
  damaged,
  newer,

  /// Решта — без подробиць (інваріант 8).
  other,
}
