import 'dart:async';
import 'dart:ui' show AppExitResponse;

import 'package:flutter/foundation.dart' show kReleaseMode;
import 'package:material_ui/material_ui.dart';

import 'accounts/accounts.dart';
import 'calls/call_show.dart';
import 'chats/chats.dart';
import 'core/core_client.dart';
import 'design/design_show.dart';
import 'design/lock_look.dart';
import 'design/look.dart';
import 'dev/note_panel.dart';
import 'l10n/generated/app_localizations.dart';
import 'motion/motion.dart';
import 'screens/account_panel.dart';
import 'screens/lock_view.dart';
import 'screens/login_panel.dart';
import 'screens/session_view.dart';
import 'screens/setup_view.dart';
import 'security/safety.dart';
import 'system/system_settings.dart';

/// Корінь: показує той екран, який назвало ядро.
class KilogramApp extends StatefulWidget {
  const KilogramApp({required this.core, super.key});

  final CoreClient core;

  @override
  State<KilogramApp> createState() => _KilogramAppState();
}

class _KilogramAppState extends State<KilogramApp> {
  late final StreamSubscription<CoreEvent> _events;
  late final AppLifecycleListener _lifecycle;

  CoreScreen? _screen;
  SetupProgress? _progress;
  SetupFailed? _setupFailure;
  ChipChanged? _chip;
  UnlockFailed? _unlockFailure;
  LockPrefs? _lock;
  Set<SecurityWarning> _warnings = const <SecurityWarning>{};
  String _note = '';
  LinkState _link = LinkState.off;
  LoginStep? _login;
  LoginRefused? _loginFailure;
  String? _account;

  /// Є, поки є акаунт.
  Chats? _chats;

  /// Скільки разів натиснули на сповіщення про чат: такий чат показується поверх будь-чого.
  int _noted = 0;

  /// Є, поки профіль відкрито.
  CallShow? _calls;
  Safety? _safety;
  SystemSettings? _system;
  Accounts? _accounts;

  /// Акаунт на екрані щойно став іншим, а чати попереднього ще в дереві.
  bool _arriving = false;
  CoveredCall _covered = CoveredCall.nothing;
  bool? _callsDirect;

  /// Дозвіл на з'єднання напряму надіслано, відповіді ще немає.
  bool _savingDirect = false;

  /// Система просить темне.
  bool _systemDark = false;
  ThemeChoice? _theme;

  /// Рух, який людина вимкнула в цьому профілі.
  MotionOff _motionOff = const MotionOff();

  /// Система просить менше руху: це про вікно, а не про профіль.
  bool _calm = false;

  /// Кольори екрана блокування: з профілем не міняються, тож і не забуваються.
  LockLook _lockLook = LockLook.standard();
  bool _savingLockLook = false;

  /// Кадри ще не показуються.
  bool _hidden = true;

  DesignShow? _designs;

  /// Вибір теми надіслано, відповіді ще немає.
  bool _savingTheme = false;

  /// Крок входу чи вихід надіслано, відповіді ще немає.
  bool _loginBusy = false;

  /// Зміну налаштувань надіслано, відповіді ще немає.
  bool _savingLock = false;

  /// Нове вікно отримує фокус, на мить губить і отримує знову: коротший за це фокус — ще не
  /// фокус, інакше «блокувати за втратою фокуса» замикало б профіль одразу після входу.
  static const Duration _settled = Duration(milliseconds: 500);

  /// Скільки відкритий профіль може стояти у вікні, яке фокуса так і не отримало: власник пішов,
  /// поки перевірявся пароль.
  static const Duration _firstFocus = Duration(seconds: 5);

  /// Іде, поки вікно у фокусі.
  final Stopwatch _focused = Stopwatch();

  /// Після першого справжнього фокуса втрата — будь-яка, навіть коротка.
  bool _hadFocus = false;

  /// Ядру сказано, що вікно втратило фокус, і ще не сказано, що він повернувся.
  bool _left = false;
  Timer? _unfocused;

