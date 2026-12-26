import 'dart:async';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';

import '../core/core_client.dart';
import 'stickers.dart';

/// Котра з картинок повідомлення.
enum PictureSize {
  /// Мініатюра з самого повідомлення.
  tiny,

  /// Для чату.
  small,

  /// На все вікно.
  full,
}

/// Довша сторона фото в чаті.
const double photoSide = 360;

/// Прохання до ядра; `side` — довша сторона, у якій картинку видно, пікселів екрана.
typedef AskPicture = void Function(
  int id, {
  required bool full,
  required int side,
  required PictureNeed need,
});

typedef PictureDecoder = Future<ui.Image> Function(Pixels pixels);

/// Пікселі — в картинку рушія. Декодера тут немає: байти вже розібрав Rust (інваріант 10).
Future<ui.Image> imageOf(Pixels pixels) async {
  final ui.ImmutableBuffer buffer = await ui.ImmutableBuffer.fromUint8List(
    pixels.rgba,
  );
  final ui.ImageDescriptor descriptor = ui.ImageDescriptor.raw(
    buffer,
    width: pixels.width,
    height: pixels.height,
    pixelFormat: ui.PixelFormat.rgba8888,
  );
  final ui.Codec codec = await descriptor.instantiateCodec();
  try {
    return (await codec.getNextFrame()).image;
  } finally {
    codec.dispose();
    descriptor.dispose();
    buffer.dispose();
  }
}

/// Спільна межа пам'яті на картинки: відкритого чату й залишених закритих.
class PictureRoom {
  PictureRoom({this.limit = 96 * 1024 * 1024});

  final int limit;

  /// Від давно закритого чату до відкритого.
  final List<Pictures> _all = <Pictures>[];

  bool get _isFull =>
      _all.fold(0, (int sum, Pictures one) => sum + one._bytes) > limit;

  void _enter(Pictures pictures) => _all
    ..remove(pictures)
    ..add(pictures);

  /// Спершу те, чого не було на екрані, далі — видиме в закритих: з нього вони й починаються. Того,
  /// що перед очима, не чіпає, навіть коли це понад межу.
  void _fit() {
    for (final bool seen in const <bool>[false, true]) {
      for (final Pictures one in _all) {
        while ((!seen || one._isLeft) && _isFull && one._dropOldest(seen)) {}
      }
    }
  }
}

/// Картинки одного чату: просить у ядра ті, що на екрані, а за ними — ті, до яких недалеко, і
/// тримає, доки є місце в [_room]. Екран бере картинку щоразу звідси й не зберігає: витіснену вже звільнено.
class Pictures extends ChangeNotifier {
  Pictures(
    this._ask, {
    required this._room,
    this._decode = imageOf,
    this._place,
  }) {
    _room._enter(this);
  }

  /// Ядру зараз не до картинок: одразу воно відмовило б знову.
  static const Duration _busyPause = Duration(seconds: 1);

  /// Більшої на все вікно міст не дає.
  static const int fullSide = 2560;

  /// Наскільки більшою має стати картинка, щоб просити її знову: дрібна зміна масштабу того не
  /// варта.
  static const double _grown = 1.25;

  final AskPicture _ask;
  final PictureDecoder _decode;
  final PictureRoom _room;

  /// Довша сторона місця під картинку; `null` — яка заведена в чаті.
  final double? _place;

  /// Від тих, що найдовше не потрібні: порядок у `Map` — порядок вставляння.
  final Map<(int, PictureSize), ui.Image> _images =
      <(int, PictureSize), ui.Image>{};

  /// Пікселі, які стають картинками. Мітка — чиї саме: доки рушій працює, повідомлення могло
  /// змінити номер чи зникнути.
  final Map<(int, PictureSize), Object> _decoding =
      <(int, PictureSize), Object>{};
  final Map<int, FileTrouble> _troubles = <int, FileTrouble>{};
  final Map<(int, PictureSize), PictureNeed> _asked =
      <(int, PictureSize), PictureNeed>{};

  /// У якій стороні просили картинку для чату.
  final Map<int, int> _sides = <int, int>{};

