import 'dart:math' as math;

import '../core/talk.dart';

/// Оформлення [marks] тексту [was] після того, як його виправили на [now].
///
/// Поле редагує лише текст, і без цього виправлена літера стирала б усе оформлення повідомлення.
/// Змінено одне суцільне місце: що до нього — стоїть, що після — зсувається. Дописане впритул до
/// позначеного лишається без позначки.
List<Mark> marksAfterEdit(String was, String now, List<Mark> marks) {
  if (marks.isEmpty || was == now) {
    return marks;
  }
  final int shorter = math.min(was.length, now.length);
  int from = 0;
  while (from < shorter && was.codeUnitAt(from) == now.codeUnitAt(from)) {
    from++;
  }
  if (from > 0 && _isHigh(was.codeUnitAt(from - 1))) {
    from--;
  }
  int tail = 0;
  while (tail < shorter - from &&
      was.codeUnitAt(was.length - tail - 1) ==
          now.codeUnitAt(now.length - tail - 1)) {
    tail++;
  }
  if (tail > 0 && _isLow(was.codeUnitAt(was.length - tail))) {
    tail--;
  }
  final int to = was.length - tail;
  final int shift = now.length - was.length;
  return <Mark>[
    for (final Mark mark in marks)
      if (_moved(mark, from, to, shift) case final Mark moved) moved,
  ];
}

/// Позначка після заміни [from]–[to]; `null` — від неї нічого не лишилось.
Mark? _moved(Mark mark, int from, int to, int shift) {
  // Картинка замінює саме свій символ: з іншим текстом вона вже нічого не означає.
  if (mark.kind == MarkKind.emoji && mark.start < to && mark.end > from) {
    return null;
  }
  final int start = mark.start >= to
      ? mark.start + shift
      : mark.start <= from
      ? mark.start
      : to + shift;
  final int end = mark.end <= from
      ? mark.end
      : mark.end >= to
      ? mark.end + shift
      : from;
  return end <= start
      ? null
      : Mark(
          mark.kind,
          start,
          end - start,
          detail: mark.detail,
          number: mark.number,
        );
}

bool _isHigh(int unit) => unit & 0xFC00 == 0xD800;

bool _isLow(int unit) => unit & 0xFC00 == 0xDC00;
