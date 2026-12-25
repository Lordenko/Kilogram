import 'dart:async';

import '../core/core_client.dart';

/// Голосові, запис і забрані файли фейкового ядра. Звуку й кадрів фейк не має: лише події про них.
class FakePlay {
  FakePlay(this._emit, this._delay);

  final void Function(CoreEvent) _emit;
  final Duration _delay;

  (int, int)? _voice;
  int _from = 0;
  VoiceSpeed _speed = VoiceSpeed.usual;
  final Stopwatch _since = Stopwatch();
  Timer? _end;

  void _later(void Function() action) =>
      unawaited(Future<void>.delayed(_delay, action));

  void play(
    int chat,
    int id,
    int seconds, {
    required int from,
    required VoiceSpeed speed,
  }) {
    stop();
    _voice = (chat, id);
    _from = from;
    _later(() {
      if (_voice != (chat, id) || _end != null) {
        return;
      }
      _speed = speed;
      _since
        ..reset()
        ..start();
      _emit(VoicePlaying(chat, id, from, speed));
      final double left =
          (seconds * Duration.millisecondsPerSecond - from) / speed.times;
      _end = Timer(Duration(milliseconds: left.round()), () {
        _forget();
        _emit(VoiceSilent(chat, id, 0));
      });
    });
  }

  void stop() {
    if (_voice case (final int chat, final int id)) {
      final int at = _end == null
          ? _from
          : _from + (_since.elapsedMilliseconds * _speed.times).round();
      _forget();
      _emit(VoiceSilent(chat, id, at));
    }
  }

  void _forget() {
    _voice = null;
    _end?.cancel();
    _end = null;
  }

  static const Duration _word = Duration(milliseconds: 100);
  Timer? _record;
  int _recorded = 0;

  void record() {
    _recorded = 0;
    _record?.cancel();
    _record = Timer.periodic(_word, (Timer timer) {
      _recorded += _word.inMilliseconds;
      _emit(
        RecordChanged(
          on: true,
          listening: true,
          at: _recorded,
          level: timer.tick * 7 % (Voice.levelMax + 1),
        ),
      );
    });
  }

  /// Скільки секунд записано; `null` — не записували.
  int? endRecord() {
    final bool was = _record != null;
    _record?.cancel();
    _record = null;
    _emit(const RecordChanged(on: false));
    return was ? (_recorded / Duration.millisecondsPerSecond).ceil() : null;
  }

  CacheChanged _cache = const CacheChanged(
    used: <CacheKind, int>{
      CacheKind.photos: 220200960,
      CacheKind.films: 492830720,
      CacheKind.stickers: 9437184,
      CacheKind.faces: 3145728,
      CacheKind.other: 12582912,
    },
    limit: CacheLimit.gib1,
  );

  void tellCache({
    CacheLimit? limit,
    List<CacheKind> clear = const <CacheKind>[],
  }) {
    _cache = CacheChanged(
      used: <CacheKind, int>{
        for (final MapEntry<CacheKind, int>(
              key: CacheKind kind,
              value: int used,
            )
            in _cache.used.entries)
          if (!clear.contains(kind)) kind: used,
      },
      limit: limit ?? _cache.limit,
    );
    _later(() => _emit(_cache));
  }

  void close() {
    _end?.cancel();
    _record?.cancel();
  }
}
