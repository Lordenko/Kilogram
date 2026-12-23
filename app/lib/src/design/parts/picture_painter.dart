import 'dart:ui' as ui;

import 'package:flutter/widgets.dart';

/// Зображення дизайну на все місце: зайве обрізається, пропорції лишаються.
void paintCover(
  Canvas canvas,
  Size size,
  ui.Image image, {
  double opacity = 1,
}) {
  if (size.isEmpty || opacity == 0) {
    return;
  }
  final Size whole = Size(image.width.toDouble(), image.height.toDouble());
  final FittedSizes fitted = applyBoxFit(BoxFit.cover, whole, size);
  canvas.drawImageRect(
    image,
    Alignment.center.inscribe(fitted.source, Offset.zero & whole),
    Offset.zero & size,
    Paint()
      ..filterQuality = FilterQuality.medium
      ..color = Color.from(alpha: opacity, red: 0, green: 0, blue: 0),
  );
}

class PicturePainter extends CustomPainter {
  const PicturePainter(this.image, {this.radius = 0});

  final ui.Image image;
  final double radius;

  @override
  void paint(Canvas canvas, Size size) {
    canvas
      ..save()
      ..clipRRect(
        RRect.fromRectAndRadius(Offset.zero & size, Radius.circular(radius)),
      );
    paintCover(canvas, size, image);
    canvas.restore();
  }

  @override
  bool shouldRepaint(PicturePainter old) =>
      !identical(image, old.image) || radius != old.radius;
}
