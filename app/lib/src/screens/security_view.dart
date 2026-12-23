import 'package:material_ui/material_ui.dart';

import '../core/core_client.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/screen_body.dart';

/// Налаштування блокування й попередження про слабкі місця цього пристрою. Показує лише те, що
/// відповіло ядро: перемикач, який зрушив сам, збрехав би, якби запис не вдався.
class SecurityView extends StatefulWidget {
  const SecurityView({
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

class _SecurityViewState extends State<SecurityView> {
  static const List<int> _idleMinutes = <int>[1, 5, 15, 30, 60];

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
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final LockPrefs lock = widget.lock;
    final ValueChanged<LockPrefs>? onChanged = widget.onChanged;
    return ScreenBody(
      children: <Widget>[
        ScreenTitle(l10n.securityTitle),
        for (final String text in _warningTexts(l10n))
          ListTile(
            leading: Icon(
              Icons.warning_amber,
              color: Theme.of(context).colorScheme.error,
            ),
            title: Text(text),
          ),
        // Не попередження: метод вводу звідси не видно, тож це правда для кожного й завжди
        // (AUDIT.md D61).
        ListTile(
          leading: const Icon(Icons.info_outline),
          title: Text(l10n.securityInputMethod),
        ),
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
