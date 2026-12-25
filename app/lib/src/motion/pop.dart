import 'dart:async';

import 'package:flutter/widgets.dart';

import 'motion.dart';

/// Те, що буває й не буває: кнопка «донизу», дата над повідомленнями, позначка. З'являється й
/// зникає плавно, а сховане ні займає місця в дереві, ні чує натисків.
class Appearing extends StatefulWidget {
  const Appearing({
    required this.visible,
    required this.child,
    this.from = 0.6,
    super.key,
  });

  final bool visible;

  /// З якого розміру росте; 1 — лише проступає.
  final double from;

  /// Поки зникає, показуємо останнє, що було: нового тут уже немає.
  final Widget child;

  @override
  State<Appearing> createState() => _AppearingState();
}

class _AppearingState extends State<Appearing>
    with SingleTickerProviderStateMixin {
  late final AnimationController _place = AnimationController(
    vsync: this,
    duration: Times.pop,
    value: widget.visible ? 1 : 0,
  );
  late final Animation<double> _curve = CurvedAnimation(
    parent: _place,
    curve: Curves.easeOutCubic,
    reverseCurve: Curves.easeInCubic,
  );
  late Widget _last = widget.child;
  bool _moves = false;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _moves = Motion.of(context).chat;
    _go();
  }

  @override
  void didUpdateWidget(Appearing old) {
    super.didUpdateWidget(old);
    if (widget.visible) {
      _last = widget.child;
    }
    if (widget.visible != old.visible) {
      _go();
    }
  }

  void _go() {
    final double goal = widget.visible ? 1 : 0;
    if (!_moves || !isWatched) {
      _place.value = goal;
    } else if (_place.isAnimating || _place.value != goal) {
      // Рух назад міг лише початись і ще стояти на місці: напрям важливіший за саме значення.
      unawaited(widget.visible ? _place.forward() : _place.reverse());
    }
  }

  @override
  void dispose() {
    _place.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => AnimatedBuilder(
    animation: _place,
    child: _last,
    builder: (BuildContext context, Widget? child) => _place.value == 0
        ? const SizedBox.shrink()
        : IgnorePointer(
            ignoring: !widget.visible,
            child: ExcludeSemantics(
              excluding: !widget.visible,
              child: FadeTransition(
                opacity: _curve,
                child: Transform.scale(
                  scale: widget.from + (1 - widget.from) * _curve.value,
                  child: child,
                ),
              ),
            ),
          ),
  );
}

/// Хвиля від натиску для рядків, які малюють себе самі, без `InkWell`: їх у списку десятки, і
/// чорнило Material коштувало б дорожче за сам рядок.
class PressWave extends StatefulWidget {
  const PressWave({
    required this.color,
    required this.corners,
    required this.child,
    super.key,
  });

  final Color color;
  final BorderRadius corners;
  final Widget child;

  @override
  State<PressWave> createState() => _PressWaveState();
}

class _PressWaveState extends State<PressWave>
    with SingleTickerProviderStateMixin {
  static const Duration _time = Duration(milliseconds: 350);

  AnimationController? _wave;
  Offset _at = Offset.zero;

  void _press(PointerDownEvent event) {
    if (!Motion.of(context).chat) {
      return;
    }
    // Більшість рядків ніхто не натискає: їм і свій рух ні до чого.
    final AnimationController wave = _wave ??= AnimationController(
      vsync: this,
      duration: _time,
    );
    // Далі хвиля лише перемальовується: рядка вона щокадру не перебудовує.
    setState(() => _at = event.localPosition);
    unawaited(wave.forward(from: 0));
  }

  @override
  void dispose() {
    _wave?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => Listener(
    // І між словами рядка: вони займають не весь.
    behavior: HitTestBehavior.translucent,
    onPointerDown: _press,
    child: CustomPaint(
      painter: switch (_wave) {
        final AnimationController wave => _WavePainter(
          _at,
          wave,
          widget.color,
          widget.corners,
        ),
        null => null,
      },
      child: widget.child,
    ),
  );
}

class _WavePainter extends CustomPainter {
  _WavePainter(this.at, this.wave, this.color, this.corners)
    : super(repaint: wave);

  final Offset at;
  final Animation<double> wave;
  final Color color;
  final BorderRadius corners;

  @override
  void paint(Canvas canvas, Size size) {
    final double t = wave.value;
    if (!wave.isAnimating) {
      return;
    }
    final double far =
        <Offset>[
          Offset.zero,
          Offset(size.width, 0),
          Offset(0, size.height),
          Offset(size.width, size.height),
        ].fold(0, (double most, Offset corner) {
          final double away = (corner - at).distance;
          return away > most ? away : most;
        });
    // Спершу росте, а тоді згасає.
    final double fade = t < 0.5 ? 1 : (1 - t) * 2;
    // На GLES відстань від центра великого кола переповнюється, тож малюємо його в зменшених одиницях.
    final double unit = far > 128 ? far / 128 : 1;
    canvas
      ..clipRRect(corners.toRRect(Offset.zero & size))
      ..translate(at.dx, at.dy)
      ..scale(unit)
      ..drawCircle(
        Offset.zero,
        far / unit * Curves.easeOut.transform(t),
        Paint()..color = color.withValues(alpha: color.a * fade),
      );
  }

  @override
  bool shouldRepaint(_WavePainter old) =>
      at != old.at || color != old.color || corners != old.corners;
}