  /// Людина натиснула: діє й тоді, коли автозавантаження вимкнено.
  final Set<int> _tapped = <int>{};

  /// Не прийшло, поки його ще не було видно: стане видно — попросимо знову.
  final Set<int> _skipped = <int>{};

  /// Нові номери надісланих: відповідь ядра може бути ще про старий.
  final Map<int, int> _renamed = <int, int>{};
  Map<int, Message> _visible = const <int, Message>{};
  Map<int, Message> _ahead = const <int, Message>{};

  /// Пікселів екрана на один логічний.
  double _scale = 1;

  /// Спойлери, які людина вже відкрила.
  final Set<int> _bare = <int>{};

  /// Спойлер відкрито: анімація під ним може рушати.
  VoidCallback? onBare;

  /// Повідомлення, розгорнуте на все вікно.
  int? _open;

  /// Велика картинка, якої чекає буфер обміну: на екрані її немає.
  (int, void Function(ui.Image? image))? _taking;
  int _bytes = 0;
  Timer? _again;
  bool _isLeft = false;
  bool _disposed = false;

  ui.Image? operator []((int, PictureSize) key) => _images[key];

  /// Чому картинки немає; `null` — є або ще прийде.
  FileTrouble? troubleOf(int id) => _troubles[id];

  /// Чат закрито, а картинки лишаються. На які чекали, тих уже ніхто не прийме, а сховане під
  /// спойлером — знову сховане.
  void leave() {
    close();
    _taking = null;
    _bare.clear();
    _isLeft = true;
    _again?.cancel();
    _again = null;
    _asked.clear();
    _troubles.clear();
    _tapped.clear();
    _skipped.clear();
    _ahead = const <int, Message>{};
  }

  /// До чату вернулись.
  void enter() {
    _isLeft = false;
    _room._enter(this);
  }

  /// На екрані зараз [messages], а недалеко від нього — [ahead]; [scale] — пікселів екрана на один
  /// логічний.
  void show(
    Iterable<Message> messages, {
    Iterable<Message> ahead = const <Message>[],
    double scale = 1,
  }) {
    _scale = scale;
    _visible = _still(messages);
    _ahead = _still(ahead);
    _skipped.removeWhere((int id) => !_ahead.containsKey(id));
    _askVisible();
    if (!_room._isFull) {
      for (final MapEntry<int, Message>(key: int id, value: Message message)
          in _ahead.entries) {
        if (!_visible.containsKey(id) && !_skipped.contains(id)) {
          _askFor(id, PictureSize.small, message, PictureNeed.ahead);
        }
      }
    }
  }

  static Map<int, Message> _still(Iterable<Message> messages) => <int, Message>{
    for (final Message message in messages)
      if (message.file?.still ?? false) message.id: message,
  };

  void _askVisible() {
    // Номер — з ключа: у самого повідомлення він міг лишитись старий.
    for (final MapEntry<int, Message>(key: int id, value: Message message)
        in _visible.entries) {
      _touch((id, PictureSize.tiny));
      final bool isHere = _touch((id, PictureSize.small));
      if (message.file?.tiny case final Pixels tiny
          when !isHere && !_has((id, PictureSize.tiny))) {
        unawaited(_put((id, PictureSize.tiny), tiny));
      }
      _askFor(id, PictureSize.small, message, PictureNeed.seen);
    }
    if (_open case final int id) {
      _askFor(id, PictureSize.full, null, PictureNeed.tapped);
    }
  }

  bool _touch((int, PictureSize) key) {
    final ui.Image? image = _images.remove(key);
    if (image != null) {
      _images[key] = image;
    }
    return image != null;
  }

  bool _has((int, PictureSize) key) =>
      _images.containsKey(key) || _decoding.containsKey(key);

  void _askFor(int id, PictureSize size, Message? message, PictureNeed need) {
    final (int, PictureSize) key = (id, size);
    final PictureNeed now = _tapped.contains(id) ? PictureNeed.tapped : need;
    // Те саме вдруге — хіба що тепер воно потрібне дужче.
    if (_troubles.containsKey(id) || (_asked[key]?.index ?? -1) >= now.index) {
      return;
    }
    final int side = message == null
        ? fullSide
        : ((_place ?? _placeOf(message)) * _scale).ceil().clamp(1, fullSide);
    if (_has(key) && !_isSmallFor(id, side)) {
      return;
    }
    _asked[key] = now;
    if (size == PictureSize.small) {
      _sides[id] = side;
    }
    _ask(id, full: size == PictureSize.full, side: side, need: now);
  }

