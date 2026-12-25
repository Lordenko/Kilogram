import 'dart:math' as math;

import '../core/chats.dart';

/// Котре з двох старіше: спершу надіслані за номером, далі ненадіслані — там менший номер новіший.
int compareIds(int a, int b) {
  if ((a < 0) != (b < 0)) {
    return a < 0 ? 1 : -1;
  }
  return a.abs().compareTo(b.abs());
}

/// Частина історії відкритого чату, яка є в UI: без пропусків, від старіших до новіших.
///
/// Росте в обидва боки від опори [pivot] і не далі ніж на [side] повідомлень: список із SDK
/// розкладає все, що пропустив, за один кадр (AUDIT.md U13). Про екран тут нічого немає: опору
/// ставить він сам — на те, що зараз читають.
class ChatWindow {
  static const int side = 300;

  List<Message> _messages = <Message>[];

  /// Від старіших до новіших.
  List<Message> get messages => _messages;

  /// Старіших немає.
  bool start = false;

  /// Новіших немає, і нові приходять самі.
  bool end = false;

  /// Номер опорного повідомлення.
  int pivot = 0;

  /// До якого повідомлення просили прокрутити; 0 — до кінця.
  int at = 0;

  /// Росте, коли вікно починається заново: старе місце на екрані вже нічого не означає.
  int epoch = 0;

  /// Показане — з минулого разу, а що в чаті тепер, ядро ще не сказало. Сусідніх частин доти не
  /// просимо й нового не додаємо: між ними й показаним лишився б непомічений пропуск.
  bool held = false;

  /// Що вже просили в ядра: один запит у кожен бік за раз.
  bool _asksOlder = false;
  bool _asksNewer = false;

  int get pivotIndex => math.max(0, _find(pivot));

  /// Порожньо, бо ядро ще вантажить, а не бо повідомлень немає.
  bool get isLoading => _messages.isEmpty && !start;

  /// З історії ще немає нічого: щонайбільше — ненадіслане. Просити далі нема від чого, її принесе
  /// лише відкриття чату.
  bool get isBlank => !start && (_messages.isEmpty || _messages.first.id < 0);

  /// Номер, від якого просити старіші; `null` — не треба або вже просили.
  int? askOlder() {
    if (_asksOlder || held || start || isBlank) {
      return null;
    }
    _asksOlder = true;
    return _messages.first.id;
  }

  /// Те саме для новіших.
  int? askNewer() {
    if (_asksNewer || held || end || _messages.isEmpty || isBlank) {
      return null;
    }
    _asksNewer = true;
    return _messages.last.id;
  }

  /// Відповіді на прохання вже не чекаємо: можна просити знову.
  void forgetAsked() {
    _asksOlder = false;
    _asksNewer = false;
  }

  Message? operator [](int id) {
    final int index = _find(id);
    return index < 0 ? null : _messages[index];
  }

  void add(History part) {
    switch (part.part) {
      case HistoryPart.opened:
        _open(part);
      case HistoryPart.older:
        _addOlder(part);
      case HistoryPart.newer:
        _addNewer(part);
    }
    _trim();
  }

  void _open(History part) {
    _messages = part.messages.toList();
    start = part.start;
    end = part.end;
    at = part.at;
    held = false;
    forgetAsked();
    _begin();
  }

  /// Чи є в [part] місце опори. Доки ядро відповідало, людина могла прогорнути далі.
  bool isCoveredBy(History part) {
    final List<Message> now = part.messages;
    return (part.start ||
            now.isNotEmpty && compareIds(now.first.id, pivot) <= 0) &&
        (part.end || now.isNotEmpty && compareIds(now.last.id, pivot) >= 0);
  }

  /// Замінює показане з минулого разу тим, що є тепер. Місце на екрані те саме: опора лишається, а
  /// коли її видалили — стає наступне за нею.
  void renew(History part) {
    _messages = part.messages.toList();
    start = part.start;
    end = part.end;
    at = part.at;
    held = false;
    forgetAsked();
    if (_messages.isNotEmpty && _find(pivot) < 0) {
      pivot = _messages[math.min(_lowerBound(pivot), _messages.length - 1)].id;
    }
    _trim();
  }

