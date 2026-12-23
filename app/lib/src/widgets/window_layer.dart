import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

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
  final FocusScopeNode _scope = FocusScopeNode();
  final FocusNode _close = FocusNode();

  /// Де людина була до шару: туди фокус і повернеться. Сам він пішов би в поле.
  FocusNode? _before;

  @override
  void initState() {
    super.initState();
    // Не `autofocus`: він не відбирає фокуса в поля під шаром, а набране йшло б туди.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) {
        _before = FocusManager.instance.primaryFocus;
        _close.requestFocus();
      }
    });
  }

  /// Тут, а не в `dispose`: там вузли дітей уже зняті, і фокуса в шару ніби й не було.
  @override
  void deactivate() {
    final FocusNode? before = _before;
    if (_scope.hasFocus) {
      // Після кадру: доти його забрала б сама зміна дерева.
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (before?.context?.mounted ?? false) {
          before?.requestFocus();
        }
      });
    }
    super.deactivate();
  }

  @override
  void dispose() {
    _scope.dispose();
    _close.dispose();
    super.dispose();
  }

  KeyEventResult _onKey(FocusNode _, KeyEvent event) {
    if (event is KeyDownEvent &&
        event.logicalKey == LogicalKeyboardKey.escape) {
      widget.onClose();
      return KeyEventResult.handled;
    }
    return KeyEventResult.ignored;
  }

  @override
  Widget build(BuildContext context) => BlockSemantics(
    child: Semantics(
      container: true,
      explicitChildNodes: true,
      label: widget.label,
      child: Theme(
        data: ThemeData.dark(),
        // Область — щоб Tab не заходив у те, що під шаром.
        child: FocusScope(
          node: _scope,
          onKeyEvent: _onKey,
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
      ),
    ),
  );
}
