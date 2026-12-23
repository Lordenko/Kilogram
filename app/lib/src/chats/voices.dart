import 'dart:async';

import 'package:flutter/foundation.dart';

import '../core/core_client.dart';

/// Голосове, яке слухають: одне на вікно. Де воно зараз, рахує екран: ядро каже лише, звідки
/// почало і де замовкло.
class VoiceShow extends ChangeNotifier {
  VoiceShow(this._core, this._tell);

  /// Як часто посувати позначку.
  static const Duration _step = Duration(milliseconds: 50);

  final CoreClient _core;

  /// Куди сказати, чому не грає.
  final void Function(int chat, PlayTrouble trouble) _tell;

  (int, int)? _now;
  bool _playing = false;
  int _from = 0;
  final Stopwatch _since = Stopwatch();
  Timer? _tick;

  /// Де спинились: звідти й далі.
  final Map<(int, int), int> _stopped = <(int, int), int>{};
  VoiceSpeed _speed = VoiceSpeed.usual;

  VoiceSpeed get speed => _speed;

  /// Грає чи ось-ось заграє.
  bool isOn(int chat, int id) => _now == (chat, id);

  /// Просили, а звуку ще немає.
  bool isWaiting(int chat, int id) => isOn(chat, id) && !_playing;

  /// Місце, мілісекунд від початку.
  int positionOf(int chat, int id) {
    if (!isOn(chat, id)) {
      return _stopped[(chat, id)] ?? 0;
    }
    return _playing
        ? _from + (_since.elapsedMilliseconds * _speed.times).round()
        : _from;
  }

  void toggle(int chat, int id) =>
      isOn(chat, id) ? stop() : _play(chat, id, positionOf(chat, id));

  /// Перейти до місця [at]; що мовчить, лише запам'ятає його.
  void seek(int chat, int id, int at) {
    if (isOn(chat, id)) {
      _play(chat, id, at);
    } else {
      _stopped[(chat, id)] = at;
      notifyListeners();
    }
  }

  void nextSpeed() {
    final (int, int)? now = _now;
    final int at = now == null ? 0 : positionOf(now.$1, now.$2);
    _speed = VoiceSpeed.values[(_speed.index + 1) % VoiceSpeed.values.length];
    if (now case (final int chat, final int id)) {
      _play(chat, id, at);
    }
    notifyListeners();
  }

  void _play(int chat, int id, int from) {
    _remember();
    _now = (chat, id);
    _from = from;
    _core.playVoice(chat, id, from: from, speed: _speed);
    notifyListeners();
  }

  void stop() {
    if (_now != null) {
      _core.stopVoice();
      _remember();
      notifyListeners();
    }
  }

  /// Те, що грало, більше не грає, але місце його відоме.
  void _remember() {
    if (_now case (final int chat, final int id)) {
      _stopped[(chat, id)] = positionOf(chat, id);
    }
    _now = null;
    _playing = false;
    _tick?.cancel();
    _since.stop();
  }

  void apply(VoiceEvent event) {
    final (int, int) place = (event.chat, event.id);
    switch (event) {
      case VoicePlaying():
        // Поки починало, могли попросити іншої швидкості: відповідь на неї ще прийде.
        if (_now != place || event.speed != _speed) {
          return;
        }
        _playing = true;
        _from = event.at;
        _since
          ..reset()
          ..start();
        _tick?.cancel();
        _tick = Timer.periodic(_step, (_) => notifyListeners());
      case VoiceSilent(:final PlayTrouble? trouble):
        if (_now == place && !_playing && trouble == null) {
          // Це про попередній раз: його спинив наш же перехід до іншого місця.
          return;
        }
        if (_now == place) {
          _remember();
        }
        if (_now != place) {
          _stopped[place] = event.at;
        }
        if (trouble != null) {
          _tell(event.chat, trouble);
        }
    }
    notifyListeners();
  }

  @override
  void dispose() {
    _tick?.cancel();
    if (_now != null) {
      _core.stopVoice();
    }
    super.dispose();
  }
}
