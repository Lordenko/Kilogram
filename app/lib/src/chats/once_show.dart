import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import '../core/core_client.dart';

/// Кадр одноразового фото на екрані.
typedef OnceFrame = ({int texture, int width, int height, Duration? left});

/// Одноразове фото (інваріант 15): одне на вікно, від натиску «Відкрити» до зникнення.
///
/// Пікселів тут немає. Міст тримає їх сам, а runner малює в `Texture`, номер якої віддає каналом.
/// Скільки показувати, рахує міст: він закриє фото й тоді, коли UI завис.
class OnceShow extends ChangeNotifier {
  OnceShow(this._core, this._tell);

  /// Відповідає runner: `linux/runner/once_texture.cc`.
  @visibleForTesting
  static const MethodChannel channel = MethodChannel('kilogram/once');

  final CoreClient _core;

  /// Куди сказати, що не вийшло.
  final void Function(int chat, FileTrouble trouble) _tell;

  (int, int)? _place;
  OnceFrame? _frame;

  /// Runner просили показувати, а відповіді ще немає.
  bool _showing = false;
  int? _leaving;
  bool _disposed = false;

  /// Фото відкрито чи ось-ось буде.
  bool get isOpen => _place != null;

  /// `null` — ще завантажується.
  OnceFrame? get frame => _frame;

  /// `Texture`, яку ще треба намалювати раз: порожнім кадром runner затирає фото й на відеокарті.
  int? get leaving => _leaving;

  void open(int chat, int id) {
    close();
    _place = (chat, id);
    _core.openOnce(chat, id);
    notifyListeners();
  }

  /// Закрити, з якої б причини не було: кадр зникає одразу, а не з відповіддю ядра.
  void close() {
    if (isOpen) {
      _core.closeOnce();
      _end();
    }
  }

  void apply(OnceEvent event) {
    final (int, int) place = (event.chat, event.id);
    switch (event) {
      case OnceOpened():
        if (place == _place && _frame == null) {
          unawaited(_show(event));
        } else {
          // Його закрили раніше, ніж воно прийшло: дивитись нема кому.
          _core.closeOnce();
        }
      case OnceClosed(:final FileTrouble? trouble):
        if (place == _place) {
          final bool shown = _frame != null;
          _end();
          if (trouble != null || !shown) {
            _tell(event.chat, trouble ?? FileTrouble.unreadable);
          }
        } else if (_place case (final int chat, final int id)
            when _frame == null) {
          // Разом із попереднім ядро могло кинути й те, на яке чекаємо.
          _core.openOnce(chat, id);
        }
    }
  }

  /// Повідомлень більше немає.
  void gone(int chat, List<int> ids) {
    if (_place case (final int c, final int id) when c == chat) {
      if (ids.contains(id)) {
        close();
      }
    }
  }

  Future<void> _show(OnceOpened event) async {
    final (int, int) place = (event.chat, event.id);
    _showing = true;
    int? texture;
    try {
      texture = await channel.invokeMethod<int>('show');
    } on PlatformException {
      // Нижче: показати нема на чому.
    } on MissingPluginException {
      // Те саме.
    }
    if (_place != place) {
      // Закрили, поки чекали: «сховати» runner уже отримав.
      return;
    }
    if (texture == null) {
      close();
      _tell(event.chat, FileTrouble.other);
      return;
    }
    _showing = false;
    _leaving = null;
    _frame = (
      texture: texture,
      width: event.width,
      height: event.height,
      left: event.left,
    );
    notifyListeners();
  }

  void _end() {
    final int? texture = _frame?.texture;
    final bool hides = _showing || texture != null;
    _place = null;
    _frame = null;
    _showing = false;
    if (hides) {
      unawaited(_hide(texture));
    }
    notifyListeners();
  }

  Future<void> _hide(int? texture) async {
    _leaving = texture;
    try {
      await channel.invokeMethod<void>('hide');
    } on PlatformException {
      // Прибирати вже нема чого.
    } on MissingPluginException {
      // Те саме.
    }
    if (!_disposed && texture != null && _leaving == texture) {
      _leaving = null;
      notifyListeners();
    }
  }

  @override
  void dispose() {
    close();
    _disposed = true;
    super.dispose();
  }
}