  /// Нічого не показано й нічого не відомо.
  void clear() {
    _messages = <Message>[];
    start = false;
    end = false;
    at = 0;
    held = false;
    forgetAsked();
    epoch++;
  }

  void _addOlder(History part) {
    // Порожня частина без краю — ядро ще шукає: просити те саме одразу знову нема чого.
    _asksOlder = part.messages.isEmpty && !part.start;
    if (_messages.isEmpty) {
      _messages = part.messages.toList();
      start = part.start;
      _begin();
      return;
    }
    final int oldest = _messages.first.id;
    _messages.insertAll(
      0,
      part.messages.where((Message m) => compareIds(m.id, oldest) < 0),
    );
    start = part.start;
  }

  void _addNewer(History part) {
    _asksNewer = part.messages.isEmpty && !part.end;
    // Ненадіслані стоять у кінці: разом із кінцем вони прийдуть знову.
    _dropUnsent();
    if (_messages.isEmpty) {
      _messages = part.messages.toList();
      end = part.end;
      _begin();
      return;
    }
    final int newest = _messages.last.id;
    _messages.addAll(
      part.messages.where((Message m) => compareIds(m.id, newest) > 0),
    );
    end = part.end;
  }

  /// Опора — повідомлення [at] або перше після нього: самого його могло вже не стати.
  void _begin() {
    epoch++;
    if (_messages.isEmpty) {
      return;
    }
    final int index = at == 0 ? _messages.length : _lowerBound(at);
    pivot = _messages[math.min(index, _messages.length - 1)].id;
  }

  /// Нові чи змінені повідомлення.
  void put(Iterable<Message> messages) {
    messages.forEach(_put);
    _trim();
  }

  void _put(Message message) {
    final int waited = message.was == 0 ? -1 : _find(message.was);
    if (waited >= 0) {
      // Номер змінився, а з ним і місце: з двох ненадісланих новіше могло дійти першим.
      _messages.removeAt(waited);
      if (pivot == message.was) {
        pivot = message.id;
      }
    }
    final int known = _find(message.id);
    if (known >= 0) {
      _messages[known] = message;
      return;
    }
    if (waited < 0 && !_belongs(message.id)) {
      return;
    }
    if (_messages.isEmpty) {
      pivot = message.id;
    }
    _messages.insert(_lowerBound(message.id), message);
  }

  /// Чи місце повідомленню у вікні. За краєм, де ще є невідоме, лишився б непомічений пропуск.
  bool _belongs(int id) {
    if (held) {
      return end && id < 0;
    }
    if (_messages.isEmpty || compareIds(id, _messages.last.id) > 0) {
      return end;
    }
    return compareIds(id, _messages.first.id) > 0;
  }

  /// Повідомлень більше немає.
  void remove(Iterable<int> ids) {
    for (final int id in ids) {
      final int index = _find(id);
      if (index < 0) {
        continue;
      }
      _messages.removeAt(index);
      if (id == pivot && _messages.isNotEmpty) {
        pivot = _messages[math.min(index, _messages.length - 1)].id;
      }
    }
    if (held && _messages.isEmpty) {
      clear();
    }
  }

  void _trim() {
    if (_messages.isEmpty) {
      return;
    }
    if (!end) {
      _dropUnsent();
    }
    final int newer = pivotIndex + 1 + side;
    if (_messages.length > newer) {
      _messages.removeRange(newer, _messages.length);
      end = false;
      _dropUnsent();
    }
    final int older = pivotIndex - side;
    if (older > 0) {
      _messages.removeRange(0, older);
      start = false;
    }
  }

  /// Ненадіслані — завжди після всіх надісланих, а тих ми тут не знаємо.
  void _dropUnsent() {
    _messages.removeWhere((Message m) => m.id < 0);
    if (pivot < 0 && _messages.isNotEmpty) {
      pivot = _messages.last.id;
    }
  }

  int _find(int id) {
    final int index = _lowerBound(id);
    return index < _messages.length && _messages[index].id == id ? index : -1;
  }

  /// Перше повідомлення, не старіше за [id].
  int _lowerBound(int id) {
    int low = 0;
    int high = _messages.length;
    while (low < high) {
      final int middle = (low + high) ~/ 2;
      if (compareIds(_messages[middle].id, id) < 0) {
        low = middle + 1;
      } else {
        high = middle;
      }
    }
    return low;
  }
}
