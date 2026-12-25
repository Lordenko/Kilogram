import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:material_ui/material_ui.dart';

import '../motion/motion.dart';
import 'design.dart';
import 'generated.dart';

/// У якому стані те, що малюємо: рядок списку й бік бульбашки.
@immutable
class Tone {
  const Tone({this.over = false, this.active = false, this.out = false});

  /// Під вказівником.
  final bool over;

  /// Відкрите, вибране.
  final bool active;

  /// Своє повідомлення.
  final bool out;

  int _shift(Vary vary) => switch (vary) {
    Vary.one => 0,
    Vary.row => active ? 2 : (over ? 1 : 0),
    Vary.side => out ? 1 : 0,
  };
}

/// Колір, що прийшов числом: ARGB, а з [opaque] прозорості в ньому немає.
Color solidColor(int argb, {bool opaque = true}) => Color.fromARGB(
  opaque ? 0xFF : argb >> 24 & 0xFF,
  argb >> 16 & 0xFF,
  argb >> 8 & 0xFF,
  argb & 0xFF,
);

/// Той самий дизайн у двох темах.
typedef LookPair = ({Look light, Look dark});

extension LookOf on LookPair {
  Look of(Brightness brightness) =>
      brightness == Brightness.dark ? dark : light;
}

/// Єдине джерело вигляду: кольори, тексти, розміри й іконки (`ARCHITECTURE.md` §9.3). Готових
/// кольорів і розмірів шрифту в екранах немає.
@immutable
class Look {
  Look._(this.design, this.brightness, this._pictures)
    : _colors = brightness == Brightness.dark ? design.dark : design.light;

  Look._worn(Look look, this._colors)
    : design = look.design,
      brightness = look.brightness,
      _pictures = look._pictures;

