import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

import '../design/generated.dart';
import '../design/look.dart';

/// Рядок, який можна вибрати: доки вибирають, натиск на будь-яке місце перемикає його, а не робить
/// те, що під вказівником. Саму позначку малює `PickSlot`.
class PickRow extends StatelessWidget {
  const PickRow({
    required this.picked,
    required this.onPick,
    required this.child,
    super.key,
  });

  /// `null` — зараз не вибирають.
  final bool? picked;

  /// `range` — натиснуто із Shift: вибрати все до останнього вибраного.
  final void Function({required bool range}) onPick;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final bool? picked = this.picked;
    void pick() => onPick(range: HardwareKeyboard.instance.isShiftPressed);
    // Дерево те саме і з вибором, і без нього: інакше відкрите в повідомленні закрилось би.
    return Stack(
      fit: StackFit.passthrough,
      children: <Widget>[
        child,
        if (picked != null)
          Positioned.fill(
            child: Semantics(
              checked: picked,
              onTap: pick,
              child: MouseRegion(
                cursor: SystemMouseCursors.click,
                child: GestureDetector(
                  behavior: HitTestBehavior.opaque,
                  excludeFromSemantics: true,
                  onTap: pick,
                  child: DecoratedBox(
                    decoration: BoxDecoration(
                      color: picked
                          ? Look.of(context).color(ColorRole.select)
                          : null,
                    ),
                  ),
                ),
              ),
            ),
          ),
      ],
    );
  }
}
