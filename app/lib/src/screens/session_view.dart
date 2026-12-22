import 'package:material_ui/material_ui.dart';

import '../core/core_client.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/screen_body.dart';

/// Відкритий профіль. Чатів ще немає (фаза 2).
class SessionView extends StatefulWidget {
  const SessionView({
    required this.screen,
    required this.onLock,
    required this.onShown,
    this.dev,
    super.key,
  });

  final SessionScreen screen;
  final VoidCallback onLock;

  /// Екран намальовано: власник бачить кількість невдалих спроб.
  final VoidCallback onShown;

  /// Лише збірка розробника.
  final Widget? dev;

  @override
  State<SessionView> createState() => _SessionViewState();
}

class _SessionViewState extends State<SessionView> {
  @override
  void initState() {
    super.initState();
    // Після кадру, а не до нього: процес міг би впасти раніше, ніж щось показав.
    WidgetsBinding.instance.addPostFrameCallback((_) => widget.onShown());
  }

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    return ScreenBody(
      children: <Widget>[
        if (widget.screen.failedAttempts > 0)
          ErrorNote(l10n.sessionFailedAttempts(widget.screen.failedAttempts)),
        Text(l10n.sessionEmpty, textAlign: TextAlign.center),
        FilledButton.icon(
          onPressed: widget.onLock,
          icon: const Icon(Icons.lock_outline),
          label: Text(l10n.sessionLock),
        ),
        ?widget.dev,
      ],
    );
  }
}
