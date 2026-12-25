import 'package:flutter/foundation.dart' show kReleaseMode;
import 'package:material_ui/material_ui.dart';

import '../core/core_client.dart';
import '../l10n/generated/app_localizations.dart';
import '../security/safety.dart';
import '../system/system_settings.dart';
import '../widgets/screen_body.dart';
import 'devices_view.dart';
import 'guard_form.dart';
import 'guard_pages.dart';
import 'system_pages.dart';

/// Налаштування блокування й попередження про слабкі місця цього пристрою. Показує лише те, що
/// відповіло ядро: перемикач, який зрушив сам, збрехав би, якби запис не вдався.
class SecurityView extends StatefulWidget {
  const SecurityView({
    required this.safety,
    required this.system,
    required this.link,
    required this.onActive,
    required this.minPasswordChars,
    required this.hasAccount,
    required this.lock,
    required this.warnings,
    required this.eraseAfterLost,
    required this.onChanged,
    required this.callsDirect,
    required this.onCallsDirect,
    required this.onDesignReset,
    required this.onBack,
    super.key,
  });

  final Safety safety;
  final SystemSettings system;

  /// Чи є зв'язок: його показує екран проксі.
  final LinkState link;

  /// Користувач щось набирає.
  final VoidCallback onActive;

  /// Найменша довжина нового пароля.
  final int minPasswordChars;

  /// Чи є акаунт, а з ним і його пристрої.
  final bool hasAccount;
  final LockPrefs lock;
  final Set<SecurityWarning> warnings;
  final bool eraseAfterLost;

  /// `null` — попередня зміна ще записується.
  final ValueChanged<LockPrefs>? onChanged;

  /// Чи з'єднуватись із контактами напряму; `null` — ядро ще не сказало.
  final bool? callsDirect;

  /// `null` — попередня зміна ще записується.
  final ValueChanged<bool>? onCallsDirect;

  /// Стандартний дизайн: сюди можна дійти й тоді, коли з чатами вже нічого не вдіяти.
  final VoidCallback onDesignReset;
  final VoidCallback onBack;

  @override
  State<SecurityView> createState() => _SecurityViewState();
}

enum _Page {
  password,
  reserve,
  duress,
  hidden,
  devices,
  limit,
  proxy,
  notify,
  privacy,
}

class _SecurityViewState extends State<SecurityView> {
  static const List<int> _idleMinutes = <int>[1, 5, 15, 30, 60];

  /// Від `ERASE_AFTER_MIN` до `ERASE_AFTER_MAX` у `kg-vault`.
  static const List<int> _eraseAfter = <int>[5, 10, 20, 50];

  /// Екран однієї дії; `null` — перелік.
  _Page? _page;

  /// Межа спроб, на яку ще треба згода.
  int? _confirmsAfter;

  /// Стирання без питань — лише після окремої згоди. Не діалогом: він лежав би поверх екрана,
  /// який змінило ядро.
  bool _confirmsErase = false;

  void _setPanicErases(bool on) {
    setState(() => _confirmsErase = on);
    if (!on) {
      widget.onChanged?.call(widget.lock.copyWith(panicErases: false));
    }
  }

  @override
  void initState() {
    super.initState();
    // Повернулись із форми, нічого не зробивши, або в резервний акаунт уже входили (AUDIT.md
    // U160): сказати про це нічого.
    if (widget.safety.answer
        case GuardRefused() || GuardSucceeded(deed: GuardDeed.reserveReady)) {
      widget.safety.forgetAnswer();
    }
  }

  @override
  void dispose() {
    widget.safety.forgetAnswer();
    super.dispose();
  }

  void _back() => setState(() {
    widget.safety.forgetAnswer();
    _page = null;
  });

  /// Послаблена межа, на яку ядро спитає пароль.
  int _weaker = 0;

  void _setEraseAfter(int times) {
    final Safety safety = widget.safety;
    setState(() {
      if (safety.isWeaker(times)) {
        _confirmsAfter = null;
        _weaker = times;
        _page = _Page.limit;
      } else {
        // Та, що й діє, нічого не міняє: питати згоди немає на що.
        _confirmsAfter = times == safety.shownEraseAfter ? null : times;
      }
    });
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: widget.safety,
    builder: (BuildContext context, Widget? child) =>
        switch (widget.safety.answer) {
          final GuardSucceeded answer => GuardDonePage(
            answer: answer,
            onBack: _back,
          ),
          _ => _screen(context),
        },
  );

