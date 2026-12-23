import 'dart:math' as math;

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

/// Список рядків відомої висоти, яким ходять стрілками: теми, знайдене.
class RowList extends StatefulWidget {
  const RowList({
    required this.count,
    required this.extentOf,
    required this.build,
    required this.onOpen,
    this.canOpen,
    this.onVisible,
    this.onMenu,
    this.autofocus = false,
    super.key,
  });

  final int count;
  final double Function(int index) extentOf;
  final Widget Function(BuildContext context, int index, bool focused) build;
  final ValueChanged<int> onOpen;

  /// Заголовки між рядками клавіатура минає; `null` — їх немає.
  final bool Function(int index)? canOpen;

  /// Яке вікно рядків видно.
  final void Function(int first, int count)? onVisible;

  /// Клавіша меню на рядку; точка — на екрані.
  final void Function(int index, Offset at)? onMenu;
  final bool autofocus;

  @override
  State<RowList> createState() => RowListState();
}

class RowListState extends State<RowList> {
  final ScrollController _scroll = ScrollController();
  final FocusNode _focus = FocusNode();
  int _cursor = 0;

  @override
  void initState() {
    super.initState();
    _scroll.addListener(_look);
  }

  @override
  void dispose() {
    _scroll.dispose();
    _focus.dispose();
    super.dispose();
  }

  /// Стрілки — сюди.
  void takeFocus() => _focus.requestFocus();

  void _look() {
    if (!mounted || !_scroll.hasClients || !_scroll.position.haveDimensions) {
      return;
    }
    final double from = _scroll.offset;
    final double to = from + _scroll.position.viewportDimension;
    double top = 0;
    int first = 0;
    int last = 0;
    for (int i = 0; i < widget.count && top < to; i++) {
      if (top <= from) {
        first = i;
      }
      last = i;
      top += widget.extentOf(i);
    }
    widget.onVisible?.call(first, last - first + 1);
  }

  bool _opens(int index) => widget.canOpen?.call(index) ?? true;

  KeyEventResult _onKey(FocusNode _, KeyEvent event) {
    if (event is KeyUpEvent || widget.count == 0) {
      return KeyEventResult.ignored;
    }
    final LogicalKeyboardKey key = event.logicalKey;
    switch (key) {
      case LogicalKeyboardKey.arrowUp:
        _move(-1);
      case LogicalKeyboardKey.arrowDown:
        _move(1);
      case LogicalKeyboardKey.pageUp:
        _move(-8);
      case LogicalKeyboardKey.pageDown:
        _move(8);
      case LogicalKeyboardKey.home:
        _move(-widget.count);
      case LogicalKeyboardKey.end:
        _move(widget.count);
      case LogicalKeyboardKey.enter ||
              LogicalKeyboardKey.numpadEnter ||
              LogicalKeyboardKey.space
          when event is KeyDownEvent:
        if (_cursor < widget.count && _opens(_cursor)) {
          widget.onOpen(_cursor);
        }
      case LogicalKeyboardKey.contextMenu || LogicalKeyboardKey.f10
          when event is KeyDownEvent &&
              (key == LogicalKeyboardKey.contextMenu ||
                  HardwareKeyboard.instance.isShiftPressed):
        _menu();
      default:
        return KeyEventResult.ignored;
    }
    return KeyEventResult.handled;
  }

  double _topOf(int index) {
    double top = 0;
    for (int i = 0; i < index; i++) {
      top += widget.extentOf(i);
    }
    return top;
  }

  void _menu() {
    final RenderObject? box = context.findRenderObject();
    if (box is RenderBox && _cursor < widget.count) {
      final double y =
          _topOf(_cursor) - _scroll.offset + widget.extentOf(_cursor) / 2;
      widget.onMenu?.call(
        _cursor,
        box.localToGlobal(Offset(box.size.width / 2, y)),
      );
    }
  }

  void _move(int step) {
    final int last = widget.count - 1;
    int next = (_cursor + step).clamp(0, last);
    final int way = step < 0 ? -1 : 1;
    while (!_opens(next) && next + way >= 0 && next + way <= last) {
      next += way;
    }
    if (!_opens(next)) {
      return;
    }
    setState(() => _cursor = next);
    final double top = _topOf(next);
    final double bottom = top + widget.extentOf(next);
    final ScrollPosition position = _scroll.position;
    if (top < position.pixels) {
      position.jumpTo(top);
    } else if (bottom > position.pixels + position.viewportDimension) {
      position.jumpTo(bottom - position.viewportDimension);
    }
  }

  @override
  Widget build(BuildContext context) {
    // Перший запит іде й з порожнього списку: доки не спитати, ядро рядків не дасть.
    WidgetsBinding.instance.addPostFrameCallback((_) => _look());
    int cursor = math.min(_cursor, math.max(0, widget.count - 1));
    while (cursor + 1 < widget.count && !_opens(cursor)) {
      cursor++;
    }
    _cursor = cursor;
    return Focus(
      focusNode: _focus,
      autofocus: widget.autofocus,
      onKeyEvent: _onKey,
      onFocusChange: (_) => setState(() {}),
      child: ListView.builder(
        controller: _scroll,
        itemCount: widget.count,
        itemExtentBuilder: (int index, _) =>
            index < widget.count ? widget.extentOf(index) : null,
        itemBuilder: (BuildContext context, int index) =>
            widget.build(context, index, _focus.hasFocus && index == cursor),
      ),
    );
  }
}
