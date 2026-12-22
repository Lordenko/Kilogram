import 'dart:async';
import 'dart:collection';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart';

import 'rust/api.dart' as rust;
import 'rust/frb_generated.dart';

/// Історія чату: сторінки з Rust на вимогу. У Dart лежить лише вікно навколо екрана, як і буде в
/// застосунку, — тож замір охоплює й міст.
class History extends ChangeNotifier {
  History._(this._length);

  static Future<History> load() async {
    // За абсолютним шляхом, як у застосунку (AUDIT.md S51).
    final Directory bundle = File(Platform.resolvedExecutable).parent;
    await RustLib.init(
      externalLibrary: ExternalLibrary.open(
        '${bundle.path}/lib/libchat_prototype.so',
      ),
    );
    return History._(rust.historyLen());
  }

  static const int _pageSize = 32;
  static const int _keptPages = 24;

  final LinkedHashMap<int, List<rust.Message>> _pages =
      LinkedHashMap<int, List<rust.Message>>();
  final List<rust.Message> _incoming = <rust.Message>[];
  int _length;

  /// Скільки повідомлень разом із вхідними.
  int get length => _length;

  /// Повідомлення від найстарішого.
  rust.Message operator [](int id) {
    final int stored = _length - _incoming.length;
    if (id >= stored) {
      return _incoming[id - stored];
    }
    final int number = id ~/ _pageSize;
    // Прибрали й поклали знову — сторінка тепер найсвіжіша, а викидається перша.
    final List<rust.Message> page =
        _pages.remove(number) ??
        rust.page(from: number * _pageSize, count: _pageSize);
    _pages[number] = page;
    if (_pages.length > _keptPages) {
      _pages.remove(_pages.keys.first);
    }
    return page[id % _pageSize];
  }

  /// Приймає [count] вхідних, [perSecond] на секунду; завершується з останнім.
  Future<void> receive({required int count, required int perSecond}) => rust
      .incoming(from: _length, count: count, perSecond: perSecond)
      .forEach((rust.Message message) {
        _incoming.add(message);
        _length++;
        notifyListeners();
      });
}
