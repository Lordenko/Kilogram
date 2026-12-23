import 'package:material_ui/material_ui.dart';

import '../core/core_client.dart';
import '../design/parts/settings.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/screen_body.dart';

/// «Вигляд»: світла, темна чи як у системі.
class LookView extends StatelessWidget {
  const LookView({
    required this.mode,
    required this.onMode,
    required this.onBack,
    super.key,
  });

  /// `null` — ядро ще не сказало.
  final ThemeChoice? mode;

  /// `null` — попередня зміна ще записується.
  final ValueChanged<ThemeChoice>? onMode;
  final VoidCallback onBack;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final ValueChanged<ThemeChoice>? onMode = mode == null ? null : this.onMode;
    return ScreenBody(
      children: <Widget>[
        ScreenTitle(l10n.lookTitle),
        SettingsSection(
          title: l10n.lookTheme,
          children: <Widget>[
            for (final (ThemeChoice choice, String label)
                in <(ThemeChoice, String)>[
                  (ThemeChoice.system, l10n.lookThemeSystem),
                  (ThemeChoice.light, l10n.lookThemeLight),
                  (ThemeChoice.dark, l10n.lookThemeDark),
                ])
              SettingsRow(
                label: label,
                selected: mode == choice,
                onTap: onMode == null ? null : () => onMode(choice),
              ),
          ],
        ),
        OutlinedButton(onPressed: onBack, child: Text(l10n.actionBack)),
      ],
    );
  }
}
