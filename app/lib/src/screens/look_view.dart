import 'package:material_ui/material_ui.dart';

import '../core/core_client.dart';
import '../design/design_show.dart';
import '../design/parts/settings.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/screen_body.dart';
import 'design_panel.dart';

/// «Вигляд»: світла, темна чи як у системі, і дизайн чатів. Сам цей екран дизайн не міняє: звідси
/// мусить бути шлях назад (інваріант 14).
class LookView extends StatelessWidget {
  const LookView({
    required this.mode,
    required this.onMode,
    required this.designs,
    required this.onBack,
    super.key,
  });

  /// `null` — ядро ще не сказало.
  final ThemeChoice? mode;

  /// `null` — попередня зміна ще записується.
  final ValueChanged<ThemeChoice>? onMode;
  final DesignShow designs;
  final VoidCallback onBack;

  /// Прикладу чатів у вузькому стовпчику не роздивитись.
  static const double _wide = 760;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: designs,
    builder: (BuildContext context, Widget? _) => _screen(context),
  );

  Widget _screen(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final ValueChanged<ThemeChoice>? onMode = mode == null ? null : this.onMode;
    return ScreenBody(
      maxWidth: designs.preview == null ? 420 : _wide,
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
        // Сам «Вигляд» дизайн не міняє, тож пробу видно лише на чатах.
        DesignPanel(designs: designs, onTrial: onBack),
        OutlinedButton(onPressed: onBack, child: Text(l10n.actionBack)),
      ],
    );
  }
}
