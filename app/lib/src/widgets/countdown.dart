import 'dart:async';

import 'package:flutter/foundation.dart';

/// Відлік до миті, коли можна пробувати знову. Лише показ: справжню затримку тримає ядро чи сервер.
class Countdown extends ChangeNotifier {
  Duration _wait = Duration.zero;
  final Stopwatch _waited = Stopwatch();
  Timer? _tick;

  void start(Duration wait) {
    _tick?.cancel();
    _wait = wait;
    _waited
      ..reset()
      ..start();
    if (wait > Duration.zero) {
      _tick = Timer.periodic(const Duration(seconds: 1), (Timer timer) {
        if (left == Duration.zero) {
          timer.cancel();
        }
        notifyListeners();
      });
    }
  }

  Duration get left {
    final Duration left = _wait - _waited.elapsed;
    return left.isNegative ? Duration.zero : left;
  }

  bool get isOver => left == Duration.zero;

  /// Угору: «0:00», поки чекати ще треба, збивало б.
  String get clock => durationText(
    (left.inMilliseconds / Duration.millisecondsPerSecond).ceil(),
  );

  @override
  void dispose() {
    _tick?.cancel();
    super.dispose();
  }
}

/// `4:59` чи `1:04:59`.
String durationText(int seconds) {
  final int hours = seconds ~/ Duration.secondsPerHour;
  final int minutes = seconds ~/ Duration.secondsPerMinute;
  final String rest = _two(seconds % Duration.secondsPerMinute);
  return hours == 0
      ? '$minutes:$rest'
      : '$hours:${_two(minutes % Duration.minutesPerHour)}:$rest';
}

String _two(int number) => number.toString().padLeft(2, '0');
