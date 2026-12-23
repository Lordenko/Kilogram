import 'package:material_ui/material_ui.dart';

import '../generated.dart';
import '../icon_sizes.dart';

/// Іконка застосунку одним кольором. Для зчитувача екрана її немає: про все каже той, хто її
/// показує.
class AppIconView extends StatelessWidget {
  const AppIconView(this.icon, {this.color, this.size, super.key});

  final AppIcon icon;

  /// `null` — колір довкола: кнопки, пункту меню.
  final Color? color;

  /// Більша сторона; `null` — як намальовано.
  final double? size;

  @override
  Widget build(BuildContext context) {
    final (double width, double height) = iconSizes[icon.asset]!;
    final double scale = size == null
        ? 1
        : size! / (width > height ? width : height);
    return Image.asset(
      'assets/icons/${icon.asset}.png',
      width: width * scale,
      height: height * scale,
      fit: BoxFit.contain,
      filterQuality: FilterQuality.medium,
      color: color ?? IconTheme.of(context).color,
      excludeFromSemantics: true,
      gaplessPlayback: true,
    );
  }
}
