import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/widgets.dart';

import 'history.dart';
import 'lists/chat_list.dart';
import 'metrics.dart';

/// Сценарії S1–S6 з `docs/research/ui.md` §8.
class Scenarios {
  Scenarios({
    required this.history,
    required this.open,
    required this.report,
    required this.cycles,
  });

  final History history;

  /// Показує новий список, відкритий на повідомленні.
  final ChatListState<ChatList> Function() Function(int id) open;

  final void Function(Map<String, Object?> line) report;

  /// Скільки разів пройти S1: на трьох ще видно розігрів, а не витік.
  final int cycles;

  final Frames _frames = Frames();
  late ChatListState<ChatList> Function() _list;

  /// Стрибки й відкриття, які список шукає гортанням, тривають секунди: досить кількох.
  static const Duration _enough = Duration(seconds: 12);

  /// А хто не дійшов і за стільки, той не дійде.
  static const Duration _lost = Duration(seconds: 30);
  static const int _jumps = 10;
  static const int _far = 5000;
  static const int _flung = 10000;

  /// Пікселів на секунду: [_flung] повідомлень приблизно за 15 с.
  static const double _speed = 86000;

  /// Найшвидший справжній кидок: стеля Flutter — `kMaxFlingVelocity`.
  static const double _realSpeed = 8000;

  /// Зсув за один кадр: смуга прокрутки або прокрутка після зависання.
  static const double _lurch = 100000;

  /// Найбільший зсув, коли в списку лише вікно ±300 повідомлень (`docs/research/ui.md` §2.1).
  static const double _windowLurch = 40000;

  Future<void> run() async {
    final int unread = history.length - _far;
    await _run('S3', () => _opened(unread));
    await _run('S3-few', _openedNearEnd);
    await _run('S2', () => _jumped(unread));
    await _run('S1-real', _flingReal);
    report(<String, Object?>{'pss': 0, 'kib': await _settledPss()});
    for (int cycle = 1; cycle <= cycles; cycle++) {
      // Туди й назад по тих самих повідомленнях: інакше третій прогін показав би інші.
      await _run('S1-$cycle', () => _flingThrough(older: cycle.isOdd));
      report(<String, Object?>{'pss': cycle, 'kib': await _settledPss()});
    }
    await _list().jumpTo(unread);
    await _run('S4', () => _received(count: 100, perSecond: 20));
    await _list().jumpTo(unread);
    // Після обриву мережі чи довгого кадру вхідні приходять пачкою, а не по одному.
    await _run('S4-burst', () => _received(count: 30, perSecond: 1000000));
    await _list().jumpTo(unread);
    await _run('S5', _resized);
    await _list().jumpTo(unread);
    // Менший — першим: пам'ять, яку забрав більший, процес не віддає.
    await _run('S6-window', () => _lurched(_windowLurch));
    await _list().jumpTo(unread);
    await _run('S6', () => _lurched(_lurch));
  }

  Future<void> _run(
    String name,
    Future<Map<String, Object?>> Function() action,
  ) async {
    // Залишки попереднього сценарію — не його кадри.
    await Future<void>.delayed(const Duration(milliseconds: 500));
    report(<String, Object?>{'started': name});
    report(await _frames.measure(name, action));
  }

  static Future<int> _settledPss() async {
    await Future<void>.delayed(const Duration(seconds: 1));
    return pssKib();
  }

  Future<void> _frame() => WidgetsBinding.instance.endOfFrame;

  /// Скільки кадрів показано не те, що просили, поки верх [id] не став на верх списку.
  Future<({int wrong, double error, int ms})> _arrival(
    int id,
    Future<void> Function() move,
  ) async {
    final Stopwatch watch = Stopwatch()..start();
    int frames = 0;
    int wrong = 0;
    int ms = 0;
    bool there = false;
    bool moving = true;
    unawaited(move().whenComplete(() => moving = false));
    // Десять кадрів після прибуття: виправлення висот можуть зрушити список і пізніше.
    for (int still = 0; still < 10 && watch.elapsed < _lost;) {
      await _frame();
      frames++;
      final double? top = _list().topOf(id);
      final bool now = top != null && top.abs() < 1;
      if (now && !there) {
        ms = watch.elapsedMilliseconds;
      }
      if (!now) {
        wrong = frames;
      }
      there = now;
      still = moving ? 0 : still + 1;
    }
    return (
      wrong: wrong,
      error: _list().topOf(id)?.abs() ?? double.infinity,
      ms: there ? ms : watch.elapsedMilliseconds,
    );
  }

  static Map<String, Object?> _arrivals(
    List<({int wrong, double error, int ms})> all,
  ) => <String, Object?>{
    'times': all.length,
    'wrong': all.map((a) => a.wrong).reduce(math.max),
    'ms': all.map((a) => a.ms).reduce(math.max),
    'error': _number(all.map((a) => a.error).reduce(math.max)),
  };

  // JSON не знає нескінченності: `null` — повідомлення не на екрані.
  static double? _number(double value) => value.isFinite ? value : null;

  Future<Map<String, Object?>> _opened(int id) async {
    final List<({int wrong, double error, int ms})> all =
        <({int wrong, double error, int ms})>[];
    final Stopwatch watch = Stopwatch()..start();
    while (all.length < 5 && watch.elapsed < _enough) {
      all.add(await _arrival(id, () => _open(id)));
    }
    return _arrivals(all);
  }

