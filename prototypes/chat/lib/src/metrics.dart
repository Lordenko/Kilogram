import 'dart:developer' as developer;
import 'dart:io';
import 'dart:ui';

import 'package:flutter/scheduler.dart';

/// Час кадрів. `addTimingsCallback`, а не `traceAction`: той на Linux працює, але тримає лише останні
/// кілька секунд подій і на довгому сценарії губить більшість кадрів (AUDIT.md U10).
class Frames {
  Frames() {
    SchedulerBinding.instance.addTimingsCallback(_timings.addAll);
  }

  final List<FrameTiming> _timings = <FrameTiming>[];

  /// Виконує [action] й рахує лише його кадри.
  Future<Map<String, Object?>> measure(
    String name,
    Future<Map<String, Object?>> Function() action,
  ) async {
    _timings.clear();
    final int from = developer.Timeline.now;
    final Map<String, Object?> result = await action();
    final int to = developer.Timeline.now;
    // Рушій віддає заміри пачками, із запізненням.
    await Future<void>.delayed(const Duration(milliseconds: 400));
    final List<FrameTiming> frames = _timings.where((FrameTiming frame) {
      final int start = frame.timestampInMicroseconds(FramePhase.buildStart);
      return start >= from && start < to;
    }).toList();
    final double seconds = (to - from) / Duration.microsecondsPerSecond;
    final List<double> build = <double>[
      for (final FrameTiming f in frames) _ms(f.buildDuration),
    ]..sort();
    final List<double> raster = <double>[
      for (final FrameTiming f in frames) _ms(f.rasterDuration),
    ]..sort();
    final List<double> both = <double>[
      for (final FrameTiming f in frames)
        _ms(f.buildDuration) + _ms(f.rasterDuration),
    ]..sort();
    return <String, Object?>{
      'scenario': name,
      'frames': frames.length,
      'seconds': seconds,
      'build': _spread(build),
      'raster': _spread(raster),
      'both': _spread(both),
      'late': both.where((double ms) => ms > _budget).length,
      ...result,
    };
  }

  static const double _budget = 1000 / 60;

  static double _ms(Duration time) =>
      time.inMicroseconds / Duration.microsecondsPerMillisecond;

  /// p50, p90, p99 і найгірший.
  static List<double> _spread(List<double> sorted) => sorted.isEmpty
      ? const <double>[]
      : <double>[
          for (final double share in const <double>[0.5, 0.9, 0.99])
            sorted[(sorted.length * share).floor()],
          sorted.last,
        ];
}

/// Pss процесу, КіБ: на відміну від RSS, спільні бібліотеки рахує часткою.
int pssKib() {
  for (final String line in File('/proc/self/smaps_rollup').readAsLinesSync()) {
    if (line.startsWith('Pss:')) {
      return int.parse(line.replaceAll(RegExp('[^0-9]'), ''));
    }
  }
  return 0;
}
