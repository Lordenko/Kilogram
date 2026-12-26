import 'dart:async';

import 'package:flutter/foundation.dart';

import '../core/core_client.dart';
import 'hinting.dart';

/// Де шукати: один чат чи тема.
@immutable
final class SearchPlace {
  const SearchPlace(
    this.chat, {
    this.topic = 0,
    this.title = '',
    this.kind = ChatKind.person,
  });

  final int chat;
  final int topic;
  final String title;
  final ChatKind kind;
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

  /// Чиї повідомлення; `null` — усіх.
  Hint? from;

  /// Лише цього дня: його початок, Unix; 0 — будь-коли.
  int day = 0;

  /// Серед відкритих дописів усього Telegram, а не своїх чатів.
  bool public = false;

  /// Лише з цим тегом «Збереженого».
  SavedTag? tag;

  /// Люди, з яких вибирають [from]; `null` — не вибирають.
  List<Hint>? people;
  int _peopleNumber = 0;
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
      query.trim().isNotEmpty ||
      place != null &&
          (filter != SearchFilter.all ||
              from != null ||
              day != 0 ||
              tag != null);

  /// Хештег, за яким можна шукати й серед чужих відкритих дописів.
  bool get isTag =>
      place == null && RegExp(r'^\s*[#$][^\s#$]+\s*$').hasMatch(query);

  /// Чи питати сервер точніше, ніж звичайним пошуком.
  bool get _isExact =>
      from != null || day != 0 || tag != null || public && isTag;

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
    _anyone();
    _later(Duration.zero);
  }

  /// Шукати саме [text]: його дали не з поля.
  void ask(String text) {
    query = text;
    filter = SearchFilter.all;
    place = null;
    _anyone();
    _later(Duration.zero);
  }

  /// Без людини, дня й тегу: вони були про інше місце.
  void _anyone() {
    from = null;
    day = 0;
    tag = null;
    public = false;
    people = null;
  }

  void choose(Hint? person) {
    from = person;
    people = null;
    _later(Duration.zero);
  }

  /// [day] — початок дня, Unix; 0 — будь-який.
  void onDay(int day) {
    this.day = day;
    _later(Duration.zero);
  }

  void showPublic({required bool on}) {
    public = on;
    _later(Duration.zero);
  }

  void withTag(SavedTag? tag) {
    this.tag = tag;
    _later(Duration.zero);
  }

  /// Показати людей чату, чиї імена починаються з [text]; `null` — більше не вибирають.
  void lookFor(String? text) {
    final SearchPlace? place = this.place;
    if (text == null || place == null) {
      people = null;
      _peopleNumber = 0;
    } else {
      people ??= const <Hint>[];
      _peopleNumber = Hinting.nextNumber();
      _core.reach.askHints(
        _peopleNumber,
        Room(place.chat, topic: place.topic),
        HintKind.people,
        text,
      );
    }
    notifyListeners();
  }

  void hinted(ReachNews news) {
    if (news is HintsFound && news.number == _peopleNumber && people != null) {
      people = news.hints;
      notifyListeners();
    }
  }

  void close() {
    query = '';
    filter = SearchFilter.all;
    place = null;
    _anyone();
    _later(Duration.zero);
  }

  /// Запит іще раз: відповідь на попередній забрав хтось інший.
  void again() {
    if (isActive) {
      _later(Duration.zero);
    }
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
    final String asked = query.trim();
    final DateTime start = DateTime.fromMillisecondsSinceEpoch(day * 1000);
    final bool taken = _isExact
        ? _core.reach.find(
            _number,
            Quest(
              room: Room(place?.chat ?? 0, topic: place?.topic ?? 0),
              filter: filter,
              from: from?.chat ?? 0,
              since: day,
              // Не «плюс 24 години»: день, коли переводять годинник, має їх інакше.
              until: day == 0
                  ? 0
                  : DateTime(
                          start.year,
                          start.month,
                          start.day + 1,
                        ).millisecondsSinceEpoch ~/
                        1000,
              public: public && isTag,
              tag: tag?.mark,
            ),
            asked,
          )
        : _core.talk.search(
            _number,
            asked,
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
