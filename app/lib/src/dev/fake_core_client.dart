import 'dart:async';

import '../core/core_client.dart';

/// Ядро для розробки екранів і тестів: сховище — у пам'яті цього процесу, криптографії немає.
/// У release не потрапляє (`core/connect.dart`).
class FakeCoreClient implements CoreClient {
  FakeCoreClient({
    CoreScreen first = const SetupScreen(
      gibLevels: <int>[2, 4, 8, 16, 32],
      suggestedGib: 8,
      minPasswordChars: 12,
    ),
    this.stepDelay = const Duration(milliseconds: 150),
  }) {
    _events.add(first);
  }

  /// Вільних спроб до затримки й сама затримка — як у `kg-vault` (`throttle.rs`), лише без
  /// наростання.
  static const int freeAttempts = 4;
  static const Duration throttle = Duration(seconds: 30);

  /// Скільки триває один крок: створення одного ГіБ чи перевірка пароля.
  final Duration stepDelay;

  // Не broadcast: перша подія чекає на підписку.
  final StreamController<CoreEvent> _events = StreamController<CoreEvent>();
  String? _password;
  int _failures = 0;
  final Stopwatch _sinceFailure = Stopwatch();

  @override
  Stream<CoreEvent> get events => _events.stream;

  /// Подія, якої сам фейк не дасть: пошкоджене сховище, збій створення.
  void emit(CoreEvent event) => _events.add(event);

  @override
  void createVault({required String password, required int gib}) {
    unawaited(_create(password, gib));
  }

  Future<void> _create(String password, int gib) async {
    for (int done = 0; done < gib; done++) {
      emit(SetupProgress(done / gib));
      await Future<void>.delayed(stepDelay);
    }
    _password = password;
    emit(const SessionScreen());
  }

  @override
  void unlock({required String password}) {
    unawaited(_unlock(password));
  }

  Future<void> _unlock(String password) async {
    final Duration wait = _wait();
    if (wait > Duration.zero) {
      emit(UnlockFailed(UnlockFailure.tooEarly, wait: wait));
      return;
    }
    await Future<void>.delayed(stepDelay);
    if (password != _password) {
      _failures++;
      _sinceFailure
        ..reset()
        ..start();
      emit(UnlockFailed(UnlockFailure.wrongPassword, wait: _wait()));
      return;
    }
    emit(SessionScreen(failedAttempts: _failures));
  }

  Duration _wait() {
    if (_failures < freeAttempts) {
      return Duration.zero;
    }
    final Duration left = throttle - _sinceFailure.elapsed;
    return left.isNegative ? Duration.zero : left;
  }

  @override
  void failedAttemptsShown() => _failures = 0;

  @override
  void setLockPrefs(LockPrefs prefs) => emit(LockPrefsChanged(prefs));

  // Блокування за бездіяльністю й фокусом — справа ядра, фейк його не має.
  @override
  void userActive() {}

  @override
  void windowBlurred() {}

  @override
  void putNote(String text) => emit(NoteChanged(text));

  @override
  void lock() => emit(LockScreen(wait: _wait()));

  @override
  void close() => unawaited(_events.close());
}
