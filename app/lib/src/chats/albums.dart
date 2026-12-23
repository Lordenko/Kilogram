import 'dart:math' as math;

import '../core/core_client.dart';

/// Альбом — сусідні повідомлення з однаковим [Message.album]: на екрані вони одне. Список чату
/// лишається списком повідомлень, а це — лише як їх згрупувати.

/// Одного номера мало: бульбашка — одна, і автор у неї теж один.
bool _together(Message one, Message next) =>
    one.album != 0 &&
    one.album == next.album &&
    one.out == next.out &&
    one.authorId == next.authorId;

/// Місце першого повідомлення альбому, до якого належить [index]; саме [index], якщо альбому немає.
int albumStart(List<Message> messages, int index) {
  int start = index;
  while (start > 0 && _together(messages[start - 1], messages[start])) {
    start--;
  }
  return start;
}

/// Місце за останнім повідомленням того самого альбому.
int albumEnd(List<Message> messages, int index) {
  int end = index + 1;
  while (end < messages.length && _together(messages[end - 1], messages[end])) {
    end++;
  }
  return end;
}

/// Скільки картинок із сторонами [ratios] (ширина до висоти) ставити в кожен рядок, згори вниз.
///
/// Рядок заповнює всю ширину, тож його висота — одиниця на суму сторін. Перебираємо всі поділи
/// по порядку й беремо той, де висоти найближчі до [_rowHeight]: картинок не більше десяти.
/// Близькість — у скільки разів, а не на скільки: інакше три фото стали б смужкою в один рядок.
List<int> albumRows(List<double> ratios) {
  final int count = ratios.length;
  final List<double> cost = List<double>.filled(count + 1, double.infinity);
  final List<int> from = List<int>.filled(count + 1, 0);
  cost[0] = 0;
  for (int end = 1; end <= count; end++) {
    double sum = 0;
    for (int start = end - 1; start >= 0 && end - start <= _rowMax; start--) {
      sum += ratios[start];
      final double miss = math.log(1 / sum / _rowHeight);
      final double total = cost[start] + miss * miss;
      // З рівних — той, де менше картинок угорі: перша велика, як у зразку.
      if (total < cost[end] + 1e-9) {
        cost[end] = total;
        from[end] = start;
      }
    }
  }
  final List<int> rows = <int>[];
  for (int end = count; end > 0; end = from[end]) {
    rows.insert(0, end - from[end]);
  }
  return rows;
}

/// Найбільше картинок у рядку.
const int _rowMax = 4;

/// Бажана висота рядка частками ширини альбому.
const double _rowHeight = 0.45;
