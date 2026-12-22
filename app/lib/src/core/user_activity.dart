import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';

/// Помічає дії користувача у вікні: від них ядро відлічує автоблокування (інваріант 4).
///
/// Введене через IME клавіш може не дати: поле вводу повідомлень мусить казати про зміну тексту
/// саме (AUDIT.md D45). Непомічена дія — лише зайве блокування.
class UserActivity {
  UserActivity(this._report) {
    GestureBinding.instance.pointerRouter.addGlobalRoute(_onPointer);
    HardwareKeyboard.instance.addHandler(_onKey);
  }

  /// Частіше ядру знати нема чого: час у налаштуваннях — хвилини.
  static const Duration _pause = Duration(seconds: 1);

  final VoidCallback _report;
  final Stopwatch _sinceReport = Stopwatch();

  void dispose() {
    GestureBinding.instance.pointerRouter.removeGlobalRoute(_onPointer);
    HardwareKeyboard.instance.removeHandler(_onKey);
  }

  void _onPointer(PointerEvent event) {
    // Ці надсилає й сам рушій: миша ввійшла чи вийшла, бо зрушилось вікно.
    if (event is! PointerAddedEvent && event is! PointerRemovedEvent) {
      _onAction();
    }
  }

  bool _onKey(KeyEvent event) {
    // Повтор — клавіша, на якій щось лежить: з ним блокування не настало б ніколи.
    if (event is! KeyRepeatEvent) {
      _onAction();
    }
    return false;
  }

  void _onAction() {
    if (_sinceReport.isRunning && _sinceReport.elapsed < _pause) {
      return;
    }
    _sinceReport
      ..reset()
      ..start();
    _report();
  }
}
