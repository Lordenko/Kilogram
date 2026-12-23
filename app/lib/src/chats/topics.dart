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

  /// Чому сервер відмовив.
  ChatRefusal? trouble;

  /// Назва, якої він ще не прийняв, і тема, якій її давали; без теми — нова.
  ({Topic? topic, String title})? _named;

  /// Та сама назва після відмови: набирати її вдруге нема чого.
  ({Topic? topic, String title})? unnamed;
  bool _refused = false;

  /// Списку, у якому відмовили, чекати вже нема чого.
  bool get isLoading => list.loading && !_refused;

  int get chat => group.chat;

  void apply(TopicsChanged event) {
    // Попередня група ще може договорювати.
    if (event.chat == chat) {
      list = event;
      _refused = false;
      if (event.rows.any((TopicRow r) => r.info.title == _named?.title)) {
        _named = null;
      }
      notifyListeners();
    }
  }

  /// Відмова. [tells] — сказати про неї тут: деінде її не видно.
  void refused(ChatRefusal why, {required bool tells}) {
    _refused = true;
    trouble = tells ? why : null;
    unnamed = _named;
    _named = null;
    notifyListeners();
  }

  void forgetTrouble() {
    trouble = null;
    unnamed = null;
    notifyListeners();
  }

  /// Нова дія: попередня відмова вже ні до чого.
  void _act() {
    _named = null;
    if (trouble != null || unnamed != null) {
      forgetTrouble();
    }
  }

  TopicRow? operator [](int index) {
    final int at = index - list.first;
    return at >= 0 && at < list.rows.length ? list.rows[at] : null;
  }

  void showRows(int first, int count) => _rows.show(first, count);

  /// `false` — назва задовга.
  bool create(String title) => _name(null, title);

  bool rename(Topic topic, String title) => _name(topic, title);

  bool _name(Topic? topic, String title) {
    _act();
    final bool taken = topic == null
        ? _core.talk.createTopic(chat, title)
        : _core.talk.renameTopic(chat, topic.topic, title, icon: topic.icon);
    _named = taken ? (topic: topic, title: title) : null;
    return taken;
  }

  void close(Topic topic, {required bool on}) {
    _act();
    _core.talk.closeTopic(chat, topic.topic, on: on);
  }

  void pin(Topic topic, {required bool on}) {
    _act();
    _core.talk.pinTopic(chat, topic.topic, on: on);
  }

  void hide(Topic topic, {required bool on}) {
    _act();
    _core.talk.hideTopic(chat, topic.topic, on: on);
  }

  void delete(Topic topic) {
    _act();
    _core.talk.deleteTopic(chat, topic.topic);
  }

  @override
  void dispose() {
    _rows.dispose();
    // Інакше ядро й далі складало б список, якого ніхто не бачить.
    _core.talk.showTopics(chat, first: 0, count: 0);
    super.dispose();
  }
}