  @override
  void initState() {
    super.initState();
    // У вікні ще те, що було до цього процесу: колір екрана блокування чи сам він. Порожній кадр
    // блимнув би поверх.
    WidgetsBinding.instance.deferFirstFrame();
    _events = widget.core.events.listen(
      (CoreEvent event) {
        // Чатів слухають самі екрани, а картинок і рядків за один перехід приходить з десяток:
        // перебудовувати заради кожної весь застосунок — це кадри, яких бракувало б руху.
        if (event is ChatEvent && event is! NoteOpened) {
          _apply(event);
          return;
        }
        setState(() {
          _apply(event);
          if (event is CoreScreen) {
            _showFrames();
          }
        });
      },
      // Ядра немає: показаного не лишаємо. Причина в тексті помилки, і її ніхто не друкує
      // (інваріант 8).
      onError: (Object _) => _loseCore(),
      onDone: _loseCore,
    );
    _lifecycle = AppLifecycleListener(
      onExitRequested: () async {
        widget.core.close();
        return AppExitResponse.exit;
      },
      onStateChange: _onLifecycle,
    );
    // Вікно, яке вже у фокусі, окремої події про це не дає.
    _onLifecycle(WidgetsBinding.instance.lifecycleState);
  }

  void _loseCore() {
    setState(() {
      _forget();
      _showFrames();
    });
  }

  void _showFrames() {
    if (_hidden) {
      _hidden = false;
      WidgetsBinding.instance.allowFirstFrame();
    }
  }

  @override
  void dispose() {
    _showFrames();
    _unfocused?.cancel();
    unawaited(_events.cancel());
    _lifecycle.dispose();
    _chats?.dispose();
    _calls?.dispose();
    _safety?.dispose();
    _system?.dispose();
    _accounts?.dispose();
    _designs?.dispose();
    super.dispose();
  }

  void _onLifecycle(AppLifecycleState? state) {
    if (state == AppLifecycleState.resumed) {
      _focused.start();
      if (_left) {
        _left = false;
        if (_screen is SessionScreen) {
          // Людина повернулась. Після системного діалогу файлів ядро чекає на це лише кілька
          // секунд, а далі блокує.
          widget.core.windowFocused();
        }
      }
      return;
    }
    final bool lost =
        _focused.isRunning && (_hadFocus || _focused.elapsed >= _settled);
    _hadFocus = _hadFocus || lost;
    _focused
      ..stop()
      ..reset();
    if (lost) {
      _tellLeft();
    }
  }

  void _tellLeft() {
    _left = true;
    widget.core.windowBlurred();
  }

  void _expectFocus() {
    _unfocused = Timer(_firstFocus, () {
      if (!_focused.isRunning) {
        _tellLeft();
      }
    });
  }

  void _forget() {
    _disposeLater(_designs);
    _designs = null;
    _unfocused?.cancel();
    _screen = null;
    _progress = null;
    _setupFailure = null;
    _chip = null;
    _unlockFailure = null;
    _lock = null;
    _warnings = const <SecurityWarning>{};
    _note = '';
    _savingLock = false;
    _forgetShown();
    _arriving = false;
    _disposeLater(_accounts);
    _accounts = null;
    _disposeLater(_calls);
    _calls = null;
    _disposeLater(_safety);
    _safety = null;
    _disposeLater(_system);
    _system = null;
    _covered = CoveredCall.nothing;
    _callsDirect = null;
    _savingDirect = false;
    _theme = null;
    _motionOff = const MotionOff();
    _savingTheme = false;
    _savingLockLook = false;
  }

  /// Усе про той акаунт, що був на екрані.
  void _forgetShown() {
    _link = LinkState.off;
    _login = null;
    _loginFailure = null;
    _loginBusy = false;
    _forgetAccount();
  }

  void _onStudio(StudioNews news) {
    switch (news) {
      case LoadsChanged():
        _system?.loadsChanged(news);
        // Того, що тепер можна, більше ніхто не попросить.
        _chats?.loadAgain();
      case PickedTrimmed():
        _chats?.open?.attachment.trimmed(news);
      case LensReady():
        _chats?.open?.recorder.sees(news);
      case MusicChanged() || SongsChanged():
        _chats?.music.apply(news);
    }
  }

