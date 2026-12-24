import 'dart:async';

import 'package:flutter/foundation.dart';

import '../core/core_client.dart';

/// Де шукати: один чат чи тема.
@immutable
final class SearchPlace {
  const SearchPlace(this.chat, {this.topic = 0, this.title = ''});

  final int chat;
  final int topic;
  final String title;
}

/// Пошук: запит, де й що шукати, і знайдене.
class Search extends ChangeNotifier {
  Search(this._core);

  /// Скільки чекати після останньої літери: кожен запит — це запит серверу.
  static const Duration _pause = Duration(milliseconds: 300);

  /// Номери запитів не повторюються: відповідь на минулий не стане поруч із новим.
  static int _last = 0;

  final CoreClient _core;
  Timer? _timer;
  int _number = 0;

  String query = '';
  SearchFilter filter = SearchFilter.all;

  /// `null` — усюди.
  SearchPlace? place;
  List<FoundChat> chats = const <FoundChat>[];
  List<FoundMessage> messages = const <FoundMessage>[];

  /// Чати, за показ яких заплачено: між своїми й чужими (F300).
  List<Ad> ads = const <Ad>[];
  bool loading = false;
  bool more = false;
  int total = 0;
  ChatRefusal? trouble;

  /// Чи є що шукати: порожній запит з видом теж щось означає — «усі фото чату».
  bool get isActive =>
      query.trim().isNotEmpty || place != null && filter != SearchFilter.all;

  /// Чи показувати пошук замість списку.
  bool get isOpen => isActive || place != null;

  void type(String text) {
    if (text != query) {
      query = text;
      _later(_pause);
    }
  }

  void pick(SearchFilter kind) {
    if (kind != filter) {
      filter = kind;
      _later(Duration.zero);
    }
  }

  /// Шукати лише в [where]; `null` — усюди.
  void within(SearchPlace? where) {
    place = where;
    _later(Duration.zero);
  }

  void close() {
    query = '';
    filter = SearchFilter.all;
    place = null;
    _later(Duration.zero);
  }

  void _later(Duration pause) {
    _timer?.cancel();
    if (_number != 0) {
      _core.talk.stopSearch();
      _number = 0;
    }
    chats = const <FoundChat>[];
    messages = const <FoundMessage>[];
    ads = const <Ad>[];
    more = false;
    total = 0;
    trouble = null;
    loading = isActive;
    if (isActive) {
      _timer = Timer(pause, _ask);
    }
    notifyListeners();
  }

  void _ask() {
    _number = ++_last;
    final bool taken = _core.talk.search(
      _number,
      query.trim(),
      chat: place?.chat ?? 0,
      topic: place?.topic ?? 0,
      filter: filter,
    );
    if (!taken) {
      loading = false;
      trouble = ChatRefusal.tooLong;
      notifyListeners();
    }
  }

  /// Реклама буває лише у виді «усе», а номера пошуку не несе: та, що розминулась зі зміною виду, —
  /// уже ні до чого (`AUDIT.md` U122).
  void advertise(List<Ad> found) {
    if (_number != 0 && place == null && filter == SearchFilter.all) {
      ads = found;
      notifyListeners();
    }
  }

  void apply(Found found) {
    if (found.search != _number || _number == 0) {
      return;
    }
    chats = <FoundChat>[...chats, ...found.chats];
    messages = <FoundMessage>[...messages, ...found.messages];
    loading = found.loading;
    more = found.more;
    trouble = found.trouble;
    if (found.total != 0) {
      total = found.total;
    }
    notifyListeners();
  }

  /// Видно кінець знайденого.
  void next() {
    if (more && !loading) {
      loading = true;
      _core.talk.moreFound(_number);
      notifyListeners();
    }
  }

  @override
  void dispose() {
    _timer?.cancel();
    if (_number != 0) {
      _core.talk.stopSearch();
    }
    super.dispose();
  }
}
