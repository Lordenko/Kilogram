import 'dart:math' as math;

import 'package:flutter/widgets.dart';

import '../core/talk.dart';
import 'motion.dart';

/// Значок того, що людина зараз робить, — перед словами про це. Без руху він стоїть, а слова кажуть
/// те саме.
class ActivityGlyph extends StatefulWidget {
  const ActivityGlyph({required this.act, required this.color, super.key});

  static const Size size = Size(18, 12);

  final TypingAct act;
  final Color color;

  @override
  State<ActivityGlyph> createState() => _ActivityGlyphState();
}

class _ActivityGlyphState extends State<ActivityGlyph>
    with SingleTickerProviderStateMixin {
  late final AnimationController _turn = AnimationController(
    vsync: this,
    duration: const Duration(milliseconds: 1200),
    value: 0.3,
  );

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (Motion.of(context).chat) {
      _turn.repeat();
    } else {
      _turn
        ..stop()
        ..value = 0.3;
    }
  }

  @override
  void dispose() {
    _turn.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => RepaintBoundary(
    child: CustomPaint(
      size: ActivityGlyph.size,
      painter: _GlyphPainter(_turn, widget.act, widget.color),
    ),
  );
}

class _GlyphPainter extends CustomPainter {
  _GlyphPainter(this.turn, this.act, this.color) : super(repaint: turn);

  final Animation<double> turn;
  final TypingAct act;
  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    final double t = turn.value;
    final Paint paint = Paint()
      ..color = color
      ..strokeCap = StrokeCap.round
      ..strokeWidth = 2;
    final double middle = size.height / 2;
    switch (act) {
      case TypingAct.voice:
        // Рівень голосу: чотири смужки.
        for (int i = 0; i < 4; i++) {
          final double tall =
              2 + 3.5 * (0.5 + 0.5 * math.sin((t + i * 0.27) * 2 * math.pi));
          final double x = 2 + i * 4.5;
          canvas.drawLine(
            Offset(x, middle - tall),
            Offset(x, middle + tall),
            paint,
          );
        }
      case TypingAct.video || TypingAct.round:
        // Іде запис: крапка то ясніша, то блідіша.
        canvas.drawCircle(
          Offset(size.width / 2, middle),
          4,
          paint
            ..color = color.withValues(
              alpha:
                  color.a *
                  (0.4 + 0.6 * (0.5 + 0.5 * math.cos(t * 2 * math.pi))),
            ),
        );
      case TypingAct.photo || TypingAct.file:
        // Файл у дорозі: смужка біжить доріжкою.
        canvas.drawLine(
          Offset(1, middle),
          Offset(size.width - 1, middle),
          paint..color = color.withValues(alpha: color.a * 0.35),
        );
        final double at =
            1 + (size.width - 8) * (0.5 - 0.5 * math.cos(t * 2 * math.pi));
        canvas.drawLine(
          Offset(at, middle),
          Offset(at + 6, middle),
          paint..color = color,
        );
      case TypingAct.text ||
          TypingAct.sticker ||
          TypingAct.game ||
          TypingAct.nothing:
        for (int i = 0; i < 3; i++) {
          final double own = (t - i * 0.16) % 1;
          final double wave = own < 0.5 ? math.sin(own * 2 * math.pi) : 0;
          canvas.drawCircle(
            Offset(3 + i * 6, middle),
            1.4 + 1.1 * wave,
            paint
              ..color = color.withValues(alpha: color.a * (0.5 + 0.5 * wave)),
          );
        }
    }
  }

  @override
  bool shouldRepaint(_GlyphPainter old) => act != old.act || color != old.color;
}

/// Те, що дихає, доки триває: запис, виклик. Без руху просто стоїть.
class Pulsing extends StatefulWidget {
  const Pulsing({
    required this.on,
    required this.moves,
    required this.builder,
    this.period = const Duration(milliseconds: 1000),
    super.key,
  });

  /// Чи триває.
  final bool on;

  /// Чи дозволено рухатись саме цьому.
  final bool Function(Motion motion) moves;
  final Duration period;

  /// Від 0 до 1 і назад; коли стоїть — 1.
  final Widget Function(BuildContext context, double t) builder;

  @override
  State<Pulsing> createState() => _PulsingState();
}

class _PulsingState extends State<Pulsing> with SingleTickerProviderStateMixin {
  late final AnimationController _beat = AnimationController(
    vsync: this,
    duration: widget.period,
    value: 1,
  );
  bool _moves = false;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _moves = widget.moves(Motion.of(context));
    _go();
  }

  @override
  void didUpdateWidget(Pulsing old) {
    super.didUpdateWidget(old);
    if (widget.on != old.on) {
      _go();
    }
  }

  void _go() {
    if (_moves && widget.on) {
      if (!_beat.isAnimating) {
        _beat.repeat(reverse: true);
      }
    } else {
      _beat
        ..stop()
        ..value = 1;
    }
  }

  @override
  void dispose() {
    _beat.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => AnimatedBuilder(
    animation: _beat,
    builder: (BuildContext context, _) =>
        widget.builder(context, Curves.easeInOut.transform(_beat.value)),
  );
}

/// Поступ, що доходить до нового числа плавно, а не стрибками.
class SmoothFraction extends StatelessWidget {
  const SmoothFraction(this.fraction, {required this.builder, super.key});

  /// `null` — скільки лишилось, невідомо.
  final double? fraction;
  final Widget Function(BuildContext context, double? fraction) builder;

  @override
  Widget build(BuildContext context) => switch (fraction) {
    null => builder(context, null),
    final double fraction => TweenAnimationBuilder<double>(
      tween: Tween<double>(end: fraction),
      duration: Motion.of(context).chat ? Times.slide : Duration.zero,
      builder: (BuildContext context, double now, _) => builder(context, now),
    ),
  };
}

/// Слова про те, що людина робить, зі значком перед ними; нічого не робить — лише слова.
class ActivityLine extends StatelessWidget {
  const ActivityLine({
    required this.act,
    required this.color,
    required this.child,
    super.key,
  });

  final TypingAct? act;
  final Color color;
  final Widget child;

  @override
  Widget build(BuildContext context) => switch (act) {
    null => child,
    final TypingAct act => Row(
      mainAxisSize: MainAxisSize.min,
      spacing: 5,
      children: <Widget>[
        ActivityGlyph(act: act, color: color),
        Flexible(child: child),
      ],
    ),
  };
}
