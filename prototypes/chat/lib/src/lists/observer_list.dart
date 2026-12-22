import 'dart:async';

import 'package:flutter/widgets.dart';
import 'package:scrollview_observer/scrollview_observer.dart';

import 'chat_list.dart';

/// `scrollview_observer`: звичайний перевернутий `ListView`, позицію тримає його `ScrollPhysics`.
class ObserverChatList extends ChatList {
  const ObserverChatList({
    required super.history,
    required super.openAt,
    super.key,
  });

  @override
  ChatListState<ObserverChatList> createState() => _ObserverChatListState();
}

class _ObserverChatListState extends ChatListState<ObserverChatList> {
  @override
  final ScrollController scroll = ScrollController();
  // Кеш зсувів хибний, щойно прийшло вхідне: індекси їдуть. Так само радить README пакета.
  // Відкриття — теж його засобом: до власного post-frame пакет списку ще не знає.
  late final ListObserverController _observer =
      ListObserverController(controller: scroll)
        ..cacheJumpIndexOffset = false
        ..initialIndexModel = ObserverIndexPositionModel(
          index: shown - 1 - widget.openAt,
          alignment: 1,
          offset: _viewport,
        );
  late final ChatScrollObserver _chat = ChatScrollObserver(_observer)
    ..fixedPositionOffset = 5;
  late final ScrollPhysics _physics = ChatObserverClampingScrollPhysics(
    observer: _chat,
  );

  // Кінець повідомлення на початок осі, мінус висота екрана — кінець на кінець, тобто верх угорі.
  double _viewport(double _) => scroll.position.viewportDimension;

  @override
  Future<void> jumpTo(int id) async {
    bool done = false;
    unawaited(
      _observer
          .jumpTo(index: shown - 1 - id, alignment: 1, offset: _viewport)
          .whenComplete(() => done = true),
    );
    // Пакет закінчує в post-frame, але кадру сам не замовляє: якщо ціль уже на місці, його `Future`
    // не завершився б ніколи (AUDIT.md U12).
    while (!done) {
      await WidgetsBinding.instance.endOfFrame;
    }
  }

  @override
  void scrollUp(double pixels) => scroll.position.pointerScroll(pixels);

  @override
  void appended(int count) => unawaited(_chat.standby(changeCount: count));

  @override
  Widget build(BuildContext context) => ListViewObserver(
    controller: _observer,
    child: ListView.builder(
      reverse: true,
      controller: scroll,
      physics: _physics,
      addAutomaticKeepAlives: false,
      itemCount: shown,
      findChildIndexCallback: (Key key) =>
          shown - 1 - (key as ValueKey<int>).value,
      itemBuilder: (_, int index) => row(shown - 1 - index),
    ),
  );
}
