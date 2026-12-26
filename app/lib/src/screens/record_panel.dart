import 'package:flutter/services.dart' show LogicalKeyboardKey;
import 'package:material_ui/material_ui.dart';

import '../calls/call_show.dart';
import '../chats/chats.dart';
import '../chats/recorder.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/icon_action.dart';
import '../design/parts/menu_entry.dart';
import '../l10n/generated/app_localizations.dart';
import '../motion/activity.dart';
import '../motion/motion.dart';
import '../widgets/countdown.dart' show durationText;
import '../widgets/screen_body.dart';
import 'ask_panel.dart';
import 'chat_slots.dart';
import 'chat_texts.dart';
import 'round_lens.dart';

/// Мікрофон або камера на місці «надіслати», поки надсилати нічого.
Widget? recordButton(BuildContext context, OpenChat chat) =>
    _RecordButton(chat: chat);

/// Пише те, що писали востаннє; решту — з меню, як і в «надіслати».
class _RecordButton extends StatefulWidget {
  const _RecordButton({required this.chat});

  final OpenChat chat;

  @override
  State<_RecordButton> createState() => _RecordButtonState();
}

class _RecordButtonState extends State<_RecordButton> {
  final MenuController _menu = MenuController();

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final OpenChat chat = widget.chat;
    final bool round = chat.recordMode.round;
    final VoidCallback? open = chat.recorder.isOpen ? null : _menu.open;
    VoidCallback records({required bool round}) =>
        () => chat.startRecording(round: round);
    return MenuAnchor(
      controller: _menu,
      consumeOutsideTap: true,
      animated: Motion.of(context).chat,
      semanticLabel: l10n.recordMenu,
      menuChildren: <Widget>[
        MenuEntry(
          icon: AppIcon.recordVoice,
          label: l10n.recordStart,
          onPressed: records(round: false),
        ),
        MenuEntry(
          icon: AppIcon.recordRound,
          label: l10n.recordRound,
          onPressed: records(round: true),
        ),
      ],
      // Клавіатурою до меню — так само, як і в списках.
      child: CallbackShortcuts(
        bindings: <ShortcutActivator, VoidCallback>{
          const SingleActivator(LogicalKeyboardKey.contextMenu): ?open,
          const SingleActivator(LogicalKeyboardKey.f10, shift: true): ?open,
        },
        child: GestureDetector(
          excludeFromSemantics: true,
          onSecondaryTap: open,
          onLongPress: open,
          child: IconAction(
            icon: round ? AppIcon.recordRound : AppIcon.recordVoice,
            tip: round ? l10n.recordRoundTip : l10n.recordVoiceTip,
            color: ColorRole.composerIcon,
            size: const Size(44, 46),
            onPressed: open == null ? null : records(round: round),
          ),
        ),
      ),
    );
  }
}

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
                    child: RecordPanel(chat: chat, small: true),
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
  const RecordPanel({required this.chat, this.small = false, super.key});

  final OpenChat chat;

  /// Поверх чужого екрана: камеру видно тут, а не посеред розмови ([roundHint]).
  final bool small;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    final Recorder recorder = chat.recorder;
    return ListenableBuilder(
      listenable: recorder,
      builder: (BuildContext context, _) {
        final bool listening = recorder.stage == RecordStage.listening;
        final bool round = recorder.isRound;
        final String past = durationText(
          recorder.at ~/ Duration.millisecondsPerSecond,
        );
        // Кружечок має кінець, і краще знати про нього наперед.
        final String time = round && recorder.stage != RecordStage.stopped
            ? '$past / ${durationText(Recorder.roundSeconds)}'
            : past;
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
                  RecordStage.stopped when round => l10n.recordRoundStopped(
                    time,
                  ),
                  RecordStage.stopped => l10n.recordStopped(time),
                  RecordStage.sending when round => l10n.recordRoundSending,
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
              tip: round ? l10n.recordRoundSend : l10n.recordSend,
              color: ColorRole.composerSend,
              onPressed: recorder.canSend && !recorder.isAsked
                  ? chat.sendRecording
                  : null,
            ),
          ],
        );
        // Одноразове — лише людині, як і фото.
        final bool canOnce = chat.kind == ChatKind.person;
        final bool shows = round && small;
        if (!canOnce && !recorder.isAsked && !shows) {
          return row;
        }
        return Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          spacing: 4,
          children: <Widget>[
            if (shows)
              Center(
                child: RoundLens(recorder: recorder, side: RoundLens.small),
              ),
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
