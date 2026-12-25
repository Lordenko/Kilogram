import 'package:flutter/gestures.dart';
import 'package:flutter/widgets.dart';

/// Те, що перетягують мишею. Дотиком той самий рядок гортають, а довгий дотик відкриває меню.
class MouseDrag<T extends Object> extends Draggable<T> {
  const MouseDrag({
    required super.data,
    required super.feedback,
    required super.child,
    super.childWhenDragging,
    super.maxSimultaneousDrags,
    super.key,
  }) : super(dragAnchorStrategy: pointerDragAnchorStrategy);

  @override
  MultiDragGestureRecognizer createRecognizer(
    GestureMultiDragStartCallback onStart,
  ) => _MouseDrag()..onStart = onStart;
}

class _MouseDrag extends MultiDragGestureRecognizer {
  _MouseDrag()
    : super(
        debugOwner: null,
        supportedDevices: const <PointerDeviceKind>{PointerDeviceKind.mouse},
        allowedButtonsFilter: (int buttons) => buttons == kPrimaryButton,
      );

  @override
  MultiDragPointerState createNewPointerState(PointerDownEvent event) =>
      _State(event.position, event.kind, gestureSettings);

  @override
  String get debugDescription => 'mouse drag';
}

class _State extends MultiDragPointerState {
  _State(super.initialPosition, super.kind, super.deviceGestureSettings);

  /// Рушій починав би тягнути вже з першого пікселя, і клац тремкою рукою не відкрив би чату.
  static const double _slop = 8;

  @override
  void checkForResolutionAfterMove() {
    if (pendingDelta!.distance > _slop) {
      resolve(GestureDisposition.accepted);
    }
  }

  @override
  void accepted(GestureMultiDragStartCallback starter) =>
      starter(initialPosition);
}
