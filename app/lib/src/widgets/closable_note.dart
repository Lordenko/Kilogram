import 'package:material_ui/material_ui.dart';

import '../design/generated.dart';
import '../design/parts/icon_action.dart';
import '../l10n/generated/app_localizations.dart';
import 'screen_body.dart';

/// Рядок, який стоїть, доки людина його не закриє.
class ClosableNote extends StatelessWidget {
  const ClosableNote(
    this.text, {
    required this.onClose,
    this.tooltip,
    super.key,
  });

  final String text;
  final VoidCallback onClose;

  /// Що зробить хрестик; `null` — просто закриє.
  final String? tooltip;

  @override
  Widget build(BuildContext context) => Row(
    children: <Widget>[
      Expanded(child: ErrorNote(text)),
      IconAction(
        icon: AppIcon.close,
        tip: tooltip ?? AppLocalizations.of(context).actionClose,
        onPressed: onClose,
      ),
    ],
  );
}
