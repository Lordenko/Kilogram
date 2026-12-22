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
  const SessionScreen({this.failedAttempts = 0});

  /// Скільки спроб не вдалося, відколи власник бачив це число востаннє
  /// (`Opened::failed_before`).
  final int failedAttempts;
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
