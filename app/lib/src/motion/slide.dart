import 'dart:async';

import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';

import 'motion.dart';
import 'still.dart';

/// Частина вікна, вміст якої змінюється цілком: чат, папка, тема. Новий в'їжджає поверх старого.
///
/// Новий видно з першого ж кадру, і стоїть він одразу на своєму місці по висоті: рух не мусить
/// затримувати того, по що людина прийшла (`AUDIT.md` U180).
class SlideSwitch extends StatefulWidget {
  const SlideSwitch({
    required this.id,
    required this.child,
    this.rank = 0,
    this.moves = true,
    this.keeps = true,
    super.key,
  });

  /// Інший — інший вміст.
  final Object? id;

  /// Менший за попередній — ідемо назад: новий в'їжджає зліва.
  final int rank;

  /// Чи їздити тут узагалі: у вузькому вікні разом із цим уже їде все.
  final bool moves;

  /// Чи можна на мить лишити теперішній вміст, коли його змінить інший. Секретний чат — ні.
  final bool keeps;
  final Widget child;

  @override
  State<SlideSwitch> createState() => _SlideSwitchState();
}

class _SlideSwitchState extends State<SlideSwitch>
    with SingleTickerProviderStateMixin {
  late final AnimationController _controller = AnimationController(
    vsync: this,
    duration: Times.slide,
    value: 1,
  );
  final GlobalKey _shown = GlobalKey();
  Still? _old;
  Timer? _limit;
  bool _moves = false;
  bool _back = false;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _moves = Motion.of(context).chat;
  }

  @override
  void didUpdateWidget(SlideSwitch old) {
    super.didUpdateWidget(old);
    if (widget.id == old.id) {
      return;
    }
    _drop();
    _back = widget.rank < old.rank;
    if (!_moves || !widget.moves || !isWatched) {
      _controller.value = 1;
      return;
    }
    if (old.keeps) {
      _old = switch (_shown.currentContext?.findRenderObject()) {
        final RenderStillBoundary shown => shown.takeStill(),
        _ => null,
      };
    }
    unawaited(_controller.forward(from: 0));
    _limit = Timer(Times.slide * 1.5, () => setState(_drop));
  }

  void _drop() {
    _limit?.cancel();
    _limit = null;
    _old?.dispose();
    _old = null;
  }

  @override
  void dispose() {
    _drop();
    _controller.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => _Slide(
    place: _controller,
    old: _old,
    back: _back,
    child: StillBoundary(key: _shown, child: widget.child),
  );
}

class _Slide extends SingleChildRenderObjectWidget {
  const _Slide({
    required this.place,
    required this.old,
    required this.back,
    required super.child,
  });

  final Animation<double> place;
  final Still? old;
  final bool back;

  @override
  _RenderSlide createRenderObject(BuildContext context) =>
      _RenderSlide(place, old, back: back);

  @override
  void updateRenderObject(
    BuildContext context,
    // Приватний тип того самого файла.
    // ignore: library_private_types_in_public_api
    _RenderSlide renderObject,
  ) => renderObject
    ..old = old
    ..back = back;
}

class _RenderSlide extends RenderProxyBox {
  _RenderSlide(this._place, this._old, {required this.back});

  /// На скільки зсунуто новий на початку.
  static const double _shift = 100;

  final Animation<double> _place;
  bool back;
  Still? _old;

  set old(Still? old) {
    if (!identical(old, _old)) {
      _old = old;
      markNeedsPaint();
    }
  }

  final LayerHandle<ClipRectLayer> _clip = LayerHandle<ClipRectLayer>();
  final LayerHandle<ClipRectLayer> _strip = LayerHandle<ClipRectLayer>();

  @override
  bool get isRepaintBoundary => true;

  @override
  bool get alwaysNeedsCompositing => true;

  @override
  void attach(PipelineOwner owner) {
    super.attach(owner);
    _place.addListener(markNeedsPaint);
  }

  @override
  void detach() {
    _place.removeListener(markNeedsPaint);
    super.detach();
  }

  @override
  void paint(PaintingContext context, Offset offset) {
    final double t = Curves.easeOutCubic.transform(_place.value);
    if (t == 1) {
      _clip.layer = null;
      _strip.layer = null;
      super.paint(context, offset);
      return;
    }
    final double from = back ? -_shift : _shift;
    final double by = from * (1 - t);
    _clip.layer = context.pushClipRect(true, offset, Offset.zero & size, (
      PaintingContext context,
      Offset offset,
    ) {
      // Старе — лише там, куди новий ще не доїхав, а сам новий непрозорий: прозорість на весь чат
      // коштувала б другого повного малювання щокадру (`ARCHITECTURE.md` §1.20).
      _strip.layer = _old == null
          ? null
          : context.pushClipRect(
              true,
              offset,
              Rect.fromLTWH(
                back ? size.width + by : 0,
                0,
                by.abs(),
                size.height,
              ),
              (PaintingContext context, Offset offset) =>
                  _old?.paint(context, offset.translate(-from / 3 * t, 0)),
              oldLayer: _strip.layer,
            );
      super.paint(context, offset.translate(by, 0));
    }, oldLayer: _clip.layer);
  }

  @override
  void dispose() {
    _clip.layer = null;
    _strip.layer = null;
    super.dispose();
  }
}
