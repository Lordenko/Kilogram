import 'dart:math' as math;

import 'package:flutter/gestures.dart';
import 'package:flutter/widgets.dart';

import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/app_icon.dart';
import 'motion.dart';

/// Відповісти, протягнувши повідомлення вліво. Мишею — ні: нею в тому самому місці виділяють текст,
/// а меню й так під рукою.
class SwipeReply extends StatefulWidget {
  const SwipeReply({required this.find, required this.child, super.key});

  /// Що зробити; `null` — на це повідомлення не відповісти. Питаємо, лише коли вже тягнуть.
  final VoidCallback? Function() find;
  final Widget child;

  @override
  State<SwipeReply> createState() => _SwipeReplyState();
}

class _SwipeReplyState extends State<SwipeReply>
    with SingleTickerProviderStateMixin {
  /// Звідки жест уже діє, і далі за що рядок не йде.
  static const double _enough = 48;
  static const double _most = 72;

  AnimationController? _back;
  VoidCallback? _reply;
  double _by = 0;
  double _from = 0;

  void _start(DragStartDetails _) {
    _back?.stop();
    _reply = widget.find();
  }

  void _move(DragUpdateDetails drag) {
    if (_reply != null) {
      setState(() => _by = (_by - drag.delta.dx).clamp(0, _most));
    }
  }

  void _end([DragEndDetails? _]) {
    final VoidCallback? reply = _by >= _enough ? _reply : null;
    _reply = null;
    if (_by != 0) {
      if (Motion.of(context).chat) {
        _from = _by;
        (_back ??= AnimationController(vsync: this, duration: Times.row)
              ..addListener(
                () => setState(
                  () => _by =
                      _from * (1 - Curves.easeOut.transform(_back!.value)),
                ),
              ))
            .forward(from: 0);
      } else {
        setState(() => _by = 0);
      }
    }
    reply?.call();
  }

  void _cancel() {
    _by = math.min(_by, _enough - 1);
    _end();
  }

  @override
  void dispose() {
    _back?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => RawGestureDetector(
    excludeFromSemantics: true,
    gestures: <Type, GestureRecognizerFactory>{
      HorizontalDragGestureRecognizer:
          GestureRecognizerFactoryWithHandlers<HorizontalDragGestureRecognizer>(
            () => HorizontalDragGestureRecognizer(
              supportedDevices: const <PointerDeviceKind>{
                PointerDeviceKind.touch,
                PointerDeviceKind.stylus,
                PointerDeviceKind.trackpad,
              },
            ),
            (HorizontalDragGestureRecognizer drag) => drag
              ..onStart = _start
              ..onUpdate = _move
              ..onEnd = _end
              ..onCancel = _cancel,
          ),
    },
    child: Stack(
      fit: StackFit.passthrough,
      clipBehavior: Clip.none,
      children: <Widget>[
        Transform.translate(offset: Offset(-_by, 0), child: widget.child),
        if (_by > 0)
          Positioned(
            right: 12,
            top: 0,
            bottom: 0,
            child: Center(child: _mark(context)),
          ),
      ],
    ),
  );

  Widget _mark(BuildContext context) {
    final Look look = Look.of(context);
    final double t = (_by / _enough).clamp(0, 1);
    return Opacity(
      opacity: t,
      child: Transform.scale(
        scale: 0.5 + 0.5 * t,
        child: DecoratedBox(
          decoration: BoxDecoration(
            color: look.color(ColorRole.serviceBg),
            shape: BoxShape.circle,
          ),
          child: Padding(
            padding: const EdgeInsets.all(6),
            child: AppIconView(
              AppIcon.reply,
              color: look.color(ColorRole.serviceFg),
              size: 20,
            ),
          ),
        ),
      ),
    );
  }
}
