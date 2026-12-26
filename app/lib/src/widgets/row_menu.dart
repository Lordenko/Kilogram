import 'package:material_ui/material_ui.dart';

import '../motion/motion.dart';

/// Меню рядка списку: одне на список, відкривається в точці екрана.
class RowMenu extends StatefulWidget {
  const RowMenu({
    required this.label,
    required this.items,
    required this.child,
    super.key,
  });

  /// Що це за меню, для зчитувача екрана.
  final String label;

  /// Пункти для рядка, на якому відкрили; порожньо — відкривати нема чого.
  final List<Widget> Function(Object row) items;
  final Widget child;

  @override
  State<RowMenu> createState() => RowMenuState();
}

class RowMenuState extends State<RowMenu> {
  final MenuController _menu = MenuController();
  Object? _row;

  void open(Object row, Offset at) {
    if (widget.items(row).isEmpty) {
      return;
    }
    setState(() => _row = row);
    final RenderBox box = context.findRenderObject()! as RenderBox;
    _menu.open(position: box.globalToLocal(at));
  }

  @override
  Widget build(BuildContext context) => MenuAnchor(
    animated: Motion.of(context).chat,
    controller: _menu,
    consumeOutsideTap: true,
    semanticLabel: widget.label,
    menuChildren: switch (_row) {
      null => const <Widget>[],
      final Object row => widget.items(row),
    },
    child: widget.child,
  );
}
