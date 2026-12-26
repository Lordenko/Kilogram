import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../calls/call_show.dart' show CallFrame;
import '../chats/recorder.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/app_icon.dart';
import '../l10n/generated/app_localizations.dart';

/// Те, що бачить камера, поки пишеться кружечок: саме те коло, яке побачить співрозмовник. Довкола —
/// скільки часу вже минуло.
class RoundLens extends StatelessWidget {
  const RoundLens({required this.recorder, this.small = false, super.key});

  static const double _side = 200;
  static const double _smallSide = 64;

  final Recorder recorder;
  final bool small;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    final CallFrame? frame = recorder.frame;
    return Semantics(
      image: true,
      label: AppLocalizations.of(context).callOwnCamera,
      child: SizedBox.square(
        dimension: small ? _smallSide : _side,
        child: CustomPaint(
          foregroundPainter: _TimePainter(
            part:
                recorder.at /
                (Recorder.roundSeconds * Duration.millisecondsPerSecond),
            color: look.color(ColorRole.accentBg),
          ),
          child: Padding(
            padding: const EdgeInsets.all(_TimePainter.width * 2),
            child: ClipOval(
              child: ColoredBox(
                color: look.color(ColorRole.windowBgOver),
                child: frame == null
                    ? const Center(child: AppIconView(AppIcon.recordRound))
                    // Себе людина звикла бачити як у дзеркалі; співрозмовник побачить, як є.
                    : Transform.flip(
                        flipX: true,
                        child: FittedBox(
                          fit: BoxFit.cover,
                          child: SizedBox(
                            width: frame.width.toDouble(),
                            height: frame.height.toDouble(),
                            child: Texture(textureId: frame.texture),
                          ),
                        ),
                      ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// Скільки минуло: дуга згори за стрілкою.
class _TimePainter extends CustomPainter {
  const _TimePainter({required this.part, required this.color});

  static const double width = 3;

  final double part;
  final Color color;

  @override
  void paint(Canvas canvas, Size size) => canvas.drawArc(
    (Offset.zero & size).deflate(width / 2),
    -math.pi / 2,
    math.min(part, 1) * 2 * math.pi,
    false,
    Paint()
      ..color = color
      ..style = PaintingStyle.stroke
      ..strokeCap = StrokeCap.round
      ..strokeWidth = width,
  );

  @override
  bool shouldRepaint(_TimePainter old) =>
      old.part != part || old.color != color;
}
