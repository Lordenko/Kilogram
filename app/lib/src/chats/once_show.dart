import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import '../core/core_client.dart';
import 'films.dart';
import 'voices.dart';

/// Кадр одноразового фото на екрані.
typedef OnceFrame = ({int texture, int width, int height, Duration? left});

/// Одноразове (інваріант 15): одне на вікно, від натиску «Відкрити» до зникнення.
///
/// Пікселів тут немає. Міст тримає їх сам, а runner малює в `Texture`, номер якої віддає каналом.
/// Скільки показувати, рахує міст: він закриє його й тоді, коли UI завис. Відео й голосове грають
/// тими самими [Films] і [VoiceShow], лише байти для них ядро тримає в пам'яті.
class OnceShow extends ChangeNotifier {
  OnceShow(
    this._core,
    this._tell, {
    required this._films,
    required this._voices,
  }) {
    _films.addListener(_onPlay);
    _voices.addListener(_onPlay);
  }

  /// Довша сторона відео на все вікно.
  static const double _filmSide = 1280;

  /// Відповідає runner: `linux/runner/bridge_texture.cc`.
  @visibleForTesting
  static const MethodChannel channel = MethodChannel('kilogram/once');

  final CoreClient _core;
  final Films _films;
  final VoiceShow _voices;

  /// Куди сказати, що не вийшло.
  final void Function(int chat, FileTrouble trouble) _tell;

  (int, int)? _place;
  OnceFrame? _frame;

  /// Те, що грає: `null` — фото чи ще не прийшло.
  OnceOpened? _playing;

  /// Його відео. Тримаємо саме його, а не шукаємо: воно зникає й само, а кадр ще треба замалювати.
  Film? _film;

  /// Runner просили показувати, а відповіді ще немає.
  bool _showing = false;
  int? _leaving;
  bool _disposed = false;

  /// Відкрито чи ось-ось буде.
  bool get isOpen => _place != null;

  /// `null` — ще завантажується.
  OnceFrame? get frame =>
      _frame ??
      switch (_film?.frame) {
        final FilmFrame frame => (
          texture: frame.texture,
          width: frame.width,
          height: frame.height,
          left: left,
        ),
        null => null,
      };

  /// Скільки показуватиметься від миті, коли відкрилось.
  Duration? get left => _frame?.left ?? _playing?.left;

  /// Звучить голосове: показати нема чого, крім нього самого.
  bool get isVoice => _playing?.kind == MediaKind.voice;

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

  /// Подія про фото, яке вже закрили, — запізніла: за тим, що відкрито зараз, стежить міст.
  void apply(OnceEvent event) {
    final (int, int) place = (event.chat, event.id);
    switch (event) {
      case OnceOpened():
        if (place != _place || _frame != null || _playing != null) {
          return;
        }
        if (event.kind == MediaKind.picture) {
          unawaited(_show(event));
        } else {
          _play(event);
        }
      case OnceClosed(:final FileTrouble? trouble):
        if (place == _place) {
          _end();
          if (trouble != null) {
            _tell(event.chat, trouble);
          }
        }
    }
  }

  void _play(OnceOpened event) {
    if (event.kind.isFilm) {
      final Film? film = _films.play(
        event.chat,
        event.id,
        FilmUse.once,
        side: _filmSide,
      );
      if (film == null) {
        close();
        _tell(event.chat, FileTrouble.other);
        return;
      }
      _film = film;
    } else {
      _voices.play(event.chat, event.id);
    }
    // Лише тепер: доти слухач побачив би, що нічого не грає, і закрив би.
    _playing = event;
    notifyListeners();
  }

  void _onPlay() {
    if (_playing case final OnceOpened now) {
      if (!now.kind.isFilm) {
        // Дограло чи замовкло.
        if (!_voices.isOn(now.chat, now.id)) {
          close();
        }
        return;
      }
      switch (_film) {
        // Не вийшло: чому, уже сказано.
        case null || Film(isGone: true):
          close();
        // Поки є час, його можна додивитись ще раз.
        case Film(state: FilmState.over) && final Film film:
          now.left == null ? close() : _films.toggle(film);
        // Зазвучало інше: одноразового без звуку не лишаємо на екрані.
        case Film(state: FilmState.paused):
          close();
        case Film():
          notifyListeners();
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
    final int? texture = frame?.texture;
    final Film? film = _film;
    final OnceOpened? played = _playing;
    final bool hides = _showing || _frame != null;
    _place = null;
    _frame = null;
    _playing = null;
    _film = null;
    _showing = false;
    if (played != null && !played.kind.isFilm) {
      _voices.gone(played.chat, <int>[played.id]);
    }
    if (film != null) {
      unawaited(_hide(texture, () => _films.stop(film)));
    } else if (hides) {
      unawaited(_hide(texture, _hidePhoto));
    }
    notifyListeners();
  }

  static Future<void> _hidePhoto() async {
    try {
      await channel.invokeMethod<void>('hide');
    } on PlatformException {
      // Прибирати вже нема чого.
    } on MissingPluginException {
      // Те саме.
    }
  }

  Future<void> _hide(int? texture, Future<void> Function() hide) async {
    _leaving = texture;
    await hide();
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
