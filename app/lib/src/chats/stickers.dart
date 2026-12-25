import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import '../core/core_client.dart';

/// Кадр стікера, який зараз рухається.
typedef StickerFrame = ({int texture, int width, int height});

class _Moving {
  _Moving(this.place);

  /// Номер каналу `Texture`.
  final int place;
  StickerFrame? frame;
}

/// Рухомі стікери відкритого чату: рухаються лише ті, що на екрані, і не більше, ніж дає міст.
/// Пікселів тут немає: їх малює `Texture`.
class Stickers extends ChangeNotifier {
  Stickers(this._core, this._chat);

  /// Довша сторона стікера в чаті.
  static const double side = 224;

  /// Більшого квадрата міст не малює (`SIDES` у `kg-bridge`).
  static const int _sideMax = 512;

  /// Відповідає runner: `linux/runner/bridge_texture.cc`.
  @visibleForTesting
  static MethodChannel channelOf(int place) =>
      MethodChannel('kilogram/sticker/$place');

  final CoreClient _core;
  final int _chat;
  final Map<int, _Moving> _moving = <int, _Moving>{};

  /// Не пішли. Назавжди — лише те, чого повтор не змінить ([PlayTrouble.isFinal]); решту просимо
  /// знову, коли стікер повернеться на екран.
  final Map<int, PlayTrouble> _troubles = <int, PlayTrouble>{};

  /// Людина натиснула: діє й тоді, коли автозавантаження вимкнено.
  final Set<int> _tapped = <int>{};
  bool _disposed = false;

  /// `null` — не рухається чи ще не пішов.
  StickerFrame? frameOf(int id) => _moving[id]?.frame;

  PlayTrouble? troubleOf(int id) => _troubles[id];

  /// Людина натиснула на стікер, якого ще не забрали; далі — [show].
  void tap(int id) {
    if (_troubles.remove(id) != null) {
      _tapped.add(id);
    }
  }

  /// Автозавантаження ввімкнули; далі — [show].
  void loadAgain() =>
      _troubles.removeWhere((_, PlayTrouble why) => why == PlayTrouble.off);

  /// Чи має місце: тоді нерухомої картинки йому не треба.
  bool moves(int id) => _moving.containsKey(id);

  /// На екрані зараз [messages]; [scale] — пікселів екрана на один логічний. [calm] — людина
  /// просила систему без анімацій. [keep] — ті, що від'їхали, можна пам'ятати: чат не
  /// секретний, а про стерте у відкритому ядро скаже номерами.
  void show(
    Iterable<Message> messages, {
    required double scale,
    required bool calm,
    bool keep = false,
  }) {
    final Map<int, bool> wanted = <int, bool>{
      if (!calm)
        for (final Message message in messages)
          if (message.file case final Media media when media.moves)
            message.id: media.kind == MediaKind.clip,
    };
    _troubles.removeWhere(
      (int id, PlayTrouble why) => !wanted.containsKey(id) && !why.isFinal,
    );
    // Спершу звільнити місця, потім займати.
    _moving.keys
        .where((int id) => !wanted.containsKey(id))
        .toList()
        .forEach((int id) => _stop(id, keep: keep));
    final int pixels = (side * scale).round().clamp(1, _sideMax);
    for (final MapEntry<int, bool>(key: int id, value: bool clip)
        in wanted.entries) {
      if (_moving.containsKey(id) || _troubles.containsKey(id)) {
        continue;
      }
      final int? place = _core.playSticker(
        _chat,
        id,
        clip: clip,
        side: pixels,
        tapped: _tapped.contains(id),
      );
      if (place == null) {
        break;
      }
      _moving[id] = _Moving(place);
    }
  }

  void moving(StickerMoving event) {
    if (_moving[event.id] case final _Moving moving) {
      unawaited(_show(event, moving));
    }
  }

  Future<void> _show(StickerMoving event, _Moving moving) async {
    int? texture;
    try {
      texture = await channelOf(moving.place).invokeMethod<int>('show');
    } on PlatformException {
      // Нижче: показати нема на чому.
    } on MissingPluginException {
      // Те саме.
    }
    if (_disposed || !identical(_moving[event.id], moving)) {
      // Зник з екрана, поки чекали: «сховати» runner уже отримав.
      return;
    }
    if (texture == null) {
      _stop(event.id);
      _troubles[event.id] = PlayTrouble.other;
    } else {
      moving.frame = (
        texture: texture,
        width: event.width,
        height: event.height,
      );
    }
    notifyListeners();
  }

  void still(StickerStill event) {
    // Місце міст уже звільнив сам.
    if (_moving.remove(event.id) case final _Moving moving) {
      _hide(moving);
      _troubles[event.id] = event.trouble;
      notifyListeners();
    }
  }

  void _stop(int id, {bool keep = false}) {
    if (_moving.remove(id) case final _Moving moving) {
      _hide(moving);
      _core.stopSticker(_chat, id, keep: keep);
      if (!_disposed) {
        notifyListeners();
      }
    }
  }

  static void _hide(_Moving moving) => unawaited(_tellHide(moving.place));

  static Future<void> _tellHide(int place) async {
    try {
      await channelOf(place).invokeMethod<void>('hide');
    } on PlatformException {
      // Прибирати вже нема чого.
    } on MissingPluginException {
      // Те саме.
    }
  }

  void forget(Iterable<int> ids) {
    ids.forEach(_stop);
    ids.forEach(_troubles.remove);
    ids.forEach(_tapped.remove);
  }

  @override
  void dispose() {
    _disposed = true;
    _moving.keys.toList().forEach(_stop);
    super.dispose();
  }
}
