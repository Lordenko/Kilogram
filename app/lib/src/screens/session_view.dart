import 'dart:ui' show FrameTiming;

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../accounts/accounts.dart';
import '../calls/call_show.dart';
import '../chats/chats.dart';
import '../chats/faces.dart';
import '../core/core_client.dart';
import '../core/user_activity.dart';
import '../design/design_show.dart';
import '../design/lock_look.dart';
import '../design/look.dart';
import '../l10n/generated/app_localizations.dart';
import '../security/safety.dart';
import '../system/system_settings.dart';
import 'accounts_view.dart';
import 'call_view.dart';
import 'chats_view.dart';
import 'design_trial.dart';
import 'look_view.dart';
import 'main_menu.dart';
import 'music_bar.dart';
import 'pages.dart';
import 'record_panel.dart';
import 'security_view.dart';
import 'voice_bar.dart';

/// Відкритий профіль.
class SessionView extends StatefulWidget {
  const SessionView({
    required this.screen,
    required this.onLock,
    required this.onShown,
    required this.onActive,
    required this.lock,
    required this.warnings,
    required this.onLockPrefs,
    required this.safety,
    required this.system,
    required this.accounts,
    required this.onSwitch,
    required this.telegram,
    required this.account,
    required this.themeMode,
    required this.onThemeMode,
    required this.designs,
    required this.lockLook,
    required this.lockColors,
    required this.onLockLook,
    required this.onMotion,
    required this.link,
    required this.chats,
    required this.noted,
    required this.calls,
    required this.callsDirect,
    required this.onCallsDirect,
    this.dev,
    super.key,
  });

  final SessionScreen screen;
  final VoidCallback onLock;

  /// Екран намальовано на відеокарті: власник бачить кількість невдалих спроб.
  final VoidCallback onShown;

  /// Користувач щось робить у вікні.
  final VoidCallback onActive;

  final LockPrefs lock;
  final Set<SecurityWarning> warnings;

  /// `null` — попередня зміна ще записується.
  final ValueChanged<LockPrefs>? onLockPrefs;

  /// Паролі, резервний акаунт і пристрої.
  final Safety safety;

  /// Проксі й сповіщення.
  final SystemSettings system;

  /// Акаунти профілю.
  final Accounts accounts;

  /// Показати інший.
  final ValueChanged<AccountRow> onSwitch;

  /// Вхід у Telegram чи акаунт.
  final Widget telegram;

  /// Ім'я акаунта; порожнє — входу ще не було.
  final String account;

  /// Як у [LookView].
  final ThemeChoice? themeMode;
  final ValueChanged<ThemeChoice>? onThemeMode;
  final DesignShow designs;

  /// Як у [LookView].
  final LockLook lockLook;
  final List<int> Function(List<int> cells, {bool? dark}) lockColors;
  final ValueChanged<List<int>>? onLockLook;
  final ValueChanged<MotionOff> onMotion;
  final LinkState link;

  /// Чати акаунта; `null` — вхід ще не зроблено, і головним лишається цей екран.
  final Chats? chats;

  /// Скільки разів натиснули на сповіщення про чат.
  final int noted;
  final CallShow calls;

  /// Як у [SecurityView].
  final bool? callsDirect;
  final ValueChanged<bool>? onCallsDirect;

  /// Лише збірка розробника.
  final Widget? dev;

  /// Старі секретні чати втрачено.
  bool get secretsLost => warnings.contains(SecurityWarning.secretsLost);

  @override
  State<SessionView> createState() => _SessionViewState();
}

class _SessionViewState extends State<SessionView> {
  late final UserActivity _activity;

  /// Екран поверх чатів.
  AppPage? _page;

  /// Дію з паролем зроблено: вікно після неї вже інше, а відповіді чекають на екрані безпеки. Про
  /// резервний акаунт каже сам вхід у нього.
  bool get _answered => switch (widget.safety.answer) {
    null => false,
    GuardSucceeded(:final GuardDeed deed) => deed != GuardDeed.reserveReady,
    GuardRefused() => true,
  };

