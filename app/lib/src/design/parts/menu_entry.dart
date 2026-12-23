import 'package:material_ui/material_ui.dart';

import '../generated.dart';
import '../look.dart';
import 'app_icon.dart';

/// Пункт меню: іконка, текст; небезпечне — своїм кольором.
class MenuEntry extends StatelessWidget {
  const MenuEntry({
    required this.label,
    required this.onPressed,
    this.icon,
    this.danger = false,
    this.focusNode,
    super.key,
  });

  final String label;
  final VoidCallback? onPressed;
  final AppIcon? icon;

  /// Назад не повернути.
  final bool danger;
  final FocusNode? focusNode;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    final AppIcon? icon = this.icon;
    final Color? color = danger ? look.color(ColorRole.dangerFg) : null;
    return MenuItemButton(
      focusNode: focusNode,
      onPressed: onPressed,
      style: MenuItemButton.styleFrom(
        foregroundColor: color,
        iconColor: color,
        overlayColor: danger ? look.color(ColorRole.dangerBgOver) : null,
      ),
      leadingIcon: icon == null
          ? null
          : Padding(
              padding: const EdgeInsets.only(right: 6),
              child: SizedBox.square(
                dimension: 24,
                child: Center(child: AppIconView(icon, color: color)),
              ),
            ),
      child: Text(label),
    );
  }
}
