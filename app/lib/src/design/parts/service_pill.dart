import 'package:flutter/widgets.dart';

import '../generated.dart';
import '../look.dart';

/// Текст посередині чату, поверх тла: день, подія, «повідомлень ще немає».
class ServicePill extends StatelessWidget {
  const ServicePill(this.text, {super.key});

  final String text;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    return Center(
      heightFactor: 1,
      child: Container(
        margin: const EdgeInsets.symmetric(horizontal: 10, vertical: 4),
        padding: const EdgeInsets.fromLTRB(12, 3, 12, 4),
        decoration: BoxDecoration(
          color: look.color(ColorRole.serviceBg),
          borderRadius: BorderRadius.circular(
            look.metric(Metric.chatServiceRadius),
          ),
        ),
        child: Text(
          text,
          textAlign: TextAlign.center,
          style: look.text(TextRole.service, ColorRole.serviceFg),
        ),
      ),
    );
  }
}
