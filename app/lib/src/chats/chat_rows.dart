import 'dart:async';
import 'dart:math' as math;

import '../core/core_client.dart';

/// Рядки, які просять у ядра.
typedef RowRange = ({int first, int count});

/// Просить рядки, поки список гортають: із запасом і не частіше, ніж раз на [_pause].
class RowsAsker {
  RowsAsker(this._ask);

  static const Duration _pause = Duration(milliseconds: 100);

  final void Function(int first, int count) _ask;
  RowRange? _asked;
  RowRange? _visible;
  Timer? _timer;

  /// Видно [count] рядків від [first].
  void show(int first, int count) {
    _visible = (first: first, count: count);
    if (!(_timer?.isActive ?? false)) {
      _next();
    }
  }

  void _next() {
    final RowRange? visible = _visible;
    if (visible == null) {
      return;
    }
    final RowRange? next = rowsToAsk(
      _asked,
      visible.first,
      visible.first + visible.count - 1,
    );
    if (next != null) {
      _asked = next;
      _timer = Timer(_pause, _next);
      _ask(next.first, next.count);
    }
  }

  /// Список інший: просити з початку й одразу.
  void restart() {
    final RowRange? visible = _visible;
    _asked = null;
    _timer?.cancel();
    if (visible != null) {
      show(0, visible.count);
    }
  }

  void dispose() => _timer?.cancel();
}

/// Що попросити, коли видно рядки від [first] до [last]; `null` — досить того, що вже просили.
///
/// Запас — по екрану з кожного боку, а просимо наново, коли його лишилась половина: інакше кожен
/// рядок гортання коштував би запиту.
RowRange? rowsToAsk(RowRange? asked, int first, int last) {
  final int visible = last - first + 1;
  final int spare = visible ~/ 2;
  if (asked != null &&
      asked.first <= math.max(0, first - spare) &&
      asked.first + asked.count > last + spare) {
    return null;
  }
  final int from = math.max(0, first - visible);
  final RowRange next = (
    first: from,
    count: math.min(chatRowsMax, last + visible - from + 1),
  );
  return next == asked ? null : next;
}

/// Рядок за номером; `null` — ядро його ще не дало.
ChatRow? rowAt(ChatList list, int index) {
  final int at = index - list.first;
  return at >= 0 && at < list.rows.length ? list.rows[at] : null;
}

/// З якого рядка починається архів. Межа поза вікном лишається там, де її бачили востаннє
/// ([known]); `null` — невідома.
int? archiveStart(ChatList list, int? known) {
  final int at = list.rows.indexWhere((ChatRow row) => row.archived);
  if (at > 0 || at == 0 && list.first == 0) {
    return list.first + at;
  }
  if (known == null) {
    return null;
  }
  final bool outside = at == 0
      ? known <= list.first
      : known >= list.first + list.rows.length && known < list.total;
  return outside ? known : null;
}
