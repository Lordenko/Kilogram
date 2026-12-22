import 'dart:ui' show FrameTiming;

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

  /// Екран намальовано на відеокарті: власник бачить кількість невдалих спроб.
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

  void _stopWaiting() {
    if (_frame != null) {
      _frame = null;
      WidgetsBinding.instance.removeTimingsCallback(_onDrawn);
    }
  }

  @override
  void dispose() {
    _stopWaiting();
    super.dispose();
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
