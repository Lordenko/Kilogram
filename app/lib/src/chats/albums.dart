import 'dart:math' as math;

import '../core/core_client.dart';

/// Альбом — сусідні повідомлення з однаковим [Message.album]: на екрані вони одне. Список чату
/// лишається списком повідомлень, а це — лише як їх згрупувати.

/// Місце першого повідомлення альбому, до якого належить [index]; саме [index], якщо альбому немає.
int albumStart(List<Message> messages, int index) {
  final int album = messages[index].album;
  int start = index;
  while (album != 0 && start > 0 && messages[start - 1].album == album) {
    start--;
  }
  return start;
}

/// Місце за останнім повідомленням того самого альбому.
int albumEnd(List<Message> messages, int index) {
  final int album = messages[index].album;
  int end = index + 1;
  while (album != 0 && end < messages.length && messages[end].album == album) {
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
      if (total < cost[end]) {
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
