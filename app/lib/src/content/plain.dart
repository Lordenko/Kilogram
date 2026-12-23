import 'package:flutter/widgets.dart';

import '../chats/marks.dart';
import '../core/talk.dart';
import '../l10n/generated/app_localizations.dart';
import '../screens/chat_texts.dart';
import 'scene.dart';

/// Звичайний текст.
BubbleContent textContent(BuildContext context, MessageScene scene) =>
    BubbleContent(text: Marked(scene.message.text, scene.message.more.marks));

/// Те, чого ще не показуємо: назва, а за нею — підпис.
BubbleContent namedContent(BuildContext context, MessageScene scene) {
  final AppLocalizations l10n = AppLocalizations.of(context);
  final String name = messageText(l10n, scene.message, peer: scene.peer);
  final String caption = captionOf(scene.message);
  if (caption.isEmpty) {
    return BubbleContent(text: Marked(name), italic: true);
  }
  final int shift = name.length + 1;
  return BubbleContent(
    text: Marked('$name\n$caption', <Mark>[
      for (final Mark mark in scene.message.more.marks)
        Mark(
          mark.kind,
          mark.start + shift,
          mark.len,
          detail: mark.detail,
          number: mark.number,
        ),
    ]),
    italic: true,
  );
}
