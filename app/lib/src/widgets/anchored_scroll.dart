import 'dart:math' as math;

import 'package:flutter/widgets.dart';

import '../motion/motion.dart';

/// Прокрутка `CustomScrollView(center:)`, у якого опору можна міняти, не зрушивши показаного:
/// нуль — верх опорного рядка, тож з новою опорою рахунок починається від неї.
class AnchoredScrollController extends ScrollController {
  AnchoredScrollController({
    required this.below,
    required this.follows,
    super.initialScrollOffset,
  });

  /// Висота всього від опори вниз, за останньою розкладкою.
  final double Function() below;

  /// Триматись кінця, хоч би що змінилось: нове повідомлення, розмір вікна чи поля вводу.
  final bool Function() follows;

  /// Звідки почне список, якого ще не розкладено: де він стояв, ядро каже вже після відкриття.
  double? startsAt;

  @override
  double get initialScrollOffset => startsAt ?? super.initialScrollOffset;

  AnchoredScrollPosition get anchored => position as AnchoredScrollPosition;

  @override
  ScrollPosition createScrollPosition(
    ScrollPhysics physics,
    ScrollContext context,
    ScrollPosition? oldPosition,
  ) => AnchoredScrollPosition(
    below: below,
    follows: follows,
    physics: physics,
    context: context,
    initialPixels: initialScrollOffset,
    oldPosition: oldPosition,
  );
}

/// `Viewport` вважає, що опора може лежати на верху екрана завжди. Коли повідомлень під нею менше
/// за екран, унизу лишалась би порожнеча: тут межа прокрутки — останнє повідомлення.
class AnchoredScrollPosition extends ScrollPositionWithSingleContext {
  AnchoredScrollPosition({
    required this.below,
    required this.follows,
    required super.physics,
    required super.context,
    super.initialPixels,
    super.oldPosition,
  });

  final double Function() below;
  final bool Function() follows;

  /// Наскільки екран ще не доїхав до кінця: нове повідомлення виростає знизу, а не вискакує.
  double _lag = 0;
  double _far = 0;
  bool _glides = false;
  bool _layouts = false;
  late final AnimationController _glide = AnimationController(
    vsync: context.vsync,
    duration: Times.row,
  )..addListener(_ride);

  /// Кінець, що ось-ось від'їде через нове повідомлення, наздогнати плавно.
  void glide() => _glides = true;

  void _ride() {
    if (_layouts) {
      return;
    }
    _lag = _far * (1 - Curves.easeOutCubic.transform(_glide.value));
    if (follows() && hasContentDimensions) {
      forcePixels(math.max(minScrollExtent, maxScrollExtent - _lag));
    }
  }

  /// Далі веде людина.
  void _land() {
    if (_lag != 0) {
      _lag = 0;
      _glide.stop();
    }
  }

  @override
  void applyUserOffset(double delta) {
    _land();
    super.applyUserOffset(delta);
  }

  @override
  void pointerScroll(double delta) {
    _land();
    super.pointerScroll(delta);
  }

  @override
  void dispose() {
    _glide.dispose();
    super.dispose();
  }

  /// Наскільки зсунулась опора, відколи розкладали востаннє: межі рахує лише розкладка.
  double _shift = 0;

  @override
  double get minScrollExtent => super.minScrollExtent - _shift;

  @override
  double get maxScrollExtent => super.maxScrollExtent - _shift;

  bool get isAtEnd => pixels + _lag >= maxScrollExtent - 0.01;

  /// Опора тепер на [offset] нижче. На екрані не зрушується нічого, і гортання триває.
  void rebase(double offset) {
    correctBy(-offset);
    _shift += offset;
    if (activity case final _Fling fling) {
      fling.shift += offset;
    }
  }

  @override
  void goBallistic(double velocity) {
    final Simulation? simulation = physics.createBallisticSimulation(
      this,
      velocity,
    );
    if (simulation == null) {
      goIdle();
    } else {
      beginActivity(
        _Fling(this, simulation, context.vsync, shouldIgnorePointer),
      );
    }
  }

  /// Стати на [value] від нової опори; межі виправить розкладка.
  void restartAt(double value) {
    _land();
    goIdle();
    correctBy(value - pixels);
  }

  @override
  bool applyContentDimensions(double minScrollExtent, double maxScrollExtent) {
    final double? was = _glides && hasContentDimensions
        ? this.maxScrollExtent
        : null;
    _shift = 0;
    // Коротку історію, що вся влазить в екран, притискаємо до верху.
    final double end = math.max(
      minScrollExtent,
      math.min(maxScrollExtent, below() - viewportDimension),
    );
    if (was != null && follows() && end > was) {
      _lag = math.min(_lag + end - was, viewportDimension);
      _far = _lag;
      _layouts = true;
      _glide.forward(from: 0);
      _layouts = false;
    }
    _glides = false;
    final double place = follows()
        ? math.max(minScrollExtent, end - _lag)
        : pixels.clamp(minScrollExtent, end);
    if ((place - pixels).abs() > 0.01) {
      correctPixels(place);
      super.applyContentDimensions(minScrollExtent, end);
      return false;
    }
    return super.applyContentDimensions(minScrollExtent, end);
  }
}

/// Гортання за інерцією, якому нова опора не заважає: воно веде за числами від старої. Почати його
/// наново між кадрами не можна — кожне повідомлення коштувало б кадру, і воно б зупинилось.
class _Fling extends BallisticScrollActivity {
  _Fling(
    super.delegate,
    super.simulation,
    super.vsync,
    super.shouldIgnorePointer,
  );

  /// Наскільки зсунулась опора від початку гортання.
  double shift = 0;

  @override
  bool applyMoveTo(double value) => super.applyMoveTo(value - shift);
}
