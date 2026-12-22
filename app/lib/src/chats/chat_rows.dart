import 'dart:math' as math;

import '../core/core_client.dart';

/// Рядки, які просять у ядра.
typedef RowRange = ({int first, int count});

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
