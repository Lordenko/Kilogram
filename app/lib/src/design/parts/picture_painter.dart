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
  const PicturePainter(this.image);

  final ui.Image image;

  @override
  void paint(Canvas canvas, Size size) => paintCover(canvas, size, image);

  @override
  bool shouldRepaint(PicturePainter old) => !identical(image, old.image);
}