  Widget _screen(BuildContext context) => switch (_page) {
    null => _menu(context),
    _Page.password => ChangePasswordPage(
      safety: widget.safety,
      minChars: widget.minPasswordChars,
      onBack: _back,
    ),
    _Page.reserve => ReservePage(safety: widget.safety, onBack: _back),
    _Page.duress => DuressPage(
      safety: widget.safety,
      minChars: widget.minPasswordChars,
      onBack: _back,
    ),
    _Page.hidden => HiddenPage(
      safety: widget.safety,
      minChars: widget.minPasswordChars,
      onBack: _back,
    ),
    _Page.devices => DevicesView(safety: widget.safety, onBack: _back),
    _Page.limit => WeakerLimitPage(
      safety: widget.safety,
      times: _weaker,
      onBack: _back,
    ),
    _Page.proxy => ProxyPage(
      settings: widget.system,
      link: widget.link,
      onActive: widget.onActive,
      onBack: _back,
    ),
    _Page.notify => NotifyPage(settings: widget.system, onBack: _back),
    _Page.privacy => PrivacyPage(settings: widget.system, onBack: _back),
  };

  /// Рядки однакові в кожному профілі: що з цього вже є, екран не каже (інваріант 6).
  List<Widget> _pages(AppLocalizations l10n) => <Widget>[
    for (final (_Page page, IconData icon, String title, String hint)
        in <(_Page, IconData, String, String)>[
          (
            _Page.password,
            Icons.password,
            l10n.changePasswordTitle,
            l10n.changePasswordHint,
          ),
          (
            _Page.reserve,
            Icons.switch_account_outlined,
            l10n.reserveTitle,
            l10n.reserveHint,
          ),
          (
            _Page.duress,
            Icons.front_hand_outlined,
            l10n.duressTitle,
            l10n.duressHint,
          ),
          (
            _Page.hidden,
            Icons.layers_outlined,
            l10n.hiddenTitle,
            l10n.hiddenHint,
          ),
          if (widget.hasAccount) ...<(_Page, IconData, String, String)>[
            (_Page.devices, Icons.devices, l10n.devicesTitle, l10n.devicesHint),
            (
              _Page.privacy,
              Icons.visibility_off_outlined,
              l10n.privacyTitle,
              l10n.privacyHint,
            ),
          ],
          (
            _Page.notify,
            Icons.notifications_none,
            l10n.notifyTitle,
            l10n.notifyHint,
          ),
          (_Page.proxy, Icons.alt_route, l10n.proxyTitle, l10n.proxyHint),
        ])
      ListTile(
        leading: Icon(icon),
        title: Text(title),
        subtitle: Text(hint),
        trailing: const Icon(Icons.chevron_right),
        onTap: () => setState(() => _page = page),
      ),
  ];

  List<Widget> _eraseAfterChoice(BuildContext context, AppLocalizations l10n) {
    final Safety safety = widget.safety;
    final int shown = safety.shownEraseAfter;
    final int? wanted = _confirmsAfter;
    final bool ready = safety.eraseAfter != null;
    return <Widget>[
      Text(
        l10n.eraseAfterLabel,
        style: Theme.of(context).textTheme.titleMedium,
        textAlign: TextAlign.center,
      ),
      Wrap(
        alignment: WrapAlignment.center,
        spacing: screenGap / 2,
        runSpacing: screenGap / 2,
        children: <Widget>[
          for (final int times in <int>{0, ..._eraseAfter, shown})
            ChoiceChip(
              label: Text(l10n.eraseAfterTimes(times)),
              selected: times == (wanted ?? shown),
              onSelected: ready ? (_) => _setEraseAfter(times) : null,
            ),
        ],
      ),
      Text(
        l10n.eraseAfterHint,
        style: Theme.of(context).textTheme.bodySmall,
        textAlign: TextAlign.center,
      ),
      if (wanted != null) ...<Widget>[
        ErrorNote(l10n.eraseAfterConfirm(wanted)),
        Wrap(
          alignment: WrapAlignment.center,
          spacing: screenGap / 2,
          runSpacing: screenGap / 2,
          children: <Widget>[
            TextButton(
              onPressed: () => setState(() => _confirmsAfter = null),
              child: Text(l10n.actionCancel),
            ),
            FilledButton(
              onPressed: ready
                  ? () {
                      setState(() => _confirmsAfter = null);
                      safety.setEraseAfter(wanted);
                    }
                  : null,
              child: Text(l10n.panicErasesEnable),
            ),
          ],
        ),
      ],
    ];
  }

