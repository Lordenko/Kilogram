import 'dart:async';

import 'package:flutter/foundation.dart';

import '../core/core_client.dart';
import 'presence.dart';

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

  /// Звідки воно, коли того чату вже не видно.
  String _title = '';

  /// На скільки прохань грати ядро ще не сказало «замовкло». Воно каже це рівно раз на кожне і
  /// по порядку, тож за цим і видно, чи подія про останнє: номера прохання в ній немає, а чат,
  /// повідомлення й швидкість у двох поспіль бувають однакові.
  int _owed = 0;
  int _from = 0;
  final Stopwatch _since = Stopwatch();
  late final Presence _presence = Presence(_core);
  Timer? _tick;

  /// Де спинились: звідти й далі.
  final Map<(int, int), int> _stopped = <(int, int), int>{};
  VoiceSpeed _speed = VoiceSpeed.usual;

  VoiceSpeed get speed => _speed;

  /// Те, що звучить: чат і повідомлення.
  (int, int)? get now => _now;

  /// Чат, з якого вийшли, поки воно звучало.
  String get title => _title;

  void leave(int chat, String title) {
    if (_now?.$1 == chat) {
      _title = title;
    }
  }

  void gone(int chat, Iterable<int> ids) {
    if (ids.any((int id) => isOn(chat, id))) {
      stop();
    }
  }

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

  void toggle(int chat, int id) => isOn(chat, id) ? stop() : play(chat, id);

  void play(int chat, int id) => _play(chat, id, positionOf(chat, id));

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
    _owed++;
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
    _presence.go(on: false);
    _tick?.cancel();
    _since.stop();
  }

  /// Надіслане отримало номер від сервера: грає те саме.
  void rename(int chat, int was, int id) {
    if (_now == (chat, was)) {
      _now = (chat, id);
    }
    if (_stopped.remove((chat, was)) case final int at) {
      _stopped[(chat, id)] = at;
    }
  }

  /// Номер повідомлення в події — той, що був у проханні: відтоді він міг і змінитись.
  void apply(VoiceEvent event) {
    switch (event) {
      case VoicePlaying():
        // Поки починало, могли перейти до іншого місця чи спинити.
        if (_now == null || _owed != 1) {
          return;
        }
        _playing = true;
        _presence.go(on: true);
        _from = event.at;
        _since
          ..reset()
          ..start();
        _tick?.cancel();
        _tick = Timer.periodic(_step, (_) => notifyListeners());
      case VoiceSilent(:final PlayTrouble? trouble):
        _owed = _owed > 0 ? _owed - 1 : 0;
        if (_owed > 0) {
          // Це про попередній раз: його спинив наш же перехід до іншого місця.
          return;
        }
        // Замовкло саме, а не з нашого прохання: де — знає ядро.
        if (_now case final (int, int) now) {
          _remember();
          _stopped[now] = event.at;
        }
        if (trouble != null) {
          _tell(event.chat, trouble);
        }
    }
    notifyListeners();
  }

  @override
  void dispose() {
    _presence.go(on: false);
    _tick?.cancel();
    if (_now != null) {
      _core.stopVoice();
    }
    super.dispose();
  }
}
