import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter/widgets.dart';

import 'motion.dart';
import 'still.dart';

/// Рядки списку, що їдуть на місце. Список розкладено одразу начисто, а рядок лише малюється
/// збоку й доїжджає: ні місць, ні прокрутки це не чіпає, а кадр коштує одного зсуву шару.
class Mover {
  Mover(TickerProvider vsync) {
    _ticker = vsync.createTicker(_tick);
  }

  late final Ticker _ticker;
  final Map<Object, RenderMovingRow> _rows = <Object, RenderMovingRow>{};
  final Map<Object, _Move> _moves = <Object, _Move>{};

  /// Рядки, які тримає рука.
  final Map<Object, Offset> _held = <Object, Offset>{};
  Duration _now = Duration.zero;

  /// Рядок, який зараз показує хтось інший: на своєму місці він лише тримає висоту.
  Object? _absent;

  /// Рядки, що зараз у дереві.
  Map<Object, RenderMovingRow> get rows => _rows;

  bool get isMoving => _moves.isNotEmpty;

  /// Рядок [id] починає з [from] від свого місця; той, що ще їде, — звідти, де зараз є.
  void move(
    Object id, {
    Offset from = Offset.zero,
    double scale = 1,
    Alignment anchor = Alignment.center,
  }) {
    final _Move? going = _moves[id];
    if (!_ticker.isActive) {
      _now = Duration.zero;
      _ticker.start();
    }
    _moves[id] = _Move(
      from: from + (going?.at(_now) ?? Offset.zero),
      scale: scale,
      anchor: anchor,
      start: _now,
    );
    _put(id);
  }

  /// Повідомлення дістало номер, а рядок ще в дорозі.
  void rename(Object was, Object id) {
    if (_moves.remove(was) case final _Move move) {
      _moves[id] = move;
      _put(id);
    }
  }

  void hold(Object id, Offset at) {
    _held[id] = at;
    _put(id);
  }

  /// Відпущене доїжджає до свого місця.
  void release(Object id, {bool glides = true}) {
    if (_held.remove(id) case final Offset at) {
      _moves.remove(id);
      if (glides) {
        move(id, from: at);
      } else {
        _put(id);
      }
    }
  }

  /// Рядка [id] у списку поки не видно; `null` — видно всі.
  void hide(Object? id) {
    if (id != _absent) {
      final RenderMovingRow? old = _rows[_absent];
      _absent = id;
      old?.isAbsent = false;
      _rows[id]?.isAbsent = true;
    }
  }

  /// Усі — на своїх місцях.
  void stop() {
    _moves.clear();
    _held.clear();
    _ticker.stop();
    _rows.keys.forEach(_put);
  }

  void _tick(Duration elapsed) {
    _now = elapsed;
    final List<Object> over = <Object>[
      for (final MapEntry<Object, _Move> move in _moves.entries)
        if (move.value.progress(_now) >= 1) move.key,
    ];
    over.forEach(_moves.remove);
    over.forEach(_put);
    _moves.keys.forEach(_put);
    if (_moves.isEmpty) {
      _ticker.stop();
    }
  }

  void _put(Object id) {
    final RenderMovingRow? row = _rows[id];
    if (row == null) {
      return;
    }
    final _Move? move = _moves[id];
    row.place(
      _held[id] ?? move?.at(_now) ?? Offset.zero,
      move?.scaleAt(_now) ?? 1,
      move?.anchor ?? Alignment.center,
    );
  }

  void _enter(Object id, RenderMovingRow row) {
    _rows[id] = row;
    row.isAbsent = id == _absent;
    _put(id);
  }

  void _leave(Object id, RenderMovingRow row) {
    // З новою опорою новий рядок з'являється раніше, ніж зникає старий.
    if (identical(_rows[id], row)) {
      _rows.remove(id);
    }
  }

  void dispose() => _ticker.dispose();
}

class _Move {
  _Move({
    required this.from,
    required this.scale,
    required this.anchor,
    required this.start,
  });

  final Offset from;
  final double scale;
  final Alignment anchor;
  final Duration start;