  factory Look.of(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<LookScope>()!.look;

  /// Обидві теми одразу: віджети порівнюють вигляд за посиланням.
  static LookPair pair(
    Design design, [
    List<ui.Image> pictures = const <ui.Image>[],
  ]) => (
    light: Look._(design, Brightness.light, pictures),
    dark: Look._(design, Brightness.dark, pictures),
  );

  /// Закриті екрани: пароль, вхід, стирання, попередження. Від дизайну не залежить нічим
  /// (інваріант 14).
  static LookPair get safe {
    if (!identical(_safe?.light.design, Design.standard)) {
      _safe = pair(Design.standard);
    }
    return _safe!;
  }

  static LookPair? _safe;

  final Design design;
  final Brightness brightness;
  final List<Color> _colors;
  final List<ui.Image> _pictures;

  /// Той самий вигляд, кольори якого перефарбував [dress]: по одному на місце палітри.
  Look wearing(List<int> Function(List<int> colors) dress) {
    final List<int> worn = dress(<int>[
      for (final Color color in _colors) color.toARGB32(),
    ]);
    return worn.length == _colors.length
        ? Look._worn(this, <Color>[
            for (final int color in worn) solidColor(color, opaque: false),
          ])
        : this;
  }

  /// Зображення дизайну; `null` — не задано чи ще не дійшло. Звільняє його той, хто дав.
  ui.Image? picture(int? number) =>
      number == null || number >= _pictures.length ? null : _pictures[number];

  /// Після шрифту дизайну. Емодзі — першими: в Inter серце, сонце й «увага» є, але чорні. Далі —
  /// знаки, яких бракує Open Sans (₴), перська й арабська.
  static const List<String> fallback = <String>[
    'KgEmoji',
    'Inter',
    'Vazirmatn',
  ];

  /// [role], якщо його видно на [on], а ні — [or], який читається завжди: тло там міг назвати
  /// співрозмовник, і кольору небезпеки на ньому може не бути видно.
  Color seen(
    ColorRole role, {
    required ColorRole on,
    required ColorRole or,
    Tone tone = const Tone(),
  }) {
    double shine(Color color) => color.computeLuminance() + 0.05;
    final double over = shine(color(role, tone));
    final double under = shine(color(on, tone));
    final double contrast = over > under ? over / under : under / over;
    return color(contrast < _marked ? or : role, tone);
  }

  /// Менше за найтихіше в стандартному дизайні: червоне на своїй бульбашці вночі.
  static const double _marked = 1.9;

  Color color(ColorRole role, [Tone tone = const Tone()]) =>
      _colors[role.slot + tone._shift(role.vary)];

  TextStyle text(
    TextRole role, [
    ColorRole color = ColorRole.windowFg,
    Tone tone = const Tone(),
  ]) => TextStyle(
    fontFamily: role == TextRole.mono ? 'Noto Sans Mono' : design.font,
    fontFamilyFallback: fallback,
    fontSize: design.sizes[role.index],
    fontWeight: design.weights[role.index],
    // Інакше Material додав би свої: літери рідші, а рядки вищі, ніж у зразка.
    letterSpacing: 0,
    height: kTextHeightNone,
    color: this.color(color, tone),
  );

  /// Розмір у пікселях, прозорість чи частка.
  double metric(Metric metric) => design.metrics[metric.index] / 100;

  /// Висота рядка тексту: разом із шрифтом, який людина збільшила в системі.
  double grown(BuildContext context, Metric metric) {
    const double base = 14;
    final double scale = MediaQuery.textScalerOf(context).scale(base) / base;
    return this.metric(metric) * math.max(1, scale);
  }

  bool flag(Metric metric) => design.metrics[metric.index] != 0;

  /// Номер у переліку формату; для картинки — її номер, `null` — немає.
  int? choice(Metric metric) {
    final int value = design.metrics[metric.index];
    return value == notSet ? null : value;
  }

  /// Те саме для готових віджетів Material: меню, кнопок, полів, перемикачів.
  late final ThemeData theme = _theme(this);

  /// Вона ж, а від натиску розходиться хвиля.
  late final ThemeData lively = theme.copyWith(
    splashFactory: InkRipple.splashFactory,
    splashColor: color(ColorRole.windowBgRipple),
  );

  static ThemeData _theme(Look look) {
    Color of(ColorRole role) => look.color(role);
    final Color back = of(ColorRole.windowBg);
    final Color over = of(ColorRole.windowBgOver);
    final Color front = of(ColorRole.windowFg);
    final Color sub = of(ColorRole.windowSubFg);
    final Color accent = of(ColorRole.linkFg);
    final TextStyle body = look.text(TextRole.body);
    final TextStyle title = look.text(TextRole.title, ColorRole.windowBoldFg);
    final TextStyle small = look.text(TextRole.small, ColorRole.windowSubFg);
    final TextStyle button = look.text(TextRole.button);
    final OutlinedBorder shape = RoundedRectangleBorder(
      borderRadius: BorderRadius.circular(look.metric(Metric.buttonRadius)),
    );
    final Size least = Size(64, look.metric(Metric.buttonHeight));
    // Без тіні Material: рамку фокуса й тло під вказівником дає дизайн.
    ButtonStyle flat(ButtonStyle style, ColorRole hover) => style.copyWith(
      overlayColor: WidgetStateProperty.resolveWith(
        (Set<WidgetState> states) => states.contains(WidgetState.focused)
            ? of(ColorRole.focus).withAlpha(60)
            : of(hover)
                  .withAlpha(states.contains(WidgetState.pressed) ? 255 : 200),
      ),
    );
    return ThemeData(
      brightness: look.brightness,
      fontFamily: look.design.font,
      fontFamilyFallback: fallback,
      scaffoldBackgroundColor: back,
      canvasColor: back,
      splashFactory: NoSplash.splashFactory,
      hoverColor: over,
      focusColor: of(ColorRole.focus).withAlpha(60),
      visualDensity: VisualDensity.compact,
      colorScheme: ColorScheme(
        brightness: look.brightness,
        primary: accent,
        onPrimary: of(ColorRole.accentFg),
        primaryContainer: of(ColorRole.accentBg),
        onPrimaryContainer: of(ColorRole.accentFg),
        secondary: accent,
        onSecondary: of(ColorRole.accentFg),
        secondaryContainer: over,
        onSecondaryContainer: front,
        error: of(ColorRole.dangerFg),
        onError: back,
        surface: back,
        onSurface: front,
        onSurfaceVariant: sub,
        surfaceContainerLowest: back,
        surfaceContainerLow: back,
        surfaceContainer: back,
        surfaceContainerHigh: over,
        surfaceContainerHighest: over,
        outline: of(ColorRole.inputLine),
        outlineVariant: of(ColorRole.line),
        shadow: of(ColorRole.shadow),
      ),
      textTheme: TextTheme(
        headlineSmall: title.copyWith(fontSize: title.fontSize! * 1.4),
        titleLarge: title.copyWith(fontSize: title.fontSize! * 1.2),
        titleMedium: title,
        titleSmall: look.text(TextRole.section, ColorRole.windowBoldFg),
        bodyLarge: body,
        bodyMedium: body,
        bodySmall: small,
        labelLarge: button,
        labelMedium: small,
        labelSmall: small,
      ),
      dividerTheme: DividerThemeData(
        color: of(ColorRole.line),
        thickness: 1,
        space: 1,
      ),
      iconTheme: IconThemeData(color: of(ColorRole.iconFg), size: 24),
      filledButtonTheme: FilledButtonThemeData(
        style: flat(
          FilledButton.styleFrom(
            backgroundColor: of(ColorRole.buttonBg),
            foregroundColor: of(ColorRole.buttonFg),
            disabledBackgroundColor: over,
            disabledForegroundColor: of(ColorRole.disabledFg),
            textStyle: button,
            shape: shape,
            minimumSize: least,
          ),
          ColorRole.buttonBgOver,
        ),
      ),
      textButtonTheme: TextButtonThemeData(
        style: flat(
          TextButton.styleFrom(
            foregroundColor: accent,
            disabledForegroundColor: of(ColorRole.disabledFg),
            textStyle: button,
            shape: shape,
            minimumSize: least,
          ),
          ColorRole.buttonLightBgOver,
        ),
      ),
      outlinedButtonTheme: OutlinedButtonThemeData(
        style: flat(
          OutlinedButton.styleFrom(
            foregroundColor: accent,
            disabledForegroundColor: of(ColorRole.disabledFg),
            textStyle: button,
            shape: shape,
            side: BorderSide(color: of(ColorRole.inputLine)),
            minimumSize: least,
          ),
          ColorRole.buttonLightBgOver,
        ),
      ),
      iconButtonTheme: IconButtonThemeData(
        style: IconButton.styleFrom(
          foregroundColor: of(ColorRole.iconFg),
          disabledForegroundColor: of(ColorRole.disabledFg),
          hoverColor: over,
        ),
      ),
      menuTheme: MenuThemeData(
        style: MenuStyle(
          backgroundColor: WidgetStatePropertyAll<Color>(back),
          elevation: const WidgetStatePropertyAll<double>(6),
          shadowColor: WidgetStatePropertyAll<Color>(of(ColorRole.shadow)),
          padding: const WidgetStatePropertyAll<EdgeInsets>(
            EdgeInsets.symmetric(vertical: 5),
          ),
          shape: WidgetStatePropertyAll<OutlinedBorder>(
            RoundedRectangleBorder(
              borderRadius: BorderRadius.circular(
                look.metric(Metric.menuRadius),
              ),
            ),
          ),
        ),
      ),
      menuButtonTheme: MenuButtonThemeData(
        style: MenuItemButton.styleFrom(
          foregroundColor: front,
          iconColor: of(ColorRole.iconFg),
          textStyle: body,
          minimumSize: Size(140, look.metric(Metric.menuItemHeight)),
          padding: const EdgeInsets.symmetric(horizontal: 14),
        ),
      ),
      // Без цього курсор під іншим виглядом лишився б кольору теми застосунку.
      textSelectionTheme: TextSelectionThemeData(cursorColor: accent),
      inputDecorationTheme: InputDecorationThemeData(
        labelStyle: small,
        floatingLabelStyle: small.copyWith(color: accent),
        hintStyle: look.text(TextRole.body, ColorRole.placeholderFg),
        enabledBorder: UnderlineInputBorder(
          borderSide: BorderSide(color: of(ColorRole.inputLine)),
        ),
        focusedBorder: UnderlineInputBorder(
          borderSide: BorderSide(
            color: of(ColorRole.inputLineActive),
            width: 2,
          ),
        ),
      ),
      switchTheme: SwitchThemeData(
        trackOutlineColor: const WidgetStatePropertyAll<Color>(
          Colors.transparent,
        ),
        thumbColor: WidgetStatePropertyAll<Color>(back),
        trackColor: WidgetStateProperty.resolveWith(
          (Set<WidgetState> states) => states.contains(WidgetState.selected)
              ? of(ColorRole.accentBg)
              : of(ColorRole.iconFg),
        ),
      ),
      scrollbarTheme: ScrollbarThemeData(
        thumbColor: WidgetStatePropertyAll<Color>(of(ColorRole.scrollBar)),
        thickness: const WidgetStatePropertyAll<double>(5),
      ),
      progressIndicatorTheme: ProgressIndicatorThemeData(
        color: of(ColorRole.accentBg),
        linearTrackColor: over,
      ),
      tooltipTheme: TooltipThemeData(
        waitDuration: const Duration(milliseconds: 600),
        textStyle: look.text(TextRole.small, ColorRole.windowBg),
        decoration: BoxDecoration(
          color: front.withAlpha(220),
          borderRadius: BorderRadius.circular(4),
        ),
      ),
    );
  }
}

/// Вигляд для всього під ним, і для готових віджетів теж.
class LookScope extends InheritedWidget {
  LookScope({required this.look, required Widget child, super.key})
    : super(
        child: _LookTheme(look: look, child: child),
      );

  final Look look;

  @override
  bool updateShouldNotify(LookScope old) => !identical(look, old.look);
}

/// Готовим віджетам — той самий вигляд; хвиля від натиску — лише поки рух дозволено.
class _LookTheme extends StatelessWidget {
  const _LookTheme({required this.look, required this.child});

  final Look look;
  final Widget child;

  @override
  Widget build(BuildContext context) => Theme(
    data: Motion.of(context).chat ? look.lively : look.theme,
    child: child,
  );
}
