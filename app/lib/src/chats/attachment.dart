import 'dart:async';
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';

import '../core/core_client.dart';
import 'pictures.dart';

/// Файл, вибраний для надсилання в цей чат: від кнопки до миті, коли він став повідомленням.
class Attachment extends ChangeNotifier {
  Attachment(this._core, {this._decode = imageOf});

  final CoreClient _core;
  final PictureDecoder _decode;

  /// Діалог на екрані.
  bool _asking = false;
  FilePicked? _file;

  /// Як фото його ще може й не вийти надіслати.
  bool _checking = false;
  ui.Image? _preview;
  bool _asPhoto = true;
  bool _once = false;
  bool _sending = false;
  FileMoving? _moving;
  bool _disposed = false;

  FilePicked? get file => _file;

  /// Саме фото: доки його немає, надіслати файл можна лише файлом.
  ui.Image? get preview => _preview;
  bool get isChecking => _checking;
  bool get isAsking => _asking;
  bool get isSending => _sending;
  FileMoving? get moving => _moving;

  /// Поки не ясно, чи це фото, не надсилаємо: файлом пішли б і координати, яких людина не бачить.
  bool get isReady => _file != null && !_checking && !_sending;

  bool get asPhoto => _asPhoto && _preview != null;
  bool get once => _once && asPhoto;

  set asPhoto(bool value) {
    _asPhoto = value;
    notifyListeners();
  }

  set once(bool value) {
    _once = value;
    notifyListeners();
  }

  void pick() {
    if (!_asking && _file == null) {
      _asking = true;
      _core.pickFile();
      notifyListeners();
    }
  }

  void cancel() {
    if (_file != null) {
      _core.unpickFile();
      _clear();
    }
  }

  void apply(PickEvent event) {
    switch (event) {
      case FilePicked():
        if (!_asking) {
          // Вибрано для чату, який уже закрили: у цей воно потрапити не мусить.
          _core.unpickFile();
          return;
        }
        _clear();
        _file = event;
        _checking = event.picture;
      case PickedPicture(:final Pixels? pixels):
        if (_checking) {
          unawaited(_check(pixels));
          return;
        }
      case FileNotPicked():
        _asking = false;
        // Відмова могла прийти й після вибору: файл змінився, поки його читали.
        _clear();
    }
    notifyListeners();
  }

  Future<void> _check(Pixels? pixels) async {
    final FilePicked? file = _file;
    ui.Image? image;
    try {
      image = pixels == null ? null : await _decode(pixels);
    } on Object {
      // Нижче: це не фото.
    }
    if (_disposed || !identical(file, _file)) {
      image?.dispose();
      return;
    }
    _preview = image;
    _checking = false;
    notifyListeners();
  }

  /// `false` — підпис задовгий: ядро нічого не отримало, і файл досі вибрано.
  bool send(
    int chat,
    String text, {
    required int reply,
    List<Mark> marks = const <Mark>[],
  }) {
    final bool taken = _core.sendPicked(
      chat,
      text,
      reply: reply,
      asPhoto: asPhoto,
      once: once,
      marks: marks,
    );
    _sending = taken;
    notifyListeners();
    return taken;
  }

  void moved(FileMoving event) {
    if (_sending) {
      _moving = event;
      notifyListeners();
    }
  }

  /// Файл пішов або не пішов. В обох випадках ядро його вже не тримає, і надіслати той самий ще
  /// раз не вийде. `false` — про надсилання, якого вже немає.
  bool finish() {
    final bool mine = _sending;
    if (mine) {
      _clear();
    }
    return mine;
  }

  void _clear() {
    _asking = false;
    _file = null;
    _checking = false;
    _preview?.dispose();
    _preview = null;
    _asPhoto = true;
    _once = false;
    _sending = false;
    _moving = null;
    if (!_disposed) {
      notifyListeners();
    }
  }

  @override
  void dispose() {
    _disposed = true;
    // Те, що вже надсилається, — рішення людини: закритий чат його не скасовує.
    if (_asking || _file != null && !_sending) {
      _core.unpickFile();
    }
    _clear();
    super.dispose();
  }
}
