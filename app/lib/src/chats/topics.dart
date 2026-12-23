import 'package:flutter/foundation.dart';

import '../core/core_client.dart';
import 'chat_rows.dart';

/// Список тем однієї групи.
class Topics extends ChangeNotifier {
  Topics(this._core, this.group);

  final CoreClient _core;

  /// Рядок, з якого групу відкрили.
  final ChatRow group;
  late final RowsAsker _rows = RowsAsker(
    (int first, int count) =>
        _core.talk.showTopics(group.chat, first: first, count: count),
  );

  TopicsChanged list = const TopicsChanged(chat: 0, loading: true);

  int get chat => group.chat;

  void apply(TopicsChanged event) {
    // Попередня група ще може договорювати.
    if (event.chat == chat) {
      list = event;
      notifyListeners();
    }
  }

  TopicRow? operator [](int index) {
    final int at = index - list.first;
    return at >= 0 && at < list.rows.length ? list.rows[at] : null;
  }

  void showRows(int first, int count) => _rows.show(first, count);

  /// `false` — назва задовга.
  bool create(String title) => _core.talk.createTopic(chat, title);

  bool rename(Topic topic, String title) =>
      _core.talk.renameTopic(chat, topic.topic, title, icon: topic.icon);

  void close(Topic topic, {required bool on}) =>
      _core.talk.closeTopic(chat, topic.topic, on: on);

  void pin(Topic topic, {required bool on}) =>
      _core.talk.pinTopic(chat, topic.topic, on: on);

  void hide(Topic topic, {required bool on}) =>
      _core.talk.hideTopic(chat, topic.topic, on: on);

  void delete(Topic topic) => _core.talk.deleteTopic(chat, topic.topic);

  @override
  void dispose() {
    _rows.dispose();
    // Інакше ядро й далі складало б список, якого ніхто не бачить.
    _core.talk.showTopics(chat, first: 0, count: 0);
    super.dispose();
  }
}