  Widget _menu(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final LockPrefs lock = widget.lock;
    final ValueChanged<LockPrefs>? onChanged = widget.onChanged;
    return ScreenBody(
      children: <Widget>[
        ScreenTitle(l10n.securityTitle),
        for (final String text in _warningTexts(l10n)) WarningTile(text),
        if (widget.safety.hasNoCloudPassword)
          WarningTile(l10n.twoFactorMissing),
        // Замість попереджень, яких не виправити: файли в теці людини, а чипа збірка не чіпає
        // (AUDIT.md D180).
        if (!kReleaseMode)
          ListTile(
            leading: const Icon(Icons.info_outline),
            title: Text(l10n.securityDevBuild),
          ),
        // Не попередження: метод вводу звідси не видно, тож це правда для кожного й завжди
        // (AUDIT.md D61).
        ListTile(
          leading: const Icon(Icons.info_outline),
          title: Text(l10n.securityInputMethod),
        ),
        ..._pages(l10n),
        const Divider(),
        Text(
          l10n.lockIdleLabel,
          style: Theme.of(context).textTheme.titleMedium,
          textAlign: TextAlign.center,
        ),
        Wrap(
          alignment: WrapAlignment.center,
          spacing: screenGap / 2,
          runSpacing: screenGap / 2,
          children: <Widget>[
            for (final int minutes in <int>{..._idleMinutes, lock.idleMinutes})
              ChoiceChip(
                label: Text(l10n.lockIdleMinutes(minutes)),
                selected: minutes == lock.idleMinutes,
                onSelected: onChanged == null
                    ? null
                    : (_) => onChanged(lock.copyWith(idleMinutes: minutes)),
              ),
          ],
        ),
        Text(
          l10n.lockIdleHint,
          style: Theme.of(context).textTheme.bodySmall,
          textAlign: TextAlign.center,
        ),
        SwitchListTile(
          title: Text(l10n.lockOnBlur),
          subtitle: Text(l10n.lockOnBlurHint),
          value: lock.onBlur,
          onChanged: onChanged == null
              ? null
              : (bool on) => onChanged(lock.copyWith(onBlur: on)),
        ),
        SwitchListTile(
          title: Text(l10n.lockStrict),
          subtitle: Text(l10n.lockStrictHint),
          value: lock.strict,
          onChanged: onChanged == null
              ? null
              : (bool on) => onChanged(lock.copyWith(strict: on)),
        ),
        SwitchListTile(
          title: Text(l10n.panicErases),
          subtitle: Text(l10n.panicErasesHint),
          value: lock.panicErases,
          onChanged: onChanged == null || _confirmsErase
              ? null
              : _setPanicErases,
        ),
        if (_confirmsErase) ...<Widget>[
          ErrorNote(l10n.panicErasesConfirm),
          Wrap(
            alignment: WrapAlignment.center,
            spacing: screenGap / 2,
            runSpacing: screenGap / 2,
            children: <Widget>[
              TextButton(
                onPressed: () => setState(() => _confirmsErase = false),
                child: Text(l10n.actionCancel),
              ),
              FilledButton(
                onPressed: onChanged == null
                    ? null
                    : () {
                        setState(() => _confirmsErase = false);
                        onChanged(lock.copyWith(panicErases: true));
                      },
                child: Text(l10n.panicErasesEnable),
              ),
            ],
          ),
        ],
        ..._eraseAfterChoice(context, l10n),
        if (widget.callsDirect case final bool direct)
          SwitchListTile(
            title: Text(l10n.callsDirect),
            subtitle: Text(l10n.callsDirectHint),
            value: direct,
            onChanged: widget.onCallsDirect,
          ),
        ListTile(
          title: Text(l10n.designReset),
          subtitle: Text(l10n.designResetHint),
          onTap: widget.onDesignReset,
        ),
        OutlinedButton(onPressed: widget.onBack, child: Text(l10n.actionBack)),
      ],
    );
  }

  List<String> _warningTexts(AppLocalizations l10n) => <String>[
    for (final SecurityWarning warning in SecurityWarning.values)
      if (widget.warnings.contains(warning))
        switch (warning) {
          SecurityWarning.replaceable => l10n.warningReplaceable,
          SecurityWarning.weakerMemory => l10n.warningWeakerMemory,
          SecurityWarning.sharedParent => l10n.warningSharedParent,
          SecurityWarning.weakerSandbox => l10n.warningWeakerSandbox,
          SecurityWarning.lockUnseen => l10n.warningLockUnseen,
          SecurityWarning.sleepUnheld => l10n.warningSleepUnheld,
          SecurityWarning.keepsOld => l10n.warningKeepsOld,
          SecurityWarning.softErase => l10n.warningSoftErase,
          SecurityWarning.secretsLost => l10n.warningSecretsLost,
        },
    if (widget.eraseAfterLost) l10n.warningEraseAfterLost,
  ];
}
