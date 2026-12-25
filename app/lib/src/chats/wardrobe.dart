import 'dart:async';
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';

import '../core/core_client.dart';
import 'pictures.dart' show PictureDecoder, imageOf;

/// З чого вибирають вигляд чату і фото шпалер. Фото живуть лише тут: на диск вони не йдуть
/// (`AUDIT.md` D182).
class Wardrobe extends ChangeNotifier {
  Wardrobe(this._core, {this._decode = imageOf, this._isWorn = _always});

  /// Фото на все вікно — це мегабайти: пам'ятаємо останні чати, між якими ходять.
  static const int most = 3;

  /// Розмите однаково розмите: різкість просити нема чого.
  static const int _blurred = 72;

  final CoreClient _core;
  final PictureDecoder _decode;

  /// Чи носить ці шпалери чат, який іще в пам'яті.
  final bool Function(int wall) _isWorn;

  static bool _always(int _) => true;

  /// Від найдавніше показаних: порядок у `Map` — порядок вставляння.
  final Map<int, ui.Image> _photos = <int, ui.Image>{};
  final Map<int, ui.Image> _tiny = <int, ui.Image>{};

  /// Уже просили.
  final Set<int> _asked = <int>{};
  bool _disposed = false;

  /// `null` — вибирати ще не починали.
  OutfitsChanged? outfits;

  void ask() {
    outfits = const OutfitsChanged(loading: true);
    _core.scene.askOutfits();
    notifyListeners();
  }

  void apply(SceneNews news) {
    switch (news) {
      case OutfitsChanged():
        outfits = news;
        notifyListeners();
      case WallArrived():
        unawaited(_put(_photos, news.wall, news.pixels));
      default:
    }
  }

  /// Чим зараз показати фото [wall]: ним самим чи мініатюрою; `null` — поки лише кольорами.
  ui.Image? pictureOf(Wall wall) => _photos[wall.id] ?? _tiny[wall.id];

  /// Шпалери стали на екран; [side] — його довша сторона, пікселів.
  void want(Wall wall, {required int side}) {
    if (!wall.photo) {
      return;
    }
    if (_photos.remove(wall.id) case final ui.Image image) {
      _photos[wall.id] = image;
      return;
    }
    if (_asked.add(wall.id)) {
      _core.scene.showWall(wall.id, side: wall.blur ? _blurred : side);
    }
    if (!_tiny.containsKey(wall.id)) {
      if (wall.tiny case final Uint8List rgba) {
        unawaited(
          _put(
            _tiny,
            wall.id,
            Pixels(width: wall.tinyWidth, height: wall.tinyHeight, rgba: rgba),
          ),
        );
      }
    }
  }

  /// Про вигляд сказали знову: не вийшло минулого разу — може вийти тепер.
  void forgetAsked(int? wall) => _asked.remove(wall);

  /// Шпалери зняли чи чату вже немає: співрозмовник міг поставити й особисте фото.
  void trim() {
    bool changed = false;
    for (final Map<int, ui.Image> images in <Map<int, ui.Image>>[
      _photos,
      _tiny,
    ]) {
      images.removeWhere((int wall, ui.Image image) {
        final bool over = !_isWorn(wall);
        if (over) {
          image.dispose();
          _asked.remove(wall);
          changed = true;
        }
        return over;
      });
    }
    if (changed) {
      notifyListeners();
    }
  }

  Future<void> _put(Map<int, ui.Image> into, int wall, Pixels pixels) async {
    final ui.Image image;
    try {
      image = await _decode(pixels);
    } on Object {
      // Лишаються кольори.
      return;
    }
    if (_disposed || !_isWorn(wall)) {
      image.dispose();
      _asked.remove(wall);
      return;
    }
    into.remove(wall)?.dispose();
    into[wall] = image;
    while (into.length > most) {
      final int oldest = into.keys.first;
      into.remove(oldest)?.dispose();
      _asked.remove(oldest);
    }
    notifyListeners();
  }

  @override
  void dispose() {
    _disposed = true;
    for (final ui.Image image in _photos.values.followedBy(_tiny.values)) {
      image.dispose();
    }
    super.dispose();
  }
}
