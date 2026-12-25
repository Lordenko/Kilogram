import 'dart:async';
import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter/widgets.dart';

import 'motion.dart';
import 'still.dart';

/// Видалені повідомлення, що розсипаються на місці. Тримає останній кадр кожного, а отже, й стертий
/// текст: не довше за [Times.dust] — і це каже таймер, а не кадри (`ARCHITECTURE.md` §1.20).
class Dust extends ChangeNotifier {
  Dust(TickerProvider vsync) {
    _ticker = vsync.createTicker(_tick);
  }

  /// Більше за раз не роздивитись, а кожна — свій шар.
  static const int most = 12;

  late final Ticker _ticker;
  final List<_Cloud> _clouds = <_Cloud>[];
  final math.Random _random = math.Random();
  Duration _now = Duration.zero;

  int get length => _clouds.length;

  /// [still] стояв на [place], а видне в ньому — [body]; порошинки — кольорів [colors].
  void add(
    Still still, {
    required Offset place,
    required Rect body,
    required List<Color> colors,
  }) {
    if (_clouds.length >= most) {
      still.dispose();
      return;
    }
    if (!_ticker.isActive) {
      _now = Duration.zero;
      _ticker.start();
    }
    final _Cloud cloud = _Cloud(still, place, body, colors, _random, _now);
    cloud.limit = Timer(Times.dust, () => _forget(cloud));
    _clouds.add(cloud);
    notifyListeners();
  }

  void _forget(_Cloud cloud) {
    cloud.dispose();
    _clouds.remove(cloud);
    if (_clouds.isEmpty) {
      _ticker.stop();
    }
    notifyListeners();
  }

  void clear() => _clouds.toList().forEach(_forget);

  void _tick(Duration elapsed) {
    _now = elapsed;
    notifyListeners();
  }

  @override
  void dispose() {
    for (final _Cloud cloud in _clouds) {
      cloud.dispose();
    }
    _clouds.clear();
    _ticker.dispose();
    super.dispose();
  }
}

class _Cloud {
  _Cloud(
    this.still,
    this.place,
    this.body,
    this.colors,
    math.Random random,
    this.start,
  ) : _grains = Float32List(_count(body) * _cells) {
    for (int at = 0; at < _grains.length; at += _cells) {
      final double x = random.nextDouble();
      _grains[at] = body.left + x * body.width;
      _grains[at + 1] = body.top + random.nextDouble() * body.height;
      // Угору й праворуч: туди ж, куди йде край.
      _grains[at + 2] = 10 + random.nextDouble() * 60;
      _grains[at + 3] = 14 - random.nextDouble() * 60;
      _grains[at + 4] = x * _wiped;
      _grains[at + 5] = random.nextInt(colors.length).toDouble();
    }
  }

  /// На порошинку: місце, швидкість, коли рушає й колір.
  static const int _cells = 6;

  /// На скільки частин ділиться непрозорість: кожна малюється одним викликом.
  static const int _shades = 3;

  /// Яку частку часу край іде через усе повідомлення, і яка він завширшки.
  static const double _wiped = 0.55;
  static const double _edge = 0.25;

  static int _count(Rect body) =>
      (body.width * body.height / 50).round().clamp(60, 900);

  final Still still;
  final Offset place;
  final Rect body;
  final List<Color> colors;
  final Duration start;
  final Float32List _grains;
  late final Timer limit;
  final LayerHandle<ShaderMaskLayer> _mask = LayerHandle<ShaderMaskLayer>();

  void paint(PaintingContext context, Offset offset, Duration now) {
    final double t = ((now - start).inMicroseconds / Times.dust.inMicroseconds)
        .clamp(0, 1);
    final Offset at = offset + place;
    final Rect whole = at & still.size;
    final double front = t / _wiped * (1 + _edge);
    if (front < 1 + _edge && !still.isGone) {
      _mask.layer = (_mask.layer ?? ShaderMaskLayer())
        ..shader = LinearGradient(
          stops: <double>[(front - _edge).clamp(0, 1), front.clamp(0, 1)],
          // Маска: важить лише прозорість.
          colors: const <Color>[_clear, _solid],
        ).createShader(body)
        ..maskRect = whole
        ..blendMode = BlendMode.dstIn;
      context.pushLayer(_mask.layer!, still.paint, at);
    }
    _dust(context.canvas, at, t);
  }

