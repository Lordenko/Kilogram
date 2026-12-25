import 'package:material_ui/material_ui.dart';

import '../calls/call_show.dart';
import '../chats/chats.dart';
import '../chats/recorder.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/icon_action.dart';
import '../l10n/generated/app_localizations.dart';
import '../motion/activity.dart';
import '../motion/motion.dart';
import '../widgets/countdown.dart' show durationText;
import '../widgets/screen_body.dart';
import 'ask_panel.dart';
import 'chat_slots.dart';
import 'chat_texts.dart';

/// Мікрофон на місці «надіслати», поки надсилати нічого.
Widget? recordButton(BuildContext context, OpenChat chat) => IconAction(
  icon: AppIcon.recordVoice,
  tip: AppLocalizations.of(context).recordStart,
  color: ColorRole.composerIcon,
  size: const Size(44, 46),
  onPressed: chat.recorder.isOpen ? null : chat.startRecording,
);

/// Панель над полем, поки записують.
Widget? recordPanel(BuildContext context, OpenChat chat) =>
    chat.recorder.isOpen ? RecordPanel(chat: chat) : null;

/// Той самий запис над усіма екранами, поки панелі в чаті не видно: мікрофон не слухає мовчки.
class RecordBar extends StatelessWidget {
  const RecordBar({
    required this.chats,
    required this.calls,
    required this.covered,
    super.key,
  });

  final Chats chats;
  final CallShow calls;

  /// Замість чатів — інший екран.
  final bool covered;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: chats,
    builder: (BuildContext context, _) => switch (chats.open) {
      null => const SizedBox.shrink(),
      final OpenChat chat => ListenableBuilder(
        listenable: Listenable.merge(<Listenable>[chat, chats.once, calls]),
        builder: (BuildContext context, _) =>
            chat.recorder.isOpen &&
                (covered || chat.isCovered || calls.isExpanded)
            ? Material(
                color: Look.of(context).color(ColorRole.composerBg),
                child: SafeArea(
                  bottom: false,
                  child: Padding(
                    padding: const EdgeInsets.symmetric(horizontal: 8),
                    child: RecordPanel(chat: chat),
                  ),
                ),
              )
            : const SizedBox.shrink(),
      ),
    },
  );
}

/// Чому не грає чи не записується.
Widget? playNotice(BuildContext context, OpenChat chat) {
  final AppLocalizations l10n = AppLocalizations.of(context);
  return switch (chat.playTrouble) {
    null => null,
    final PlayTrouble trouble => Row(
      children: <Widget>[
        Expanded(child: ErrorNote(playTroubleText(l10n, trouble))),
        IconAction(
          icon: AppIcon.close,
          tip: l10n.actionClose,
          onPressed: chat.forgetRefusal,
        ),
      ],
    ),
  };
}

/// Послухати з меню повідомлення: із клавіатури до кнопок у бульбашці не дійти.
Iterable<MessageAction> voiceActions(
  BuildContext context,
  OpenChat chat,
  Message message,
) sync* {
  if (message.file?.voice != null) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final bool on = chat.voices.isOn(chat.chat, message.id);
    yield (
      icon: on ? AppIcon.pause : AppIcon.play,
      label: on ? l10n.voicePause : l10n.voicePlay,
      run: () => chat.voices.toggle(chat.chat, message.id),
      danger: false,
    );
  }
}

class RecordPanel extends StatelessWidget {
  const RecordPanel({required this.chat, super.key});

  final OpenChat chat;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    final Recorder recorder = chat.recorder;
    return ListenableBuilder(
      listenable: recorder,
      builder: (BuildContext context, _) {
        final bool listening = recorder.stage == RecordStage.listening;
        final String time = durationText(
          recorder.at ~/ Duration.millisecondsPerSecond,
        );
        final Widget row = Row(
          spacing: 8,
          children: <Widget>[
            // Червона крапка — лише поки мікрофон справді слухає.
            SizedBox.square(
              dimension: 12,
              child: Pulsing(
                on: listening,
                moves: (Motion motion) => motion.chat,
                builder: (_, double t) => DecoratedBox(
                  decoration: BoxDecoration(
                    // Навіть найблідіша її видно: мікрофон слухає весь цей час.
                    color: look
                        .color(
                          listening ? ColorRole.dangerFg : ColorRole.disabledFg,
                        )
                        .withValues(alpha: 0.5 + 0.5 * t),
                    shape: BoxShape.circle,
                  ),
                ),
              ),
            ),
            // `Flexible` віддав би незайняте кінцю рядка, і кнопки відійшли б від краю.
            Expanded(
              child: Semantics(
                liveRegion: recorder.stage == RecordStage.stopped,
                child: Text(switch (recorder.stage) {
                  RecordStage.stopped => l10n.recordStopped(time),
                  RecordStage.sending => l10n.recordSending,
                  _ => l10n.recordOn(time),
                }, style: look.text(TextRole.body, ColorRole.windowFg)),
              ),
            ),
            Expanded(
              child: ExcludeSemantics(
                child: SizedBox(
                  height: 24,
                  child: CustomPaint(
                    painter: _LevelsPainter(
                      levels: recorder.levels.toList(growable: false),
                      color: look.color(ColorRole.accentBg),
                    ),
                  ),
                ),
              ),
            ),
            IconAction(
              icon: AppIcon.delete,
              tip: l10n.recordDrop,
              onPressed: recorder.stage == RecordStage.sending
                  ? null
                  : recorder.drop,
            ),
            IconAction(
              icon: AppIcon.send,
              tip: l10n.recordSend,
              color: ColorRole.composerSend,
              onPressed: recorder.canSend && !recorder.isAsked
                  ? chat.sendRecording
                  : null,
            ),
          ],
        );
        // Одноразове — лише людині, як і фото.
        final bool canOnce = chat.kind == ChatKind.person;
        if (!canOnce && !recorder.isAsked) {
          return row;
        }
        return Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          spacing: 4,
          children: <Widget>[
            row,
            if (canOnce)
              FilterChip(
                label: Text(l10n.attachOneTime),
                selected: recorder.once,
                onSelected: recorder.stage == RecordStage.sending
                    ? null
                    : (bool once) => recorder.once = once,
              ),
            // Інваріант 15: сказати до надсилання, а не після.
            if (canOnce && recorder.once)
              Text(
                l10n.attachOneTimeNote,
                style: look.text(TextRole.small, ColorRole.windowSubFg),
              ),
            if (recorder.isAsked)
              AskPanel(
                text: l10n.talkSendAsk(placeTitle(l10n, chat)),
                action: l10n.composerSend,
                danger: false,
                onNo: () => recorder.ask(on: false),
                onYes: (_) => chat.sendRecording(sure: true),
              ),
          ],
        );
      },
    );
  }
}

/// Гучність мікрофона: видно, що він чує саме людину.
class _LevelsPainter extends CustomPainter {
  const _LevelsPainter({required this.levels, required this.color});

  static const double _step = 4;

  final List<int> levels;
  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    final Paint paint = Paint()..color = color;
    // Найновіше — праворуч.
    double x = size.width - _step;
    for (final int level in levels.reversed) {
      if (x < 0) {
        return;
      }
      final double height = 2 + (size.height - 2) * level / Voice.levelMax;
      canvas.drawRRect(
        RRect.fromRectAndRadius(
          Rect.fromLTWH(x, (size.height - height) / 2, _step / 2, height),
          const Radius.circular(_step / 4),
        ),
        paint,
      );
      x -= _step;
    }
  }

  @override
  bool shouldRepaint(_LevelsPainter old) =>
      old.levels != levels || old.color != color;
}
