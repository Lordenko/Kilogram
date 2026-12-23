import 'package:material_ui/material_ui.dart';

import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/app_icon.dart';
import '../l10n/generated/app_localizations.dart';
import '../screens/chat_texts.dart';
import 'scene.dart';

/// Одноразове: лише назва, чи відкрито і кнопка. Ні мініатюри, ні підпису тут немає навіть тоді,
/// коли їх дало ядро (інваріант 15).
BubbleContent onceContent(BuildContext context, MessageScene scene) {
  final AppLocalizations l10n = AppLocalizations.of(context);
  final Look look = Look.of(context);
  final Message message = scene.message;
  final String once = onceText(l10n, message);
  final TextStyle note = look.text(
    TextRole.small,
    ColorRole.bubbleDate,
    scene.tone,
  );
  final Widget name = ExcludeSemantics(
    child: Text(
      messageText(l10n, message, peer: scene.peer),
      style: look
          .text(TextRole.message, ColorRole.bubbleText, scene.tone)
          .copyWith(fontStyle: FontStyle.italic),
    ),
  );
  return BubbleContent(
    block: Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: <Widget>[
        name,
        if (once.isNotEmpty) ExcludeSemantics(child: Text(once, style: note)),
        if (message.canOpen)
          ExcludeFocus(
            child: TextButton.icon(
              onPressed: scene.commands.open,
              style: TextButton.styleFrom(
                foregroundColor: look.color(ColorRole.bubbleLink, scene.tone),
              ),
              icon: const AppIconView(AppIcon.image),
              label: Text(l10n.onceOpen),
            ),
          ),
        if (scene.moving case final FileMoving moving)
          ExcludeSemantics(
            child: Text(progressText(l10n, moving), style: note),
          ),
      ],
    ),
  );
}
