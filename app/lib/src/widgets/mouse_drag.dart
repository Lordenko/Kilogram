import 'package:flutter/gestures.dart';
import 'package:flutter/widgets.dart';

/// Рушій починав би тягнути мишею вже з першого пікселя, і клац тремкою рукою не відкрив би чату.
const double mouseSlop = 8;

/// Те, що перетягують мишею. Дотиком той самий рядок гортають, а довгий дотик відкриває меню.
class MouseDrag<T extends Object> extends Draggable<T> {
  const MouseDrag({
    required super.data,
    required super.feedback,
    required super.child,
    super.childWhenDragging,
    super.maxSimultaneousDrags,
    super.affinity,
    super.key,
  }) : super(dragAnchorStrategy: pointerDragAnchorStrategy);

  @override
  MultiDragGestureRecognizer createRecognizer(
    GestureMultiDragStartCallback onStart,
  ) => _MouseDrag(affinity)..onStart = onStart;
}

class _MouseDrag extends MultiDragGestureRecognizer {
  _MouseDrag(this._axis)
    : super(
        debugOwner: null,
        supportedDevices: const <PointerDeviceKind>{PointerDeviceKind.mouse},
        allowedButtonsFilter: (int buttons) => buttons == kPrimaryButton,
      );

  /// Куди треба повести, щоб потягнути; `null` — будь-куди.
  final Axis? _axis;

  @override
  MultiDragPointerState createNewPointerState(PointerDownEvent event) =>
      _State(event.position, event.kind, gestureSettings, _axis);

  @override
  String get debugDescription => 'mouse drag';
}

class _State extends MultiDragPointerState {
  _State(
    super.initialPosition,
    super.kind,
    super.deviceGestureSettings,
    this._axis,
  );

  final Axis? _axis;

  @override
  void checkForResolutionAfterMove() {
    final Offset moved = pendingDelta!;
    final double far = switch (_axis) {
      Axis.horizontal => moved.dx.abs(),
      Axis.vertical => moved.dy.abs(),
      null => moved.distance,
    };
    if (far > mouseSlop) {
      resolve(GestureDisposition.accepted);
    }
  }

  @override
  void accepted(GestureMultiDragStartCallback starter) =>
      starter(initialPosition);
}
