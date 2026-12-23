import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/widgets.dart';

import '../generated.dart';
import '../look.dart';
import 'picture_painter.dart';

/// Тло чату: чотири кольори, що плавно переходять один в одного, і візерунок поверх. Обчислено так
/// само, як у Telegram Desktop (`GenerateSmallComplexGradient`), тож кольори шпалер Telegram
/// виглядають тут так, як там.
class ChatBack extends StatefulWidget {
  const ChatBack({super.key});

  @override
  State<ChatBack> createState() => _ChatBackState();
}

class _ChatBackState extends State<ChatBack> {
  ImageStream? _stream;
  late final ImageStreamListener _listener = ImageStreamListener(
    _onImage,
    // Без візерунка тло теж тло.
    onError: (_, _) {},
  );
  ImageInfo? _pattern;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final bool wanted = Look.of(context).color(ColorRole.chatPattern).a > 0;
    if (wanted && _stream == null) {
      _stream = const AssetImage(
        'assets/pattern.png',
      ).resolve(createLocalImageConfiguration(context))..addListener(_listener);
    }
  }

  void _onImage(ImageInfo image, bool _) {
    setState(() {
      _pattern?.dispose();
      _pattern = image;
    });
  }

  @override
  void dispose() {
    _stream?.removeListener(_listener);
    _pattern?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    return RepaintBoundary(
      child: CustomPaint(
        size: Size.infinite,
        painter: _BackPainter(
          <Color>[
            look.color(ColorRole.chatBg1),
            look.color(ColorRole.chatBg2),
            look.color(ColorRole.chatBg3),
            look.color(ColorRole.chatBg4),
          ],
          look.color(ColorRole.chatPattern),
          _pattern?.image,
          look.picture(look.choice(Metric.chatImage)),
          look.metric(Metric.chatImageOpacity),
        ),
      ),
    );
  }
}

class _BackPainter extends CustomPainter {
  _BackPainter(
    this.colors,
    this.line,
    this.pattern,
    this.picture,
    this.opacity,
  );

  final List<Color> colors;
  final Color line;
  final ui.Image? pattern;

  /// Зображення дизайну і наскільки воно видне.
  final ui.Image? picture;
  final double opacity;

  @override
  void paint(Canvas canvas, Size size) {
    canvas.clipRect(Offset.zero & size);
    if (colors.every((Color color) => color == colors.first)) {
      canvas.drawColor(colors.first, BlendMode.srcOver);
    } else {
      canvas
        ..save()
        ..scale(size.width, size.height)
        ..drawVertices(_mesh(colors), BlendMode.dst, Paint())
        ..restore();
    }
    if (picture case final ui.Image picture) {
      paintCover(canvas, size, picture, opacity: opacity);
    }
    final ui.Image? pattern = this.pattern;
    if (pattern == null || line.a == 0 || size.isEmpty) {
      return;
    }
    // Малюнок — заввишки з чат; колонок непарна кількість, і середня — точно посередині.
    final double height = size.height;
    final double width = height * pattern.width / pattern.height;
    final int columns = (size.width / width).ceil() ~/ 2 * 2 + 1;
    final double left = (size.width - columns * width) / 2;
    final Rect whole =
        Offset.zero & Size(pattern.width.toDouble(), pattern.height.toDouble());
    final Paint paint = Paint()
      ..filterQuality = FilterQuality.medium
      ..colorFilter = ColorFilter.mode(line, BlendMode.srcIn)
      ..blendMode = BlendMode.softLight;
    for (int i = 0; i < columns; i++) {
      canvas.drawImageRect(
        pattern,
        whole,
        Rect.fromLTWH(left + i * width, 0, width, height),
        paint,
      );
    }
  }

  @override
  bool shouldRepaint(_BackPainter old) =>
      line != old.line ||
      !identical(pattern, old.pattern) ||
      !identical(picture, old.picture) ||
      opacity != old.opacity ||
      !_same(colors, old.colors);

  static bool _same(List<Color> a, List<Color> b) =>
      a.indexed.every(((int, Color) item) => item.$2 == b[item.$1]);
}

/// Клітинок уздовж боку: переходи пологі, решту згладжує відеокарта.
const int _cells = 32;

/// Де стоять чотири кольори, коли градієнт не обернено.
const List<Offset> _anchors = <Offset>[
  Offset(0.8, 0.9),
  Offset(0.35, 0.75),
  Offset(0.2, 0.1),
  Offset(0.65, 0.25),
];

/// Квадрат 1×1 із кольором у кожному вузлі сітки.
ui.Vertices _mesh(List<Color> colors) {
  const int side = _cells + 1;
  final Float32List places = Float32List(side * side * 2);
  final Int32List paints = Int32List(side * side);
  final Uint16List corners = Uint16List(_cells * _cells * 6);
  for (int y = 0; y < side; y++) {
    for (int x = 0; x < side; x++) {
      final int at = y * side + x;
      places[at * 2] = x / _cells;
      places[at * 2 + 1] = y / _cells;
      paints[at] = _mix(colors, x / _cells, y / _cells);
    }
  }
  int next = 0;
  for (int y = 0; y < _cells; y++) {
    for (int x = 0; x < _cells; x++) {
      final int at = y * side + x;
      for (final int corner in <int>[
        at,
        at + 1,
        at + side,
        at + 1,
        at + side,
        at + side + 1,
      ]) {
        corners[next++] = corner;
      }
    }
  }
  return ui.Vertices.raw(
    ui.VertexMode.triangles,
    places,
    colors: paints,
    indices: corners,
  );
}

int _mix(List<Color> colors, double x, double y) {
  final double dx = x - 0.5;
  final double dy = y - 0.5;
  final double swirl = 0.35 * math.sqrt(dx * dx + dy * dy);
  final double turn = swirl * swirl * 0.8 * 8;
  final double sin = math.sin(turn);
  final double cos = math.cos(turn);
  final double px = (0.5 + dx * cos - dy * sin).clamp(0, 1);
  final double py = (0.5 + dx * sin + dy * cos).clamp(0, 1);
  double sum = 0;
  double red = 0;
  double green = 0;
  double blue = 0;
  for (final (int i, Color color) in colors.indexed) {
    final Offset anchor = _anchors[i];
    final double away = math.sqrt(
      math.pow(px - anchor.dx, 2) + math.pow(py - anchor.dy, 2),
    );
    final double weight = math.pow(math.max(0, 0.9 - away), 4).toDouble();
    sum += weight;
    red += weight * color.r;
    green += weight * color.g;
    blue += weight * color.b;
  }
  return Color.from(
    alpha: 1,
    red: red / sum,
    green: green / sum,
    blue: blue / sum,
  ).toARGB32();
}
