import 'package:material_ui/material_ui.dart';

import '../design/generated.dart';
import '../design/look.dart';

/// Рамка місця, куди ось-ось покладуть.
class DropFrame extends StatelessWidget {
  const DropFrame({required this.on, required this.child, super.key});

  final bool on;
  final Widget child;

  @override
  Widget build(BuildContext context) => DecoratedBox(
    position: DecorationPosition.foreground,
    decoration: BoxDecoration(
      border: on
          ? Border.all(
              color: Look.of(context).color(ColorRole.accentBg),
              width: 2,
            )
          : null,
    ),
    child: child,
  );
}

/// Що тягнуть: назва поруч із вказівником.
class DragPill extends StatelessWidget {
  const DragPill(this.title, {super.key});

  static const double _width = 220;

  final String title;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    return Padding(
      // Щоб вказівник не закривав літер.
      padding: const EdgeInsets.only(left: 12, top: 12),
      child: Material(
        color: look.color(ColorRole.accentBg),
        borderRadius: BorderRadius.circular(16),
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: _width),
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 6),
            child: Text(
              title,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: look.text(TextRole.body, ColorRole.accentFg),
            ),
          ),
        ),
      ),
    );
  }
}
