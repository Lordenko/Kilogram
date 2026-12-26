import 'package:flutter/foundation.dart';

import '../core/core_client.dart';
import 'acts.dart';

/// Вибрані повідомлення відкритого чату. Вибирають лише надіслане: з рештою разом нічого не
/// зробиш.
class MessagePicks extends ChangeNotifier {
  Set<int>? _ids;

  /// Повідомлення, від якого Shift бере всі до натиснутого.
  int _last = 0;

  /// Вибирають, на що скаржитись: інших дій тоді немає.
  bool reports = false;

  /// `null` — зараз не вибирають.
  Set<int>? get ids => _ids;

  bool get isOn => _ids != null;

  static bool can(Message message) =>
      message.id > 0 && !message.content.isService;

  void start({
    Iterable<Message> first = const <Message>[],
    bool reports = false,
  }) {
    this.reports = reports;
    _ids = <int>{};
    _add(first);
    notifyListeners();
  }

  void stop() {
    if (_ids != null) {
      _ids = null;
      _last = 0;
      reports = false;
      notifyListeners();
    }
  }

  /// Вибрати чи зняти рядок: альбом — разом.
  void toggle(Iterable<Message> row) {
    final Set<int>? ids = _ids;
    if (ids == null) {
      return;
    }
    if (row.every((Message one) => ids.contains(one.id))) {
      ids.removeAll(row.map((Message one) => one.id));
    } else {
      _add(row);
    }
    notifyListeners();
  }

  /// Вибрати все від останнього вибраного до [row] серед [all].
  void upTo(List<Message> all, Iterable<Message> row) {
    final int from = all.indexWhere((Message one) => one.id == _last);
    final int to = all.indexWhere((Message one) => one.id == row.first.id);
    if (from < 0 || to < 0) {
      toggle(row);
      return;
    }
    _add(from < to ? all.sublist(from, to) : all.sublist(to, from));
    _add(row);
    notifyListeners();
  }

  /// Понад межу не беремо: ядро відмовило б у всьому разом.
  void _add(Iterable<Message> row) {
    for (final Message one in row) {
      if (can(one) && _ids!.length < pickedMessagesMax) {
        _ids!.add(one.id);
        _last = one.id;
      }
    }
  }

  void gone(Iterable<int> ids) {
    if (_ids case final Set<int> now when ids.any(now.contains)) {
      now.removeAll(ids);
      notifyListeners();
    }
  }
}

/// Вибрані чати списку. Пам'ятаємо їх самі: вибраний міг уже вийти з показаного вікна. Уривка
/// останнього повідомлення тут немає: стерте в чаті жило б у ньому до кінця вибору.
class ChatPicks extends ChangeNotifier {
  Map<int, ChatTarget>? _chosen;

  bool get isOn => _chosen != null;

  List<ChatTarget> get targets =>
      _chosen?.values.toList(growable: false) ?? const <ChatTarget>[];

  int get count => _chosen?.length ?? 0;

  /// `null` — зараз не вибирають.
  bool? has(int chat) => _chosen?.containsKey(chat);

  void start([ChatRow? first]) {
    _chosen = <int, ChatTarget>{
      if (first != null) first.chat: ChatTarget.row(first),
    };
    notifyListeners();
  }

  void stop() {
    if (_chosen != null) {
      _chosen = null;
      notifyListeners();
    }
  }

  void toggle(ChatRow row) {
    final Map<int, ChatTarget>? chosen = _chosen;
    if (chosen == null) {
      return;
    }
    if (chosen.remove(row.chat) == null && chosen.length < pickedMax) {
      chosen[row.chat] = ChatTarget.row(row);
    }
    notifyListeners();
  }

  /// Список прийшов наново: що з чатом можна, могло змінитись.
  void renew(List<ChatRow> shown) {
    if (_chosen case final Map<int, ChatTarget> chosen) {
      for (final ChatRow row in shown) {
        if (chosen.containsKey(row.chat)) {
          chosen[row.chat] = ChatTarget.row(row);
        }
      }
      notifyListeners();
    }
  }
}
