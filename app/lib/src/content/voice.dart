import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../chats/marks.dart';
import '../chats/voices.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/app_icon.dart';
import '../l10n/generated/app_localizations.dart';
import '../screens/chat_texts.dart';
import '../widgets/countdown.dart' show durationText;
import '../widgets/meta_text.dart';
import 'scene.dart';

/// Голосове: «грати», хвиля, якою можна мотати, і час. Самого звуку UI не має: грає його ядро.
BubbleContent voiceContent(BuildContext context, MessageScene scene) {
  final Marked caption = markedCaption(scene.message);
  return BubbleContent(
    block: ExcludeFocus(
      child: VoiceRow(
        chat: scene.chat,
        id: scene.message.id,
        voice: scene.message.file!.voice!,
        voices: scene.voices,
        tone: scene.tone,
        meta: caption.isEmpty ? scene.meta : null,
      ),
    ),
    text: caption,
    hasMeta: caption.isEmpty,
  );
}

class VoiceRow extends StatelessWidget {
  const VoiceRow({
    required this.chat,
    required this.id,
    required this.voice,
    required this.voices,
    this.tone = const Tone(),
    this.meta,
    super.key,
  });

  static const double _wave = 200;

  final int chat;
  final int id;
  final Voice voice;
  final VoiceShow voices;
  final Tone tone;

  /// Час і стан — у рядку тривалості; `null` — вони під підписом.
  final Widget? meta;

  /// Мілісекунд. Нульової тривалості не буває: інакше мотати було б нікуди.
  int get _length =>
      math.max(1, voice.seconds) * Duration.millisecondsPerSecond;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    return ListenableBuilder(
      listenable: voices,
      builder: (BuildContext context, _) {
        final bool on = voices.isOn(chat, id);
        final int at = math.min(voices.positionOf(chat, id), _length);
        final Widget time = _time(look, on: on, at: at);
        return Row(
          mainAxisSize: MainAxisSize.min,
          spacing: 12,
          children: <Widget>[
            PlayButton(
              on: on,
              waiting: voices.isWaiting(chat, id),
              tip: on ? l10n.voicePause : l10n.voicePlay,
              onPressed: () => voices.toggle(chat, id),
              tone: tone,
            ),
            Flexible(
              child: SizedBox(
                width: _wave,
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  spacing: 2,
                  children: <Widget>[
                    VoiceWave(
                      wave: voice.wave,
                      at: at,
                      length: _length,
                      tone: tone,
                      onSeek: (int at) => voices.seek(chat, id, at),
                    ),
                    if (meta case final Widget meta)
                      ExcludeSemantics(
                        child: Align(
                          alignment: Alignment.centerLeft,
                          child: MetaText(body: time, meta: meta),
                        ),
                      )
                    else
                      ExcludeSemantics(child: time),
                  ],
                ),
              ),
            ),
            _speedButton(context, look),
          ],
        );
      },
    );
  }

  /// `0:12`, а почате — `0:03 / 0:12`. Крапка — ще не прослухано.
  Widget _time(Look look, {required bool on, required int at}) {
    final String whole = durationText(voice.seconds);
    final String now = durationText(at ~/ Duration.millisecondsPerSecond);
    return Text.rich(
      TextSpan(
        text: on || at > 0 ? '$now / $whole' : whole,
        children: <InlineSpan>[
          if (voice.unheard)
            TextSpan(
              text: ' ●',
              style: TextStyle(color: look.color(ColorRole.bubbleFileBg, tone)),
            ),
        ],
      ),
      maxLines: 1,
      style: look.text(TextRole.body, ColorRole.bubbleDate, tone),
    );
  }

  Widget _speedButton(BuildContext context, Look look) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final String speed = l10n.voiceSpeed(voices.speed.times);
    return Tooltip(
      message: l10n.voiceSpeedChange,
      child: TextButton(
        onPressed: voices.nextSpeed,
        style: TextButton.styleFrom(
          foregroundColor: look.color(ColorRole.bubbleLink, tone),
          padding: EdgeInsets.zero,
          minimumSize: const Size(40, 32),
          tapTargetSize: MaterialTapTargetSize.shrinkWrap,
        ),
        child: Text(speed),
      ),
    );
  }
}

/// Кругла кнопка того, що звучить: «грати» чи «пауза», а доки звуку немає — ще й коло довкола.
class PlayButton extends StatelessWidget {
  const PlayButton({
    required this.on,
    required this.waiting,
    required this.tip,
    required this.onPressed,
    this.tone = const Tone(),
    super.key,
  });

  static const double _size = 44;

