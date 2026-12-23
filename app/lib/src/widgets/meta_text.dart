import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';

/// Місця в [MetaText].
enum MetaSlot { body, meta }

/// Текст, у кінець останнього рядка якого стають час і стан, якщо влізуть; якщо ні — під ним.
/// Останній рядок справа наліво місця праворуч не має, тож там час завжди нижче.
class MetaText
    extends SlottedMultiChildRenderObjectWidget<MetaSlot, RenderBox> {
  const MetaText({required this.body, required this.meta, super.key});

  /// Один абзац.
  final Widget body;
  final Widget meta;

  @override
  Iterable<MetaSlot> get slots => MetaSlot.values;

  @override
  Widget childForSlot(MetaSlot slot) => switch (slot) {
    MetaSlot.body => body,
    MetaSlot.meta => meta,
  };

  @override
  SlottedContainerRenderObjectMixin<MetaSlot, RenderBox> createRenderObject(
    BuildContext context,
  ) => _RenderMetaText();
}

class _RenderMetaText extends RenderBox
    with SlottedContainerRenderObjectMixin<MetaSlot, RenderBox> {
  /// Проміжок між словом і часом.
  static const double _space = 12;

  /// Час заходить у поле бульбашки, як у зразка.
  static const Offset _shift = Offset(2, 5);

  /// Останній рядок довший за це число знаків не буває.
  static const int _lineChars = 300;

  RenderBox get _body => childForSlot(MetaSlot.body)!;
  RenderBox get _meta => childForSlot(MetaSlot.meta)!;

  /// Перший раз — ще порожній: дітей кладуть уже після під'єднання.
  @override
  Iterable<RenderBox> get children => <RenderBox>[
    ?childForSlot(MetaSlot.body),
    ?childForSlot(MetaSlot.meta),
  ];

  static RenderParagraph? _paragraphIn(RenderObject at) {
    if (at is RenderParagraph) {
      return at;
    }
    RenderParagraph? found;
    at.visitChildren((RenderObject child) => found ??= _paragraphIn(child));
    return found;
  }

  /// Де кінчається останній рядок; `null` — праворуч від нього місця немає.
  double? _lastLine() {
    final RenderParagraph? paragraph = _paragraphIn(_body);
    if (paragraph == null || paragraph.didExceedMaxLines) {
      return null;
    }
    final int end = paragraph.text.toPlainText().length;
    if (end == 0) {
      return 0;
    }
    final List<TextBox> boxes = paragraph.getBoxesForSelection(
      TextSelection(
        baseOffset: math.max(0, end - _lineChars),
        extentOffset: end,
      ),
    );
    if (boxes.isEmpty) {
      return null;
    }
    final TextBox last = boxes.last;
    if (last.direction == TextDirection.rtl) {
      return null;
    }
    final double middle = (last.top + last.bottom) / 2;
    return boxes
        .where((TextBox box) => box.top < middle && box.bottom > middle)
        .map((TextBox box) => box.right)
        .reduce(math.max);
  }

  @override
  void performLayout() {
    final BoxConstraints loose = BoxConstraints(maxWidth: constraints.maxWidth);
    final Size body = (_body..layout(loose, parentUsesSize: true)).size;
    final Size meta = (_meta..layout(loose, parentUsesSize: true)).size;
    final double? last = _lastLine();
    final double beside = (last ?? 0) + _space + meta.width - _shift.dx;
    final bool fits = last != null && beside <= constraints.maxWidth;
    size = constraints.constrain(
      Size(
        math.max(body.width, fits ? beside : meta.width - _shift.dx),
        fits
            ? math.max(body.height, meta.height - _shift.dy)
            : body.height + meta.height - _shift.dy,
      ),
    );
    _place(_body, Offset.zero);
    _place(
      _meta,
      Offset(
        size.width + _shift.dx - meta.width,
        size.height + _shift.dy - meta.height,
      ),
    );
  }

  static void _place(RenderBox child, Offset offset) =>
      (child.parentData! as BoxParentData).offset = offset;

  @override
  double computeMinIntrinsicWidth(double height) => math.max(
    _body.getMinIntrinsicWidth(height),
    _meta.getMinIntrinsicWidth(height),
  );

  @override
  double computeMaxIntrinsicWidth(double height) =>
      _body.getMaxIntrinsicWidth(height) +
      _space +
      _meta.getMaxIntrinsicWidth(height) -
      _shift.dx;

  @override
  void paint(PaintingContext context, Offset offset) {
    for (final RenderBox child in children) {
      context.paintChild(
        child,
        offset + (child.parentData! as BoxParentData).offset,
      );
    }
  }

  @override
  bool hitTestChildren(BoxHitTestResult result, {required Offset position}) =>
      _body.hitTest(result, position: position);
}
