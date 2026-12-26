import 'dart:async';

import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';

import '../chats/pictures.dart';
import 'motion.dart';
import 'still.dart';

/// Де на екрані стоїть фото повідомлення: звідси воно розгортається й сюди вертається.
class PhotoSpot extends SingleChildRenderObjectWidget {
  const PhotoSpot({
    required this.pictures,
    required this.id,
    required super.child,
    super.key,
  });

  /// Чиє: кожен чат має свої.
  final Pictures pictures;
  final int id;

  /// Повідомлення у фокусі стоїть у дереві двічі: чинне — те, що з'явилось останнім, а з ним
  /// зникає — знову перше.
  static final Expando<Map<int, List<RenderPhotoSpot>>> _spots =
      Expando<Map<int, List<RenderPhotoSpot>>>();

  static Rect? _of(Pictures pictures, int id) =>
      _spots[pictures]?[id]?.lastOrNull?._rect;

  @override
  RenderPhotoSpot createRenderObject(BuildContext context) =>
      RenderPhotoSpot(pictures, id);

  @override
  void updateRenderObject(BuildContext context, RenderPhotoSpot renderObject) =>
      renderObject._become(pictures, id);
}

class RenderPhotoSpot extends RenderProxyBox {
  RenderPhotoSpot(this._pictures, this._id);

  Pictures _pictures;
  int _id;

  Rect? get _rect =>
      attached && hasSize ? localToGlobal(Offset.zero) & size : null;

  void _become(Pictures pictures, int id) {
    if (id != _id || !identical(pictures, _pictures)) {
      _leave();
      _pictures = pictures;
      _id = id;
      _enter();
    }
  }

  void _enter() =>
      ((PhotoSpot._spots[_pictures] ??= <int, List<RenderPhotoSpot>>{})[_id] ??=
              <RenderPhotoSpot>[])
          .add(this);

  void _leave() {
    final Map<int, List<RenderPhotoSpot>>? spots = PhotoSpot._spots[_pictures];
    final List<RenderPhotoSpot>? here = spots?[_id];
    here?.remove(this);
    if (here?.isEmpty ?? false) {
      spots!.remove(_id);
    }
  }

  @override
  void attach(PipelineOwner owner) {
    super.attach(owner);
    _enter();
  }

  @override
  void detach() {
    _leave();
    super.detach();
  }
}

/// Фото на все вікно, що виростає зі свого місця в чаті й туди ж згортається.
class PhotoZoom extends StatefulWidget {
  const PhotoZoom({
    required this.pictures,
    required this.id,
    required this.ratio,
    required this.leaves,
    required this.builder,
    super.key,
  });

  final Pictures pictures;

  /// Яке розгорнуто; `null` — жодного.
  final int? id;

  /// Ширина до висоти.
  final double ratio;

  /// Чи можна показати, як [id] згортається: стерте зникає одразу.
  final bool Function(int id) leaves;

  /// Шар на все вікно; саме фото він огортає в `fly`.
  final Widget Function(
    BuildContext context,
    Widget Function(Widget picture) fly,
  )
  builder;

  @override
  State<PhotoZoom> createState() => _PhotoZoomState();
}

