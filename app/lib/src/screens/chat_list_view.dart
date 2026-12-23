import 'dart:math' as math;

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../chats/chat_rows.dart';
import '../chats/chats.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../l10n/generated/app_localizations.dart';
import 'chat_row_tile.dart';

/// Список чатів. Рядки — однієї висоти: місце кожного відоме й тоді, коли самого рядка ядро ще
/// не дало.
class ChatListView extends StatefulWidget {
  const ChatListView({required this.chats, super.key});

  final Chats chats;

  @override
  State<ChatListView> createState() => _ChatListViewState();
}

class _ChatListViewState extends State<ChatListView> {
  final ScrollController _scroll = ScrollController();
  final FocusNode _focus = FocusNode();

  double _rowHeight = 0;
  double _headingHeight = 0;

  /// Перший рядок архіву, коли відомий.
  int? _archive;

  /// Рядок, на якому стоїть клавіатура. Номер чату, а не місце: список переставляється сам, і
  /// Enter відкрив би чужий чат.
  int? _cursor;
  int _cursorIndex = 0;

  ChatList get _list => widget.chats.list;

  @override
  void initState() {
    super.initState();
    _archive = archiveStart(_list, null);
    widget.chats.addListener(_onChange);
    _scroll.addListener(_look);
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final Look look = Look.of(context);
    _rowHeight = look.grown(context, Metric.listRowHeight);
    _headingHeight = 8 + MediaQuery.textScalerOf(context).scale(20);
  }

  @override
  void dispose() {
    widget.chats.removeListener(_onChange);
    _scroll.dispose();
    _focus.dispose();
    super.dispose();
  }

  void _onChange() {
    final int? archive = archiveStart(_list, _archive);
    if (archive != _archive && _scroll.hasClients) {
      // Заголовок вище від видимого з'явився чи зник: рядки під ним лишаються на місці.
      final double rows = _rowsAbove(_scroll.offset);
      _archive = archive;
      _scroll.position.correctBy(_topOf(rows) - _scroll.offset);
    }
    setState(() => _archive = archive);
  }

  /// Прокрутка без заголовка архіву, у пікселях.
  double _rowsAbove(double offset) {
    final double? start = _archive == null ? null : _archive! * _rowHeight;
    return start == null || offset <= start
        ? offset
        : math.max(start, offset - _headingHeight);
  }

  /// Обернене до [_rowsAbove].
  double _topOf(double rows) =>
      _archive != null && rows > _archive! * _rowHeight
      ? rows + _headingHeight
      : rows;

  void _look() {
    if (!mounted || !_scroll.hasClients || !_scroll.position.haveDimensions) {
      return;
    }
    final double height = _scroll.position.viewportDimension;
    final int first = math.max(0, _rowsAbove(_scroll.offset) ~/ _rowHeight);
    widget.chats.showRows(first, height ~/ _rowHeight + 2);
  }

  KeyEventResult _onKey(FocusNode _, KeyEvent event) {
    if (event is KeyUpEvent || _list.total == 0) {
      return KeyEventResult.ignored;
    }
    final int page = math.max(
      1,
      _scroll.position.viewportDimension ~/ _rowHeight - 1,
    );
    switch (event.logicalKey) {
      case LogicalKeyboardKey.arrowUp:
        _move(-1);
      case LogicalKeyboardKey.arrowDown:
        _move(1);
      case LogicalKeyboardKey.pageUp:
        _move(-page);
      case LogicalKeyboardKey.pageDown:
        _move(page);
      case LogicalKeyboardKey.home:
        _move(-_list.total);
      case LogicalKeyboardKey.end:
        _move(_list.total);
      case LogicalKeyboardKey.enter ||
              LogicalKeyboardKey.numpadEnter ||
              LogicalKeyboardKey.space
          when event is KeyDownEvent:
        _openCursor();
      default:
        return KeyEventResult.ignored;
    }
    return KeyEventResult.handled;
  }

