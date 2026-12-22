import 'package:material_ui/material_ui.dart';

import '../chats/once_show.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/countdown.dart';
import '../widgets/window_layer.dart';

/// Одноразове фото на все вікно (інваріант 15). Кадр малює runner; ні зберегти, ні скопіювати, ні
/// переслати звідси не можна, і зникає він від будь-якої дії, навіть коли вікно лише втратило
/// фокус.
class OnceView extends StatefulWidget {
  const OnceView({required this.once, super.key});

  final OnceShow once;

  @override
  State<OnceView> createState() => _OnceViewState();
}

class _OnceViewState extends State<OnceView> {
  final Countdown _left = Countdown();
  late final AppLifecycleListener _lifecycle;
  OnceFrame? _frame;

  @override
  void initState() {
    super.initState();
    widget.once.addListener(_onChange);
    _left.addListener(_rebuild);
    _lifecycle = AppLifecycleListener(
      onStateChange: (AppLifecycleState state) {
        if (state != AppLifecycleState.resumed) {
          widget.once.close();
        }
      },
    );
  }

  @override
  void dispose() {
    _lifecycle.dispose();
    widget.once.removeListener(_onChange);
    widget.once.close();
    _left.dispose();
    super.dispose();
  }

  void _rebuild() => setState(() {});

  void _onChange() {
    final OnceFrame? frame = widget.once.frame;
    if (frame != _frame) {
      _frame = frame;
      _left.start(frame?.left ?? Duration.zero);
    }
    setState(() {});
  }

  @override
  Widget build(BuildContext context) {
    final OnceShow once = widget.once;
    final OnceFrame? frame = once.frame;
    if (!once.isOpen) {
      return switch (once.leaving) {
        // Одна точка на один кадр: runner малює в неї чорне, і на відеокарті фото теж немає.
        final int texture => Align(
          alignment: Alignment.topLeft,
          child: SizedBox.square(
            dimension: 1,
            child: Texture(textureId: texture),
          ),
        ),
        null => const SizedBox.shrink(),
      };
    }
    final AppLocalizations l10n = AppLocalizations.of(context);
    return WindowLayer(
      label: l10n.contentOneTime,
      closeLabel: l10n.actionClose,
      onClose: once.close,
      note: frame?.left == null ? null : Text(l10n.onceLeft(_left.clock)),
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        excludeFromSemantics: true,
        onTap: once.close,
        child: frame == null
            ? Center(
                child: CircularProgressIndicator(
                  semanticsLabel: l10n.photoLoading,
                ),
              )
            : FittedBox(
                child: SizedBox(
                  width: frame.width.toDouble(),
                  height: frame.height.toDouble(),
                  child: Texture(textureId: frame.texture),
                ),
              ),
      ),
    );
  }
}
