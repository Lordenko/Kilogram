import 'dart:convert';
import 'dart:math' as math;

import 'package:flutter/foundation.dart';

import '../core/talk.dart';

/// Текст разом з оформленням.
@immutable
final class Marked {
  const Marked(this.text, [this.marks = const <Mark>[]]);

  static const Marked empty = Marked('');

  final String text;
  final List<Mark> marks;

  bool get isEmpty => text.isEmpty;
}

/// Текст, у якому сховане замінено на `▒`: для місць, де торкнутись і відкрити його не можна —
/// цитата, рядок закріпленого, зчитувач екрана. Те саме робить ядро у списку чатів.
String covered(String text, List<Mark> marks) {
  final List<Mark> hidden = <Mark>[
    for (final Mark mark in marks)
      if (mark.kind == MarkKind.spoiler) mark,
  ];
  if (hidden.isEmpty) {
    return text;
  }
  final StringBuffer out = StringBuffer();
  int at = 0;
  for (final int rune in text.runes) {
    final String char = String.fromCharCode(rune);
    final bool covers = hidden.any((Mark m) => m.start <= at && at < m.end);
    out.write(covers && char.trim().isNotEmpty ? '▒' : char);
    at += char.length;
  }
  return out.toString();
}

/// Ставить позначку [kind] на [start]–[end] чи, коли вся ця частина вже з нею, знімає.
List<Mark> toggled(List<Mark> marks, MarkKind kind, int start, int end) {
  if (start >= end) {
    return marks;
  }
  // Сусідні й перекриті одного виду — одна позначка: інакше зняти довелося б двічі.
  int from = start;
  int to = end;
  bool whole = false;
  final List<Mark> rest = <Mark>[];
  for (final Mark mark in marks) {
    if (mark.kind != kind || mark.end < start || mark.start > end) {
      rest.add(mark);
      continue;
    }
    whole = whole || mark.start <= start && mark.end >= end;
    from = math.min(from, mark.start);
    to = math.max(to, mark.end);
  }
  return <Mark>[
    ...rest,
    if (!whole)
      Mark(kind, from, to - from)
    else ...<Mark>[
      if (from < start) Mark(kind, from, start - from),
      if (to > end) Mark(kind, end, to - end),
    ],
  ];
}

/// Найдовша адреса під словом, байтів: довшої ядро не бере.
const int maxAddress = 2048;

/// Адреса, набрана людиною; `null` — це не вебадреса. Без схеми — `https`: `http` людина мусить
/// написати сама.
String? webAddress(String typed) {
  final String text = typed.trim();
  final String whole = text.contains('://') ? text : 'https://$text';
  final Uri? uri = Uri.tryParse(whole);
  final bool fits =
      uri != null &&
      const <String>{'http', 'https', 'tg'}.contains(uri.scheme) &&
      uri.userInfo.isEmpty &&
      (uri.scheme == 'tg' || uri.host.contains('.')) &&
      uri.host.isNotEmpty &&
      utf8.encode(whole).length <= maxAddress &&
      !whole.contains(RegExp(r'\s'));
  return fits ? whole : null;
}

/// Посилання, що стоїть на [start]–[end] чи торкається їх; порожньо — жодного.
String linkOn(List<Mark> marks, int start, int end) => marks
    .where(
      (Mark mark) =>
          mark.kind == MarkKind.link && mark.start < end && mark.end > start,
    )
    .map((Mark mark) => mark.detail)
    .firstWhere((_) => true, orElse: () => '');

/// Ставить на [start]–[end] посилання [address]; `null` — прибирає всі, що там є.
List<Mark> withLink(
  List<Mark> marks,
  String? address,
  int start,
  int end,
) => <Mark>[
  for (final Mark mark in marks)
    if (mark.kind != MarkKind.link || mark.end <= start || mark.start >= end)
      mark
    else if (address != null) ...<Mark>[
      // Два посилання на одному слові сервер не розрізнить: старе лишається довкола нового.
      if (mark.start < start)
        Mark(
          MarkKind.link,
          mark.start,
          start - mark.start,
          detail: mark.detail,
        ),
      if (mark.end > end)
        Mark(MarkKind.link, end, mark.end - end, detail: mark.detail),
    ],
  if (address != null && start < end)
    Mark(MarkKind.link, start, end - start, detail: address),
];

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

/// Ті самі позначки, коли перед текстом стало на [by] літер більше.
Iterable<Mark> shifted(Iterable<Mark> marks, int by) => marks.map(
  (Mark mark) => Mark(
    mark.kind,
    mark.start + by,
    mark.len,
    detail: mark.detail,
    number: mark.number,
  ),
);

/// Чи те саме оформлення тих самих місць.
bool sameMarks(List<Mark> a, List<Mark> b) =>
    a.length == b.length &&
    a.indexed.every(((int, Mark) one) {
      final Mark other = b[one.$1];
      return one.$2.kind == other.kind &&
          one.$2.start == other.start &&
          one.$2.len == other.len &&
          one.$2.detail == other.detail;
    });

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
