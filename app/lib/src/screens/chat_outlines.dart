import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/widgets.dart';

import '../design/generated.dart';
import '../design/look.dart';
import '../l10n/generated/app_localizations.dart';

/// Обриси бульбашок, доки чат вантажиться (F444), — від низу, як стоятимуть самі повідомлення.
///
/// З'являються не одразу: чат із бази відкривається за один-два кадри, і обриси на цю мить лише
/// блимнули б.
class ChatOutlines extends StatefulWidget {
  const ChatOutlines({super.key});

  static const Duration delay = Duration(milliseconds: 150);
  static const Duration _fade = Duration(milliseconds: 200);

  @override
  State<ChatOutlines> createState() => _ChatOutlinesState();
}

class _ChatOutlinesState extends State<ChatOutlines> {
  bool _shown = false;
  late final Timer _wait;

  @override
  void initState() {
    super.initState();
    _wait = Timer(ChatOutlines.delay, () => setState(() => _shown = true));
  }

  @override
  void dispose() {
    _wait.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => Semantics(
    label: AppLocalizations.of(context).chatLoading,
    liveRegion: true,
    child: AnimatedOpacity(
      opacity: _shown ? 1 : 0,
      duration: MediaQuery.disableAnimationsOf(context)
          ? Duration.zero
          : ChatOutlines._fade,
      child: CustomPaint(
        painter: _Bubbles(Look.of(context)),
        size: Size.infinite,
      ),
    ),
  );
}

class _Bubbles extends CustomPainter {
  _Bubbles(this.look);

  /// Обрис блідіший за справжню бульбашку: за неї його прийняти не можна.
  static const int _alpha = 110;

  /// Частка найбільшої ширини, рядків тексту, своє — і так по колу знизу вгору.
  static const List<(double, int, bool)> _rows = <(double, int, bool)>[
    (0.55, 1, true),
    (0.8, 3, false),
    (0.4, 1, false),
    (0.7, 2, true),
    (0.6, 2, false),
    (0.35, 1, true),
    (0.9, 4, false),
  ];

  static const double _line = 20;

  final Look look;

  @override
  void paint(Canvas canvas, Size size) {
    final double near = look.metric(Metric.bubbleMarginNear);
    final double gap = look.metric(Metric.bubbleGap);
    final double inside = 2 * look.metric(Metric.bubblePaddingY);
    final Radius radius = Radius.circular(look.metric(Metric.bubbleRadius));
    final double widest = math.min(
      look.metric(Metric.bubbleMaxWidth),
      size.width - 2 * near,
    );
    if (widest <= 0) {
      return;
    }
    double bottom = size.height - gap;
    for (int i = 0; bottom > 0; i++) {
      final (double share, int lines, bool out) = _rows[i % _rows.length];
      final double width = widest * share;
      final double height = lines * _line + inside;
      canvas.drawRRect(
        RRect.fromRectAndRadius(
          Rect.fromLTWH(
            out ? size.width - near - width : near,
            bottom - height,
            width,
            height,
          ),
          radius,
        ),
        Paint()
          ..color = look
              .color(ColorRole.bubbleBg, Tone(out: out))
              .withAlpha(_alpha),
      );
      bottom -= height + gap;
    }
  }

  @override
  bool shouldRepaint(_Bubbles old) => old.look != look;
}
