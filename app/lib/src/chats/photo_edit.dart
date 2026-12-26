import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:flutter/painting.dart';

/// Намальоване поверх фото. Місця й розміри — в пікселях фото, вже віддзеркаленого й повернутого:
/// повернули ще раз — намальоване повертається разом із ним.
sealed class PhotoInk {
  const PhotoInk(this.color);

  final Color color;

  /// Після чверті за стрілкою; [height] — висота до неї.
  PhotoInk turned(double height);

  /// У дзеркалі; [width] — ширина фото.
  PhotoInk flipped(double width);
}

/// Лінія.
final class Stroke extends PhotoInk {
  const Stroke(super.color, {required this.width, required this.points});

  final double width;
  final List<Offset> points;

  /// Та сама лінія, продовжена до [point].
  Stroke to(Offset point) =>
      Stroke(color, width: width, points: <Offset>[...points, point]);

  @override
  Stroke turned(double height) => _moved((Offset p) => _quarter(p, height));

  @override
  Stroke flipped(double width) => _moved((Offset p) => _mirror(p, width));

  Stroke _moved(Offset Function(Offset) move) =>
      Stroke(color, width: width, points: points.map(move).toList());
}

/// Напис.
final class Caption extends PhotoInk {
  const Caption(
    super.color, {
    required this.text,
    required this.at,
    required this.size,
    this.quarters = 0,
  });

  final String text;

  /// Середина.
  final Offset at;

  /// Висота рядка.
  final double size;

  /// Як повернуто сам напис. У дзеркалі він лишається читним.
  final int quarters;

  Caption copyWith({
    Color? color,
    String? text,
    Offset? at,
    double? size,
    int? quarters,
  }) => Caption(
    color ?? this.color,
    text: text ?? this.text,
    at: at ?? this.at,
    size: size ?? this.size,
    quarters: quarters ?? this.quarters,
  );

  @override
  Caption turned(double height) =>
      copyWith(at: _quarter(at, height), quarters: (quarters + 1) % 4);

  @override
  Caption flipped(double width) =>
      copyWith(at: _mirror(at, width), quarters: -quarters % 4);
}

Offset _quarter(Offset p, double height) => Offset(height - p.dy, p.dx);

Offset _mirror(Offset p, double width) => Offset(width - p.dx, p.dy);

/// Край чи кут рамки, за який тягнуть; усі `false` — усю рамку.
typedef FrameGrip = ({bool left, bool top, bool right, bool bottom});

/// Правки одного фото. Не змінюється: кожна правка — нове значення, тож «назад» — це попереднє.
final class PhotoEdit {
  const PhotoEdit({
    required this.size,
    required this.frame,
    this.flip = false,
    this.quarters = 0,
    this.inks = const <PhotoInk>[],
  });

  /// Фото розміром [size], якого ще не чіпали.
  PhotoEdit.of(Size size) : this(size: size, frame: Offset.zero & size);

  /// Розмір фото, вже повернутого.
  final Size size;

  /// Що лишиться.
  final Rect frame;

  /// Спершу віддзеркалено, тоді повернуто на [quarters] чвертей за стрілкою.
  final bool flip;
  final int quarters;
  final List<PhotoInk> inks;

  /// Найменша сторона рамки.
  static const double _least = 32;

  /// Довше за стільки ширин сервер фото не бере (`RATIO` у мості — 20).
  static const double _longest = 19;

  bool get isNone =>
      !flip && quarters == 0 && inks.isEmpty && frame == Offset.zero & size;

  PhotoEdit _with({Rect? frame, List<PhotoInk>? inks}) => PhotoEdit(
    size: size,
    frame: frame ?? this.frame,
    flip: flip,
    quarters: quarters,
    inks: inks ?? this.inks,
  );

  PhotoEdit turned() => PhotoEdit(
    size: size.flipped,
    frame: Rect.fromPoints(
      _quarter(frame.topLeft, size.height),
      _quarter(frame.bottomRight, size.height),
    ),
    flip: flip,
    quarters: (quarters + 1) % 4,
    inks: inks.map((PhotoInk ink) => ink.turned(size.height)).toList(),
  );

  /// Віддзеркалює те, що видно: дзеркало перед поворотом — це поворот у другий бік після дзеркала.
  PhotoEdit flipped() => PhotoEdit(
    size: size,
    frame: Rect.fromPoints(
      _mirror(frame.topLeft, size.width),
      _mirror(frame.bottomRight, size.width),
    ),
    flip: !flip,
    quarters: -quarters % 4,
    inks: inks.map((PhotoInk ink) => ink.flipped(size.width)).toList(),
  );

  PhotoEdit drawn(PhotoInk ink) => _with(inks: <PhotoInk>[...inks, ink]);

  /// Без написів, у яких нічого не написали: їх не видно, а фото через них вважалось би правленим.
  PhotoEdit get written => _with(
    inks: inks
        .where((PhotoInk ink) => ink is! Caption || ink.text.trim().isNotEmpty)
        .toList(),
  );

  /// На вигляд те саме.
  bool isSame(PhotoEdit other) =>
      flip == other.flip &&
      quarters == other.quarters &&
      frame == other.frame &&
      listEquals(inks, other.inks);

  /// Замість [old] — [now]; `null` — нічого.
  PhotoEdit replaced(PhotoInk old, PhotoInk? now) => _with(
    inks: <PhotoInk>[
      for (final PhotoInk ink in inks)
        if (!identical(ink, old)) ink else ?now,
    ],
  );

  /// Рамка, яку потягли за [grip] на [by]. За край фото вона не виходить і надто вузькою не стає.
  PhotoEdit pulled(FrameGrip grip, Offset by) {
    final (:bool left, :bool top, :bool right, :bool bottom) = grip;
    if (!left && !top && !right && !bottom) {
      final Offset to = Offset(
        (frame.left + by.dx).clamp(0, size.width - frame.width),
        (frame.top + by.dy).clamp(0, size.height - frame.height),
      );
      return _with(frame: to & frame.size);
    }
    // Одна вісь після другої: найменша ширина залежить від висоти.
    double least(double whole, double other) =>
        math.min(whole, math.max(_least, other / _longest));
    final double wide = least(size.width, top || bottom ? 0 : frame.height);
    final (double x1, double x2) = _pull(
      (frame.left, frame.right),
      (left, right),
      by.dx,
      wide,
      size.width,
    );
    final (double y1, double y2) = _pull(
      (frame.top, frame.bottom),
      (top, bottom),
      by.dy,
      least(size.height, x2 - x1),
      size.height,
    );
    // Тягнули за кут, і висота змаліла надто, — ширина йде за нею.
    final double long = (y2 - y1) * _longest;
    final double x = left ? math.max(x1, x2 - long) : x1;
    return _with(frame: Rect.fromLTRB(x, y1, math.min(x2, x + long), y2));
  }

  static (double, double) _pull(
    (double, double) side,
    (bool, bool) grips,
    double by,
    double least,
    double whole,
  ) {
    final (double from, double to) = side;
    if (grips.$1) {
      return ((from + by).clamp(0, math.max(0, to - least)), to);
    }
    return grips.$2
        ? (from, (to + by).clamp(math.min(whole, from + least), whole))
        : side;
  }

  /// Рамка в цілих пікселях: такою її бере міст.
  Rect get cut {
    final double left = frame.left.floorToDouble();
    final double top = frame.top.floorToDouble();
    return Rect.fromLTRB(
      left,
      top,
      frame.right.roundToDouble().clamp(left + 1, size.width),
      frame.bottom.roundToDouble().clamp(top + 1, size.height),
    );
  }
}
