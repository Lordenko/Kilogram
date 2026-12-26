import 'package:material_ui/material_ui.dart';

import '../calls/call_show.dart';
import '../core/core_client.dart';
import '../design/parts/avatar.dart';
import '../l10n/generated/app_localizations.dart';
import '../motion/activity.dart';
import '../motion/motion.dart';
import '../widgets/countdown.dart' show durationText;
import '../widgets/window_layer.dart';

const Color _hangUp = Color(0xFFC62828);
const Color _answer = Color(0xFF2E7D32);

/// Дзвінок на все вікно. Згорнутий лишається рядком угорі ([CallBar]), тож чати доступні й під час
/// розмови.
class CallView extends StatelessWidget {
  const CallView({required this.calls, this.photoOf, super.key});

  final CallShow calls;

  /// Яке фото в чату; `null` — чатів немає.
  final int Function(int chat)? photoOf;

  static const double _gap = 12;
  static const double _ownWidth = 160;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: calls,
    builder: (BuildContext context, Widget? _) {
      final Call? call = calls.call;
      return call == null || !calls.isExpanded
          ? const SizedBox.shrink()
          : _layer(context, call);
    },
  );

  Widget _layer(BuildContext context, Call call) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    return WindowLayer(
      label: l10n.callTitle,
      closeLabel: l10n.callCollapse,
      closeIcon: Icons.close_fullscreen,
      onClose: calls.collapse,
      child: Column(
        children: <Widget>[
          Expanded(child: _picture(l10n, call)),
          Padding(
            padding: const EdgeInsets.all(_gap),
            child: CallButtons(calls: calls, call: call),
          ),
        ],
      ),
    );
  }

  Widget _picture(AppLocalizations l10n, Call call) {
    final CallFrame? theirs = calls.theirs;
    final CallFrame? ours = calls.ours;
    final List<String> notes = _troubles(l10n, call);
    final Widget? trouble = notes.isEmpty
        ? null
        : Padding(
            padding: EdgeInsets.fromLTRB(
              _gap,
              0,
              _gap + (ours == null ? 0 : _ownWidth + _gap),
              _gap,
            ),
            child: Center(
              heightFactor: 1,
              child: _shade(
                Text(notes.join('\n'), textAlign: TextAlign.center),
              ),
            ),
          );
    return Stack(
      children: <Widget>[
        if (theirs != null)
          Positioned.fill(child: FittedBox(child: _frame(theirs)))
        else
          Positioned.fill(
            // Попередження — під текстом, а не поверх нього: там звіряють емодзі. Бере воно лише
            // стільки, скільки треба: порівну поділене вікно обрізало б емодзі навпіл.
            child: LayoutBuilder(
              builder: (BuildContext context, BoxConstraints box) => Column(
                children: <Widget>[
                  Expanded(
                    child: _Person(
                      calls: calls,
                      call: call,
                      photo: photoOf?.call(call.chat) ?? 0,
                    ),
                  ),
                  if (trouble != null)
                    ConstrainedBox(
                      constraints: BoxConstraints(maxHeight: box.maxHeight / 2),
                      child: SingleChildScrollView(child: trouble),
                    ),
                ],
              ),
            ),
          ),
        // Поверх відео — рядком, інакше імені не було б видно зовсім.
        if (theirs != null)
          Positioned(
            left: _gap,
            top: _gap,
            child: _shade(
              Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: <Widget>[
                  Text(callerName(l10n, calls)),
                  Text(callStatus(l10n, calls)),
                  if (call.emoji.isNotEmpty)
                    Tooltip(
                      message: l10n.callEmojiHint,
                      child: _emoji(call, null),
                    ),
                  if (call.direct)
                    ConstrainedBox(
                      constraints: const BoxConstraints(maxWidth: 240),
                      child: Text(l10n.callDirectNote),
                    ),
                ],
              ),
            ),
          ),
        if (ours != null)
          Positioned(
            right: _gap,
            bottom: _gap,
            width: _ownWidth,
            child: Semantics(
              label: l10n.callOwnCamera,
              // Себе людина звикла бачити як у дзеркалі.
              child: Transform.flip(
                flipX: true,
                child: AspectRatio(
                  aspectRatio: ours.width / ours.height,
                  child: Texture(textureId: ours.texture),
                ),
              ),
            ),
          ),
        if (theirs != null && trouble != null)
          Positioned(left: 0, right: 0, bottom: 0, child: trouble),
      ],
    );
  }

  static Widget _frame(CallFrame frame) => SizedBox(
    width: frame.width.toDouble(),
    height: frame.height.toDouble(),
    child: Texture(textureId: frame.texture),
  );

  static Widget _shade(Widget child) => DecoratedBox(
    decoration: const BoxDecoration(
      color: Colors.black87,
      borderRadius: BorderRadius.all(Radius.circular(8)),
    ),
    child: Padding(
      padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 6),
      child: child,
    ),
  );

  /// Чому когось не чути чи не видно.
  static List<String> _troubles(AppLocalizations l10n, Call call) =>
      call.stage == CallStage.ended
      ? const <String>[]
      : <String>[
          if (call.microphone == Gear.broken) l10n.callMicrophoneBroken,
          if (call.camera == Gear.broken) l10n.callCameraBroken,
          if (!call.speaker) l10n.callSpeakerBroken,
          if (call.stage.isTalk && !call.theirMicrophone)
            l10n.callTheirMicrophoneOff,
        ];
}