  /// Де тепер рядок клавіатури: за номером чату, а поки його не видно — де був.
  int get _cursorNow {
    final int at = _list.rows.indexWhere((ChatRow r) => r.chat == _cursor);
    return at < 0 ? _cursorIndex : _list.first + at;
  }

  void _move(int step) {
    final int next = (_cursorNow + step).clamp(0, _list.total - 1);
    setState(() {
      _cursorIndex = next;
      _cursor = rowAt(_list, next)?.chat;
    });
    final double top =
        next * _rowHeight +
        (_archive != null && next >= _archive! ? _headingHeight : 0);
    final ScrollPosition position = _scroll.position;
    if (top < position.pixels) {
      position.jumpTo(top);
    } else if (top + _rowHeight >
        position.pixels + position.viewportDimension) {
      position.jumpTo(top + _rowHeight - position.viewportDimension);
    }
  }

  void _openCursor() {
    final int now = _cursorNow;
    final ChatRow? row = rowAt(_list, now);
    // Рядок, якого ще не було видно, коли на нього стали: відкриваємо лише побачене.
    if (row != null && row.chat == _cursor) {
      widget.chats.openChat(row);
    } else if (row != null) {
      setState(() => _cursor = row.chat);
    }
  }

  void _open(ChatRow row, int index) {
    _cursor = row.chat;
    _cursorIndex = index;
    widget.chats.openChat(row);
  }

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    final int total = _list.total;
    final int before = math.min(_archive ?? total, total);
    // Перший запит іде й з порожнього списку: доки не спитати, ядро рядків не дасть.
    WidgetsBinding.instance.addPostFrameCallback((_) => _look());
    return Column(
      children: <Widget>[
        if (_list.loading) const LinearProgressIndicator(minHeight: 2),
        Expanded(
          child: Stack(
            children: <Widget>[
              if (total == 0)
                Center(
                  child: Text(
                    _list.loading ? l10n.chatLoading : l10n.sessionEmpty,
                    style: look.text(TextRole.body, ColorRole.windowSubFg),
                  ),
                ),
              Focus(
                focusNode: _focus,
                // Щойно ввійшли чи розблокували: стрілки — одразу по чатах.
                autofocus: true,
                onKeyEvent: _onKey,
                onFocusChange: (bool focused) => setState(() {
                  if (focused) {
                    _cursorIndex = _cursorNow;
                    _cursor ??= rowAt(_list, _cursorIndex)?.chat;
                  }
                }),
                child: CustomScrollView(
                  controller: _scroll,
                  slivers: <Widget>[
                    _rows(0, before),
                    if (before < total)
                      SliverToBoxAdapter(
                        child: SizedBox(
                          height: _headingHeight,
                          child: Center(
                            child: Semantics(
                              header: true,
                              child: Text(
                                l10n.chatArchive,
                                style: look.text(
                                  TextRole.section,
                                  ColorRole.windowSubFg,
                                ),
                              ),
                            ),
                          ),
                        ),
                      ),
                    if (before < total) _rows(before, total - before),
                  ],
                ),
              ),
            ],
          ),
        ),
      ],
    );
  }

  Widget _rows(int from, int count) => SliverFixedExtentList.builder(
    itemExtent: _rowHeight,
    itemCount: count,
    itemBuilder: (_, int at) {
      final int index = from + at;
      final ChatRow? row = rowAt(_list, index);
      final bool focused = _focus.hasFocus && index == _cursorNow;
      return row == null
          ? _Placeholder(focused: focused)
          : ChatRowTile(
              // Інший чат на цьому місці — інший рядок: інакше початий дотик відкрив би його.
              key: ValueKey<int>(row.chat),
              row: row,
              open: widget.chats.open?.chat == row.chat,
              focused: focused,
              onTap: () => _open(row, index),
            );
    },
  );
}

/// Рядок, якого ядро ще не дало.
class _Placeholder extends StatelessWidget {
  const _Placeholder({required this.focused});

  final bool focused;

  @override
  Widget build(BuildContext context) => ChatRowBack(
    tone: const Tone(),
    focused: focused,
    child: const SizedBox.expand(),
  );
}
