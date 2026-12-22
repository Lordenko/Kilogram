import 'dart:math' as math;

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../chats/chat_rows.dart';
import '../chats/chats.dart';
import '../core/core_client.dart';
import '../l10n/generated/app_localizations.dart';
import 'chat_texts.dart';
import 'message_bubble.dart' show DeliveryIcon;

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
    final TextScaler scaler = MediaQuery.textScalerOf(context);
    _rowHeight = 20 + math.max(44, scaler.scale(24) + scaler.scale(20));
    _headingHeight = 8 + scaler.scale(20);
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
    final int total = _list.total;
    final int before = math.min(_archive ?? total, total);
    // Перший запит іде й з порожнього списку: доки не спитати, ядро рядків не дасть.
    WidgetsBinding.instance.addPostFrameCallback((_) => _look());
    return Column(
      children: <Widget>[
        if (_list.loading) const LinearProgressIndicator(),
        Expanded(
          child: Stack(
            children: <Widget>[
              if (total == 0)
                Center(
                  child: Text(
                    _list.loading ? l10n.chatLoading : l10n.sessionEmpty,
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
                                style: Theme.of(context).textTheme.labelMedium,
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
          : _Tile(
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

BoxDecoration _frame(BuildContext context, {required bool focused}) =>
    BoxDecoration(
      border: Border.all(
        color: focused
            ? Theme.of(context).colorScheme.primary
            : Colors.transparent,
        width: 2,
      ),
    );

/// Рядок, якого ядро ще не дало.
class _Placeholder extends StatelessWidget {
  const _Placeholder({required this.focused});

  final bool focused;

  @override
  Widget build(BuildContext context) => Container(
    decoration: _frame(context, focused: focused),
    padding: const EdgeInsets.symmetric(horizontal: 10),
    alignment: Alignment.centerLeft,
    child: CircleAvatar(
      radius: 22,
      backgroundColor: Theme.of(context).colorScheme.surfaceContainerHigh,
    ),
  );
}

class _Tile extends StatelessWidget {
  const _Tile({
    required this.row,
    required this.open,
    required this.focused,
    required this.onTap,
    super.key,
  });

  final ChatRow row;
  final bool open;
  final bool focused;
  final VoidCallback onTap;

  /// Останнє повідомлення одним рядком.
  String _preview(AppLocalizations l10n, String title) {
    if (row.date == 0) {
      return '';
    }
    final String who = row.out ? l10n.chatYou : row.author;
    final String what = contentText(
      l10n,
      row.content,
      name: who,
      detail: row.text,
      out: row.out,
      peer: title,
    );
    return who.isEmpty || row.content.isService || row.kind == ChatKind.saved
        ? what
        : '$who: $what';
  }

  static String _time(int date) =>
      sameDay(date, DateTime.now().millisecondsSinceEpoch ~/ 1000)
      ? clockText(date)
      : dateText(date);

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final ThemeData theme = Theme.of(context);
    final ColorScheme colors = theme.colorScheme;
    final String title = chatTitle(l10n, row.kind, row.title);
    final String preview = _preview(l10n, title);
    final bool secret = row.kind == ChatKind.secret;
    final bool state = row.out && row.date != 0 && !row.content.isService;
    return Semantics(
      container: true,
      excludeSemantics: true,
      button: true,
      selected: open,
      focused: focused,
      onTap: onTap,
      label: <String>[
        // Перед назвою: звичайний чат із тією самою людиною зветься так само.
        if (secret) l10n.secretChat,
        title,
        if (row.unread > 0) l10n.chatUnread(row.unread),
        if (row.unread == 0 && row.marked) l10n.chatMarkedUnread,
        if (preview.isNotEmpty) preview,
        if (row.date != 0) _time(row.date),
        if (state) deliveryText(l10n, row.delivery, read: row.read),
        if (row.pinned) l10n.chatPinned,
      ].join(', '),
      child: InkWell(
        canRequestFocus: false,
        onTap: onTap,
        child: Container(
          decoration: _frame(
            context,
            focused: focused,
          ).copyWith(color: open ? colors.secondaryContainer : null),
          padding: const EdgeInsets.symmetric(horizontal: 10),
          child: Row(
            spacing: 10,
            children: <Widget>[
              CircleAvatar(
                radius: 22,
                // Літера росте разом із шрифтом, а коло — ні.
                child: Text(initialOf(title), textScaler: TextScaler.noScaling),
              ),
              Expanded(
                child: Column(
                  mainAxisAlignment: MainAxisAlignment.center,
                  children: <Widget>[
                    Row(
                      spacing: 4,
                      children: <Widget>[
                        if (secret)
                          Icon(Icons.lock, size: 16, color: colors.primary),
                        Expanded(
                          child: _line(title, theme.textTheme.titleMedium),
                        ),
                        if (state)
                          DeliveryIcon(delivery: row.delivery, read: row.read),
                        if (row.date != 0)
                          ConstrainedBox(
                            constraints: const BoxConstraints(maxWidth: 160),
                            child: _line(
                              _time(row.date),
                              theme.textTheme.bodySmall,
                            ),
                          ),
                      ],
                    ),
                    Row(
                      spacing: 4,
                      children: <Widget>[
                        Expanded(
                          child: _line(preview, theme.textTheme.bodyMedium),
                        ),
                        if (row.pinned)
                          Icon(
                            Icons.push_pin_outlined,
                            size: 16,
                            color: colors.outline,
                          ),
                        if (row.unread > 0)
                          Badge(
                            label: Text(
                              row.unread.toString(),
                              textScaler: TextScaler.noScaling,
                            ),
                          )
                        else if (row.marked)
                          const Badge(),
                      ],
                    ),
                  ],
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }

  static Widget _line(String text, TextStyle? style) =>
      Text(text, maxLines: 1, overflow: TextOverflow.ellipsis, style: style);
}
