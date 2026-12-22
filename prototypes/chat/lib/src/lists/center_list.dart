import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';

import 'chat_list.dart';

/// Голий SDK: два списки, що ростуть у різні боки від опорного повідомлення.
///
/// Стрибок — це нова опора: розкладати проміжне не треба, а висоти над опорою нікого не зсувають.
class CenterChatList extends ChatList {
  const CenterChatList({
    required super.history,
    required super.openAt,
    super.key,
  });

  @override
  ChatListState<CenterChatList> createState() => _CenterChatListState();
}

class _CenterChatListState extends ChatListState<CenterChatList> {
  @override
  late final ScrollController scroll = _Controller(_below);
  late int _pivot = widget.openAt;

  /// Список від опори вниз. Нова опора — новий ключ: старий список ішов би до неї через усе проміжне.
  GlobalKey _newer = GlobalKey();

  double _below() {
    final RenderSliver sliver =
        _newer.currentContext!.findRenderObject()! as RenderSliver;
    return sliver.geometry!.scrollExtent;
  }

  @override
  Future<void> jumpTo(int id) async {
    setState(() {
      _pivot = id;
      _newer = GlobalKey();
    });
    scroll.jumpTo(0);
  }

  @override
  void scrollUp(double pixels) => scroll.position.pointerScroll(-pixels);

  // Нові ростуть униз від опори: зсувати нічого.
  @override
  void appended(int count) {}

  @override
  Widget build(BuildContext context) => CustomScrollView(
    controller: scroll,
    center: _newer,
    slivers: <Widget>[
      SliverList.builder(
        key: ObjectKey(_newer),
        addAutomaticKeepAlives: false,
        itemCount: _pivot,
        itemBuilder: (_, int index) => row(_pivot - 1 - index),
      ),
      SliverList.builder(
        key: _newer,
        addAutomaticKeepAlives: false,
        itemCount: shown - _pivot,
        itemBuilder: (_, int index) => row(_pivot + index),
      ),
    ],
  );
}

class _Controller extends ScrollController {
  _Controller(this._below);

  final double Function() _below;

  @override
  ScrollPosition createScrollPosition(
    ScrollPhysics physics,
    ScrollContext context,
    ScrollPosition? oldPosition,
  ) => _Position(
    below: _below,
    physics: physics,
    context: context,
    oldPosition: oldPosition,
  );
}

/// `Viewport` вважає, що опора може лежати на верху екрана завжди. Коли повідомлень під нею менше за
/// екран, унизу лишалась би порожнеча: тут межа прокрутки — останнє повідомлення.
class _Position extends ScrollPositionWithSingleContext {
  _Position({
    required this.below,
    required super.physics,
    required super.context,
    super.oldPosition,
  });

  final double Function() below;

  @override
  bool applyContentDimensions(double minScrollExtent, double maxScrollExtent) {
    // Коротку історію, що вся влазить в екран, притискаємо до верху.
    final double max = math.max(
      minScrollExtent,
      math.min(maxScrollExtent, below() - viewportDimension),
    );
    if (pixels > max && maxScrollExtent > max) {
      correctPixels(max);
      super.applyContentDimensions(minScrollExtent, max);
      return false;
    }
    return super.applyContentDimensions(minScrollExtent, max);
  }
}
