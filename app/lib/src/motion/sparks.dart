import 'dart:async';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/scheduler.dart';
import 'package:flutter/widgets.dart';

import '../design/generated.dart';
import '../design/look.dart';
import 'motion.dart';

/// Короткі ефекти поверх чатів: реакція летить на своє місце, емодзі сиплються на весь чат,
/// правильна відповідь вікторини — феєрверк. Нічого, крім самого емодзі, вони не тримають.
class Sparks extends StatefulWidget {
  const Sparks({required this.child, super.key});

  final Widget child;

  /// Де їх пускати; `null` — нема де або людина просила без них.
  static SparksState? of(BuildContext context) => Motion.of(context).emoji
      ? context.getInheritedWidgetOfExactType<_SparkScope>()?.sparks
      : null;

  @override
  State<Sparks> createState() => SparksState();
}

class SparksState extends State<Sparks> with SingleTickerProviderStateMixin {
  /// Скільки чекати, доки реакція з'явиться на повідомленні: далі летіти їй уже нема чого.
  static const Duration _patience = Duration(seconds: 3);

  /// Більше за раз — уже не свято, а завіса.
  static const int _most = 6;

  late final Ticker _ticker = createTicker(_tick);
  final ValueNotifier<Duration> _now = ValueNotifier<Duration>(Duration.zero);
  final List<_Spark> _sparks = <_Spark>[];

  /// Поставлене й ще не показане на повідомленні: звідки воно полетить.
  final Map<(int, String), Offset> _launched = <(int, String), Offset>{};
  final Set<Timer> _timers = <Timer>{};

  void _tick(Duration elapsed) {
    _now.value = elapsed;
    if (_sparks.any((_Spark spark) => spark.isOver(elapsed))) {
      setState(
        () => _sparks.removeWhere((_Spark spark) {
          final bool over = spark.isOver(elapsed);
          if (over) {
            spark.dispose();
          }
          return over;
        }),
      );
      if (_sparks.isEmpty) {
        _ticker.stop();
      }
    }
  }

  void _add(_Spark Function(Duration now) make) {
    if (_sparks.length >= _most || !isWatched) {
      return;
    }
    if (!_ticker.isActive) {
      _now.value = Duration.zero;
      unawaited(_ticker.start());
    }
    setState(() => _sparks.add(make(_now.value)));
  }

  RenderBox get _box => context.findRenderObject()! as RenderBox;

  /// Емодзі заввишки [size].
  TextPainter _paint(String emoji, double size) {
    final TextStyle style = Look.of(context).text(TextRole.title);
    return TextPainter(
      text: TextSpan(text: emoji, style: style),
      textScaler: TextScaler.linear(size / (style.fontSize ?? size)),
      textDirection: TextDirection.ltr,
    )..layout();
  }

  /// Реакцію [emoji] поставили на повідомлення [message] кнопкою в точці [from] екрана.
  void launch(int message, String emoji, Offset from) {
    if (emoji.isEmpty) {
      return;
    }
    final (int, String) key = (message, emoji);
    _launched[key] = from;
    late final Timer timer;
    timer = Timer(_patience, () {
      _launched.remove(key);
      _timers.remove(timer);
    });
    _timers.add(timer);
  }

  /// Своя реакція з'явилась на повідомленні, у точці [to] екрана; [launched] — лише якщо її щойно
  /// пустили звідси.
  void land(int message, String emoji, Offset to, {required bool launched}) {
    final Offset? from = _launched.remove((message, emoji));
    if (emoji.isEmpty || launched && from == null) {
      return;
    }
    final RenderBox box = _box;
    final Offset goal = box.globalToLocal(to);
    _add(
      (Duration now) => _Flight(
        _paint(emoji, 22),
        from: from == null ? null : box.globalToLocal(from),
        to: goal,
        start: now,
      ),
    );
  }

