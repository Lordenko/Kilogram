import 'dart:async';

import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';
import 'package:super_sliver_list/super_sliver_list.dart';

import 'chat_list.dart';

/// `super_sliver_list`: один перевернутий список, індекс 0 — найновіше.
///
/// Позицію при вхідних пакет не тримає (upstream #71): рядок бере місце того, хто мав його індекс до
/// вставки. Тому зсув виправляє [_HoldPhysics].
class SuperChatList extends ChatList {
  const SuperChatList({
    required super.history,
    required super.openAt,
    super.key,
  });

  @override
  ChatListState<SuperChatList> createState() => _SuperChatListState();
}

class _SuperChatListState extends ChatListState<SuperChatList> {
  @override
  final ScrollController scroll = ScrollController();
  final ListController _list = ListController();
  late final _HoldPhysics _physics = _HoldPhysics(_shift);

  /// Повідомлення, яке мусить лишитись на місці, і де воно було відносно прокрутки.
  (int, double)? _held;

  @override
  void initState() {
    super.initState();
    // Стрибнути можна лише після першої розкладки: до неї `ListController` ні до чого не приєднано.
    WidgetsBinding.instance.addPostFrameCallback(
      (_) => unawaited(jumpTo(widget.openAt)),
    );
  }

  @override
  void dispose() {
    _list.dispose();
    super.dispose();
  }

  @override
  Future<void> jumpTo(int id) async => _list.jumpToItem(
    index: shown - 1 - id,
    scrollController: scroll,
    // Список перевернутий, тож верх екрана — кінець осі.
    alignment: 1,
  );

  @override
  void scrollUp(double pixels) => scroll.position.pointerScroll(pixels);

  @override
  void appended(int count) {
    // Діапазон пакета, а не `visible`: довге повідомлення може не вміститись в екран цілим.
    if (_list.visibleRange case (final int newest, _)) {
      final int id = shown - 1 - newest;
      _held = (id, _placeOf(id) - scroll.position.pixels);
    }
    for (int n = 0; n < count; n++) {
      _list.addItem(0);
    }
  }

  /// Розкладений рядок стоїть не завжди там, де каже таблиця висот, тож спершу питаємо його. Але пачка
  /// вхідних відсуває його за межу кешу, і його вже прибрано: тоді лишається таблиця (AUDIT.md U11).
  double _placeOf(int id) {
    RenderObject? child = renderOf(id);
    while (child != null) {
      if (child.parentData case final SliverMultiBoxAdaptorParentData data) {
        return data.layoutOffset!;
      }
      child = child.parent;
    }
    double place = 0;
    for (int index = shown - 2 - id; index >= 0; index--) {
      place += _list.extentForIndex(index).$1;
    }
    return place;
  }

  /// На скільки поїхало утримуване повідомлення; питають один раз, під час розкладки.
  double _shift(double pixels) {
    final (int, double)? held = _held;
    _held = null;
    if (held == null) {
      return 0;
    }
    return _placeOf(held.$1) - pixels - held.$2;
  }

  @override
  Widget build(BuildContext context) => SuperListView.builder(
    reverse: true,
    controller: scroll,
    physics: _physics,
    listController: _list,
    addAutomaticKeepAlives: false,
    itemCount: shown,
    findChildIndexCallback: (Key key) =>
        shown - 1 - (key as ValueKey<int>).value,
    itemBuilder: (_, int index) => row(shown - 1 - index),
  );
}

/// Додає зсув ще до малювання: `false` від позиції змушує `Viewport` розкласти кадр наново.
class _HoldPhysics extends ScrollPhysics {
  const _HoldPhysics(this._shift, {super.parent});

  final double Function(double pixels) _shift;

  @override
  _HoldPhysics applyTo(ScrollPhysics? ancestor) =>
      _HoldPhysics(_shift, parent: buildParent(ancestor));

  @override
  double adjustPositionForNewDimensions({
    required ScrollMetrics oldPosition,
    required ScrollMetrics newPosition,
    required bool isScrolling,
    required double velocity,
  }) =>
      super.adjustPositionForNewDimensions(
        oldPosition: oldPosition,
        newPosition: newPosition,
        isScrolling: isScrolling,
        velocity: velocity,
      ) +
      _shift(newPosition.pixels);
}
