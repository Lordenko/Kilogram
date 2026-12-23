import 'dart:async';
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/scheduler.dart';

import '../chats/pictures.dart';
import '../core/core_client.dart';
import '../widgets/countdown.dart';
import 'design.dart';
import 'look.dart';

/// Дизайн відкритого профілю: який діє, скільки ще триває проба і що показала перевірка нового.
/// Без віджетів.
///
/// Що діє, вирішує ядро: саме тут нічого не застосовується й не скасовується (`ARCHITECTURE.md`
/// §9.2).
class DesignShow extends ChangeNotifier {
  DesignShow(this._core, {this._decode = imageOf});

  final CoreClient _core;
  final PictureDecoder _decode;

  DesignState state = DesignState.kept;
  DesignFile file = DesignFile.standard;

  /// Скільки лишилось на рішення.
  final Countdown trial = Countdown();

  /// Відповіді ядра на перевірку чи вибір файла ще немає.
  bool isChecking = false;

  /// Новий дизайн, ще не застосований.
  DesignFile? checked;

  /// Чому файла дизайну немає.
  FileTrouble? trouble;

  _Drawn? _shown;
  _Drawn? _preview;

  /// Чим малювати чати.
  LookPair get looks => _shown?.looks ?? Look.safe;

  /// Чим малювати приклад [checked]; `null` — його не прийнято.
  LookPair? get preview => _preview?.looks;

  void apply(DesignEvent event) {
    switch (event) {
      case DesignChanged():
        state = event.state;
        file = event.file;
        trial.start(event.left);
        _shown?.dispose();
        _shown = state == DesignState.paused ? null : _drawn(file);
      case DesignChecked():
        isChecking = false;
        checked = event.file;
        trouble = null;
        _preview?.dispose();
        _preview = _drawn(event.file);
      case DesignNotPicked():
        isChecking = false;
        trouble = event.trouble == FileTrouble.cancelled ? null : event.trouble;
    }
    notifyListeners();
  }

  _Drawn? _drawn(DesignFile file) =>
      file.isAccepted ? _Drawn(file, _decode, notifyListeners) : null;

  String prompt(String wish) => _core.designPrompt(wish);

  void check(String answer) {
    _start();
    _core.checkDesign(answer);
  }

  void pick() {
    _start();
    _core.pickDesign();
  }

  void _start() {
    forget();
    isChecking = true;
    notifyListeners();
  }

  /// Нового дизайну більше не треба.
  void forget() {
    isChecking = false;
    checked = null;
    trouble = null;
    _preview?.dispose();
    _preview = null;
    notifyListeners();
  }

  /// Показати [design] на пробу.
  void tryOut(DesignFile design) {
    _core.tryDesign(design);
    forget();
  }

  void keep() => _core.keepDesign();

  void back() => _core.dropDesign();

  void reset() => _core.resetDesign();

  void useContrast() => _core.useContrastDesign();

  @override
  void dispose() {
    trial.dispose();
    _shown?.dispose();
    _preview?.dispose();
    super.dispose();
  }
}

/// Дизайн, готовий до малювання. Його зображення доходять на кадр-другий пізніше: рушій бере
/// пікселі не одразу, а чекати на них із порожнім вікном гірше.
class _Drawn {
  _Drawn(DesignFile file, PictureDecoder decode, VoidCallback onReady)
    : _design = Design.decode(file.cells) {
    looks = Look.pair(_design);
    if (file.pictures.isNotEmpty) {
      unawaited(_fill(file.pictures, decode, onReady));
    }
  }

  final Design _design;
  late LookPair looks;
  List<ui.Image> _images = const <ui.Image>[];
  bool _isGone = false;

  Future<void> _fill(
    List<Pixels> pictures,
    PictureDecoder decode,
    VoidCallback onReady,
  ) async {
    final List<ui.Image> images = <ui.Image>[
      for (final Pixels pixels in pictures) await decode(pixels),
    ];
    if (_isGone) {
      _free(images);
      return;
    }
    _images = images;
    looks = Look.pair(_design, images);
    onReady();
  }

  void dispose() {
    _isGone = true;
    // Після кадру: цей ще може їх малювати.
    SchedulerBinding.instance.addPostFrameCallback((_) => _free(_images));
  }

  static void _free(List<ui.Image> images) {
    for (final ui.Image image in images) {
      image.dispose();
    }
  }
}
