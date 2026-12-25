import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../design/generated.dart';
import '../design/look.dart';
import '../widgets/screen_body.dart';

/// Сцена екрана блокування: гиря із замковою щілиною, а під нею — те, що дав екран.
///
/// Кольори — з [looks]: стандартні або ті, які людина сама зробила видними без пароля. Який профіль
/// було відкрито, з них не видно (інваріанти 6 і 14). З руху — теж: гиря гойдається від будь-якої
/// відмови однаково.
class LockScene extends StatefulWidget {
  const LockScene({
    required this.looks,
    required this.checking,
    required this.refusal,
    required this.children,
    super.key,
  });

  final LookPair looks;

  /// Пароль перевіряється: світиться кільце довкола гирі.
  final bool checking;

  /// Остання відмова; нова — за екземпляром.
  final Object? refusal;
  final List<Widget> children;

  @override
  State<LockScene> createState() => _LockSceneState();
}

class _LockSceneState extends State<LockScene>
    with SingleTickerProviderStateMixin {
  late final AnimationController _swing = AnimationController(
    vsync: this,
    duration: const Duration(milliseconds: 1100),
  );

  @override
  void didUpdateWidget(LockScene old) {
    super.didUpdateWidget(old);
    if (widget.refusal != null &&
        !identical(widget.refusal, old.refusal) &&
        !MediaQuery.disableAnimationsOf(context)) {
      _swing.forward(from: 0);
    }
  }

  @override
  void dispose() {
    _swing.dispose();
    super.dispose();
  }

  /// Маятник, який заспокоюється: тричі туди й назад.
  double get _angle {
    final double left = 1 - _swing.value;
    return math.sin(_swing.value * 6 * math.pi) * 0.2 * left * left;
  }

  @override
  Widget build(BuildContext context) {
    // Тема — від системи: вибору людини до пароля не прочитати.
    final Look look = widget.looks.of(Theme.of(context).brightness);
    return LookScope(
      look: look,
      child: Theme(
        data: look.theme.copyWith(
          inputDecorationTheme: _field(look),
          filledButtonTheme: FilledButtonThemeData(
            style: _ringed(look, look.theme.filledButtonTheme.style),
          ),
          outlinedButtonTheme: OutlinedButtonThemeData(
            style: _ringed(look, look.theme.outlinedButtonTheme.style),
          ),
          textButtonTheme: TextButtonThemeData(
            style: _ringed(look, look.theme.textButtonTheme.style),
          ),
        ),
        child: ScreenBody(
          maxWidth: 340,
          children: <Widget>[
            Center(child: _weight(context, look)),
            ...widget.children,
          ],
        ),
      ),
    );
  }

  Widget _weight(BuildContext context, Look look) {
    // У низькому вікні головне — поле, а не гиря.
    final double side = (MediaQuery.sizeOf(context).height * 0.24).clamp(
      110,
      190,
    );
    return ExcludeSemantics(
      child: SizedBox.square(
        dimension: side,
        child: Stack(
          alignment: Alignment.center,
          children: <Widget>[
            Positioned.fill(child: CustomPaint(painter: _HaloPainter(look))),
            if (widget.checking)
              const Positioned.fill(
                child: CircularProgressIndicator(
                  strokeWidth: 3,
                  backgroundColor: Colors.transparent,
                ),
              ),
            AnimatedBuilder(
              animation: _swing,
              builder: (BuildContext context, Widget? child) =>
                  Transform.rotate(
                    angle: _swing.isAnimating ? _angle : 0,
                    alignment: Alignment.topCenter,
                    child: child,
                  ),
              child: SizedBox.square(
                dimension: side * 0.62,
                child: CustomPaint(painter: _WeightPainter(look)),
              ),
            ),
          ],
        ),
      ),
    );
  }

  /// Кнопка, на якій клавіатура, — у світлому кільці з просвітом: на латуні інакше не видно, що
  /// натисне Enter, а тут буває й «Почати спочатку».
  static ButtonStyle _ringed(Look look, ButtonStyle? style) => style!.copyWith(
    side: WidgetStateProperty.resolveWith(
      (Set<WidgetState> states) => states.contains(WidgetState.focused)
          ? BorderSide(
              color: look.color(ColorRole.windowFg),
              width: 2,
              strokeAlign: 5,
            )
          : style.side?.resolve(states),
    ),
  );

  static InputDecorationThemeData _field(Look look) {
    OutlineInputBorder border(ColorRole role, [double width = 1]) =>
        OutlineInputBorder(
          borderRadius: BorderRadius.circular(look.metric(Metric.buttonRadius)),
          borderSide: BorderSide(color: look.color(role), width: width),
        );
    return look.theme.inputDecorationTheme.copyWith(
      filled: true,
      // Над рамкою Flutter зменшує підпис на чверть.
      floatingLabelStyle: look.text(TextRole.title, ColorRole.linkFg),
      fillColor: look.color(ColorRole.searchBg),
      contentPadding: const EdgeInsets.symmetric(horizontal: 18, vertical: 16),
      enabledBorder: border(ColorRole.inputLine),
      disabledBorder: border(ColorRole.windowBgRipple),
      focusedBorder: border(ColorRole.inputLineActive, 2),
    );
  }
}