/// Хто на тому кінці, поки відео немає.
class _Person extends StatelessWidget {
  const _Person({required this.calls, required this.call, required this.photo});

  static const double _face = 80;

  final CallShow calls;
  final Call call;

  /// Номер фото; 0 — немає.
  final int photo;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final TextTheme text = Theme.of(context).textTheme;
    final String name = callerName(l10n, calls);
    return Center(
      child: SingleChildScrollView(
        padding: const EdgeInsets.all(24),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          spacing: 12,
          children: <Widget>[
            ExcludeSemantics(
              // Поки не відповіли, обличчя ледь дихає.
              child: Pulsing(
                on:
                    call.stage != CallStage.talking &&
                    call.stage != CallStage.ended,
                moves: (Motion motion) => motion.calls,
                builder: (_, double t) => Transform.scale(
                  scale: 0.94 + 0.06 * t,
                  child: Avatar(
                    face: AvatarFace.chat(
                      call.chat,
                      ChatKind.person,
                      name,
                      photo: photo,
                    ),
                    size: _face,
                  ),
                ),
              ),
            ),
            Text(name, style: text.headlineSmall, textAlign: TextAlign.center),
            Semantics(
              // Відлік щосекунди зчитувач екрана не вимовляє.
              liveRegion: call.stage != CallStage.talking,
              child: Text(callStatus(l10n, calls), textAlign: TextAlign.center),
            ),
            // Після розмови звіряти вже нічого.
            if (call.emoji.isNotEmpty &&
                call.stage != CallStage.ended) ...<Widget>[
              _emoji(call, text.headlineMedium),
              ConstrainedBox(
                constraints: const BoxConstraints(maxWidth: 360),
                child: Text(
                  l10n.callEmojiHint,
                  textAlign: TextAlign.center,
                  style: text.bodySmall,
                ),
              ),
            ],
            if (call.direct && call.stage != CallStage.ended)
              Text(
                l10n.callDirectNote,
                textAlign: TextAlign.center,
                style: text.bodySmall,
              ),
          ],
        ),
      ),
    );
  }
}

/// Кнопки дзвінка: відповісти й відхилити або мікрофон, камера й «покласти».
class CallButtons extends StatelessWidget {
  const CallButtons({required this.calls, required this.call, super.key});

  final CallShow calls;
  final Call call;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    return Wrap(
      alignment: WrapAlignment.center,
      spacing: 12,
      runSpacing: 8,
      children: switch (call.stage) {
        CallStage.incoming => <Widget>[
          _button(
            Icons.call,
            l10n.callAnswer,
            () => calls.answer(video: false),
            color: _answer,
          ),
          _button(
            Icons.videocam,
            l10n.callAnswerVideo,
            () => calls.answer(video: true),
            color: _answer,
          ),
          _button(
            Icons.call_end,
            l10n.callDecline,
            calls.hangUp,
            color: _hangUp,
          ),
        ],
        CallStage.ended => <Widget>[
          _button(Icons.close, l10n.actionClose, calls.dismiss),
        ],
        _ => <Widget>[
          _button(
            call.microphone == Gear.off ? Icons.mic_off : Icons.mic,
            call.microphone == Gear.off
                ? l10n.callMicrophoneOn
                : l10n.callMicrophoneOff,
            calls.toggleMicrophone,
          ),
          _button(
            call.camera == Gear.off ? Icons.videocam_off : Icons.videocam,
            call.camera == Gear.off ? l10n.callCameraOn : l10n.callCameraOff,
            calls.toggleCamera,
          ),
          _button(
            Icons.call_end,
            l10n.callHangUp,
            calls.hangUp,
            color: _hangUp,
          ),
        ],
      },
    );
  }

  static Widget _button(
    IconData icon,
    String label,
    VoidCallback onPressed, {
    Color? color,
  }) => IconButton.filledTonal(
    onPressed: onPressed,
    tooltip: label,
    style: color == null
        ? null
        : IconButton.styleFrom(
            backgroundColor: color,
            foregroundColor: Colors.white,
          ),
    icon: Icon(icon),
  );
}