class _PhotoZoomState extends State<PhotoZoom>
    with SingleTickerProviderStateMixin {
  late final AnimationController _place = AnimationController(
    vsync: this,
    duration: Times.zoom,
    value: 1,
  );
  final GlobalKey _shown = GlobalKey();
  Rect? _spot;
  Still? _still;
  double _ratio = 1;
  Timer? _limit;
  bool _moves = false;

  @override
  void initState() {
    super.initState();
    _ratio = widget.ratio;
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _moves = Motion.of(context).chat;
  }

  @override
  void didUpdateWidget(PhotoZoom old) {
    super.didUpdateWidget(old);
    final int? was = old.id;
    final int? now = widget.id;
    if (was == null && now != null) {
      _drop();
      _ratio = widget.ratio;
      _spot = PhotoSpot._of(widget.pictures, now);
      if (_moves && isWatched) {
        unawaited(_place.forward(from: 0));
      } else {
        _place.value = 1;
      }
    } else if (was != null && now == null) {
      _drop();
      if (!_moves || !isWatched || !widget.leaves(was)) {
        return;
      }
      _spot = PhotoSpot._of(widget.pictures, was);
      _still = switch (_shown.currentContext?.findRenderObject()) {
        final RenderStillBoundary shown => shown.takeStill(),
        _ => null,
      };
      if (_still != null) {
        unawaited(_place.reverse(from: 1));
        _limit = Timer(Times.zoom * 1.5, () => setState(_drop));
      }
    } else if (now != null) {
      // Погортали: згортатиметься вже інше.
      _ratio = widget.ratio;
    }
  }

  void _drop() {
    _limit?.cancel();
    _limit = null;
    _still?.dispose();
    _still = null;
  }

  @override
  void dispose() {
    _drop();
    _place.dispose();
    super.dispose();
  }

  Widget _fly(Widget? picture) => _Fly(
    place: _place,
    spot: _spot,
    ratio: _ratio,
    still: _still,
    child: picture == null ? null : StillBoundary(key: _shown, child: picture),
  );

  @override
  Widget build(BuildContext context) {
    if (widget.id != null) {
      return FadeTransition(
        // Тло темніє швидше, ніж доїжджає фото: інакше воно летіло б над чатом.
        opacity: CurvedAnimation(
          parent: _place,
          curve: const Interval(0, 0.7, curve: Curves.easeOut),
        ),
        child: widget.builder(context, _fly),
      );
    }
    return _still == null
        ? const SizedBox.shrink()
        : IgnorePointer(child: _fly(null));
  }
}

class _Fly extends SingleChildRenderObjectWidget {
  const _Fly({
    required this.place,
    required this.spot,
    required this.ratio,
    required this.still,
    required super.child,
  });

  final Animation<double> place;

  /// Місце на екрані; `null` — у чаті його не видно, тож лише проступає.
  final Rect? spot;
  final double ratio;
  final Still? still;

  @override
  RenderObject createRenderObject(BuildContext context) =>
      _RenderFly(place, spot, ratio, still);

  @override
  void updateRenderObject(
    BuildContext context,
    covariant _RenderFly renderObject,
  ) => renderObject
    ..spot = spot
    ..ratio = ratio
    ..still = still
    ..markNeedsPaint();
}

class _RenderFly extends RenderProxyBox {
  _RenderFly(this._place, this.spot, this.ratio, this.still);

  final Animation<double> _place;
  Rect? spot;
  double ratio;
  Still? still;
  final LayerHandle<OpacityLayer> _fade = LayerHandle<OpacityLayer>();

  @override
  bool get isRepaintBoundary => true;

  @override
  bool get alwaysNeedsCompositing => true;

  @override
  Size computeSizeForNoChild(BoxConstraints constraints) => constraints.biggest;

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
    void picture(PaintingContext context, Offset offset) {
      if (still case final Still still) {
        still.paint(context, offset);
      } else {
        super.paint(context, offset);
      }
    }

    if (t == 1) {
      _fade.layer = null;
      picture(context, offset);
      return;
    }
    final Rect whole = Offset.zero & size;
    final Rect? spot = this.spot;
    if (spot == null) {
      _fade.layer = context.pushOpacity(
        offset,
        (255 * t).round(),
        picture,
        oldLayer: _fade.layer,
      );
      return;
    }
    // Фото в чаті обрізане, а тут — ціле: поки летить, його вікно росте разом із ним.
    final Rect from = globalToLocal(spot.topLeft) & spot.size;
    final Rect fitted = Alignment.center.inscribe(
      applyBoxFit(BoxFit.contain, Size(ratio, 1), size).destination,
      whole,
    );
    final double least = fitted.isEmpty
        ? 1
        : (from.width / fitted.width) > (from.height / fitted.height)
        ? from.width / fitted.width
        : from.height / fitted.height;
    final double scale = least + (1 - least) * t;
    final Offset center = Offset.lerp(from.center, whole.center, t)!;
    context.pushClipRect(
      true,
      offset,
      Rect.lerp(from, whole, t)!,
      (PaintingContext context, Offset offset) => context.pushTransform(
        true,
        offset,
        Matrix4.identity()
          ..translateByDouble(center.dx, center.dy, 0, 1)
          ..scaleByDouble(scale, scale, 1, 1)
          ..translateByDouble(-whole.center.dx, -whole.center.dy, 0, 1),
        picture,
      ),
    );
  }

  @override
  void dispose() {
    _fade.layer = null;
    super.dispose();
  }
}
