import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/widgets.dart';

import '../design/generated.dart';
import '../design/look.dart';
import '../l10n/generated/app_localizations.dart';
import 'motion.dart';

/// Місце під позначку вибору ліворуч від повідомлення: відсуває його, коли вибір починають, і
/// ховається з ним. Що саме вибрано, знає той, хто веде вибір.
class PickSlot extends StatefulWidget {
  const PickSlot({required this.picked, required this.child, super.key});

  static const double _width = 34;

  /// `null` — зараз не вибирають.
  final bool? picked;
  final Widget child;

  @override
  State<PickSlot> createState() => _PickSlotState();
}

class _PickSlotState extends State<PickSlot>
    with SingleTickerProviderStateMixin {
  /// `null` — тут ще не вибирали: рядків десятки, і рух кожному з них ні до чого.
  AnimationController? _place;

  /// Рядок, що з'явився вже під час вибору, стоїть одразу на місці.
  late bool _opened = widget.picked != null;
  bool _was = false;

  @override
  void didUpdateWidget(PickSlot old) {
    super.didUpdateWidget(old);
    _was = old.picked ?? _was;
    final bool opened = widget.picked != null;
    if (opened == _opened) {
      return;
    }
    final AnimationController place = _place ??= AnimationController(
      vsync: this,
      duration: Times.row,
      value: _opened ? 1 : 0,
    )..addListener(() => setState(() {}));
    _opened = opened;
    if (!Motion.of(context).chat) {
      place.value = opened ? 1 : 0;
    } else if (opened) {
      unawaited(place.forward());
    } else {
      unawaited(place.reverse());
    }
  }

  @override
  void dispose() {
    _place?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final double t = Curves.easeOutCubic.transform(
      _place?.value ?? (_opened ? 1 : 0),
    );
    return Stack(
      fit: StackFit.passthrough,
      children: <Widget>[
        Padding(
          padding: EdgeInsets.only(left: PickSlot._width * t),
          child: widget.child,
        ),
        if (t > 0)
          Positioned(
            left: 10 - PickSlot._width * (1 - t),
            bottom: 6,
            child: PickMark(on: widget.picked ?? _was),
          ),
      ],
    );
  }
}

/// Кругла позначка: галочка в ній домальовується, а знята — стирається.
class PickMark extends StatelessWidget {
  const PickMark({required this.on, super.key});

  static const double size = 22;

  final bool on;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    return Semantics(
      checked: on,
      label: AppLocalizations.of(context).messageSelected,
      child: TweenAnimationBuilder<double>(
        tween: Tween<double>(end: on ? 1 : 0),
        duration: Motion.of(context).chat ? Times.pop : Duration.zero,
        builder: (_, double t, _) => CustomPaint(
          size: const Size.square(size),
          painter: _MarkPainter(
            t,
            back: look.color(ColorRole.accentBg),
            line: look.color(ColorRole.accentFg),
            ring: look.color(ColorRole.serviceFg),
            hole: look.color(ColorRole.serviceBg),
          ),
        ),
      ),
    );
  }
}

class _MarkPainter extends CustomPainter {
  _MarkPainter(
    this.t, {
    required this.back,
    required this.line,
    required this.ring,
    required this.hole,
  });

  final double t;
  final Color back;
  final Color line;
  final Color ring;
  final Color hole;

  @override
  void paint(Canvas canvas, Size size) {
    final Offset middle = size.center(Offset.zero);
    final double radius = size.shortestSide / 2 - 1;
    canvas
      ..drawCircle(middle, radius, Paint()..color = hole)
      ..drawCircle(
        middle,
        radius,
        Paint()
          ..color = ring
          ..style = PaintingStyle.stroke
          ..strokeWidth = 1.5,
      );
    if (t == 0) {
      return;
    }
    canvas.drawCircle(
      middle,
      radius * Curves.easeOut.transform(t),
      Paint()..color = back,
    );
    // Галочка — двома відрізками, один за одним.
    final Offset start = middle + const Offset(-4.5, 0.5);
    final Offset turn = middle + const Offset(-1.5, 3.5);
    final Offset end = middle + const Offset(4.5, -3);
    final double drawn = math.max(0, t * 2 - 1);
    if (drawn > 0) {
      final Path path = Path()..moveTo(start.dx, start.dy);
      final Offset first = Offset.lerp(start, turn, math.min(1, drawn * 3))!;
      path.lineTo(first.dx, first.dy);
      if (drawn > 1 / 3) {
        final Offset last = Offset.lerp(turn, end, (drawn - 1 / 3) * 1.5)!;
        path.lineTo(last.dx, last.dy);
      }
      canvas.drawPath(
        path,
        Paint()
          ..color = line
          ..style = PaintingStyle.stroke
          ..strokeWidth = 1.8
          ..strokeCap = StrokeCap.round
          ..strokeJoin = StrokeJoin.round,
      );
    }
  }

  @override
  bool shouldRepaint(_MarkPainter old) =>
      t != old.t || back != old.back || line != old.line || ring != old.ring;
}