  static double _placeOf(Message message) => switch (message.file?.kind) {
    MediaKind.sticker || MediaKind.clip || MediaKind.vector => Stickers.side,
    _ => photoSide,
  };

  /// Картинка для чату є, але її зменшили під менший масштаб.
  bool _isSmallFor(int id, int side) {
    final ui.Image? image = _images[(id, PictureSize.small)];
    final int? had = _sides[id];
    return image != null &&
        had != null &&
        side > had * _grown &&
        math.max(image.width, image.height) >= had;
  }

  /// Дає [then] велику картинку повідомлення [id], нічого не розгортаючи; `null` — не вийшло.
  /// Картинку звільняє той, хто її отримав.
  void take(int id, void Function(ui.Image? image) then) {
    if (_images[(id, PictureSize.full)] case final ui.Image image) {
      then(image.clone());
      return;
    }
    _taking?.$2(null);
    _taking = (id, then);
    _ask(id, full: true, side: fullSide, need: PictureNeed.tapped);
  }

  Future<void> _give(Pixels? pixels) async {
    final void Function(ui.Image? image)? then = _taking?.$2;
    _taking = null;
    ui.Image? image;
    try {
      image = pixels == null ? null : await _decode(pixels);
    } on Object {
      // Нижче: картинки немає.
    }
    if (_disposed) {
      image?.dispose();
    } else {
      then?.call(image);
    }
  }

  /// Чи сховано [message] під спойлером досі.
  bool isVeiled(Message message) =>
      (message.file?.spoiler ?? false) && !_bare.contains(message.id);

  /// Людина відкрила спойлер.
  void bare(int id) {
    _bare.add(id);
    notifyListeners();
    onBare?.call();
  }

  /// Повідомлення [id] розгорнуто на все вікно.
  void open(int id) {
    close();
    _open = id;
    retry(id);
  }

  /// Велика картинка потрібна, лише поки на неї дивляться.
  void close() {
    if (_open case final int id) {
      _open = null;
      _drop((id, PictureSize.full));
      notifyListeners();
    }
  }

  /// Людина просить те, що не вийшло чи чекало на натиск.
  void retry(int id) {
    _troubles.remove(id);
    _tapped.add(id);
    _askVisible();
    notifyListeners();
  }

  /// Автозавантаження ввімкнули; далі — [show].
  void loadAgain() =>
      _troubles.removeWhere((_, FileTrouble why) => why == FileTrouble.off);

  void arrived(PictureArrived event) {
    final int id = _idNow(event.id);
    final (int, PictureSize) key = (
      id,
      event.full ? PictureSize.full : PictureSize.small,
    );
    _asked.remove(key);
    _troubles.remove(id);
    if (event.full && _taking?.$1 == id) {
      unawaited(_give(event.pixels));
    }
    // Уже закрили, поки вона йшла.
    if (!event.full || _open == id) {
      unawaited(_put(key, event.pixels));
    }
  }

  void failed(PictureFailed event) {
    final int id = _idNow(event.id);
    if (_taking?.$1 == id) {
      unawaited(_give(null));
    }
    final PictureNeed? small = _asked.remove((id, PictureSize.small));
    final PictureNeed? full = _asked.remove((id, PictureSize.full));
    if (id != event.id) {
      // Старого номера ядро вже не знає, а про новий ще не питали.
      _askVisible();
    } else if (small == PictureNeed.ahead &&
        full == null &&
        event.trouble != FileTrouble.off) {
      // Його ще ніхто не бачив: чому не вийшло, скаже прохання, коли стане видно.
      if (event.trouble != FileTrouble.busy) {
        _skipped.add(id);
      }
    } else if (event.trouble == FileTrouble.busy) {
      _again ??= Timer(_busyPause, () {
        _again = null;
        _askVisible();
      });
    } else {
      _troubles[id] = event.trouble;
      notifyListeners();
    }
  }

