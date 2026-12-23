import 'package:flutter/widgets.dart';

import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/app_icon.dart';

/// Чекає, дійшло чи прочитано. Про невдачу кажуть словами, а не знаком.
class DeliveryIcon extends StatelessWidget {
  const DeliveryIcon({
    required this.delivery,
    required this.read,
    required this.tone,
    this.inList = false,
    this.over = false,
    super.key,
  });

  final Delivery delivery;
  final bool read;
  final Tone tone;

  /// У рядку списку чатів, а не в бульбашці.
  final bool inList;

  /// Поверх картинки.
  final bool over;

  @override
  Widget build(BuildContext context) {
    if (delivery == Delivery.failed) {
      return const SizedBox.shrink();
    }
    final Look look = Look.of(context);
    final bool sent = delivery == Delivery.sent;
    return AppIconView(
      !sent
          ? AppIcon.sending
          : inList
          ? (read ? AppIcon.received : AppIcon.sent)
          : (read ? AppIcon.bubbleReceived : AppIcon.bubbleSent),
      color: look.color(
        over
            ? ColorRole.mediaFg
            : !inList
            ? ColorRole.bubbleState
            : sent
            ? ColorRole.listSent
            : ColorRole.listSending,
        tone,
      ),
    );
  }
}