  final bool on;
  final bool waiting;
  final String tip;
  final VoidCallback onPressed;
  final Tone tone;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    final Color fg = look.color(ColorRole.bubbleFileFg, tone);
    return SizedBox.square(
      dimension: _size,
      child: DecoratedBox(
        decoration: BoxDecoration(
          color: look.color(ColorRole.bubbleFileBg, tone),
          shape: BoxShape.circle,
        ),
        child: Stack(
          alignment: Alignment.center,
          children: <Widget>[
            if (waiting)
              Positioned.fill(
                child: ExcludeSemantics(
                  child: Padding(
                    padding: const EdgeInsets.all(3),
                    child: CircularProgressIndicator(strokeWidth: 3, color: fg),
                  ),
                ),
              ),
            IconButton(
              onPressed: onPressed,
              tooltip: tip,
              padding: EdgeInsets.zero,
              icon: AppIconView(on ? AppIcon.pause : AppIcon.play, color: fg),
            ),
          ],
        ),
      ),
    );
  }
}

/// Хвиля голосового: натиснути чи потягнути — перейти до того місця.
class VoiceWave extends StatefulWidget {
  const VoiceWave({
    required this.wave,
    required this.at,
    required this.length,
    required this.onSeek,
    this.tone = const Tone(),
    super.key,
  });

  final List<int> wave;

  /// Місце й тривалість, мілісекунд.
  final int at;
  final int length;
  final ValueChanged<int> onSeek;
  final Tone tone;

  @override
  State<VoiceWave> createState() => _VoiceWaveState();
}

class _VoiceWaveState extends State<VoiceWave> {
  static const double _height = 24;

  /// Крок для зчитувача екрана.
  static const int _step = 5 * Duration.millisecondsPerSecond;

  /// Куди тягнуть, частка від 0 до 1: просимо лише те місце, де відпустили.
  double? _drag;

  double _shareAt(Offset place) =>
      (place.dx / context.size!.width).clamp(0, 1).toDouble();

  void _seek(double share) => widget.onSeek((share * widget.length).round());

  String _said(int at) => durationText(
    at.clamp(0, widget.length) ~/ Duration.millisecondsPerSecond,
  );

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    final int at = widget.at;
    return Semantics(
      container: true,
      slider: true,
      label: AppLocalizations.of(context).voicePlace,
      value: _said(at),
      increasedValue: _said(at + _step),
      decreasedValue: _said(at - _step),
      onIncrease: () => widget.onSeek(math.min(at + _step, widget.length)),
      onDecrease: () => widget.onSeek(math.max(at - _step, 0)),
      child: MouseRegion(
        cursor: SystemMouseCursors.click,
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          excludeFromSemantics: true,
          onTapUp: (TapUpDetails tap) => _seek(_shareAt(tap.localPosition)),
          onHorizontalDragUpdate: (DragUpdateDetails drag) =>
              setState(() => _drag = _shareAt(drag.localPosition)),
          onHorizontalDragCancel: () => setState(() => _drag = null),
          onHorizontalDragEnd: (_) {
            final double? share = _drag;
            setState(() => _drag = null);
            if (share != null) {
              _seek(share);
            }
          },
          child: CustomPaint(
            size: const Size(double.infinity, _height),
            painter: _WavePainter(
              wave: widget.wave,
              heard: _drag ?? at / widget.length,
              color: look.color(ColorRole.bubbleWave, widget.tone),
              heardColor: look.color(ColorRole.bubbleWaveActive, widget.tone),
            ),
          ),
        ),
      ),
    );
  }
}

class _WavePainter extends CustomPainter {
  const _WavePainter({
    required this.wave,
    required this.heard,
    required this.color,
    required this.heardColor,
  });

  static const double _bar = 2;
  static const double _gap = 1;

  /// І тиша — стовпчик: інакше не видно, де мотати.
  static const double _lowest = 3;

  final List<int> wave;

  /// Частка від 0 до 1.
  final double heard;
  final Color color;
  final Color heardColor;

  @override
  void paint(Canvas canvas, Size size) {
    final int bars = ((size.width + _gap) / (_bar + _gap)).floor();
    final Paint paint = Paint();
    for (int i = 0; i < bars; i++) {
      final double left = i * (_bar + _gap);
      final double height = math.max(
        _lowest,
        size.height * _levelOf(i, bars) / Voice.levelMax,
      );
      paint.color = (i + 0.5) / bars <= heard ? heardColor : color;
      canvas.drawRRect(
        RRect.fromRectAndRadius(
          Rect.fromLTWH(left, size.height - height, _bar, height),
          const Radius.circular(_bar / 2),
        ),
        paint,
      );
    }
  }

  /// Найгучніше зі своєї частки хвилі: стовпчиків на екрані менше, ніж прислав відправник.
  int _levelOf(int bar, int bars) {
    if (wave.isEmpty) {
      return 0;
    }
    final int from = bar * wave.length ~/ bars;
    final int to = math.max(from + 1, (bar + 1) * wave.length ~/ bars);
    return wave
        .sublist(from, math.min(to, wave.length))
        .fold(0, math.max)
        .clamp(0, Voice.levelMax);
  }

  @override
  bool shouldRepaint(_WavePainter old) =>
      old.heard != heard ||
      old.wave != wave ||
      old.color != color ||
      old.heardColor != heardColor;
}
