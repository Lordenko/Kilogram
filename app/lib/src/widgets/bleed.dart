import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';

/// Дитина, що виходить за своє місце на [by] з кожного боку: картинка поверх полів бульбашки.
class Bleed extends SingleChildRenderObjectWidget {
  const Bleed({required this.by, required super.child, super.key});

  final EdgeInsets by;

  @override
  RenderObject createRenderObject(BuildContext context) => _RenderBleed(by);

  @override
  void updateRenderObject(BuildContext context, RenderObject renderObject) =>
      (renderObject as _RenderBleed).by = by;
}

class _RenderBleed extends RenderShiftedBox {
  _RenderBleed(this._by) : super(null);

  EdgeInsets _by;

  set by(EdgeInsets by) {
    if (by != _by) {
      _by = by;
      markNeedsLayout();
    }
  }

  @override
  void performLayout() {
    final RenderBox child = this.child!
      ..layout(
        BoxConstraints(maxWidth: constraints.maxWidth + _by.horizontal),
        parentUsesSize: true,
      );
    (child.parentData! as BoxParentData).offset = -_by.topLeft;
    size = constraints.constrain(
      Size(
        math.max(0, child.size.width - _by.horizontal),
        math.max(0, child.size.height - _by.vertical),
      ),
    );
  }

  @override
  double computeMinIntrinsicWidth(double height) =>
      math.max(0, super.computeMinIntrinsicWidth(height) - _by.horizontal);

  @override
  double computeMaxIntrinsicWidth(double height) =>
      math.max(0, super.computeMaxIntrinsicWidth(height) - _by.horizontal);
}