  double progress(Duration now) =>
      math.min(1, (now - start).inMicroseconds / Times.row.inMicroseconds);

  double _left(Duration now) =>
      1 - Curves.easeOutCubic.transform(math.max(0, progress(now)));

  Offset at(Duration now) => from * _left(now);

  double scaleAt(Duration now) => 1 + (scale - 1) * _left(now);
}

/// Рядок, якого може посунути [Mover]. Він же — межа малювання рядка.
class MovingRow extends SingleChildRenderObjectWidget {
  const MovingRow({
    required this.mover,
    required this.id,
    required super.child,
    super.key,
  });

  final Mover mover;
  final Object id;

  @override
  RenderMovingRow createRenderObject(BuildContext context) =>
      RenderMovingRow(mover, id);

  @override
  void updateRenderObject(BuildContext context, RenderMovingRow renderObject) =>
      renderObject.become(mover, id);
}

class RenderMovingRow extends RenderProxyBox with StillSource {
  RenderMovingRow(this._mover, this._id);

  Mover _mover;
  Object _id;
  Offset _shift = Offset.zero;
  double _scale = 1;
  Alignment _anchor = Alignment.center;
  bool _isAbsent = false;

  bool get isAbsent => _isAbsent;

  set isAbsent(bool absent) {
    if (absent != _isAbsent) {
      _isAbsent = absent;
      markNeedsPaint();
    }
  }

  @override
  void paint(PaintingContext context, Offset offset) {
    if (!_isAbsent) {
      super.paint(context, offset);
    }
  }

  void become(Mover mover, Object id) {
    if (id != _id || !identical(mover, _mover)) {
      _mover._leave(_id, this);
      _mover = mover;
      _id = id;
      place(Offset.zero, 1, Alignment.center);
      _mover._enter(id, this);
    }
  }

  void place(Offset shift, double scale, Alignment anchor) {
    if (shift != _shift || scale != _scale) {
      _shift = shift;
      _scale = scale;
      _anchor = anchor;
      markNeedsCompositedLayerUpdate();
    }
  }

  @override
  void attach(PipelineOwner owner) {
    super.attach(owner);
    _mover._enter(_id, this);
  }

  @override
  void detach() {
    _mover._leave(_id, this);
    super.detach();
  }

  /// Зсув — у самому шарі: ні рядка, ні списку наново не малюємо.
  @override
  OffsetLayer updateCompositedLayer({required OffsetLayer? oldLayer}) {
    final TransformLayer layer =
        oldLayer as TransformLayer? ?? TransformLayer();
    final Matrix4 matrix = Matrix4.translationValues(_shift.dx, _shift.dy, 0);
    if (_scale != 1 && hasSize) {
      final Offset fixed = _anchor.alongSize(size);
      matrix
        ..translateByDouble(fixed.dx, fixed.dy, 0, 1)
        ..scaleByDouble(_scale, _scale, 1, 1)
        ..translateByDouble(-fixed.dx, -fixed.dy, 0, 1);
    }
    return layer..transform = matrix;
  }
}

/// Кличе [onLayout] у тому самому кадрі, коли список уже розкладено, а ще не намальовано: пізніше
/// рядки блимнули б на нових місцях. Лише раз після кожного [RenderAfterLayout.wait].
class AfterLayout extends SingleChildRenderObjectWidget {
  const AfterLayout({required this.onLayout, required super.child, super.key});

  final VoidCallback onLayout;

  @override
  RenderAfterLayout createRenderObject(BuildContext context) =>
      RenderAfterLayout(onLayout);

  @override
  void updateRenderObject(
    BuildContext context,
    RenderAfterLayout renderObject,
  ) => renderObject.onLayout = onLayout;
}

class RenderAfterLayout extends RenderProxyBox {
  RenderAfterLayout(this.onLayout);

  VoidCallback onLayout;
  bool _waits = false;

  void wait() {
    _waits = true;
    markNeedsLayout();
  }

  @override
  void performLayout() {
    super.performLayout();
    if (_waits) {
      _waits = false;
      invokeLayoutCallback<BoxConstraints>((_) => onLayout());
    }
  }
}
