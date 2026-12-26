import 'package:material_ui/material_ui.dart';

import '../core/core_client.dart';
import '../design/design_show.dart';
import '../design/generated.dart' show standardDesign;
import '../design/lock_look.dart';
import '../design/parts/settings.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/screen_body.dart';
import 'design_panel.dart';
import 'lock_look_panel.dart';
import 'motion_panel.dart';

/// «Вигляд»: світла, темна чи як у системі, і дизайн чатів. Сам цей екран дизайн не міняє: звідси
/// мусить бути шлях назад (інваріант 14).
class LookView extends StatefulWidget {
  const LookView({
    required this.mode,
    required this.onMode,
    required this.designs,
    required this.lockLook,
    required this.lockColors,
    required this.onLockLook,
    required this.onMotion,
    required this.onBack,
    super.key,
  });

  /// `null` — ядро ще не сказало.
  final ThemeChoice? mode;

  /// `null` — попередня зміна ще записується.
  final ValueChanged<ThemeChoice>? onMode;
  final DesignShow designs;

  /// Кольори екрана блокування.
  final LockLook lockLook;

  /// Запис кольорів дизайну для нього: [CoreClient.lockColors].
  final List<int> Function(List<int> cells, {bool? dark}) lockColors;

  /// `null` — попередня зміна ще записується.
  final ValueChanged<List<int>>? onLockLook;
  final ValueChanged<MotionOff> onMotion;
  final VoidCallback onBack;

  @override
  State<LookView> createState() => _LookViewState();
}

class _LookViewState extends State<LookView> {
  /// Прикладу чатів у вузькому стовпчику не роздивитись.
  static const double _wide = 760;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: widget.designs,
    builder: (BuildContext context, Widget? _) => _screen(context),
  );

  Widget _screen(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final DesignShow designs = widget.designs;
    final ThemeChoice? mode = widget.mode;
    final ValueChanged<ThemeChoice>? onMode = mode == null
        ? null
        : widget.onMode;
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
        MotionPanel(onChanged: widget.onMotion),
        // Сам «Вигляд» дизайн не міняє, тож пробу видно лише на чатах.
        DesignPanel(
          designs: designs,
          onTrial: widget.onBack,
          lock: LockLookPanel(
            shown: widget.lockLook,
            own: _own(mode, designs.file),
            onChanged: mode == null || designs.state == DesignState.trial
                ? null
                : widget.onLockLook,
          ),
        ),
        OutlinedButton(onPressed: widget.onBack, child: Text(l10n.actionBack)),
      ],
    );
  }

  (ThemeChoice?, DesignFile)? _from;
  List<int> _colors = const <int>[];

  /// Кольори, що зараз на чатах. Той самий список, доки вони ті самі: згода — саме про них.
  List<int> _own(ThemeChoice? mode, DesignFile file) {
    if (_from != (mode, file)) {
      _from = (mode, file);
      _colors = widget.lockColors(
        file.isAccepted ? file.cells : standardDesign,
        dark: switch (mode) {
          ThemeChoice.light => false,
          ThemeChoice.dark => true,
          ThemeChoice.system || null => null,
        },
      );
    }
    return _colors;
  }
}
