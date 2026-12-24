import 'dart:async';

import '../core/core_client.dart';

/// Поки грає відео чи голосове, людина є, хоч клавіш і не чіпає: раз на секунду вікно каже про це
/// ядру.
///
/// Саме вікно, а не ядро: те, що зависло, замовкне, і профіль заблокується (SECURITY.md, інваріант
/// 4). Чи справді щось грає, ядро перевіряє само.
class Presence {
  Presence(this._core);

  static const Duration _step = Duration(seconds: 1);

  final CoreClient _core;
  Timer? _beat;

  void go({required bool on}) {
    if (on) {
      _beat ??= Timer.periodic(_step, (_) => _core.filming());
    } else {
      _beat?.cancel();
      _beat = null;
    }
  }
}