  /// Емодзі [emoji] на всю частину екрана [area].
  void storm(String emoji, Rect area) => _add(
    (Duration now) => _Storm(
      _paint(emoji, 34),
      _box.globalToLocal(area.topLeft) & area.size,
      start: now,
    ),
  );

  /// Феєрверк із точки [at] екрана.
  void celebrate(Offset at) {
    final Look look = Look.of(context);
    _add(
      (Duration now) => _Fireworks(_box.globalToLocal(at), <Color>[
        for (int i = 0; i < 7; i++)
          look.color(ColorRole.values[ColorRole.peer1.index + i]),
      ], start: now),
    );
  }

  @override
  void dispose() {
    for (final Timer timer in _timers) {
      timer.cancel();
    }
    for (final _Spark spark in _sparks) {
      spark.dispose();
    }
    _ticker.dispose();
    _now.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => _SparkScope(
    sparks: this,
    child: Stack(
      fit: StackFit.passthrough,
      children: <Widget>[
        widget.child,
        if (_sparks.isNotEmpty)
          Positioned.fill(
            child: IgnorePointer(
              child: RepaintBoundary(
                child: CustomPaint(
                  painter: _SparkPainter(_sparks.toList(), _now),
                ),
              ),
            ),
          ),
      ],
    ),
  );
}

class _SparkScope extends InheritedWidget {
  const _SparkScope({required this.sparks, required super.child});

  final SparksState sparks;

  @override
  bool updateShouldNotify(_SparkScope old) => false;
}

class _SparkPainter extends CustomPainter {
  _SparkPainter(this.sparks, this.now) : super(repaint: now);

  final List<_Spark> sparks;
  final ValueNotifier<Duration> now;

  @override
  void paint(Canvas canvas, Size size) {
    canvas.clipRect(Offset.zero & size);
    for (final _Spark spark in sparks) {
      spark.paint(canvas, spark.progress(now.value));
    }
  }

  @override
  bool shouldRepaint(_SparkPainter old) => true;
}

abstract class _Spark {
  _Spark({required this.start, required this.lasts});

  final Duration start;
  final Duration lasts;

  double progress(Duration now) =>
      ((now - start).inMicroseconds / lasts.inMicroseconds).clamp(0, 1);

  bool isOver(Duration now) => now - start >= lasts;

  void paint(Canvas canvas, double t);

  void dispose() {}
}

/// Малює [emoji] посередині [at] у [scale] його розміру. Прозорість тут коштувала б окремого шару на
/// кожен, тож усе лише меншає.
void _put(Canvas canvas, TextPainter emoji, Offset at, double scale) {
  if (scale <= 0.02) {
    return;
  }
  canvas
    ..save()
    ..translate(at.dx, at.dy)
    ..scale(scale);
  emoji.paint(canvas, Offset(-emoji.width / 2, -emoji.height / 2));
  canvas.restore();
}

/// Летить дугою, а на місці розлітається дрібними.
class _Flight extends _Spark {
  _Flight(
    this.emoji, {
    required this.from,
    required this.to,
    required super.start,
  }) : super(
         lasts: from == null
             ? const Duration(milliseconds: 500)
             : Times.flight + const Duration(milliseconds: 500),
       );

  final TextPainter emoji;

  /// `null` — летіти нема звідки: лише сплеск.
  final Offset? from;
  final Offset to;

  @override
  void paint(Canvas canvas, double t) {
    final double land = from == null
        ? 0
        : Times.flight.inMicroseconds / lasts.inMicroseconds;
    if (from case final Offset from when t < land) {
      final double way = Curves.easeInOutCubic.transform(t / land);
      final double lift = math.min(120, (to - from).distance / 3);
      final Offset at =
          Offset.lerp(from, to, way)! -
          Offset(0, math.sin(way * math.pi) * lift);
      _put(canvas, emoji, at, 1 + 0.6 * math.sin(way * math.pi));
      return;
    }
    final double own = (t - land) / (1 - land);
    final double away = Curves.easeOutCubic.transform(own) * 34;
    for (int i = 0; i < 7; i++) {
      final double turn = i * 2 * math.pi / 7 - math.pi / 2;
      _put(
        canvas,
        emoji,
        to + Offset(math.cos(turn), math.sin(turn)) * away,
        0.45 * (1 - own),
      );
    }
  }

