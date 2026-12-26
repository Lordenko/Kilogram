import 'dart:math' as math;

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../actions/action.dart';
import '../actions/chat_acts.dart';
import '../chats/acts.dart';
import '../chats/chat_rows.dart';
import '../chats/chats.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/menu_entry.dart';
import '../l10n/generated/app_localizations.dart';
import '../motion/motion.dart';
import '../motion/pick_mark.dart';
import '../motion/row_moves.dart';
import '../widgets/drop_frame.dart';
import '../widgets/mouse_drag.dart';
import '../widgets/row_menu.dart';
import 'chat_row_tile.dart';
import 'chat_slots.dart' show MessageAction;
import 'chat_texts.dart';
import 'folder_places.dart';
import 'folder_tags.dart';

/// Список чатів. Рядки — однієї висоти: місце кожного відоме й тоді, коли самого рядка ядро ще
/// не дало.
class ChatListView extends StatefulWidget {
  const ChatListView({required this.chats, required this.focus, super.key});

  final Chats chats;

  /// Стрілки по чатах; тримає екран, бо вертає їх сюди після тем.
  final FocusNode focus;

  @override
  State<ChatListView> createState() => _ChatListViewState();
}

class _ChatListViewState extends State<ChatListView>
    with TickerProviderStateMixin {
  final ScrollController _scroll = ScrollController();
  final GlobalKey<RowMenuState> _menu = GlobalKey<RowMenuState>();

  late final RowMoves _moves = RowMoves(
    this,
    refresh: _rebuild,
    order: widget.chats.orderPins,
  );

  double _rowHeight = 0;
  double _headingHeight = 0;

  /// Перший рядок архіву, коли відомий.
  int? _archive;

  /// Рядок, на якому стоїть клавіатура. Номер чату, а не місце: список переставляється сам, і
  /// Enter відкрив би чужий чат.
  int? _cursor;
  int _cursorIndex = 0;

  ChatList get _list => widget.chats.list;

  FocusNode get _focus => widget.focus;

  @override
  void initState() {
    super.initState();
    _archive = archiveStart(_list, null);
    widget.chats.addListener(_onChange);
    widget.chats.typists.addListener(_rebuild);
    // Теги папок.
    widget.chats.acts.addListener(_rebuild);
    _scroll.addListener(_look);
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final Look look = Look.of(context);
    _rowHeight = look.grown(context, Metric.listRowHeight);
    _moves
      ..rowHeight = _rowHeight
      ..lively = Motion.of(context).chat
      ..update(_list);
    _headingHeight = 8 + MediaQuery.textScalerOf(context).scale(20);
  }

  @override
  void dispose() {
    widget.chats.removeListener(_onChange);
    widget.chats.typists.removeListener(_rebuild);
    widget.chats.acts.removeListener(_rebuild);
    _moves.dispose();
    _scroll.dispose();
    super.dispose();
  }

  void _rebuild() => setState(() {});

  void _onChange() {
    _moves.update(_list);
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
      case LogicalKeyboardKey.contextMenu when event is KeyDownEvent:
        _menuAtCursor();
      case LogicalKeyboardKey.f10
          when event is KeyDownEvent &&
              HardwareKeyboard.instance.isShiftPressed:
        _menuAtCursor();
      case LogicalKeyboardKey.escape
          when event is KeyDownEvent && widget.chats.picks.isOn:
        widget.chats.picks.stop();
      default:
        final ChatRow? row = rowAt(_list, _cursorNow);
        return row != null && pressed(chatActs, _scope(row), event)
            ? KeyEventResult.handled
            : KeyEventResult.ignored;
    }
    return KeyEventResult.handled;
  }

  /// Де тепер рядок клавіатури: за номером чату, а поки його не видно — де був.
  int get _cursorNow => _moves.placeOf(_cursor) ?? _cursorIndex;

  void _move(int step) {
    final int next = (_cursorNow + step).clamp(0, _list.total - 1);
    setState(() {
      _cursorIndex = next;
      _cursor = _moves.at(_list, next)?.chat;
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
    final ChatRow? row = _moves.at(_list, now);
    // Рядок, якого ще не було видно, коли на нього стали: відкриваємо лише побачене.
    if (row != null && row.chat == _cursor) {
      widget.chats.tap(row);
    } else if (row != null) {
      setState(() => _cursor = row.chat);
    }
  }

  void _open(ChatRow row, int index) {
    _cursor = row.chat;
    _cursorIndex = index;
    widget.chats.tap(row);
  }

  void _menuAtCursor() {
    final int now = _cursorNow;
    final ChatRow? row = _moves.at(_list, now);
    final RenderObject? box = context.findRenderObject();
    if (row != null && box is RenderBox) {
      final double y =
          _topOf(now * _rowHeight + 1) - _scroll.offset + _rowHeight / 2;
      _menu.currentState?.open(
        row,
        box.localToGlobal(Offset(box.size.width / 2, y)),
      );
    }
  }

  /// Рядок, а доки вибирають — усе вибране.
  ChatScope _scope(ChatRow row) {
    final Chats chats = widget.chats;
    return chats.picks.isOn && chats.forwarding == null
        ? pickedChats(chats)
        : ChatScope(chats, <ChatTarget>[ChatTarget.row(row)], row: row);
  }

  /// Що можна зробити з рядком.
  List<Widget> _items(Object of) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Chats chats = widget.chats;
    final ChatRow row = of as ChatRow;
    final ChatScope scope = _scope(row);
    final bool secret = row.kind == ChatKind.secret;
    final int here = chats.place.folder;
    // Склад спільної папки міняє лише її господар, а про секретний чат сервер не знає (F107).
    final List<Folder> folders = <Folder>[
      if (scope.row != null)
        for (final Folder folder in chats.folders.folders)
          if (folder.id != 0 && folder.id != here && (!secret || folder.id < 0))
            folder,
    ];
    final List<MessageAction> all = bound(chatActs, l10n, scope);
    return <Widget>[
      for (final MessageAction one in all)
        if (!one.danger) _entry(one),
      if (folders.isNotEmpty)
        SubmenuButton(
          menuChildren: <Widget>[
            for (final Folder folder in folders)
              MenuEntry(
                icon: folderIcon(folder.emoticon),
                label: folder.title,
                onPressed: () => chats.moveToFolder(row, folder.id, add: true),
              ),
          ],
          child: Text(l10n.talkToFolder),
        ),
      if (here != 0 && scope.row != null)
        MenuEntry(
          icon: AppIcon.remove,
          label: l10n.talkFromFolder,
          onPressed: () => chats.moveToFolder(row, here, add: false),
        ),
      for (final MessageAction one in all)
        if (one.danger) _entry(one),
    ];
  }

  static Widget _entry(MessageAction one) => MenuEntry(
    icon: one.icon,
    label: one.label,
    danger: one.danger,
    onPressed: one.run,
  );

  /// Теги папок рядка: назва й колір.
  List<RowTag> _tags(ChatRow row) => <RowTag>[
    for (final int id in row.more.tags)
      for (final Folder folder in widget.chats.folders.folders)
        if (folder.id == id && widget.chats.acts.colorOf(id) != null)
          (title: folder.title, color: widget.chats.acts.colorOf(id)!),
  ];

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
                    _cursor ??= _moves.at(_list, _cursorIndex)?.chat;
                  }
                }),
                child: RowMenu(
                  key: _menu,
                  label: l10n.chatActions,
                  items: _items,
                  child: CustomScrollView(
                    controller: _scroll,
                    slivers: <Widget>[
                      _rows(l10n, 0, before),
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
                      if (before < total) _rows(l10n, before, total - before),
                    ],
                  ),
                ),
              ),
            ],
          ),
        ),
      ],
    );
  }

  /// Рядок можна потягнути в папку, а закріплений — ще й на місце іншого закріпленого.
  Widget _dragged(ChatRow row, Widget child) {
    final Chats chats = widget.chats;
    if (chats.isAiming || chats.picks.isOn) {
      return child;
    }
    return MouseDrag<ChatRow>(
      data: row,
      // Угору й униз закріплений чат переставляють: це веде [_moves].
      affinity: row.pinned ? Axis.horizontal : null,
      feedback: DragPill(
        chatTitle(AppLocalizations.of(context), row.kind, row.title),
      ),
      child: child,
    );
  }

  Widget _rows(AppLocalizations l10n, int from, int count) =>
      SliverFixedExtentList.builder(
        itemExtent: _rowHeight,
        // Межу малювання рядок має сам: `MovingRow`.
        addRepaintBoundaries: false,
        itemCount: count,
        // Рядок переїжджає разом зі своїм станом: з новим загубився б і дотик, що його тягне.
        findChildIndexCallback: (Key key) {
          final int at = (_moves.indexOf(key) ?? -1) - from;
          return at >= 0 && at < count ? at : null;
        },
        itemBuilder: (_, int at) {
          final int index = from + at;
          final ChatRow? row = _moves.at(_list, index);
          final bool focused = _focus.hasFocus && index == _cursorNow;
          return row == null
              ? RepaintBoundary(child: _Placeholder(focused: focused))
              : _moves.wrap(
                  row,
                  _dragged(
                    row,
                    Stack(
                      fit: StackFit.passthrough,
                      children: <Widget>[
                        ChatRowTile(
                          // Інший чат на цьому місці — інший рядок: інакше початий дотик відкрив би
                          // його.
                          key: ValueKey<int>(row.chat),
                          row: row,
                          tags: _tags(row),
                          open: widget.chats.open?.chat == row.chat,
                          focused: focused,
                          typing: typingText(
                            l10n,
                            widget.chats.typists.of(row.chat),
                          ),
                          act: widget.chats.typists
                              .of(row.chat)
                              .firstOrNull
                              ?.act,
                          onTap: () => _open(row, index),
                          onMenu: (Offset at) =>
                              _menu.currentState?.open(row, at),
                        ),
                        if (widget.chats.picks.has(row.chat) case final bool on)
                          Positioned(
                            left: 40,
                            bottom: 6,
                            child: IgnorePointer(child: PickMark(on: on)),
                          ),
                      ],
                    ),
                  ),
                );
        },
      );
}

/// Вибрані чати списку очима дій.
ChatScope pickedChats(Chats chats) => ChatScope(chats, chats.picks.targets);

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