  /// Кінець відкриття — коли список сам дійшов до [id] або вже не дійде.
  Future<void> _open(int id) async {
    _list = open(id);
    final Stopwatch watch = Stopwatch()..start();
    do {
      await _frame();
    } while ((_list().topOf(id)?.abs() ?? 1) >= 1 && watch.elapsed < _enough);
  }

  /// Непрочитаних менше за екран: останнє мусить стати внизу, без порожнечі під ним.
  Future<Map<String, Object?>> _openedNearEnd() async {
    _list = open(history.length - 2);
    for (int n = 0; n < 30; n++) {
      await _frame();
    }
    final ChatListState<ChatList> list = _list();
    final double? bottom = list.bottomOf(history.length - 1);
    return <String, Object?>{
      'gap': bottom == null ? null : list.context.size!.height - bottom,
    };
  }

  Future<Map<String, Object?>> _jumped(int id) async {
    await _open(id);
    final List<({int wrong, double error, int ms})> all =
        <({int wrong, double error, int ms})>[];
    final Stopwatch watch = Stopwatch()..start();
    while (all.length < _jumps && watch.elapsed < _enough) {
      // Щоразу інша ціль: повернення туди, де все вже виміряно, легше.
      final int target =
          id - all.length ~/ 2 * 37 - (all.length.isEven ? _far : 0);
      all.add(await _arrival(target, () => _list().jumpTo(target)));
    }
    return _arrivals(all);
  }

  Future<Map<String, Object?>> _flingThrough({required bool older}) =>
      _fling(older ? _speed : -_speed, const Duration(seconds: 40));

  Future<Map<String, Object?>> _flingReal() =>
      _fling(_realSpeed, const Duration(seconds: 5));

  /// Гортає, доки не мине [_flung] повідомлень чи [longest].
  Future<Map<String, Object?>> _fling(double speed, Duration longest) async {
    final Stopwatch watch = Stopwatch()..start();
    final int start = _list().visible!.$1;
    Duration last = Duration.zero;
    int at = start;
    while ((at - start).abs() < _flung && watch.elapsed < longest) {
      await _frame();
      final Duration now = watch.elapsed;
      // Від часу, а не від кадру: повільний список мусить наздоганяти, як і під пальцем.
      final double step =
          speed * (now - last).inMicroseconds / Duration.microsecondsPerSecond;
      last = now;
      at = _list().visible?.$1 ?? at;
      _list().scrollUp(step);
    }
    return <String, Object?>{'passed': (at - start).abs()};
  }

  /// Найгірше й кінцеве зміщення повідомлень, що були першим і останнім на екрані.
  Future<Map<String, Object?>> _drift(Future<void> done) async {
    // Стрибок саме перед цим: дочекатись його виправлень.
    final ChatListState<ChatList> list = _list();
    final (int first, int last) = list.visible!;
    final double top = list.topOf(first)!;
    final double bottom = list.bottomOf(last)!;
    double worst = 0;
    double worstBottom = 0;
    bool running = true;
    unawaited(done.whenComplete(() => running = false));
    while (running) {
      await _frame();
      worst = math.max(
        worst,
        ((list.topOf(first) ?? double.infinity) - top).abs(),
      );
      worstBottom = math.max(
        worstBottom,
        ((list.bottomOf(last) ?? double.infinity) - bottom).abs(),
      );
    }
    return <String, Object?>{
      'drift': _number(worst),
      'driftBottom': _number(worstBottom),
      'driftEnd': _number(((list.topOf(first) ?? double.infinity) - top).abs()),
    };
  }

  Future<Map<String, Object?>> _received({
    required int count,
    required int perSecond,
  }) async {
    final int before = history.length;
    final Map<String, Object?> drift = await _drift(
      history
          .receive(count: count, perSecond: perSecond)
          .then((_) => Future<void>.delayed(const Duration(milliseconds: 200))),
    );
    return <String, Object?>{'received': history.length - before, ...drift};
  }

  /// Скільки триває кадр, у якому список зсунули одразу на [pixels], і скільки пам'яті це лишає.
  Future<Map<String, Object?>> _lurched(double pixels) async {
    final int before = pssKib();
    int worst = 0;
    for (int n = 0; n < 5; n++) {
      await _frame();
      final Stopwatch watch = Stopwatch()..start();
      _list().scrollUp(pixels);
      await _frame();
      worst = math.max(worst, watch.elapsedMilliseconds);
    }
    return <String, Object?>{
      'lurch': worst,
      'grown': await _settledPss() - before,
    };
  }

  /// Розмір міняє `measure.py`, коли бачить початок сценарію.
  Future<Map<String, Object?>> _resized() async {
    double narrowest = double.infinity;
    final Timer watch = Timer.periodic(const Duration(milliseconds: 50), (_) {
      narrowest = math.min(narrowest, _list().context.size!.width);
    });
    final Map<String, Object?> drift = await _drift(
      Future<void>.delayed(const Duration(seconds: 5)),
    );
    watch.cancel();
    return <String, Object?>{'narrowest': _number(narrowest), ...drift};
  }
}