  /// Ядро показує інший акаунт. Каже про це йому лише тоді, коли старі чати вже закрито: вони
  /// шлють «прочитано» і наостанок, а дістатись новому воно не мусить (AUDIT.md S163).
  void _arrive() {
    _forgetShown();
    _arriving = true;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted) {
        return;
      }
      widget.core.accountArrived();
      setState(() {
        _arriving = false;
        _openChats();
      });
    });
  }

  void _openChats() {
    if (_account != null && !_arriving) {
      _chats ??= Chats(widget.core);
    }
  }

  void _switchTo(AccountRow row) {
    // Поки ядро ще слухає про цей акаунт: прочитане лишиться прочитаним.
    _chats?.closeChat();
    setState(() {
      _accounts?.switchTo(row);
      _forgetShown();
    });
  }

  /// Подія про акаунт на екрані, а не про вікно чи профіль.
  static bool _isAboutShown(CoreEvent event) => switch (event) {
    LinkChanged() ||
    LoginStep() ||
    LoginRefused() ||
    AccountChanged() ||
    ChatEvent() ||
    DevicesChanged() ||
    DevicesRefused() ||
    TwoFactorChanged() => true,
    _ => false,
  };

  void _forgetAccount() {
    _account = null;
    _safety?.forgetAccount();
    _disposeLater(_chats);
    _chats = null;
  }

  /// Після кадру: екрани, що слухають, ще в дереві.
  void _disposeLater(ChangeNotifier? shown) {
    if (shown != null) {
      WidgetsBinding.instance.addPostFrameCallback((_) => shown.dispose());
    }
  }

  void _apply(CoreEvent event) {
    if ((_accounts?.isSwitching ?? false) && _isAboutShown(event)) {
      return;
    }
    switch (event) {
      case CoreScreen():
        // Тему, рух і дизайн профілю ядро каже раніше за його екран.
        final ThemeChoice? theme = _theme;
        final MotionOff motionOff = _motionOff;
        final DesignShow? designs = _designs;
        final bool opened = event is SessionScreen;
        if (opened) {
          _designs = null;
        }
        _forget();
        _screen = event;
        if (opened) {
          _theme = theme;
          _motionOff = motionOff;
          _designs = designs ?? DesignShow(widget.core);
          _lock = event.lock;
          _warnings = event.warnings;
          _calls = CallShow(widget.core);
          _safety = Safety(widget.core);
          _system = SystemSettings(widget.core);
          _accounts = Accounts(widget.core);
          _expectFocus();
        }
      case SetupProgress():
        _progress = event;
      case SetupFailed():
        _progress = null;
        _setupFailure = event;
      case UnlockFailed():
        _unlockFailure = event;
      case LockPrefsChanged():
        _lock = event.prefs;
        _savingLock = false;
      case WarningsChanged():
        _warnings = event.warnings;
      case LinkChanged():
        _link = event.link;
      case LoginStep():
        _login = event;
        _loginFailure = null;
        _forgetAccount();
        _loginBusy = false;
      case LoginRefused():
        _loginFailure = event;
        _loginBusy = false;
      case AccountChanged():
        _account = event.name;
        _openChats();
        _login = null;
        _loginFailure = null;
        _loginBusy = false;
      case ChatEvent():
        _chats?.apply(event);
        if (event is NoteOpened) {
          _noted++;
        }
      case CallCoveredChanged():
        _covered = event.call;
      case CallDirectChanged():
        _callsDirect = event.direct;
        _savingDirect = false;
      case CallEvent():
        _calls?.apply(event);
      case GuardEvent():
        _safety?.apply(event);
      case ChipChanged():
        _chip = event;
      case SystemEvent():
        _system?.apply(event);
        if (event case AutoloadChanged(on: true)) {
          _chats?.loadAgain();
        }
      case StudioChanged(:final StudioNews news):
        _onStudio(news);
      case AccountsEvent():
        _accounts?.apply(event);
        if (event is AccountSwitched && _accounts != null) {
          _arrive();
        }
      case SystemThemeChanged():
        _systemDark = event.dark;
      case ThemeChanged():
        _theme = event.theme;
        _savingTheme = false;
      case MotionChanged():
        _motionOff = event.off;
      case CalmChanged():
        _calm = event.calm;
      case LockLookChanged():
        _lockLook = LockLook(event);
        _savingLockLook = false;
      case DesignEvent():
        (_designs ??= DesignShow(widget.core)).apply(event);
      case NoteChanged():
        _note = event.text;
    }
  }

  @override
  Widget build(BuildContext context) {
    // Тему ядро каже перед екраном. Побудований раніше застосунок починав би зі світлої й плавно
    // темнішав уже на очах (`AUDIT.md` U201).
    if (_hidden) {
      return const SizedBox.shrink();
    }
    return MaterialApp(
      debugShowCheckedModeBanner: false,
      onGenerateTitle: (BuildContext context) =>
          AppLocalizations.of(context).appTitle,
      localizationsDelegates: AppLocalizations.localizationsDelegates,
      supportedLocales: AppLocalizations.supportedLocales,
      theme: Look.safe.light.theme,
      darkTheme: Look.safe.dark.theme,
      themeMode: _themeMode,
      builder: (BuildContext context, Widget? child) => MotionScope.over(
        context,
        motion: Motion(off: _motionOff, calm: _calm),
        child: LookScope(
          look: Theme.of(context).brightness == Brightness.dark
              ? Look.safe.dark
              : Look.safe.light,
          child: child!,
        ),
      ),
      home: _home(),
    );
  }

  /// Вибір живе у профілі, тож закритий екран — завжди як у системі.
  ThemeMode get _themeMode => switch (_theme) {
    ThemeChoice.light => ThemeMode.light,
    ThemeChoice.dark => ThemeMode.dark,
    ThemeChoice.system ||
    null => _systemDark ? ThemeMode.dark : ThemeMode.light,
  };

  void _setTheme(ThemeChoice theme) {
    setState(() => _savingTheme = true);
    widget.core.setTheme(theme);
  }

  void _setLockLook(List<int> record) {
    setState(() => _savingLockLook = true);
    widget.core.setLockLook(record);
  }

  void _setLockPrefs(LockPrefs prefs) {
    setState(() => _savingLock = true);
    widget.core.setLockPrefs(prefs);
  }

  // Так кличе перемикач.
  // ignore: avoid_positional_boolean_parameters
  void _setCallsDirect(bool on) {
    setState(() => _savingDirect = true);
    widget.core.setCallDirect(on: on);
  }

  /// Команда входу; [send] — вона сама.
  void _sendLogin(VoidCallback send) {
    setState(() => _loginBusy = true);
    send();
  }

  Widget _telegram() {
    final CoreClient core = widget.core;
    final LoginStep? login = _login;
    if (_arriving) {
      return const LinearProgressIndicator();
    }
    if (_account case final String name) {
      return AccountPanel(
        name: name,
        link: _link,
        failure: _loginFailure,
        busy: _loginBusy,
        onLogOut: () => _sendLogin(core.logOut),
      );
    }
    if (login == null) {
      return const LinearProgressIndicator();
    }
    return LoginPanel(
      // Новий крок починає з порожніх полів, а новий QR-код чи повтор того самого — ні.
      key: ValueKey<Type>(login.runtimeType),
      step: login,
      failure: _loginFailure,
      busy: _loginBusy,
      commands: LoginCommands(
        phone: (String phone) => _sendLogin(() => core.loginWithPhone(phone)),
        qr: () => _sendLogin(core.loginWithQr),
        code: (String code) => _sendLogin(() => core.loginCode(code)),
        password: (String password) =>
            _sendLogin(() => core.loginPassword(password)),
        resend: () => _sendLogin(core.loginResend),
        back: () => _sendLogin(core.loginBack),
      ),
      onActive: core.userActive,
    );
  }

  // Ключ — подія ядра: новий екран того самого виду починає з порожніх полів.
  Widget _home() {
    final CoreScreen? screen = _screen;
    return switch (screen) {
      // Лише коли зникло ядро: до першого екрана застосунку ще немає.
      null => const Scaffold(),
      SetupScreen() => SetupView(
        key: ObjectKey(screen),
        screen: screen,
        progress: _progress?.fraction,
        failure: _setupFailure,
        chip: _chip,
        onCreate: (String password, int gib, {required bool bind}) =>
            widget.core.createVault(password: password, gib: gib, bind: bind),
        onFreeChip: widget.core.freeChip,
      ),
      LockScreen() => LockView(
        key: ObjectKey(screen),
        looks: _lockLook.looks,
        screen: screen,
        failure: _unlockFailure,
        onUnlock: (String password) => widget.core.unlock(password: password),
        onStartOver: widget.core.startOver,
        call: _covered,
        onHangUp: widget.core.hangUp,
      ),
      SessionScreen() => SessionView(
        key: ObjectKey(screen),
        screen: screen,
        onLock: widget.core.lock,
        onShown: widget.core.failedAttemptsShown,
        onActive: widget.core.userActive,
        safety: _safety!,
        system: _system!,
        accounts: _accounts!,
        onSwitch: _switchTo,
        lock: _lock ?? screen.lock,
        warnings: _warnings,
        // Поки ядро не відповіло, наступна зміна пішла б від старих значень.
        onLockPrefs: _savingLock ? null : _setLockPrefs,
        telegram: _telegram(),
        account: _account ?? '',
        themeMode: _theme,
        onThemeMode: _savingTheme ? null : _setTheme,
        designs: _designs!,
        lockLook: _lockLook,
        lockColors: widget.core.lockColors,
        onLockLook: _savingLockLook ? null : _setLockLook,
        onMotion: widget.core.scene.setMotion,
        link: _link,
        chats: _chats,
        noted: _noted,
        calls: _calls!,
        callsDirect: _callsDirect,
        onCallsDirect: _savingDirect ? null : _setCallsDirect,
        dev: kReleaseMode
            ? null
            : NotePanel(note: _note, onSave: widget.core.putNote),
      ),
    };
  }
}