/// Згорнутий дзвінок: рядок над усіма екранами профілю. Вхідний з'являється тут, а не на все вікно.
class CallBar extends StatelessWidget {
  const CallBar({required this.calls, super.key});

  final CallShow calls;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: calls,
    builder: (BuildContext context, Widget? _) {
      final Call? call = calls.call;
      if (call == null || calls.isExpanded) {
        return const SizedBox.shrink();
      }
      final AppLocalizations l10n = AppLocalizations.of(context);
      final String line =
          '${callerName(l10n, calls)} · ${callStatus(l10n, calls)}';
      final ColorScheme colors = Theme.of(context).colorScheme;
      return Material(
        color: colors.primaryContainer,
        child: SafeArea(
          bottom: false,
          child: Container(
            width: double.infinity,
            padding: const EdgeInsets.all(8),
            child: Wrap(
              alignment: WrapAlignment.spaceBetween,
              crossAxisAlignment: WrapCrossAlignment.center,
              spacing: 12,
              runSpacing: 8,
              children: <Widget>[
                TextButton.icon(
                  onPressed: call.stage == CallStage.ended
                      ? null
                      : calls.expand,
                  icon: Icon(
                    call.video ? Icons.videocam : Icons.call,
                    semanticLabel: l10n.callExpand,
                  ),
                  label: Text(
                    line,
                    maxLines: 2,
                    overflow: TextOverflow.ellipsis,
                  ),
                ),
                CallButtons(calls: calls, call: call),
              ],
            ),
          ),
        ),
      );
    },
  );
}

/// Емодзі для звірки мусять виглядати, як в офіційних застосунках. Частина з них без позначки
/// вигляду — звичайні літери (`✂`), а з нею однаково може знайтись чорно-білий шрифт (`✉`, `⚽`),
/// тож кольоровий названо прямо.
Widget _emoji(Call call, TextStyle? style) {
  final String emoji = call.emoji
      .map((String emoji) => emoji.length == 1 ? '$emoji\uFE0F' : emoji)
      .join(' ');
  return Text(
    emoji,
    style: (style ?? const TextStyle()).copyWith(
      fontFamily: 'Noto Color Emoji',
      fontFamilyFallback: const <String>['Segoe UI Emoji'],
    ),
  );
}

String callerName(AppLocalizations l10n, CallShow calls) =>
    calls.name.isEmpty ? l10n.callUnknown : calls.name;

/// Рядок під іменем.
String callStatus(AppLocalizations l10n, CallShow calls) {
  final Call call = calls.call!;
  return switch (call.stage) {
    CallStage.dialing => l10n.callDialing,
    CallStage.ringing => l10n.callRinging,
    CallStage.incoming =>
      call.video ? l10n.callIncomingVideo : l10n.callIncoming,
    CallStage.connecting => l10n.callConnecting,
    CallStage.talking => durationText(calls.talked.inSeconds),
    CallStage.reconnecting => l10n.callReconnecting,
    CallStage.ended => switch (call.end ?? CallEnd.other) {
      CallEnd.hungUp => l10n.callEnded,
      CallEnd.busy => l10n.callEndedBusy,
      CallEnd.missed =>
        call.outgoing ? l10n.callEndedNoAnswer : l10n.callEndedMissed,
      CallEnd.elsewhere => l10n.callEndedElsewhere,
      CallEnd.forbidden => l10n.callEndedForbidden,
      CallEnd.version => l10n.callEndedVersion,
      CallEnd.unsafe => l10n.callEndedUnsafe,
      CallEnd.lost => l10n.callEndedLost,
      CallEnd.other => l10n.callEndedOther,
    },
  };
}
