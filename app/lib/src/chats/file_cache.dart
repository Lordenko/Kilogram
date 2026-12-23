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

  int? get used => _now?.used;
  CacheLimit? get limit => _now?.limit;
  bool get isBusy => _busy || _now == null;

  void ask() => _core.askCache();

  void setLimit(CacheLimit limit) {
    _core.setCache(limit);
    _wait();
  }

  void clear() {
    _core.clearCache();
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