  @override
  void initState() {
    super.initState();
    _activity = UserActivity(widget.onActive);
    _page = _answered ? securityPage : null;
    _entering = widget.accounts.entering;
    widget.accounts.addListener(_onAccounts);
    widget.safety.addListener(_onSafety);
    widget.calls.addListener(_onCall);
    HardwareKeyboard.instance.addHandler(_onKey);
    // Кадр, лише зібраний, ще не видно: процес міг би впасти в драйвері, нічого не показавши.
    // Тому чекаємо звіту про кадр, а він приходить уже після малювання (AUDIT.md S49).
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) {
        _frame = View.of(context).platformDispatcher.frameData.frameNumber;
        WidgetsBinding.instance.addTimingsCallback(_onDrawn);
      }
    });
  }

  /// Кадр, на якому екран з'явився, поки про нього немає звіту.
  int? _frame;

  void _onDrawn(List<FrameTiming> frames) {
    if (frames.last.frameNumber >= _frame!) {
      _stopWaiting();
      widget.onShown();
    }
  }

  /// Екран свіжого вікна буває зібраний уже після того, як ядро сказало про вхід
  /// (AUDIT.md U160).
  late Entering _entering;

  /// Вхід у резервний акаунт починають з екрана безпеки, а йде він під ним.
  void _onAccounts() => setState(() {
    final Entering entering = widget.accounts.entering;
    if (entering != _entering && entering == Entering.reserve) {
      _page = null;
    }
    _entering = entering;
  });

  void _onSafety() {
    if (_answered && _page != securityPage) {
      _open(securityPage);
    }
  }

  void _stopWaiting() {
    if (_frame != null) {
      _frame = null;
      WidgetsBinding.instance.removeTimingsCallback(_onDrawn);
    }
  }

  /// Дзвінок ліг поверх усього: відео під ним звучало б далі, а спинити його не було б чим.
  void _onCall() {
    if (widget.calls.isExpanded) {
      widget.chats?.films.hush();
    }
  }

  /// Ctrl+Alt+Shift+D — стандартний дизайн: у невдалому кнопки можна й не знайти. За місцем
  /// клавіші, а не за літерою: в українській розкладці там «В».
  bool _onKey(KeyEvent event) {
    final HardwareKeyboard keyboard = HardwareKeyboard.instance;
    final bool reset =
        event is KeyDownEvent &&
        event.physicalKey == PhysicalKeyboardKey.keyD &&
        keyboard.isControlPressed &&
        keyboard.isAltPressed &&
        keyboard.isShiftPressed;
    if (reset) {
      widget.designs.reset();
    }
    return reset;
  }

  @override
  void didUpdateWidget(SessionView old) {
    super.didUpdateWidget(old);
    if (old.calls != widget.calls) {
      old.calls.removeListener(_onCall);
      widget.calls.addListener(_onCall);
    }
    if (widget.chats == null && _page != securityPage && _page != proxyPage) {
      // Після виходу й нового входу головний — знову список чатів.
      _page = null;
    }
    if (widget.noted != old.noted) {
      // Чат, на сповіщення про який натиснули, мусить бути видно.
      _page = null;
    }
  }

  @override
  void dispose() {
    _stopWaiting();
    widget.accounts.removeListener(_onAccounts);
    widget.safety.removeListener(_onSafety);
    widget.calls.removeListener(_onCall);
    HardwareKeyboard.instance.removeHandler(_onKey);
    _activity.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final int warnings =
        SecurityWarning.shown(widget.warnings).length +
        (widget.screen.eraseAfterLost ? 1 : 0);
    final Chats? chats = widget.chats;
    final PageScene scene = PageScene(
      session: widget,
      warnings: warnings,
      onBack: () => _open(null),
      onSecurity: () => _open(securityPage),
      onProxy: () => _open(proxyPage),
    );
    final Widget? over =
        _page?.build(context, scene) ??
        (chats == null ? AccountView(scene: scene) : null);
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Widget screens = Stack(
      children: <Widget>[
        // Чати лишаються й під іншим екраном: набране не губиться, а прочитаним, поки їх не
        // видно, нічого не стає.
        if (chats != null)
          Visibility(
            visible: over == null,
            maintainState: true,
            child: _designed(
              ChatsView(
                key: ObjectKey(chats),
                chats: chats,
                safety: widget.safety,
                link: widget.link,
                failedAttempts: widget.screen.failedAttempts,
                warnings: warnings,
                softErase: widget.warnings.contains(SecurityWarning.softErase),
                secretsLost: widget.secretsLost,
                onActive: widget.onActive,
                onLock: widget.onLock,
                onSecurity: scene.onSecurity,
                onFolders: () => _open(talkPage),
                account: widget.account,
                menu: <MainMenuEntry>[
                  for (final AppPage page in appPages)
                    (
                      icon: page.icon,
                      label: page.label(l10n, scene),
                      dot: page.warns?.call(scene) ?? false,
                      run: () => _open(page),
                    ),
                ],
                calls: widget.calls,
              ),
            ),
          ),
        ?over,
        Positioned.fill(
          // Обличчя того, хто дзвонить, — те саме, що в чатах.
          child: chats == null
              ? CallView(calls: widget.calls)
              : FaceScope(
                  faces: chats.faces,
                  child: CallView(calls: widget.calls, photoOf: chats.photoOf),
                ),
        ),
      ],
    );
    return Column(
      children: <Widget>[
        DesignTrial(designs: widget.designs),
        CallBar(calls: widget.calls),
        if (chats != null)
          RecordBar(chats: chats, calls: widget.calls, covered: over != null),
        if (chats != null)
          VoiceBar(chats: chats, calls: widget.calls, covered: over != null),
        if (chats != null) MusicBar(music: chats.music, onShow: _showSong),
        AccountNoticeBar(accounts: widget.accounts),
        Expanded(child: screens),
      ],
    );
  }

  /// Дизайн діє лише на чати: безпека, акаунт і сам «Вигляд» — завжди стандартні (інваріант 14).
  Widget _designed(Widget chats) => ListenableBuilder(
    listenable: widget.designs,
    builder: (BuildContext context, Widget? chats) => LookScope(
      look: widget.designs.looks.of(Theme.of(context).brightness),
      child: chats!,
    ),
    child: chats,
  );

  void _showSong(int chat, int id) {
    _open(null);
    widget.chats?.goToChat(chat, at: id);
  }

  void _open(AppPage? page) {
    // Відео під іншим екраном не видно. Те, що лише звучить, і запис мають свої рядки над ним:
    // `VoiceBar`, `MusicBar`, `RecordBar`.
    if (page != null) {
      widget.chats?.films.leave();
    }
    setState(() => _page = page);
  }
}
