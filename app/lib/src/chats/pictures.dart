import 'dart:async';
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';

import '../core/core_client.dart';

/// Котра з картинок повідомлення.
enum PictureSize {
  /// Мініатюра з самого повідомлення.
  tiny,

  /// Для чату.
  small,

  /// На все вікно.
  full,
}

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

/// Картинки одного чату: просить у ядра лише ті, що на екрані, і тримає, доки є місце в [_room].
/// Екран бере картинку щоразу звідси й не зберігає: витіснену вже звільнено.
class Pictures extends ChangeNotifier {
  Pictures(this._ask, {required this._room, this._decode = imageOf}) {
    _room._enter(this);
  }

  /// Ядру зараз не до картинок: одразу воно відмовило б знову.
  static const Duration _busyPause = Duration(seconds: 1);

  final void Function(int id, {required bool full}) _ask;
  final PictureDecoder _decode;
  final PictureRoom _room;

  /// Від тих, що найдовше не потрібні: порядок у `Map` — порядок вставляння.
  final Map<(int, PictureSize), ui.Image> _images =
      <(int, PictureSize), ui.Image>{};

  /// Пікселі, які стають картинками. Мітка — чиї саме: доки рушій працює, повідомлення могло
  /// змінити номер чи зникнути.
  final Map<(int, PictureSize), Object> _decoding =
      <(int, PictureSize), Object>{};
  final Map<int, FileTrouble> _troubles = <int, FileTrouble>{};
  final Set<(int, PictureSize)> _asked = <(int, PictureSize)>{};

  /// Нові номери надісланих: відповідь ядра може бути ще про старий.
  final Map<int, int> _renamed = <int, int>{};
  Map<int, Message> _visible = const <int, Message>{};

  /// Повідомлення, розгорнуте на все вікно.
  int? _open;
  int _bytes = 0;
  Timer? _again;
  bool _isLeft = false;
  bool _disposed = false;

  ui.Image? operator []((int, PictureSize) key) => _images[key];

  /// Чому картинки немає; `null` — є або ще прийде.
  FileTrouble? troubleOf(int id) => _troubles[id];

  /// Чат закрито, а картинки лишаються. На які чекали, тих уже ніхто не прийме.
  void leave() {
    close();
    _isLeft = true;
    _again?.cancel();
    _again = null;
    _asked.clear();
    _troubles.clear();
  }

  /// До чату вернулись.
  void enter() {
    _isLeft = false;
    _room._enter(this);
  }

  /// На екрані зараз [messages].
  void show(Iterable<Message> messages) {
    _visible = <int, Message>{
      for (final Message message in messages)
        if (message.file?.still ?? false) message.id: message,
    };
    _askVisible();
  }

  void _askVisible() {
    // Номер — з ключа: у самого повідомлення він міг лишитись старий.
    for (final MapEntry<int, Message>(key: int id, value: Message message)
        in _visible.entries) {
      _touch((id, PictureSize.tiny));
      if (_touch((id, PictureSize.small))) {
        continue;
      }
      if (message.file?.tiny case final Pixels tiny
          when !_has((id, PictureSize.tiny))) {
        unawaited(_put((id, PictureSize.tiny), tiny));
      }
      _askFor(id, PictureSize.small);
    }
    if (_open case final int id) {
      _askFor(id, PictureSize.full);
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

  void _askFor(int id, PictureSize size) {
    final (int, PictureSize) key = (id, size);
    if (!_has(key) && !_troubles.containsKey(id) && _asked.add(key)) {
      _ask(id, full: size == PictureSize.full);
    }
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

  /// Людина просить ще раз те, що не вийшло.
  void retry(int id) {
    _troubles.remove(id);
    _askVisible();
    notifyListeners();
  }

  void arrived(PictureArrived event) {
    final int id = _idNow(event.id);
    final (int, PictureSize) key = (
      id,
      event.full ? PictureSize.full : PictureSize.small,
    );
    _asked.remove(key);
    _troubles.remove(id);
    // Уже закрили, поки вона йшла.
    if (!event.full || _open == id) {
      unawaited(_put(key, event.pixels));
    }
  }

  void failed(PictureFailed event) {
    final int id = _idNow(event.id);
    _asked
      ..remove((id, PictureSize.small))
      ..remove((id, PictureSize.full));
    if (id != event.id) {
      // Старого номера ядро вже не знає, а про новий ще не питали.
      _askVisible();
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
      if (_asked.remove(old)) {
        _asked.add(now);
      }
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
    }
    _visible = <int, Message>{..._visible}
      ..removeWhere((int id, _) => gone.contains(id));
    notifyListeners();
  }

  /// Чат почато спочатку: на що чекали, могло вже й не прийти.
  void forgetAsked() => _asked.clear();

  @override
  void dispose() {
    _disposed = true;
    _again?.cancel();
    _images.keys.toList().forEach(_drop);
    _room._all.remove(this);
    super.dispose();
  }
}
