import 'package:flutter/foundation.dart';

import '../core/core_client.dart';
import 'design.dart';
import 'look.dart';

/// Кольори екрана блокування: стандартні або ті, які людина туди перенесла. Одні на всі профілі:
/// який відкрито, з них не видно (інваріант 6). Перевіряє їх `kg-theme` за мостом.
@immutable
class LockLook {
  LockLook(LockLookChanged event)
    : record = event.record,
      looks = event.cells.isEmpty
          ? Look.safe
          : Look.pair(Design.decode(event.cells));

  LockLook.standard() : record = const <int>[], looks = Look.safe;

  /// Як він лежить у ядра; порожній — стандартні.
  final List<int> record;
  final LookPair looks;

  bool get isStandard => record.isEmpty;

  bool isSame(List<int> other) => listEquals(record, other);
}
