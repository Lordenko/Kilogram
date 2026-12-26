import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';

/// Розмиває [child]. Живе вікно, а не його знімок: копії кадру з чужим текстом немає ніде
/// (`ARCHITECTURE.md` §1.21).
class Haze extends SingleChildRenderObjectWidget {
  const Haze({
    required this.place,
    required this.shade,
    required Widget super.child,
    super.key,
  });

  /// 0 — усе чітке.
  final Animation<double> place;

  /// Колір поверх розмитого.
  final Color shade;

  @override
  RenderHaze createRenderObject(BuildContext context) =>
      RenderHaze(place, shade);

  @override
  void updateRenderObject(BuildContext context, RenderHaze renderObject) =>
      renderObject.shade = shade;
}

/// Розмиває свій вміст, а не те, що під ним (`BackdropFilter`): рушій не читає намальованого назад,
/// і на OpenGL це помітно дешевше.
class RenderHaze extends RenderProxyBox {
  RenderHaze(this._place, this._shade);

  /// Літер уже не прочитати, а де що стояло, ще видно.
  static const double _most = 12;

  final Animation<double> _place;
  final LayerHandle<ClipRectLayer> _clip = LayerHandle<ClipRectLayer>();
  final LayerHandle<ImageFilterLayer> _blur = LayerHandle<ImageFilterLayer>();
  Color _shade;

  set shade(Color shade) {
    if (shade != _shade) {
      _shade = shade;
      markNeedsPaint();
    }
  }

  /// Розмиття міняється щокадру, а намальоване під ним лишається тим самим.
  @override
  bool get isRepaintBoundary => true;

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
    if (t == 0) {
      _clip.layer = null;
      _blur.layer = null;
      super.paint(context, offset);
      return;
    }
    // Розмите ширше за чітке, і без межі залізло б на рядок дзвінка над чатами.
    _clip.layer = context.pushClipRect(true, offset, Offset.zero & size, (
      PaintingContext context,
      Offset offset,
    ) {
      final ImageFilterLayer blur = _blur.layer ??= ImageFilterLayer();
      blur.imageFilter = ui.ImageFilter.blur(
        sigmaX: _most * t,
        sigmaY: _most * t,
        tileMode: TileMode.clamp,
      );
      context
        ..pushLayer(blur, super.paint, offset)
        ..canvas.drawRect(
          offset & size,
          Paint()..color = _shade.withValues(alpha: _shade.a * t),
        );
    }, oldLayer: _clip.layer);
  }

  @override
  void dispose() {
    _clip.layer = null;
    _blur.layer = null;
    super.dispose();
  }
}

/// З чого складено піднятий рядок.
enum LiftPart { row, above, below }

/// Де рядок стоїть у чаті; місця — від кута самого шару.
@immutable
class LiftHome {
  const LiftHome({
    required this.row,
    required this.body,
    required this.area,
    required this.side,
  });

  final Rect row;

  /// Сама бульбашка — від кута рядка.
  final Rect body;

  /// Частина вікна, у якій рядок видно.
  final Rect area;

  /// До котрого краю бульбашки тулиться решта: −1 — до лівого, 1 — до правого.
  final double side;
}

/// Рядок, піднятий зі списку: над ним — одне, під ним — інше, і видно всі троє. Вищий за вікно
/// дістає стільки місця, скільки лишилось, і гортається в ньому.
///
/// Розкладено одразу начисто, а рух лише малює: рядок їде зі свого місця, решта проступає.
class Lift extends SlottedMultiChildRenderObjectWidget<LiftPart, RenderBox> {
  const Lift({
    required this.place,
    required this.home,
    required this.topNow,
    required this.scrolled,
    required this.onRoom,
    required this.row,
    required this.above,
    required this.below,
    super.key,
  });

  final Animation<double> place;
  final LiftHome home;

  /// Верх рядка у вікні зараз: поки він піднятий, список міг посунутись. `null` — у списку його не
  /// видно.
  final double? Function() topNow;

  /// Наскільки прогорнуто піднятий рядок.
  final double Function() scrolled;

