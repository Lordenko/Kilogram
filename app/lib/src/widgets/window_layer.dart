import 'package:material_ui/material_ui.dart';

import 'layer_focus.dart';

/// Темний шар на все вікно поверх екрана: не маршрут, бо екран задає ядро, і зі зміною екрана шар
/// мусить зникнути сам. Закривають Esc і кнопка.
class WindowLayer extends StatefulWidget {
  const WindowLayer({
    required this.label,
    required this.onClose,
    required this.closeLabel,
    required this.child,
    this.closeIcon = Icons.close,
    this.buttons = const <Widget>[],
    this.note,
    super.key,
  });

  /// Що тут, для зчитувача екрана.
  final String label;
  final VoidCallback onClose;
  final String closeLabel;
  final IconData closeIcon;
  final Widget child;

  /// Поруч із «Закрити».
  final List<Widget> buttons;

  /// Рядок унизу.
  final Widget? note;

  @override
  State<WindowLayer> createState() => _WindowLayerState();
}

class _WindowLayerState extends State<WindowLayer> {
  final FocusNode _close = FocusNode();

  @override
  void dispose() {
    _close.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => LayerFocus(
    label: widget.label,
    first: _close,
    onClose: widget.onClose,
    child: Theme(
      data: ThemeData.dark(),
      child: Material(
        color: Colors.black,
        child: Stack(
          children: <Widget>[
            Positioned.fill(child: widget.child),
            Positioned(
              top: 8,
              right: 8,
              child: Row(
                spacing: 8,
                children: <Widget>[
                  ...widget.buttons,
                  IconButton.filledTonal(
                    focusNode: _close,
                    onPressed: widget.onClose,
                    tooltip: widget.closeLabel,
                    icon: Icon(widget.closeIcon),
                  ),
                ],
              ),
            ),
            if (widget.note case final Widget note)
              Positioned(
                left: 8,
                right: 8,
                bottom: 8,
                child: Center(
                  child: DecoratedBox(
                    decoration: const BoxDecoration(
                      color: Colors.black87,
                      borderRadius: BorderRadius.all(Radius.circular(8)),
                    ),
                    child: Padding(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 12,
                        vertical: 6,
                      ),
                      child: note,
                    ),
                  ),
                ),
              ),
          ],
        ),
      ),
    ),
  );
}
