import 'dart:async';
import 'dart:typed_data';

import '../core/core_client.dart';
import '../design/generated.dart';
import 'fake_calls.dart';
import 'fake_chats.dart';
import 'fake_play.dart';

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
    _session(const SessionScreen());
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
    _session(SessionScreen(failedAttempts: _failures));
  }

  void _session(SessionScreen screen) {
    emit(screen);
    emit(const LinkChanged(LinkState.online));
    emit(const CallDirectChanged(direct: true));
    emit(_account ? const AccountChanged(_name) : const LoginPhone());
  }

  /// Код входу й хмарний пароль, які приймає фейк.
  static const String _secret = '12345';
  static const String _name = 'Kilogram';
  bool _account = false;

  void _enter() {
    _account = true;
    emit(const AccountChanged(_name));
  }

  @override
  void startOver() => emit(
    const SetupScreen(
      gibLevels: <int>[2, 4, 8],
      suggestedGib: 2,
      minPasswordChars: 12,
    ),
  );

  @override
  void loginWithPhone(String phone) => emit(
    const LoginCode(
      via: CodeVia.app,
      digits: _secret.length,
      resendAfter: throttle,
    ),
  );

  // Порожня рамка: справжній код рахує ядро.
  @override
  void loginWithQr() =>
      emit(LoginQr(side: 8, modules: Uint8List.fromList(_frame)));

  static const List<int> _frame = <int>[
    0xFF, 0x81, 0x81, 0x81, 0x81, 0x81, 0x81, 0xFF, //
  ];

  @override
  void loginCode(String code) => emit(
    code == _secret
        ? const LoginPassword(hint: _secret)
        : const LoginRefused(LoginFailure.code),
  );

  @override
  void loginPassword(String password) => password == _secret
      ? _enter()
      : emit(const LoginRefused(LoginFailure.password));

  @override
  void loginResend() => emit(const LoginCode(via: CodeVia.sms));

  @override
  void loginBack() => emit(const LoginPhone());

  @override
  void logOut() {
    _account = false;
    emit(const LoginPhone());
  }

  late final FakeChats _chats = FakeChats(_tell, stepDelay);

  /// Чати відповідають згодом, а вікно тим часом могли закрити.
  void _tell(CoreEvent event) {
    if (!_events.isClosed) {
      emit(event);
    }
  }

  @override
  void showChats({required int first, required int count}) =>
      _chats.show(first: first, count: count);

  @override
  void openChat(int chat, {int at = 0}) => _chats.open(chat, at);

  @override
  void closeChat() => _chats.close();

  @override
  void loadHistory(int chat, {required int from, required bool newer}) =>
      _chats.load(chat, from: from, newer: newer);

  @override
  bool sendText(int chat, String text, {int reply = 0}) {
    _chats.send(chat, text, reply);
    return true;
  }

  @override
  bool editText(int chat, int id, String text) {
    _chats.edit(chat, id, text);
    return true;
  }

  @override
  void deleteMessage(int chat, int id, {required bool forAll}) =>
      _chats.delete(chat, id);

  @override
  void retryMessage(int chat, int id) => _chats.retry(chat, id);

  @override
  void readChat(int chat, int id) => _chats.read(chat, id);

  @override
  void typing(int chat) {}

  @override
  void startSecret(int chat) => _chats.startSecret(chat);

  @override
  void acceptSecret(int chat) => _chats.acceptSecret(chat);

  @override
  void closeSecret(int chat, {required bool forget, required bool forAll}) =>
      _chats.closeSecret(chat, forget: forget);

  @override
  void setSecretTimer(int chat, int seconds) =>
      _chats.setSecretTimer(chat, seconds);

  @override
  void showPicture(int chat, int id, {required bool full}) =>
      _chats.showPicture(chat, id, full: full);

  @override
  void openOnce(int chat, int id) => _chats.openOnce(chat, id);

  @override
  void closeOnce() => _chats.closeOnce();

  @override
  void saveFile(int chat, int id) => _chats.save(chat, id);

  @override
  void stopFile(int chat, int id) => _chats.stop(chat, id);

  @override
  void pickFiles() => _chats.pick();

  @override
  void unpickFiles() => _chats.unpick();

  @override
  bool sendPicked(
    int chat,
    String text, {
    int reply = 0,
    List<int> photos = const <int>[],
    OnceLimit? once,
  }) =>
      _chats.sendPicked(chat, text, reply, photos: photos, once: once != null);

  late final FakePlay _play = FakePlay(_tell, stepDelay);

  @override
  void setCache(CacheLimit limit) => _play.tellCache(limit: limit);

  @override
  void clearCache() => _play.tellCache(clear: true);

  @override
  void askCache() => _play.tellCache();

  // Кадрів фейк не має, тож стікер лишається нерухомим.
  @override
  int? playSticker(int chat, int id, {required bool clip, required int side}) =>
      null;

  @override
  void stopSticker(int chat, int id) {}

  /// Відео тут немає звідки взяти: лишається обкладинка.
  @override
  FilmTake? playFilm(
    int chat,
    int id, {
    required int from,
    required bool loud,
    required int side,
    int? instead,
  }) => null;

  @override
  int? pauseFilm(int take) => null;

  @override
  void stopFilm(int take) {}

  @override
  int? filmAt(int take) => null;

  @override
  void playVoice(
    int chat,
    int id, {
    required int from,
    required VoiceSpeed speed,
  }) => _play.play(
    chat,
    id,
    _chats.secondsOf(chat, id),
    from: from,
    speed: speed,
  );

  @override
  void stopVoice() => _play.stop();

  @override
  void recordVoice() => _play.record();

  @override
  void sendVoice(int chat, {int reply = 0}) {
    if (_play.endRecord() case final int seconds) {
      _chats.sendVoice(chat, seconds, reply);
    }
  }

  @override
  void dropVoice() => _play.endRecord();

  late final FakeCalls _calls = FakeCalls(_tell, stepDelay);

  @override
  void dial(int chat, {required bool video}) => _calls.dial(chat, video: video);

  @override
  void answerCall({required bool video}) => _calls.answer(video: video);

  @override
  void hangUp() => _calls.hangUp();

  @override
  void setMicrophone({required bool on}) => _calls.microphone(on: on);

  @override
  void setCamera({required bool on}) => _calls.camera(on: on);

  @override
  void setCallDirect({required bool on}) => emit(CallDirectChanged(direct: on));

  @override
  void setTheme(ThemeChoice theme) => emit(ThemeChanged(theme));

  /// Перевіряє справжній `kg-theme` за мостом, а тут кожна відповідь — стандартний дизайн під своєю
  /// назвою, крім [refusedDesign].
  static const String refusedDesign = 'fail';

  static const Duration trial = Duration(seconds: 15);

  DesignFile _design = DesignFile.standard;
  DesignFile? _tried;
  Timer? _trial;

  @override
  String designPrompt(String wish) => 'Prompt. $wish';

  @override
  void checkDesign(String answer) => emit(
    DesignChecked(
      answer.contains(refusedDesign)
          ? DesignFile(
              text: answer,
              problems: const <DesignProblem>[
                DesignProblem(
                  pointer: '/tokens/light/window_bg',
                  line: 3,
                  expected: 'a colour like #ffffff',
                  got: '"white"',
                ),
              ],
              retry: 'Fix it',
            )
          : DesignFile(name: 'Demo', text: answer, cells: standardDesign),
    ),
  );

  @override
  void pickDesign() => emit(const DesignNotPicked(FileTrouble.noDialog));

  @override
  void tryDesign(DesignFile file) {
    _tried = file;
    emit(DesignChanged(DesignState.trial, file, left: trial));
    _trial?.cancel();
    _trial = Timer(trial, dropDesign);
  }

  @override
  void keepDesign() {
    if (_tried case final DesignFile file) {
      _use(file);
    }
  }

  @override
  void dropDesign() => _use(_design);

  @override
  void resetDesign() => _use(DesignFile.standard);

  @override
  void useContrastDesign() => _use(
    const DesignFile(
      kind: DesignKind.contrast,
      name: 'Contrast',
      cells: standardDesign,
    ),
  );

  void _use(DesignFile file) {
    _trial?.cancel();
    _tried = null;
    _design = file;
    emit(DesignChanged(DesignState.kept, file));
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
  void filming() {}

  @override
  void windowBlurred() {}

  @override
  void windowFocused() {}

  @override
  void putNote(String text) => emit(NoteChanged(text));

  @override
  void lock() => emit(LockScreen(wait: _wait()));

  @override
  void close() {
    _play.close();
    _trial?.cancel();
    unawaited(_events.close());
  }
}
