import 'package:flutter/foundation.dart';

import '../core/core_client.dart';

/// Виділений мишею фрагмент тексту одного повідомлення; одиниці — UTF-16, як у `String`.
@immutable
final class PickedText {
  const PickedText(this.message, this.start, this.end) : assert(start < end);

  final Message message;
  final int start;
  final int end;

  String get text => message.text.substring(start, end);

  /// Місце, на яке можна відповісти; `null` — довше, ніж бере сервер.
  ReplySpot? get spot {
    // Пропуски з країв ядро відкидає: межу рахуємо без них.
    final int most = text.trim().length;
    return most == 0 || most > quoteMax
        ? null
        : ReplySpot(message.id, start: start, len: end - start);
  }
}

/// Виділене в чаті: одне на всі повідомлення. Скопіювати дозволяє `OpenChat.canCopy`, і де не
/// можна копіювати, там не можна й виділити.
class TextPick extends ChangeNotifier {
  PickedText? _now;

  PickedText? get now => _now;

  /// Виділене саме в повідомленні [id].
  PickedText? of(int id) => _now?.message.id == id ? _now : null;

  void select(Message message, int start, int end) {
    final int from = start.clamp(0, message.text.length);
    final int to = end.clamp(from, message.text.length);
    if (from == to) {
      clear();
      return;
    }
    final PickedText? now = _now;
    if (now == null ||
        now.message.id != message.id ||
        now.start != from ||
        now.end != to) {
      _now = PickedText(message, from, to);
      notifyListeners();
    }
  }

  void clear() {
    if (_now != null) {
      _now = null;
      notifyListeners();
    }
  }

  /// Вікно чату змінилось: виділене лишається, доки під ним ті самі слова.
  void settle(Message? Function(int id) find) {
    if (_now case final PickedText now) {
      final Message? message = find(now.message.id);
      if (message == null || message.text != now.message.text) {
        clear();
      }
    }
  }
}
