import 'package:flutter/widgets.dart';

import '../l10n/generated/app_localizations.dart';
import '../screens/chat_texts.dart';
import 'scene.dart';

/// Звичайний текст.
BubbleContent textContent(BuildContext context, MessageScene scene) =>
    BubbleContent(text: scene.message.text);

/// Те, чого ще не показуємо: назва, а за нею — підпис.
BubbleContent namedContent(BuildContext context, MessageScene scene) {
  final AppLocalizations l10n = AppLocalizations.of(context);
  final String name = messageText(l10n, scene.message, peer: scene.peer);
  final String caption = captionOf(scene.message);
  return BubbleContent(
    text: caption.isEmpty ? name : '$name\n$caption',
    italic: true,
  );
}
