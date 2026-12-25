import 'package:flutter/foundation.dart';

import '../core/core_client.dart';

/// Скільки місця займають забрані фото й файли. Показує лише те, що сказало ядро.
class FileCache extends ChangeNotifier {
  FileCache(this._core);

  final CoreClient _core;

  /// `null` — ядро ще не сказало.
  CacheChanged? _now;

  /// Просили змінити чи очистити, відповіді ще немає.
  bool _busy = false;

  int? get used =>
      _now?.used.values.fold<int>(0, (int sum, int used) => sum + used);

  /// Байтів одного виду; `null` — ядро ще не сказало.
  int? usedBy(CacheKind kind) => _now == null ? null : _now?.used[kind] ?? 0;

  /// У сховищі бракує місця: нове не лишається.
  bool get isFull => _now?.isFull ?? false;
  CacheLimit? get limit => _now?.limit;
  bool get isBusy => _busy || _now == null;

  void ask() => _core.askCache();

  void setLimit(CacheLimit limit) {
    _core.setCache(limit);
    _wait();
  }

  /// Усе чи лише [kind].
  void clear([CacheKind? kind]) {
    _core.clearCache(kind);
    _wait();
  }

  void _wait() {
    _busy = true;
    notifyListeners();
  }

  void apply(CacheChanged event) {
    _now = event;
    _busy = false;
    notifyListeners();
  }
}
