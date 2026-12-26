import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';

/// Останній кадр того, чого на екрані вже немає: шари, які рушій намалював востаннє. Не картинка й
/// не віджет: пікселів у Dart немає, а стану, що міг би жити далі, — теж (`ARCHITECTURE.md` §1.20).
///
/// Доки його тримають, у пам'яті й текст, і картинки з того кадру: хто взяв, той мусить і
/// відпустити — за таймером, бо в згорнутому вікні кадрів немає.
class Still {
  Still._(ContainerLayer layer, this.size)
    : _layer = LayerHandle<OffsetLayer>(layer as OffsetLayer);

  final LayerHandle<OffsetLayer> _layer;
  final Size size;

  bool get isGone => _layer.layer == null;

  void paint(PaintingContext context, Offset offset) {
    if (_layer.layer case final OffsetLayer layer) {
      layer.offset = offset;
      context.addLayer(layer);
    }
  }

  void dispose() {
    // Батько тримав би його до наступного кадру, а той може й не настати.
    _layer.layer?.remove();
    _layer.layer = null;
  }
}

/// Рендер, у якого можна забрати останній кадр.
mixin StillSource on RenderProxyBox {
  @override
  bool get isRepaintBoundary => true;

  /// Забирає намальоване; сам він намалюється наново. `null` — ще не малювали.
  Still? takeStill() {
    final ContainerLayer? own = layer;
    if (own == null || own.firstChild == null || !hasSize) {
      return null;
    }
    final OffsetLayer still = OffsetLayer();
    Layer? next = own.firstChild;
    while (next != null) {
      final Layer child = next;
      next = child.nextSibling;
      // Без власного посилання шар, який відпустив батько, знищився б.
      final LayerHandle<Layer> held = LayerHandle<Layer>(child);
      child.remove();
      still.append(child);
      held.layer = null;
    }
    markNeedsPaint();
    return Still._(still, size);
  }
}

/// Межа малювання, з якої можна забрати останній кадр.
class StillBoundary extends SingleChildRenderObjectWidget {
  const StillBoundary({required super.child, super.key});

  @override
  RenderStillBoundary createRenderObject(BuildContext context) =>
      RenderStillBoundary();
}

class RenderStillBoundary extends RenderProxyBox with StillSource {}
