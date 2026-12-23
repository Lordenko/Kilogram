import 'dart:ui' show FrameTiming;

import 'package:material_ui/material_ui.dart';

import '../accounts/accounts.dart';
import '../calls/call_show.dart';
import '../chats/chats.dart';
import '../core/core_client.dart';
import '../core/user_activity.dart';
import '../l10n/generated/app_localizations.dart';
import '../security/safety.dart';
import '../system/system_settings.dart';
import '../widgets/screen_body.dart';
import 'accounts_view.dart';
import 'call_view.dart';
import 'chats_view.dart';
import 'security_view.dart';
import 'system_pages.dart';

/// Відкритий профіль.
class SessionView extends StatefulWidget {
  const SessionView({
    required this.screen,
    required this.onLock,
    required this.onShown,
    required this.onActive,
    required this.safety,
    required this.system,
    required this.accounts,
    required this.onSwitch,
    required this.lock,
    required this.warnings,
    required this.onLockPrefs,
    required this.telegram,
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

  final Safety safety;
  final SystemSettings system;
  final Accounts accounts;

  /// Показати інший акаунт.
  final ValueChanged<AccountRow> onSwitch;
  final LockPrefs lock;
  final Set<SecurityWarning> warnings;

  /// `null` — попередня зміна ще записується.
  final ValueChanged<LockPrefs>? onLockPrefs;

  /// Вхід у Telegram чи акаунт.
  final Widget telegram;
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

  @override
  State<SessionView> createState() => _SessionViewState();
}

class _SessionViewState extends State<SessionView> {
  late final UserActivity _activity;
  late bool _security = _answered;
  bool _account = false;

  /// Проксі, відкритий з екрана входу.
  bool _proxy = false;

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
    widget.accounts.addListener(_onAccounts);
    widget.safety.addListener(_onSafety);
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

  Entering _entering = Entering.nobody;

  /// Вхід у резервний акаунт починають з екрана безпеки, а йде він під ним.
  void _onAccounts() {
    final Entering entering = widget.accounts.entering;
    if (entering != _entering) {
      setState(() {
        _entering = entering;
        _security = _security && entering != Entering.reserve;
      });
    }
  }

  void _onSafety() {
    if (_answered && !_security) {
      setState(() => _security = true);
    }
  }

  void _stopWaiting() {
    if (_frame != null) {
      _frame = null;
      WidgetsBinding.instance.removeTimingsCallback(_onDrawn);
    }
  }

  @override
  void didUpdateWidget(SessionView old) {
    super.didUpdateWidget(old);
    if (widget.chats == null) {
      // Після виходу й нового входу головний — знову список чатів.
      _account = false;
    }
    if (widget.noted != old.noted) {
      // Чат, на сповіщення про який натиснули, мусить бути видно.
      _account = _security = _proxy = false;
    }
  }

  @override
  void dispose() {
    _stopWaiting();
    widget.accounts.removeListener(_onAccounts);
    widget.safety.removeListener(_onSafety);
    _activity.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final int warnings =
        widget.warnings.length + (widget.screen.eraseAfterLost ? 1 : 0);
    final Chats? chats = widget.chats;
    final bool secretsLost = widget.warnings.contains(
      SecurityWarning.secretsLost,
    );
    final Widget? over = _proxy
        ? ProxyPage(
            settings: widget.system,
            link: widget.link,
            onActive: widget.onActive,
            onBack: () => setState(() => _proxy = false),
          )
        : _security
        ? SecurityView(
            safety: widget.safety,
            system: widget.system,
            link: widget.link,
            onActive: widget.onActive,
            minPasswordChars: widget.screen.minPasswordChars,
            hasAccount: chats != null,
            lock: widget.lock,
            warnings: widget.warnings,
            eraseAfterLost: widget.screen.eraseAfterLost,
            onChanged: widget.onLockPrefs,
            callsDirect: widget.callsDirect,
            onCallsDirect: widget.onCallsDirect,
            onBack: () => setState(() => _security = false),
          )
        : chats == null || _account
        ? _accountScreen(l10n, warnings, secretsLost: secretsLost)
        : null;
    final Widget screens = Stack(
      children: <Widget>[
        // Чати лишаються й під іншим екраном: набране не губиться, а прочитаним, поки їх не
        // видно, нічого не стає.
        if (chats != null)
          Visibility(
            visible: over == null,
            maintainState: true,
            child: ChatsView(
              key: ObjectKey(chats),
              chats: chats,
              safety: widget.safety,
              accounts: widget.accounts,
              link: widget.link,
              failedAttempts: widget.screen.failedAttempts,
              warnings: warnings,
              softErase: widget.warnings.contains(SecurityWarning.softErase),
              secretsLost: secretsLost,
              onActive: widget.onActive,
              onLock: widget.onLock,
              onSecurity: () => setState(() => _security = true),
              onAccount: () => setState(() => _account = true),
              calls: widget.calls,
            ),
          ),
        ?over,
        Positioned.fill(child: CallView(calls: widget.calls)),
      ],
    );
    return Column(
      children: <Widget>[
        CallBar(calls: widget.calls),
        AccountNoticeBar(accounts: widget.accounts),
        Expanded(child: screens),
      ],
    );
  }

  /// Вхід чи акаунт, блокування й безпека.
  Widget _accountScreen(
    AppLocalizations l10n,
    int warnings, {
    required bool secretsLost,
  }) => ScreenBody(
    children: <Widget>[
      // З акаунтом про них каже головний екран.
      if (widget.chats == null && widget.screen.failedAttempts > 0)
        ErrorNote(l10n.sessionFailedAttempts(widget.screen.failedAttempts)),
      if (widget.chats == null && secretsLost)
        ErrorNote(l10n.warningSecretsLost),
      if (_entering == Entering.reserve) ...<Widget>[
        ScreenTitle(l10n.reserveTitle),
        Text(l10n.reserveEnter, textAlign: TextAlign.center),
      ],
      widget.telegram,
      // Однаково в кожному профілі: про інші він не знає, а сказати мусить (інваріант 6).
      if (widget.chats == null)
        Text(
          l10n.accountNewSession,
          style: Theme.of(context).textTheme.bodySmall,
          textAlign: TextAlign.center,
        ),
      // Без нього звідси, буває, й не ввійти.
      if (widget.chats == null)
        TextButton.icon(
          onPressed: () => setState(() => _proxy = true),
          icon: const Icon(Icons.alt_route),
          label: Text(l10n.proxyTitle),
        ),
      AccountsList(accounts: widget.accounts, onSwitch: widget.onSwitch),
      const Divider(),
      OutlinedButton.icon(
        onPressed: widget.onLock,
        icon: const Icon(Icons.lock_outline),
        label: Text(l10n.sessionLock),
      ),
      OutlinedButton.icon(
        onPressed: () => setState(() => _security = true),
        icon: Icon(
          warnings == 0 ? Icons.shield_outlined : Icons.gpp_maybe_outlined,
        ),
        label: Text(l10n.securityOpen(warnings)),
      ),
      if (widget.chats != null)
        OutlinedButton(
          onPressed: () => setState(() => _account = false),
          child: Text(l10n.actionBack),
        ),
      ?widget.dev,
    ],
  );
}