  /// Місце для рядка вже відоме, а самого рядка ще не розкладено: де воно починається і чи стане
  /// він туди цілим, без гортання.
  final void Function(double top, {required bool isWhole}) onRoom;
  final Widget row;
  final Widget? above;
  final Widget below;

  @override
  Iterable<LiftPart> get slots => LiftPart.values;

  @override
  Widget? childForSlot(LiftPart slot) => switch (slot) {
    LiftPart.row => row,
    LiftPart.above => above,
    LiftPart.below => below,
  };

  @override
  SlottedContainerRenderObjectMixin<LiftPart, RenderBox> createRenderObject(
    BuildContext context,
  ) => RenderLift(place, home, topNow, scrolled, onRoom);

  @override
  void updateRenderObject(BuildContext context, RenderLift renderObject) =>
      renderObject
        ..topNow = topNow
        ..scrolled = scrolled
        ..onRoom = onRoom
        ..home = home;
}

class RenderLift extends RenderBox
    with SlottedContainerRenderObjectMixin<LiftPart, RenderBox> {
  RenderLift(this._place, this._home, this.topNow, this.scrolled, this.onRoom);

  /// Поле від краю вікна й проміжок між частинами.
  static const double _margin = 10;
  static const double _gap = 6;

  /// Ширша за це частина відірвалась би від бульбашки.
  static const double _widest = 380;

  /// Скільки місця рядок має завжди, хоч би яким довгим було меню.
  static const double _share = 0.4;

  final Animation<double> _place;
  LiftHome _home;
  double? Function() topNow;
  double Function() scrolled;
  void Function(double top, {required bool isWhole}) onRoom;

  final LayerHandle<ClipRectLayer> _clip = LayerHandle<ClipRectLayer>();
  final Map<LiftPart, LayerHandle<OpacityLayer>> _fades =
      <LiftPart, LayerHandle<OpacityLayer>>{
        for (final LiftPart part in LiftPart.values)
          part: LayerHandle<OpacityLayer>(),
      };

  set home(LiftHome home) {
    if (home != _home) {
      _home = home;
      markNeedsLayout();
    }
  }

  @override
  bool get isRepaintBoundary => true;

  @override
  bool get alwaysNeedsCompositing => true;

  @override
  bool get sizedByParent => true;

  @override
  Size computeDryLayout(BoxConstraints constraints) => constraints.biggest;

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

  static Offset _at(RenderBox child) =>
      (child.parentData! as BoxParentData).offset;

  void _put(RenderBox child, double top) {
    final double left = _home.row.left + _home.body.left;
    final double free = _home.body.width - child.size.width;
    (child.parentData! as BoxParentData).offset = Offset(
      (left + free * (_home.side + 1) / 2).clamp(
        _margin,
        math.max(_margin, size.width - _margin - child.size.width),
      ),
      top,
    );
  }

  @override
  void performLayout() {
    final RenderBox row = childForSlot(LiftPart.row)!;
    final RenderBox? above = childForSlot(LiftPart.above);
    final RenderBox below = childForSlot(LiftPart.below)!;
    final double width = math.max(
      0,
      math.min(_widest, size.width - 2 * _margin),
    );
    above?.layout(BoxConstraints(maxWidth: width), parentUsesSize: true);
    final double top = _margin + (above == null ? 0 : above.size.height + _gap);
    final double free = math.max(0, size.height - top - _margin);
    // Висота та сама, що й у списку: ширина в них одна.
    final double least = math.min(_home.row.height, free * _share);
    below.layout(
      BoxConstraints(
        maxWidth: width,
        maxHeight: math.max(0, free - least - _gap),
      ),
      parentUsesSize: true,
    );
    final double most = math.max(0, free - below.size.height - _gap);
    onRoom(top, isWhole: _home.row.height <= most + 0.5);
    row.layout(
      BoxConstraints(
        minWidth: _home.row.width,
        maxWidth: _home.row.width,
        maxHeight: most,
      ),
      parentUsesSize: true,
    );
    final double at = _home.row.top.clamp(
      top,
      math.max(top, top + most - row.size.height),
    );
    (row.parentData! as BoxParentData).offset = Offset(_home.row.left, at);
    if (above != null) {
      _put(above, at - _gap - above.size.height);
    }
    _put(below, at + row.size.height + _gap);
  }

  /// Порожнє обабіч бульбашки — вже не вона: клац туди закриває шар.
  @override
  bool hitTestChildren(BoxHitTestResult result, {required Offset position}) {
    for (final LiftPart part in LiftPart.values.reversed) {
      final RenderBox? child = childForSlot(part);
      if (child == null) {
        continue;
      }
      final Offset at = position - _at(child);
      if (part == LiftPart.row &&
          !_home.body.contains(at + Offset(0, scrolled()))) {
        continue;
      }
      if (result.addWithPaintOffset(
        offset: _at(child),
        position: position,
        hitTest: (BoxHitTestResult result, Offset at) =>
            child.hitTest(result, position: at),
      )) {
        return true;
      }
    }
    return false;
  }

  @override
  void paint(PaintingContext context, Offset offset) {
    final double t = Curves.easeOutCubic.transform(_place.value);
    _paintRow(context, offset, t);
    _paintAside(context, offset, t, LiftPart.above);
    _paintAside(context, offset, t, LiftPart.below);
  }

  void _paintRow(PaintingContext context, Offset offset, double t) {
    final RenderBox row = childForSlot(LiftPart.row)!;
    final Offset at = _at(row);
    if (t == 1) {
      _clip.layer = null;
      _fades[LiftPart.row]!.layer = null;
      context.paintChild(row, offset + at);
      return;
    }
    final double? top = topNow();
    if (top == null) {
      // Вертатись нема куди.
      _clip.layer = null;
      _fades[LiftPart.row]!.layer = context.pushOpacity(
        offset + at,
        (255 * t).round(),
        (PaintingContext context, Offset offset) =>
            context.paintChild(row, offset),
        oldLayer: _fades[LiftPart.row]!.layer,
      );
      return;
    }
    _fades[LiftPart.row]!.layer = null;
    // У списку рядок обрізає край чату: поки їде, вікно росте разом із ним.
    _clip.layer = context.pushClipRect(
      true,
      offset,
      Rect.lerp(_home.area, Offset.zero & size, t)!,
      (PaintingContext context, Offset offset) => context.paintChild(
        row,
        offset + at + Offset(0, (top + scrolled() - at.dy) * (1 - t)),
      ),
      oldLayer: _clip.layer,
    );
  }

  /// Росте від краю, яким тулиться до бульбашки.
  void _paintAside(
    PaintingContext context,
    Offset offset,
    double t,
    LiftPart part,
  ) {
    final RenderBox? child = childForSlot(part);
    final LayerHandle<OpacityLayer> fade = _fades[part]!;
    if (child == null || child.size.isEmpty) {
      fade.layer = null;
      return;
    }
    final Offset at = offset + _at(child);
    if (t == 1) {
      fade.layer = null;
      context.paintChild(child, at);
      return;
    }
    final double scale = 0.9 + 0.1 * t;
    final Offset fixed = Alignment(
      _home.side,
      part == LiftPart.above ? 1 : -1,
    ).alongSize(child.size);
    fade.layer = context.pushOpacity(
      at,
      (255 * t).round(),
      (PaintingContext context, Offset offset) => context.pushTransform(
        true,
        offset,
        Matrix4.translationValues(fixed.dx, fixed.dy, 0)
          ..scaleByDouble(scale, scale, 1, 1)
          ..translateByDouble(-fixed.dx, -fixed.dy, 0, 1),
        (PaintingContext context, Offset offset) =>
            context.paintChild(child, offset),
      ),
      oldLayer: fade.layer,
    );
  }

  @override
  void dispose() {
    _clip.layer = null;
    for (final LayerHandle<OpacityLayer> fade in _fades.values) {
      fade.layer = null;
    }
    super.dispose();
  }
}
