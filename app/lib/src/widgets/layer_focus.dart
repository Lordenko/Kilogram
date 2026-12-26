import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

/// Фокус шару поверх екрана: спершу — на [first], Tab із шару не виходить, Esc закриває, а потім
/// фокус вертається туди, де людина була.
class LayerFocus extends StatefulWidget {
  const LayerFocus({
    required this.label,
    required this.first,
    required this.onClose,
    required this.child,
    this.leaves = false,
    super.key,
  });

  /// Що тут, для зчитувача екрана.
  final String label;
  final FocusNode first;
  final VoidCallback onClose;
  final Widget child;

  /// Шар уже закрито, і видно лише, як він зникає: фокус вернув той, хто його закрив.
  final bool leaves;

  @override
  State<LayerFocus> createState() => _LayerFocusState();
}

class _LayerFocusState extends State<LayerFocus> {
  final FocusScopeNode _scope = FocusScopeNode();

  /// Де людина була до шару: туди фокус і повернеться. Сам він пішов би в поле.
  FocusNode? _before;

  @override
  void initState() {
    super.initState();
    // Не `autofocus`: він не відбирає фокуса в поля під шаром, а набране йшло б туди.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) {
        _before = FocusManager.instance.primaryFocus;
        widget.first.requestFocus();
      }
    });
  }

  /// Тут, а не в `dispose`: там вузли дітей уже зняті, і фокуса в шару ніби й не було.
  @override
  void deactivate() {
    final FocusNode? before = _before;
    if (_scope.hasFocus && !widget.leaves) {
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
    blocking: !widget.leaves,
    child: Semantics(
      container: true,
      explicitChildNodes: true,
      label: widget.label,
      child: FocusScope(node: _scope, onKeyEvent: _onKey, child: widget.child),
    ),
  );
}
