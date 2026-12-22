import 'package:material_ui/material_ui.dart';

import '../core/core_client.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/screen_body.dart';

/// Відкритий профіль. Чатів ще немає (фаза 2).
class SessionView extends StatelessWidget {
  const SessionView({required this.screen, required this.onLock, super.key});

  final SessionScreen screen;
  final VoidCallback onLock;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    return ScreenBody(
      children: <Widget>[
        if (screen.failedAttempts > 0)
          ErrorNote(l10n.sessionFailedAttempts(screen.failedAttempts)),
        Text(l10n.sessionEmpty, textAlign: TextAlign.center),
        FilledButton.icon(
          onPressed: onLock,
          icon: const Icon(Icons.lock_outline),
          label: Text(l10n.sessionLock),
        ),
      ],
    );
  }
}