  @override
  void dispose() => emoji.dispose();
}

/// Емодзі злітають знизу на весь чат.
class _Storm extends _Spark {
  _Storm(this.emoji, this.area, {required super.start})
    : super(lasts: const Duration(milliseconds: 1900));

  final TextPainter emoji;
  final Rect area;
  final List<({double x, double delay, double size, double sway})> _drops =
      <({double x, double delay, double size, double sway})>[
        for (int i = 0; i < 26; i++)
          (
            x: _random.nextDouble(),
            delay: _random.nextDouble() * 0.4,
            size: 0.6 + _random.nextDouble() * 0.9,
            sway: _random.nextDouble() * 2 * math.pi,
          ),
      ];

  static final math.Random _random = math.Random();

  @override
  void paint(Canvas canvas, double t) {
    canvas
      ..save()
      ..clipRect(area);
    for (final (:double x, :double delay, :double size, :double sway)
        in _drops) {
      final double own = ((t - delay) / 0.6).clamp(0, 1);
      if (own == 0 || own == 1) {
        continue;
      }
      _put(
        canvas,
        emoji,
        Offset(
          area.left + x * area.width + math.sin(sway + own * 6) * 14,
          area.bottom + 30 - own * (area.height + 60),
        ),
        size * math.min(1, (1 - own) * 4),
      );
    }
    canvas.restore();
  }

  @override
  void dispose() => emoji.dispose();
}

/// Клаптики кольорів людей: злітають і падають.
class _Fireworks extends _Spark {
  _Fireworks(this.from, this.colors, {required super.start})
    : super(lasts: const Duration(milliseconds: 1700));

  static const double _fall = 900;

  final Offset from;
  final List<Color> colors;
  final List<({Offset speed, double delay})> _bits =
      <({Offset speed, double delay})>[
        for (int i = 0; i < 140; i++)
          (
            speed: Offset.fromDirection(
              -math.pi / 2 + (_random.nextDouble() - 0.5) * 2.2,
              220 + _random.nextDouble() * 420,
            ),
            delay: _random.nextDouble() * 0.12,
          ),
      ];

  static final math.Random _random = math.Random();

  @override
  void paint(Canvas canvas, double t) {
    final List<List<Offset>> places = <List<Offset>>[
      for (final Color _ in colors) <Offset>[],
    ];
    for (final (int i, (:Offset speed, :double delay)) in _bits.indexed) {
      final double own = math.max(0, t - delay) * 1.7;
      if (own > 0) {
        places[i % colors.length].add(
          from + speed * own + Offset(0, _fall * own * own / 2),
        );
      }
    }
    // Останню третину — гаснуть.
    final double seen = math.min(1, (1 - t) * 3);
    for (final (int i, List<Offset> points) in places.indexed) {
      canvas.drawPoints(
        ui.PointMode.points,
        points,
        Paint()
          ..strokeWidth = 5
          ..color = colors[i].withValues(alpha: colors[i].a * seen),
      );
    }
  }
}

/// Емодзі, з яких складається весь [text], якщо в ньому не більше трьох і нічого іншого; `null` —
/// це звичайний текст.
String? soleEmoji(String text) {
  final String bare = text.trim();
  final Characters all = bare.characters;
  return bare.isNotEmpty &&
          bare.length <= 40 &&
          all.length <= 3 &&
          all.every(_emoji.hasMatch)
      ? all.first
      : null;
}

final RegExp _emoji = RegExp(
  // Властивостей Unicode аналізатор не знає, а рушій знає.
  // ignore: valid_regexps
  r'^(\p{Emoji_Presentation}|\p{Extended_Pictographic}|\p{Regional_Indicator})',
  unicode: true,
);