  int _idNow(int id) => _renamed[id] ?? id;

  Future<void> _put((int, PictureSize) key, Pixels pixels) async {
    final Object mark = Object();
    _decoding[key] = mark;
    ui.Image? image;
    try {
      image = await _decode(pixels);
    } on Object {
      // Нижче: картинки немає.
    }
    final (int, PictureSize)? now = _decoding.entries
        .where((MapEntry<(int, PictureSize), Object> e) => e.value == mark)
        .firstOrNull
        ?.key;
    if (_disposed || now == null) {
      image?.dispose();
      return;
    }
    _decoding.remove(now);
    if (image != null) {
      _drop(now);
      _images[now] = image;
      _bytes += _sizeOf(image);
      _room._fit();
    } else if (now.$2 != PictureSize.tiny) {
      _troubles[now.$1] = FileTrouble.unreadable;
    }
    notifyListeners();
  }

  static int _sizeOf(ui.Image image) => image.width * image.height * 4;

  /// Прибирає найдавніше потрібну з [seen] — видимих, інакше — з решти. `false` — таких немає.
  bool _dropOldest(bool seen) {
    final (int, PictureSize)? oldest = _images.keys
        .where(
          ((int, PictureSize) key) =>
              seen == (_visible.containsKey(key.$1) || _open == key.$1),
        )
        .firstOrNull;
    if (oldest != null) {
      _drop(oldest);
    }
    return oldest != null;
  }

  void _drop((int, PictureSize) key) {
    _decoding.remove(key);
    if (_images.remove(key) case final ui.Image image) {
      _bytes -= _sizeOf(image);
      image.dispose();
    }
  }

  /// Своє повідомлення [was] дійшло й тепер зветься [id]. Картинка — та сама: інакше вона
  /// блимнула б.
  void rename(int was, int id) {
    if (_renamed.containsKey(was)) {
      return;
    }
    _renamed[was] = id;
    for (final PictureSize size in PictureSize.values) {
      final (int, PictureSize) old = (was, size);
      final (int, PictureSize) now = (id, size);
      if (_images.remove(old) case final ui.Image image) {
        _drop(now);
        _images[now] = image;
      }
      if (_decoding.remove(old) case final Object mark) {
        _decoding[now] = mark;
      }
      if (_asked.remove(old) case final PictureNeed need) {
        _asked[now] = need;
      }
    }
    if (_sides.remove(was) case final int side) {
      _sides[id] = side;
    }
    if (_tapped.remove(was)) {
      _tapped.add(id);
    }
    if (_bare.remove(was)) {
      _bare.add(id);
    }
    if (_troubles.remove(was) case final FileTrouble trouble) {
      _troubles[id] = trouble;
    }
    if (_open == was) {
      _open = id;
    }
    if (_visible[was] case final Message message) {
      _visible = <int, Message>{..._visible, id: message}..remove(was);
    }
    notifyListeners();
  }

  /// Повідомлення вже немає, або картинка в ньому інша.
  void forget(int id) => forgetAll(<int>[id]);

  void forgetAll(Iterable<int> ids) {
    final Set<int> gone = ids.toSet();
    if (gone.isEmpty) {
      return;
    }
    for (final int id in gone) {
      for (final PictureSize size in PictureSize.values) {
        _drop((id, size));
        _asked.remove((id, size));
      }
      _troubles.remove(id);
      _sides.remove(id);
      _tapped.remove(id);
      _bare.remove(id);
    }
    bool isGone(int id, _) => gone.contains(id);
    _visible = <int, Message>{..._visible}..removeWhere(isGone);
    _ahead = <int, Message>{..._ahead}..removeWhere(isGone);
    notifyListeners();
  }

  /// Чат почато спочатку: на що чекали, могло вже й не прийти.
  void forgetAsked() {
    _asked.clear();
    _skipped.clear();
  }

  @override
  void dispose() {
    _disposed = true;
    _again?.cancel();
    _images.keys.toList().forEach(_drop);
    _room._all.remove(this);
    super.dispose();
  }
}
