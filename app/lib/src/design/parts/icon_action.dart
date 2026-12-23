import 'package:material_ui/material_ui.dart';

import '../generated.dart';
import '../look.dart';
import 'app_icon.dart';

/// Кнопка-іконка: підпис обов'язковий, бо самої іконки зчитувач екрана не бачить.
class IconAction extends StatelessWidget {
  const IconAction({
    required this.icon,
    required this.tip,
    required this.onPressed,
    this.color = ColorRole.iconFg,
    this.size = const Size.square(40),
    this.dot = false,
    this.focusNode,
    super.key,
  });

  final AppIcon icon;
  final String tip;

  /// `null` — зараз не можна.
  final VoidCallback? onPressed;
  final ColorRole color;
  final Size size;

  /// Крапка: там є що подивитись.
  final bool dot;
  final FocusNode? focusNode;

  /// Той самий колір під вказівником.
  static ColorRole _over(ColorRole role) => switch (role) {
    ColorRole.iconFg => ColorRole.iconFgOver,
    ColorRole.composerIcon => ColorRole.composerIconOver,
    _ => role,
  };

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    final Widget picture = AppIconView(icon);
    return IconButton(
      focusNode: focusNode,
      onPressed: onPressed,
      tooltip: tip,
      padding: EdgeInsets.zero,
      style: ButtonStyle(
        fixedSize: WidgetStatePropertyAll<Size>(size),
        minimumSize: const WidgetStatePropertyAll<Size>(Size.zero),
        maximumSize: const WidgetStatePropertyAll<Size>(Size.infinite),
        padding: const WidgetStatePropertyAll<EdgeInsets>(EdgeInsets.zero),
        tapTargetSize: MaterialTapTargetSize.shrinkWrap,
        visualDensity: VisualDensity.standard,
        foregroundColor: _iconColor(look),
        iconColor: _iconColor(look),
        overlayColor: WidgetStatePropertyAll<Color>(
          look.color(ColorRole.windowBgOver),
        ),
        shape: const WidgetStatePropertyAll<OutlinedBorder>(CircleBorder()),
        side: WidgetStateProperty.resolveWith(
          (Set<WidgetState> states) => states.contains(WidgetState.focused)
              ? BorderSide(color: look.color(ColorRole.focus), width: 2)
              : BorderSide.none,
        ),
      ),
      icon: dot
          ? Stack(
              clipBehavior: Clip.none,
              children: <Widget>[
                picture,
                Positioned(
                  right: -1,
                  top: -1,
                  child: SizedBox.square(
                    dimension: 8,
                    child: DecoratedBox(
                      decoration: BoxDecoration(
                        color: look.color(ColorRole.dangerFg),
                        shape: BoxShape.circle,
                      ),
                    ),
                  ),
                ),
              ],
            )
          : picture,
    );
  }

  WidgetStateProperty<Color> _iconColor(Look look) =>
      WidgetStateProperty.resolveWith(
        (Set<WidgetState> states) => look.color(
          states.contains(WidgetState.disabled)
              ? ColorRole.disabledFg
              : states.contains(WidgetState.hovered) ||
                    states.contains(WidgetState.focused)
              ? _over(color)
              : color,
        ),
      );
}
