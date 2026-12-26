import 'dart:async';
import 'dart:ui' as ui;

import 'package:flutter/widgets.dart';

import '../core/core_client.dart';
import 'pictures.dart';

/// Фото одного чату чи людини. Слухає його аватар, поки він на екрані.
class Face extends ChangeNotifier {
  Face._(this._chat);

  final int _chat;

  /// Яке фото потрібне й яке зараз є.
  int _wanted = 0;
  int _photo = 0;
  ui.Image? _image;

  /// Прийшло й саме декодується.
  int _coming = 0;

  /// Попередні його фото: на них іще вказують показані раніше повідомлення.
  final Set<int> _past = <int>{};

  /// Просили в ядра: чи з натиску; `null` — не просили.
  bool? _asked;

  /// Поки ядро шукало, фото змінилось чи на нього натиснули: спитати знову.
  bool _stale = false;
  bool _tapped = false;
  FileTrouble? _trouble;

  bool get _isSeen => hasListeners;

  /// Саме це фото, а замість попереднього — нинішнє; `null` — поки літери.
  ui.Image? of(int photo) =>
      photo == _photo || _past.contains(photo) ? _image : null;

  /// Тепер у нього таке фото.
  void _turnTo(int photo) {
    if (_wanted != 0) {
      _past.add(_wanted);
    }
    _past.remove(photo);
    _wanted = photo;
    _trouble = null;
    // Натиск був про попереднє: нове без нього не забираємо.
    _tapped = false;
  }

  void _show(ui.Image image, int photo) {
    _image?.dispose();
    _image = image;
    _photo = photo;
    notifyListeners();
  }

  int get _bytes => switch (_image) {
    final ui.Image image => image.width * image.height * 4,
    null => 0,
  };

  @override
  void dispose() {
    _image?.dispose();
    _image = null;
    super.dispose();
  }
}

/// Фото всіх чатів і людей одного акаунта. Просить лише ті, що стали на екран, і кожне — раз; тих,
/// кого вже не видно, забуває від найдавнішого.
class Faces {
  Faces(this._core, {this._decode = imageOf, this.limit = 16 * 1024 * 1024});

  /// Найбільший аватар екранів; менші беруть ту саму картинку.
  static const double side = 56;

  /// Ядру зараз не до аватарів: одразу воно відмовило б знову.
  static const Duration _busyPause = Duration(seconds: 1);

  final CoreClient _core;
  final PictureDecoder _decode;
  final int limit;

  /// Від тих, що найдовше не потрібні: порядок у `Map` — порядок вставляння.
  final Map<int, Face> _faces = <int, Face>{};
  double _scale = 1;
  Timer? _again;
  bool _disposed = false;

  /// Останнє фото чату [chat], яке тут показували; 0 — жодного.
  int lastOf(int chat) => _faces[chat]?._wanted ?? 0;

  /// Фото [photo] чату [chat] стало на екран; [scale] — пікселів екрана на один логічний,
  /// [tapped] — людина прийшла саме до нього, [old] — номер відтоді міг змінитись.
  Face want(
    int chat,
    int photo, {
    required double scale,
    bool tapped = false,
    bool old = false,
  }) {
    _scale = scale;
    final Face face = _faces.remove(chat) ?? Face._(chat);
    _faces[chat] = face;
    if (face._wanted != photo && !(old && face._past.contains(photo))) {
      face
        .._turnTo(photo)
        .._stale = face._asked != null;
    }
    if (tapped && !face._tapped) {
      face
        .._tapped = true
        .._stale = face._asked != null
        .._trouble = null;
    }
    // Про решту бід казав сервер чи сховище, а ця могла й минути.
    if (face._trouble == FileTrouble.other) {
      face._trouble = null;
    }
    _ask(face);
    return face;
  }

  void _ask(Face face) {
    if (face._asked == null &&
        face._trouble == null &&
        face._coming != face._wanted &&
        face.of(face._wanted) == null) {
      face._asked = face._tapped;
      _core.showFace(
        face._chat,
        side: (side * _scale).ceil(),
        tapped: face._tapped,
      );
    }
  }

  void apply(FaceEvent event) {
    final Face? face = _faces[event.chat];
    if (face == null) {
      return;
    }
    face._asked = null;
    final bool stale = face._stale;
    face._stale = false;
    switch (event) {
      case FaceArrived():
        if (event.photo != face._wanted) {
          if (stale) {
            _ask(face);
          } else {
            // Питали вже про нинішнє, а в ядра — інше: старим був наш номер.
            face._turnTo(event.photo);
          }
        }
        unawaited(_put(face, event));
      case FaceFailed() when stale:
        _ask(face);
      case FaceFailed(trouble: FileTrouble.busy):
        _again ??= Timer(_busyPause, () {
          _again = null;
          _faces.values.where((Face face) => face._isSeen).forEach(_ask);
        });
      case FaceFailed():
        face._trouble = event.trouble;
    }
  }

  Future<void> _put(Face face, FaceArrived event) async {
    face._coming = event.photo;
    final ui.Image image;
    try {
      image = await _decode(event.pixels);
    } on Object {
      face
        .._coming = 0
        .._trouble = FileTrouble.unreadable;
      return;
    }
    face._coming = 0;
    if (_disposed || !identical(_faces[event.chat], face)) {
      image.dispose();
      return;
    }
    face._show(image, event.photo);
    _fit();
  }

  void _fit() {
    int bytes = _faces.values.fold(
      0,
      (int sum, Face face) => sum + face._bytes,
    );
    final Iterable<Face> hidden = _faces.values.where(
      (Face face) => !face._isSeen && face._bytes > 0,
    );
    for (final Face face in hidden.toList()) {
      if (bytes <= limit) {
        return;
      }
      bytes -= face._bytes;
      _faces.remove(face._chat);
      face.dispose();
    }
  }

  /// Автозавантаження ввімкнули.
  void loadAgain() {
    for (final Face face in _faces.values) {
      if (face._trouble == FileTrouble.off) {
        face._trouble = null;
        if (face._isSeen) {
          _ask(face);
        }
      }
    }
  }

  /// Екрани, що слухали, вже мусять піти з дерева.
  void dispose() {
    _disposed = true;
    _again?.cancel();
    for (final Face face in _faces.values) {
      face.dispose();
    }
    _faces.clear();
  }
}

/// Дає аватарам їхні фото. Без нього вони — літери.
class FaceScope extends InheritedWidget {
  const FaceScope({required this.faces, required super.child, super.key});

  final Faces faces;

  static Faces? of(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<FaceScope>()?.faces;

  @override
  bool updateShouldNotify(FaceScope old) => !identical(faces, old.faces);
}
