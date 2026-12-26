import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../chats/marks.dart';
import '../chats/music.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../l10n/generated/app_localizations.dart';
import '../screens/chat_texts.dart';
import '../widgets/countdown.dart' show durationText;
import '../widgets/meta_text.dart';
import 'scene.dart';
import 'voice.dart' show PlayButton;

/// Музика: «грати», виконавець із назвою і час. Решта — у рядку програвача (`MusicBar`).
BubbleContent songContent(BuildContext context, MessageScene scene) {
  final Marked caption = markedCaption(scene.message);
  return BubbleContent(
    block: ExcludeFocus(
      child: SongRow(
        chat: scene.chat,
        message: scene.message,
        music: scene.music,
        tone: scene.tone,
        meta: caption.isEmpty ? scene.meta : null,
      ),
    ),
    text: caption,
    hasMeta: caption.isEmpty,
  );
}

/// Як пісню назвати; відправник міг цього й не сказати.
String songTitle(AppLocalizations l10n, String title) =>
    title.isEmpty ? l10n.contentAudio : title;

class SongRow extends StatelessWidget {
  const SongRow({
    required this.chat,
    required this.message,
    required this.music,
    this.tone = const Tone(),
    this.meta,
    super.key,
  });

  final int chat;
  final Message message;
  final MusicShow music;
  final Tone tone;

  /// Час і стан — у рядку тривалості; `null` — вони під підписом.
  final Widget? meta;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    final int id = message.id;
    return ListenableBuilder(
      listenable: music,
      builder: (BuildContext context, _) {
        final bool on = music.isPlaying(chat, id);
        final Widget time = Text(
          _time(l10n),
          maxLines: 1,
          overflow: TextOverflow.ellipsis,
          style: look.text(TextRole.body, ColorRole.bubbleDate, tone),
        );
        return Row(
          mainAxisSize: MainAxisSize.min,
          spacing: 12,
          children: <Widget>[
            PlayButton(
              on: on,
              waiting: music.isWaiting(chat, id),
              tip: on ? l10n.musicPause : l10n.musicPlay,
              onPressed: () => music.toggle(chat, id),
              tone: tone,
            ),
            Flexible(
              child: ExcludeSemantics(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  spacing: 2,
                  children: <Widget>[
                    Text(
                      songTitle(l10n, message.detail),
                      maxLines: 2,
                      overflow: TextOverflow.ellipsis,
                      style: look.text(
                        TextRole.author,
                        ColorRole.bubbleText,
                        tone,
                      ),
                    ),
                    if (meta case final Widget meta)
                      MetaText(body: time, meta: meta)
                    else
                      time,
                  ],
                ),
              ),
            ),
          ],
        );
      },
    );
  }

  /// `3:12`, а почата — `0:03 / 3:12`; без тривалості — розмір.
  String _time(AppLocalizations l10n) {
    final Media media = message.file!;
    final int seconds = media.song ?? 0;
    final int? at = music.positionOf(chat, message.id);
    final String whole = seconds == 0
        ? sizeText(l10n, media.size)
        : durationText(seconds);
    if (at == null) {
      return whole;
    }
    final int now = at ~/ Duration.millisecondsPerSecond;
    // Тривалість — слова відправника: справжня буває й довшою.
    return '${durationText(seconds == 0 ? now : math.min(now, seconds))} / $whole';
  }
}