  static const Color _clear = Color.from(alpha: 0, red: 0, green: 0, blue: 0);
  static const Color _solid = Color.from(alpha: 1, red: 0, green: 0, blue: 0);

  void _dust(Canvas canvas, Offset at, double t) {
    final List<List<double>> sets = <List<double>>[
      for (int i = 0; i < colors.length * _shades; i++) <double>[],
    ];
    const double life = 1 - _wiped;
    for (int i = 0; i < _grains.length; i += _cells) {
      final double own = (t - _grains[i + 4]) / life;
      if (own <= 0 || own >= 1) {
        continue;
      }
      final int shade = ((1 - own) * _shades).floor().clamp(0, _shades - 1);
      sets[_grains[i + 5].toInt() * _shades + shade]
        ..add(at.dx + _grains[i] + _grains[i + 2] * own)
        ..add(at.dy + _grains[i + 1] + _grains[i + 3] * own * own);
    }
    for (final (int index, List<double> points) in sets.indexed) {
      if (points.isNotEmpty) {
        final Color color = colors[index ~/ _shades];
        canvas.drawRawPoints(
          ui.PointMode.points,
          Float32List.fromList(points),
          Paint()
            ..strokeWidth = 2.5
            ..strokeCap = StrokeCap.round
            ..color = color.withValues(
              alpha: color.a * (index % _shades + 1) / _shades,
            ),
        );
      }
    }
  }

  void dispose() {
    limit.cancel();
    still.dispose();
    _mask.layer = null;
  }
}

/// Шар, на якому розсипається [Dust].
class DustLayer extends LeafRenderObjectWidget {
  const DustLayer(this.dust, {super.key});

  final Dust dust;

  @override
  RenderObject createRenderObject(BuildContext context) => _RenderDust(dust);
}

class _RenderDust extends RenderBox {
  _RenderDust(this._dust);

  final Dust _dust;

  @override
  bool get isRepaintBoundary => true;

  @override
  bool get alwaysNeedsCompositing => true;

  @override
  bool get sizedByParent => true;

  @override
  Size computeDryLayout(BoxConstraints constraints) => constraints.biggest;

  @override
  bool hitTestSelf(Offset position) => false;

  @override
  void attach(PipelineOwner owner) {
    super.attach(owner);
    _dust.addListener(markNeedsPaint);
  }

  @override
  void detach() {
    _dust.removeListener(markNeedsPaint);
    super.detach();
  }

  @override
  void paint(PaintingContext context, Offset offset) {
    for (final _Cloud cloud in _dust._clouds) {
      cloud.paint(context, offset, _dust._now);
    }
  }
}

/// Позначає в рядку саму бульбашку: порошинки летять з неї, а не з порожнього довкола.
class BubbleSpot extends SingleChildRenderObjectWidget {
  const BubbleSpot({required super.child, super.key});

  @override
  RenderBubbleSpot createRenderObject(BuildContext context) =>
      RenderBubbleSpot();
}

class RenderBubbleSpot extends RenderProxyBox {
  /// Де бульбашка в рядку [row]; немає її — увесь рядок.
  static Rect bodyOf(RenderBox row) {
    RenderBubbleSpot? spot;
    void look(RenderObject child) {
      if (spot == null) {
        if (child is RenderBubbleSpot) {
          spot = child;
        } else {
          child.visitChildren(look);
        }
      }
    }

    row.visitChildren(look);
    final RenderBubbleSpot? found = spot;
    return found == null
        ? Offset.zero & row.size
        : MatrixUtils.transformRect(
            found.getTransformTo(row),
            Offset.zero & found.size,
          );
  }
}
