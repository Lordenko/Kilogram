import 'package:material_ui/material_ui.dart';

import '../accounts/accounts.dart';
import '../chats/chats.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/parts/app_icon.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/screen_body.dart';
import 'accounts_view.dart';
import 'bots_view.dart';
import 'look_view.dart';
import 'security_view.dart';
import 'session_view.dart';
import 'storage_view.dart';
import 'system_pages.dart';
import 'talk_view.dart';

/// Що сторінка знає про відкритий профіль.
@immutable
class PageScene {
  const PageScene({
    required this.session,
    required this.warnings,
    required this.onBack,
    required this.onSecurity,
    required this.onProxy,
  });

  final SessionView session;

  /// Скільки попереджень на екрані «Безпека».
  final int warnings;
  final VoidCallback onBack;
  final VoidCallback onSecurity;

  /// Проксі з екрана входу: без нього звідти, буває, й не ввійти.
  final VoidCallback onProxy;
}

/// Екран, що відкривається поверх чатів із головного меню.
@immutable
class AppPage {
  const AppPage({
    required this.icon,
    required this.label,
    required this.build,
    this.warns,
  });

  final AppIcon icon;
  final String Function(AppLocalizations l10n, PageScene scene) label;
  final Widget Function(BuildContext context, PageScene scene) build;

  /// Чи ставити крапку: там є що подивитись.
  final bool Function(PageScene scene)? warns;
}

/// Головне меню, згори вниз. Новий екран — рядок тут і файл поруч (`ARCHITECTURE.md` §9.3).
const List<AppPage> appPages = <AppPage>[
  AppPage(
    icon: AppIcon.contacts,
    label: _accountLabel,
    build: _account,
    warns: _accountWarns,
  ),
  talkPage,
  AppPage(icon: AppIcon.bot, label: _botsLabel, build: _bots),
  AppPage(icon: AppIcon.palette, label: _lookLabel, build: _look),
  AppPage(icon: AppIcon.storage, label: _storageLabel, build: _storage),
  securityPage,
];

const AppPage talkPage = AppPage(
  icon: AppIcon.folderSetup,
  label: _talkLabel,
  build: _talk,
);

String _talkLabel(AppLocalizations l10n, PageScene _) => l10n.talkTitle;

/// Без акаунта чатів немає, а з ними — ні папок, ні перепитувань.
Widget _talk(BuildContext context, PageScene scene) =>
    switch (scene.session.chats) {
      null => AccountView(scene: scene),
      final Chats chats => TalkView(chats: chats, onBack: scene.onBack),
    };

String _botsLabel(AppLocalizations l10n, PageScene _) => l10n.dutyBots;

Widget _bots(BuildContext context, PageScene scene) =>
    switch (scene.session.chats) {
      null => AccountView(scene: scene),
      final Chats chats => BotsView(chats: chats, onBack: scene.onBack),
    };

const AppPage securityPage = AppPage(
  icon: AppIcon.twoStep,
  label: _securityLabel,
  build: _security,
  warns: _securityWarns,
);

/// Поза меню: з акаунтом вона є на екрані безпеки.
const AppPage proxyPage = AppPage(
  icon: AppIcon.network,
  label: _proxyLabel,
  build: _proxy,
);

String _proxyLabel(AppLocalizations l10n, PageScene _) => l10n.proxyTitle;

Widget _proxy(BuildContext context, PageScene scene) => ProxyPage(
  settings: scene.session.system,
  link: scene.session.link,
  onActive: scene.session.onActive,
  onBack: scene.onBack,
);

/// Скільки непрочитаного в акаунтів, яких на екрані немає.
String _accountLabel(AppLocalizations l10n, PageScene scene) =>
    l10n.accountOpen(scene.session.accounts.unreadElsewhere);

bool _accountWarns(PageScene scene) {
  final Accounts accounts = scene.session.accounts;
  return accounts.unreadElsewhere > 0 || accounts.alertElsewhere;
}

Widget _account(BuildContext context, PageScene scene) =>
    AccountView(scene: scene);

String _lookLabel(AppLocalizations l10n, PageScene _) => l10n.lookTitle;

Widget _look(BuildContext context, PageScene scene) => LookView(
  mode: scene.session.themeMode,
  onMode: scene.session.onThemeMode,
  designs: scene.session.designs,
  lockLook: scene.session.lockLook,
  lockColors: scene.session.lockColors,
  onLockLook: scene.session.onLockLook,
  onMotion: scene.session.onMotion,
  onBack: scene.onBack,
);

String _storageLabel(AppLocalizations l10n, PageScene _) => l10n.storageTitle;

Widget _storage(BuildContext context, PageScene scene) =>
    switch (scene.session.chats) {
      final Chats chats => StorageView(
        cache: chats.cache,
        settings: scene.session.system,
        onBack: scene.onBack,
      ),
      // Меню з цим рядком без акаунта немає.
      null => AccountView(scene: scene),
    };

String _securityLabel(AppLocalizations l10n, PageScene scene) =>
    l10n.securityOpen(scene.warnings);

bool _securityWarns(PageScene scene) => scene.warnings > 0;

Widget _security(BuildContext context, PageScene scene) {
  final SessionView session = scene.session;
  return SecurityView(
    safety: session.safety,
    system: session.system,
    link: session.link,
    onActive: session.onActive,
    minPasswordChars: session.screen.minPasswordChars,
    hasAccount: session.chats != null,
    lock: session.lock,
    warnings: SecurityWarning.shown(session.warnings),
    eraseAfterLost: session.screen.eraseAfterLost,
    onChanged: session.onLockPrefs,
    callsDirect: session.callsDirect,
    onCallsDirect: session.onCallsDirect,
    onDesignReset: session.designs.reset,
    onBack: scene.onBack,
  );
}

/// Вхід чи акаунт, блокування й безпека. Без акаунта він же й головний.
class AccountView extends StatelessWidget {
  const AccountView({required this.scene, super.key});

  final PageScene scene;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final SessionView session = scene.session;
    final bool main = session.chats == null;
    return ScreenBody(
      children: <Widget>[
        // З акаунтом про них каже головний екран.
        if (main && session.screen.failedAttempts > 0)
          ErrorNote(l10n.sessionFailedAttempts(session.screen.failedAttempts)),
        if (main && session.secretsLost) ErrorNote(l10n.warningSecretsLost),
        if (session.accounts.entering == Entering.reserve) ...<Widget>[
          ScreenTitle(l10n.reserveTitle),
          Text(l10n.reserveEnter, textAlign: TextAlign.center),
        ],
        session.telegram,
        // Однаково в кожному профілі: про інші він не знає, а сказати мусить (інваріант 6).
        if (main)
          Text(
            l10n.accountNewSession,
            style: Theme.of(context).textTheme.bodySmall,
            textAlign: TextAlign.center,
          ),
        if (main)
          TextButton.icon(
            onPressed: scene.onProxy,
            icon: const AppIconView(AppIcon.network),
            label: Text(l10n.proxyTitle),
          ),
        AccountsList(accounts: session.accounts, onSwitch: session.onSwitch),
        const Divider(),
        OutlinedButton.icon(
          onPressed: session.onLock,
          icon: const AppIconView(AppIcon.lock),
          label: Text(l10n.sessionLock),
        ),
        OutlinedButton.icon(
          onPressed: scene.onSecurity,
          icon: const AppIconView(AppIcon.twoStep),
          label: Text(l10n.securityOpen(scene.warnings)),
        ),
        if (!main)
          OutlinedButton(onPressed: scene.onBack, child: Text(l10n.actionBack)),
        ?session.dev,
      ],
    );
  }
}
