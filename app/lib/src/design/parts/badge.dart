import 'package:flutter/widgets.dart';

import '../generated.dart';
import '../look.dart';
import 'app_icon.dart';

/// Лічильник непрочитаного; без числа — «позначено непрочитаним».
class CountBadge extends StatelessWidget {
  const CountBadge({
    required this.count,
    this.muted = false,
    this.tone = const Tone(),
    super.key,
  });

  static const double height = 19;
  static const double _padding = 5;

  final int count;

  /// Чат без звуку.
  final bool muted;
  final Tone tone;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    return Container(
      height: height,
      constraints: const BoxConstraints(minWidth: height),
      padding: const EdgeInsets.symmetric(horizontal: _padding),
      decoration: BoxDecoration(
        color: look.color(
          muted ? ColorRole.listUnreadMutedBg : ColorRole.listUnreadBg,
          tone,
        ),
        borderRadius: BorderRadius.circular(height / 2),
      ),
      // `widthFactor`: інакше `Center` розтягнув би позначку на весь рядок.
      child: Center(
        widthFactor: 1,
        child: count == 0
            ? null
            : Text(
                count.toString(),
                textScaler: TextScaler.noScaling,
                style: look.text(TextRole.badge, ColorRole.listUnreadFg, tone),
              ),
      ),
    );
  }
}

/// Згадка чи реакція на своє, якої людина ще не бачила: завжди помітна, хоч би й чат без звуку.
class StirBadge extends StatelessWidget {
  const StirBadge({required this.icon, this.tone = const Tone(), super.key});

  final AppIcon icon;
  final Tone tone;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    return Container(
      width: CountBadge.height,
      height: CountBadge.height,
      decoration: BoxDecoration(
        color: look.color(ColorRole.listUnreadBg, tone),
        shape: BoxShape.circle,
      ),
      child: Center(
        child: AppIconView(
          icon,
          color: look.color(ColorRole.listUnreadFg, tone),
          size: 13,
        ),
      ),
    );
  }
}
