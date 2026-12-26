import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/painting.dart';

import '../chats/photo_edit.dart';
import '../design/look.dart';

/// Чим малюють на фото. Це вміст фото, а не вигляд застосунку: дизайн кольорів не міняє.
const List<Color> inkColors = <Color>[
  Color(0xffffffff),
  Color(0xff000000),
  Color(0xffff3b30),
  Color(0xffff9500),
  Color(0xffffcc00),
  Color(0xff34c759),
  Color(0xff007aff),
  Color(0xffaf52de),
];

TextPainter _lines(Caption caption) => TextPainter(
  text: TextSpan(
    text: caption.text,
    style: TextStyle(
      color: caption.color,
      fontFamily: 'Open Sans',
      fontFamilyFallback: Look.fallback,
      fontSize: caption.size,
      fontWeight: FontWeight.w600,
      height: 1.2,
    ),
  ),
  textAlign: TextAlign.center,
  textDirection: TextDirection.ltr,
);

/// Де на фото лежить напис: за це його й беруть.
Rect captionPlace(Caption caption) {
  final TextPainter lines = _lines(caption)..layout();
  final Size size = lines.size;
  lines.dispose();
  return Rect.fromCenter(
    center: caption.at,
    width: caption.quarters.isEven ? size.width : size.height,
    height: caption.quarters.isEven ? size.height : size.width,
  );
}

void paintInk(Canvas canvas, PhotoInk ink) {
  switch (ink) {
    case Stroke(:final List<Offset> points, :final double width):
      final Paint paint = Paint()
        ..color = ink.color
        ..strokeWidth = width
        ..strokeCap = StrokeCap.round
        ..strokeJoin = StrokeJoin.round
        ..style = PaintingStyle.stroke;
      if (points.length < 2) {
        canvas.drawCircle(
          points.first,
          width / 2,
          paint..style = PaintingStyle.fill,
        );
        return;
      }
      // Крізь середини відрізків: інакше швидкий рух руки — ламана.
      final Path path = Path()..moveTo(points.first.dx, points.first.dy);
      for (int i = 1; i < points.length - 1; i++) {
        final Offset middle = (points[i] + points[i + 1]) / 2;
        path.quadraticBezierTo(
          points[i].dx,
          points[i].dy,
          middle.dx,
          middle.dy,
        );
      }
      path.lineTo(points.last.dx, points.last.dy);
      canvas.drawPath(path, paint);
    case Caption(:final Offset at, :final int quarters):
      final TextPainter lines = _lines(ink)..layout();
      canvas
        ..save()
        ..translate(at.dx, at.dy)
        ..rotate(quarters * math.pi / 2);
      lines.paint(canvas, lines.size.center(Offset.zero) * -1);
      canvas.restore();
      lines.dispose();
  }
}

/// Саме фото [image], віддзеркалене й повернуте, як каже [edit].
void paintOrigin(Canvas canvas, ui.Image image, PhotoEdit edit) {
  final Size size = edit.size;
  canvas.save();
  switch (edit.quarters) {
    case 1:
      canvas.translate(size.width, 0);
    case 2:
      canvas.translate(size.width, size.height);
    case 3:
      canvas.translate(0, size.height);
  }
  canvas.rotate(edit.quarters * math.pi / 2);
  if (edit.flip) {
    canvas
      ..translate(image.width.toDouble(), 0)
      ..scale(-1, 1);
  }
  canvas
    ..drawImage(
      image,
      Offset.zero,
      Paint()..filterQuality = FilterQuality.medium,
    )
    ..restore();
}

/// Намальоване в межах рамки — пікселями завбільшки з неї. Самого фото тут немає: його складає
/// Rust. `null` — не намальовано нічого.
Future<Uint8List?> inkPixels(PhotoEdit edit) async {
  if (edit.inks.isEmpty) {
    return null;
  }
  final Rect cut = edit.cut;
  final ui.PictureRecorder recorder = ui.PictureRecorder();
  final Canvas canvas = Canvas(recorder)..translate(-cut.left, -cut.top);
  for (final PhotoInk ink in edit.inks) {
    paintInk(canvas, ink);
  }
  final ui.Picture picture = recorder.endRecording();
  try {
    final ui.Image image = await picture.toImage(
      cut.width.toInt(),
      cut.height.toInt(),
    );
    try {
      final ByteData? pixels = await image.toByteData();
      return pixels == null
          ? throw StateError('no pixels')
          : pixels.buffer.asUint8List();
    } finally {
      image.dispose();
    }
  } finally {
    picture.dispose();
  }
}
