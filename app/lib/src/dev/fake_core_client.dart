import 'dart:async';
import 'dart:typed_data';

import '../core/core_client.dart';
import '../design/generated.dart';
import 'fake_calls.dart';
import 'fake_chats.dart';
import 'fake_guard.dart';
import 'fake_play.dart';
import 'fake_studio.dart';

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
    _open(first);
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

  /// Чипа у фейка немає, але екран створення на відповідь про нього чекає.
  void _open(CoreScreen screen) {
    emit(screen);
    if (screen is SetupScreen) {
      emit(const ChipChanged());
    }
  }

  @override
  void freeChip(int places) => emit(const ChipChanged());

  /// Подія, якої сам фейк не дасть: пошкоджене сховище, збій створення.
  void emit(CoreEvent event) => _events.add(event);

  @override
  void createVault({
    required String password,
    required int gib,
    required bool bind,
  }) {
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
    emit(const CallDirectChanged(direct: true));
    emit(const ProxyChanged(null));
    emit(const NotifyChanged(NotifyMode.plain));
    emit(AutoloadChanged(on: _autoload));
    emit(StudioChanged(LoadsChanged(_studio.loads)));
    _greet();
    _guard.greet(account: _account);
  }

  void _greet() {
    _listAccounts();
    emit(const LinkChanged(LinkState.online));
    emit(
      _account ? AccountChanged(_names[_shown] ?? _name) : const LoginPhone(),
    );
  }

  /// Номер → ім'я. Той, що на екрані, під час входу в списку ще немає.
  final Map<int, String> _names = <int, String>{};
  int _shown = 1;
  int _last = 1;
  bool _entersReserve = false;
  String? _reserve;

  void _listAccounts() => emit(
    AccountsChanged(
      <AccountRow>[
        for (final MapEntry<int, String> own in _names.entries)
          AccountRow(
            slot: own.key,
            name: own.value,
            unread: own.key == _shown ? 0 : own.key,
          ),
      ],
      shown: _shown,
      entering: _account
          ? Entering.nobody
          : _entersReserve
          ? Entering.reserve
          : Entering.own,
      full: _names.length >= 3,
    ),
  );

  /// Показує акаунт [slot]; такого немає — вхід.
  void _show(int slot) {
    _shown = slot;
    _account = _names.containsKey(slot);
    _chats.close();
    emit(const AccountSwitched());
    _greet();
  }

  @override
  void switchAccount(int slot) =>
      _show(_names.containsKey(slot) ? slot : _shown);

  @override
  void addAccount() {
    _entersReserve = false;
    _show(++_last);
  }

  @override
  void accountArrived() {}

  @override
  void enterReserve({required String current}) => _guard.check(
    current == _password,
    GuardDeed.reserveReady,
    then: () {
      addAccount();
      _entersReserve = true;
      _listAccounts();
    },
  );

  /// Код входу й хмарний пароль, які приймає фейк.
  static const String _secret = '12345';
  static const String _name = 'Kilogram';
  bool _account = false;

  void _enter() {
    _account = true;
    final String name = _names.isEmpty ? _name : '$_name $_shown';
    _names[_shown] = name;
    if (_entersReserve) {
      _entersReserve = false;
      _reserve = name;
    }
    _listAccounts();
    emit(AccountChanged(name));
    emit(ReserveChanged(_reserve));
    _guard.greet(account: true);
  }

  @override
  void startOver() => _open(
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
    _names.remove(_shown);
    _show(_names.keys.firstOrNull ?? ++_last);
  }

  late final FakeChats _chats = FakeChats(_tell, stepDelay);

  /// Чати відповідають згодом, а вікно тим часом могли закрити.
  void _tell(CoreEvent event) {
    if (!_events.isClosed) {
      emit(event);
    }
  }

  /// Екранів тем, папок і пошуку ще немає, тож відповідати нікому.
  @override
  TalkClient get talk => const _SilentTalk();

  @override
  DutyClient get duty => const _SilentDuty();

  @override
  ActClient get acts => const _SilentAct();

  @override
  ReachClient get reach => const _SilentReach();

  @override
  PanelClient get panel => const _SilentPanel();

  @override
  SceneClient get scene => const _SilentScene();

  late final FakeStudio _studio = FakeStudio(_tell, _play.record);

  @override
  StudioClient get studio => _studio;

  @override
  void showChats({
    required int first,
    required int count,
    ChatPlace place = ChatPlace.all,
  }) => _chats.show(first: first, count: count);

  @override
  void openChat(int chat, {int at = 0}) => _chats.open(chat, at);

  @override
  void standAt(
    int chat, {
    required int topic,
    required int id,
    int shift = 0,
  }) {}

  @override
  void closeChat() => _chats.close();

  @override
  void loadHistory(int chat, {required int from, required bool newer}) =>
      _chats.load(chat, from: from, newer: newer);

  @override
  bool sendText(
    int chat,
    String text, {
    int topic = 0,
    ReplySpot reply = ReplySpot.none,
    List<Mark> marks = const <Mark>[],
    bool quiet = false,
  }) {
    _chats.send(chat, text, reply.id);
    return true;
  }

  @override
  bool editText(
    int chat,
    int id,
    String text, {
    List<Mark> marks = const <Mark>[],
  }) {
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
  void showPicture(
    int chat,
    int id, {
    required bool full,
    required int side,
    PictureNeed need = PictureNeed.seen,
  }) => _chats.showPicture(
    chat,
    id,
    full: full,
    loads: _autoload || need == PictureNeed.tapped,
  );

  @override
  void showFace(int chat, {required int side, bool tapped = false}) =>
      _chats.showFace(chat, loads: _autoload || tapped);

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
    ReplySpot reply = ReplySpot.none,
    List<PickedLook> looks = const <PickedLook>[],
    OnceLimit? once,
    List<Mark> marks = const <Mark>[],
    bool hd = false,
    bool quiet = false,
    int later = 0,
  }) => _chats.sendPicked(
    chat,
    text,
    reply.id,
    photos: <int>[
      for (final PickedLook look in looks)
        if (look.photo) look.place,
    ],
    once: once != null,
    postponed: later != 0,
  );

  late final FakePlay _play = FakePlay(_tell, stepDelay);

  @override
  void setCache(CacheLimit limit) => _play.tellCache(limit: limit);

  @override
  void clearCache([CacheKind? kind]) => _play.tellCache(
    clear: kind == null ? CacheKind.values : <CacheKind>[kind],
  );

  @override
  void askCache() => _play.tellCache();

  // Кадрів фейк не має, тож стікер лишається нерухомим.
  @override
  int? playSticker(
    int chat,
    int id, {
    required bool clip,
    required int side,
    bool tapped = false,
  }) => null;

  @override
  void stopSticker(int chat, int id, {required bool keep}) {}

  /// Відео тут немає звідки взяти: лишається обкладинка.
  @override
  FilmTake? playFilm(
    int chat,
    int id, {
    required int from,
    required bool loud,
    required int side,
    bool tapped = false,
    VoiceSpeed speed = VoiceSpeed.usual,
    int volume = 100,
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
  void sendVoice(
    int chat, {
    ReplySpot reply = ReplySpot.none,
    bool once = false,
  }) {
    if (_play.endRecord() case final int seconds) {
      _chats.sendVoice(chat, seconds, reply.id, once: once);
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

  late final FakeGuard _guard = FakeGuard(_tell, stepDelay);

  /// Пароль міняє й той, хто його перевіряє.
  @override
  void changePassword({required String current, required String fresh}) =>
      _guard.check(
        current == _password,
        GuardDeed.passwordChanged,
        then: () => _password = fresh,
      );

  @override
  void addDuress({
    required String current,
    required String fresh,
    required bool logOut,
    required bool endOthers,
  }) => _guard.check(current == _password, GuardDeed.duressAdded);

  @override
  void removeDuress({required String current}) =>
      _guard.check(current == _password, GuardDeed.duressRemoved);

  @override
  void createHidden({required String current, required String fresh}) =>
      _guard.check(current == _password, GuardDeed.hiddenCreated);

  @override
  void setEraseAfter(int times, {String current = ''}) => current.isEmpty
      ? _guard.eraseAfter(times)
      : _guard.check(
          current == _password,
          GuardDeed.limitChanged,
          then: () => _guard.eraseAfter(times),
        );

  // Процес у фейка один: замінити його нічим.
  @override
  void leavePassword() {}

  @override
  void showDevices() => _guard.show();

  @override
  void endDevice(int id) => _guard.end(id);

  @override
  void endOtherDevices() => _guard.endOthers();

  @override
  void confirmDevice(int id) => _guard.confirm(id);

  @override
  void remindLater() => _guard.remindLater();

  ProxyServer? _proxy;

  @override
  void setProxy(String link) {
    final Uri? uri = Uri.tryParse(link);
    final String? host = uri?.queryParameters['server'];
    final int? port = int.tryParse(uri?.queryParameters['port'] ?? '');
    if (host == null || port == null) {
      _tell(ProxyChanged(_proxy, failure: ProxyFailure.link));
      return;
    }
    _tellProxy(ProxyServer(host: host, port: port, on: true));
  }

  @override
  void useProxy({required bool on}) {
    if (_proxy case ProxyServer(:final String host, :final int port)) {
      _tellProxy(ProxyServer(host: host, port: port, on: on));
    }
  }

  @override
  void forgetProxy() => _tellProxy(null);

  void _tellProxy(ProxyServer? proxy) => _tell(ProxyChanged(_proxy = proxy));

  bool _autoload = true;

  @override
  void setAutoload({required bool on}) {
    _autoload = on;
    _tell(AutoloadChanged(on: on));
  }

  @override
  void setNotify(NotifyMode mode) => _tell(NotifyChanged(mode));

  AccountPrivacy _privacy = const AccountPrivacy(lastSeen: LastSeen.everybody);

  @override
  void showPrivacy() => _tell(PrivacyChanged(_privacy));

  @override
  void setLastSeen(LastSeen seen) {
    _privacy = AccountPrivacy(lastSeen: seen, hidesRead: _privacy.hidesRead);
    showPrivacy();
  }

  @override
  void hideRead({required bool hide}) {
    _privacy = AccountPrivacy(lastSeen: _privacy.lastSeen, hidesRead: hide);
    showPrivacy();
  }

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

  /// Справжній запис складає `kg-theme` за мостом; тут — лише щоб різні кольори були різними.
  @override
  List<int> lockColors(List<int> cells, {bool? dark}) {
    final bool isStandard = cells.isEmpty || identical(cells, standardDesign);
    return isStandard && dark == null
        ? const <int>[]
        : <int>[if (dark case final bool dark) dark ? 2 : 1 else 0, ...cells];
  }

  @override
  void setLockLook(List<int> record) => emit(
    LockLookChanged(
      record,
      record.isEmpty
          ? const <int>[]
          : record.length == 1
          ? standardDesign
          : record.sublist(1),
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

/// Бере всі команди й мовчить.
class _SilentTalk implements TalkClient {
  const _SilentTalk();

  @override
  Object? noSuchMethod(Invocation invocation) => true;
}

class _SilentScene implements SceneClient {
  const _SilentScene();

  @override
  List<int> dressColors(List<int> colors, {Coat? paint, Wall? wall}) => colors;

  @override
  Object? noSuchMethod(Invocation invocation) => true;
}

class _SilentDuty implements DutyClient {
  const _SilentDuty();

  @override
  Object? noSuchMethod(Invocation invocation) => true;
}

class _SilentReach implements ReachClient {
  const _SilentReach();

  @override
  Spot? readSpot(String text) => null;

  @override
  Object? noSuchMethod(Invocation invocation) => true;
}

class _SilentAct implements ActClient {
  const _SilentAct();

  @override
  Object? noSuchMethod(Invocation invocation) => true;
}

/// Наборів тут немає: панель показує лише звичайні емодзі.
class _SilentPanel implements PanelClient {
  const _SilentPanel();

  @override
  Object? noSuchMethod(Invocation invocation) => true;
}
