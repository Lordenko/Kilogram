import 'package:flutter/widgets.dart';

/// Каже раз, коли дитину видно цілою: показ реклами рахується саме так (`api/sponsored-messages`).
class WholeSeen extends StatefulWidget {
  const WholeSeen({required this.onSeen, required this.child, super.key});

  final VoidCallback onSeen;
  final Widget child;

  @override
  State<WholeSeen> createState() => _WholeSeenState();
}

class _WholeSeenState extends State<WholeSeen> {
  /// Похибка округлення.
  static const double _slack = 1;

  ScrollPosition? _scroll;
  late final AppLifecycleListener _lifecycle;
  bool _shown = true;
  bool _told = false;
  bool _scheduled = false;

  @override
  void initState() {
    super.initState();
    _lifecycle = AppLifecycleListener(onStateChange: (_) => _look());
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final ScrollPosition? scroll = Scrollable.maybeOf(context)?.position;
    if (!identical(scroll, _scroll)) {
      _scroll?.removeListener(_later);
      _scroll = scroll?..addListener(_later);
    }
    _shown = Visibility.of(context);
    // Інший розмір вікна — інше місце.
    MediaQuery.sizeOf(context);
  }

  @override
  void dispose() {
    _scroll?.removeListener(_later);
    _lifecycle.dispose();
    super.dispose();
  }

  /// Після кадру: до нього все ще на старих місцях.
  void _later() {
    if (!_told && !_scheduled) {
      _scheduled = true;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        _scheduled = false;
        _look();
      });
    }
  }

  void _look() {
    if (_told ||
        !mounted ||
        !_shown ||
        WidgetsBinding.instance.lifecycleState != AppLifecycleState.resumed) {
      return;
    }
    final RenderObject? box = context.findRenderObject();
    final RenderObject? frame = Scrollable.maybeOf(context)?.context
        .findRenderObject();
    if (box is! RenderBox || !box.attached || !box.hasSize) {
      return;
    }
    final double height = frame is RenderBox
        ? frame.size.height
        : MediaQuery.sizeOf(context).height;
    final double top = box.localToGlobal(Offset.zero, ancestor: frame).dy;
    final double bottom = top + box.size.height;
    // Вище за саме вікно видно лише частинами: досить дійти до кінця.
    final bool begins = top >= -_slack || box.size.height > height;
    if (begins && bottom > 0 && bottom <= height + _slack) {
      _told = true;
      widget.onSeen();
    }
  }

  @override
  Widget build(BuildContext context) {
    _later();
    return widget.child;
  }
}
