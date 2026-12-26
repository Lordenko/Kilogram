import 'package:flutter/foundation.dart';

import '../calls/call_show.dart';
import '../core/core_client.dart';

enum RecordStage {
  no,

  /// Просили, а мікрофона ще немає.
  asking,

  /// Мікрофон слухає.
  listening,

  /// Він спинився сам: записане є, а людину вже не чути.
  stopped,

  /// Записане пішло, відповіді ще немає.
  sending,
}

/// Що пише кнопка запису. Як і в зразку, вибір лишається до закриття вікна.
final class RecordMode {
  bool round = false;
}

/// Запис голосового чи кружечка в цей чат. Звуку й знятого тут немає: вони в ядрі, стиснуті й лише в
/// пам'яті, а себе людина бачить у `Texture`.
class Recorder extends ChangeNotifier {
  Recorder(this._core, this._tell, {required this.onTurn});

  /// Довшого кружечка не буває: `RECORD_ROUND_MS` у ядрі.
  static const int roundSeconds = 60;

  /// Стільки останніх стовпчиків гучності вміщає панель.
  static const int levelsShown = 40;

  final CoreClient _core;
  final ValueChanged<PlayTrouble> _tell;

  /// Панель запису з'явилась чи зникла. Решту — гучність і час — слухає лише вона сама.
  final VoidCallback onTurn;

  RecordStage _stage = RecordStage.no;
  late final CallScreen _lens = CallScreen('kilogram/round', notifyListeners);

  /// Пишеться кружечок, а не голосове.
  bool get isRound => _round;
  bool _round = false;

  /// Своя камера; `null` — кадрів ще або вже немає.
  CallFrame? get frame => _lens.frame;
  int _at = 0;
  final List<int> _levels = <int>[];

  /// Послухати його можна буде лише раз.
  bool get once => _once;
  bool _once = false;

  set once(bool value) {
    _once = value;
    notifyListeners();
  }

  /// Поки пишеться, у полі щось набирали: далі Enter — про текст, а не про голосове.
  bool typed = false;

  bool _asked = false;

  RecordStage get stage => _stage;

  /// Перепитуємо, чи надсилати. Мікрофон тим часом слухає далі, і панель це показує.
  bool get isAsked => _asked;

  /// Панель запису на екрані.
  bool get isOpen => _stage != RecordStage.no;

  /// Є що надіслати.
  bool get canSend =>
      _stage == RecordStage.listening || _stage == RecordStage.stopped;

  /// Скільки записано, мілісекунд.
  int get at => _at;

  /// Гучність, від давнішої.
  List<int> get levels => _levels;

  void start({bool round = false}) {
    if (!isOpen) {
      typed = false;
      _round = round;
      if (round) {
        _core.studio.recordRound();
      } else {
        _core.recordVoice();
      }
      _go(RecordStage.asking);
    }
  }

  void sees(LensReady lens) {
    final bool films =
        _stage == RecordStage.asking || _stage == RecordStage.listening;
    if (_round && films) {
      _lens.sized(lens.width, lens.height);
    }
  }

  void ask({required bool on}) {
    _asked = on && canSend;
    notifyListeners();
  }

  void send(int chat, {required ReplySpot reply}) {
    if (canSend) {
      _core.sendVoice(chat, reply: reply, once: once);
      _go(RecordStage.sending);
    }
  }

  void drop() {
    if (isOpen) {
      if (_stage != RecordStage.sending) {
        _core.dropVoice();
      }
      _go(RecordStage.no);
    }
  }

  void apply(RecordChanged event) {
    if (event.on) {
      if (!isOpen) {
        // Панелі немає, а мікрофон слухає: подія не каже, чий це запис, тож спиняємо будь-який.
        _core.dropVoice();
        return;
      }
      // Запізніле: записане вже пішло.
      if (_stage == RecordStage.sending) {
        return;
      }
      _at = event.at;
      if (event.listening) {
        _levels.add(event.level);
        if (_levels.length > levelsShown) {
          _levels.removeAt(0);
        }
      }
      _go(event.listening ? RecordStage.listening : RecordStage.stopped);
      return;
    }
    if (_stage == RecordStage.asking && event.trouble == null) {
      // Про попередній запис, який щойно забули.
      return;
    }
    _go(RecordStage.no);
    if (event.trouble case final PlayTrouble trouble) {
      _tell(trouble);
    }
  }

  void _go(RecordStage stage) {
    final bool was = isOpen;
    _stage = stage;
    _asked &= canSend;
    if (stage != RecordStage.asking && stage != RecordStage.listening) {
      _lens.off();
    }
    if (stage == RecordStage.no) {
      _at = 0;
      _once = false;
      _levels.clear();
    }
    notifyListeners();
    if (isOpen != was) {
      onTurn();
    }
  }

  @override
  void dispose() {
    // Мікрофон, про який екран уже мовчить, слухати не мусить.
    if (isOpen && _stage != RecordStage.sending) {
      _core.dropVoice();
    }
    _lens.dispose();
    super.dispose();
  }
}
