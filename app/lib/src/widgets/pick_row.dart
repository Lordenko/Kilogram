import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/app_icon.dart';

/// Рядок, який можна вибрати: доки вибирають, натиск на будь-яке місце перемикає його, а не робить
/// те, що під вказівником.
class PickRow extends StatelessWidget {
  const PickRow({
    required this.picked,
    required this.onPick,
    required this.child,
    super.key,
  });

  /// Місце під позначку.
  static const double _width = 34;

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
        Padding(
          padding: EdgeInsets.only(left: picked == null ? 0 : _width),
          child: child,
        ),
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
                    child: Align(
                      alignment: Alignment.bottomLeft,
                      child: Padding(
                        padding: const EdgeInsets.fromLTRB(10, 0, 0, 6),
                        child: PickedMark(on: picked),
                      ),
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

/// Кругла позначка: вибрано чи ні. Зчитувачу екрана про це каже рядок.
class PickedMark extends StatelessWidget {
  const PickedMark({required this.on, super.key});

  static const double size = 22;

  final bool on;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    return ExcludeSemantics(
      child: Container(
        width: size,
        height: size,
        decoration: BoxDecoration(
          shape: BoxShape.circle,
          color: look.color(on ? ColorRole.accentBg : ColorRole.serviceBg),
          border: Border.all(
            color: look.color(on ? ColorRole.accentFg : ColorRole.serviceFg),
            width: 1.5,
          ),
        ),
        child: on
            ? Center(
                child: AppIconView(
                  AppIcon.save,
                  color: look.color(ColorRole.accentFg),
                  size: 14,
                ),
              )
            : null,
      ),
    );
  }
}