/// Світло за гирею й кільця, як на дисках штанги. Виходить за свої межі: далі нічого немає.
class _HaloPainter extends CustomPainter {
  const _HaloPainter(this.look);

  final Look look;

  @override
  void paint(Canvas canvas, Size size) {
    // Одиниця — сторона гирі, а не піксель: шейдери Impeller на GLES лічать відстань 16-бітними
    // числами, і далі за 256 від центра її квадрат переповнюється — видно край світла й квадрат
    // довкола кільця (`AUDIT.md` U105).
    final double side = size.shortestSide;
    canvas
      ..save()
      ..translate(size.width / 2, size.height / 2)
      ..scale(side);
    const Offset center = Offset.zero;
    final Color glow = look.color(ColorRole.windowBgOver);
    final Rect wide = Rect.fromCircle(center: center, radius: 2.4);
    canvas.drawRect(
      wide,
      Paint()
        ..shader = RadialGradient(colors: <Color>[glow, glow.withAlpha(0)])
            .createShader(wide),
    );
    final Color line = look.color(ColorRole.line);
    for (int ring = 0; ring < _rings; ring++) {
      canvas.drawCircle(
        center,
        0.5 + ring * 0.34,
        Paint()
          ..style = PaintingStyle.stroke
          ..strokeWidth = (ring == 0 ? 2 : 1) / side
          ..color = line.withValues(alpha: line.a * (1 - ring / _rings)),
      );
    }
    canvas.restore();
  }

  static const int _rings = 5;

  @override
  bool shouldRepaint(_HaloPainter old) => !identical(look, old.look);
}

/// Чавунна гиря, крізь щілину якої світить.
class _WeightPainter extends CustomPainter {
  const _WeightPainter(this.look);

  final Look look;

  static const Size _drawn = Size(120, 126);

  @override
  void paint(Canvas canvas, Size size) {
    final double scale = math.min(
      size.width / _drawn.width,
      size.height / _drawn.height,
    );
    canvas
      ..save()
      ..translate((size.width - _drawn.width * scale) / 2, 0)
      ..scale(scale);
    final Paint iron = Paint()
      ..isAntiAlias = true
      ..shader = LinearGradient(
        begin: Alignment.topLeft,
        end: Alignment.bottomRight,
        colors: <Color>[
          look.color(ColorRole.iconFgOver),
          // Саме лише тло натиску світло з'їло б: у світлій темі воно майже біле.
          Color.lerp(
            look.color(ColorRole.iconFg),
            look.color(ColorRole.windowBgRipple),
            0.4,
          )!,
        ],
        stops: const <double>[0, 0.72],
      ).createShader(Offset.zero & _drawn);

    final Path handle = Path()
      ..moveTo(33, 62)
      ..cubicTo(20, 34, 26, 9, 46, 9)
      ..lineTo(74, 9)
      ..cubicTo(94, 9, 100, 34, 87, 62);
    canvas.drawPath(
      handle,
      Paint()
        ..shader = iron.shader
        ..style = PaintingStyle.stroke
        ..strokeWidth = 14,
    );

    // Знизу зрізано: гиря стоїть.
    final Path body = Path.combine(
      PathOperation.intersect,
      Path()
        ..addOval(Rect.fromCircle(center: const Offset(60, 84), radius: 44)),
      Path()
        ..addRRect(RRect.fromLTRBR(0, 0, 120, 122, const Radius.circular(18))),
    );
    canvas
      ..drawPath(body, iron)
      ..drawPath(
        body,
        Paint()
          ..style = PaintingStyle.stroke
          ..strokeWidth = 1
          ..color = look.color(ColorRole.iconFgOver).withAlpha(36),
      );

    final Path keyhole = Path()
      ..addOval(Rect.fromCircle(center: const Offset(60, 76), radius: 9.5))
      ..addPolygon(const <Offset>[
        Offset(56, 80),
        Offset(64, 80),
        Offset(69, 104),
        Offset(51, 104),
      ], true);
    final Color light = look.color(ColorRole.accentBg);
    canvas
      ..drawPath(
        keyhole,
        Paint()
          ..color = light.withAlpha(150)
          ..maskFilter = const MaskFilter.blur(BlurStyle.normal, 9),
      )
      ..drawPath(keyhole, Paint()..color = light)
      ..restore();
  }

  @override
  bool shouldRepaint(_WeightPainter old) => !identical(look, old.look);
}
