import 'package:material_ui/material_ui.dart';

import '../chats/chats.dart';
import '../core/talk.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../l10n/generated/app_localizations.dart';
import 'scene.dart';

/// Дає вмісту бульбашки дістатись чату: сам він знає лише своє повідомлення.
class ChatLinks extends InheritedWidget {
  const ChatLinks({
    required this.chat,
    required this.onChat,
    required super.child,
    super.key,
  });

  /// Відкритий чат: реакції, голоси й посилання — через нього.
  final OpenChat chat;

  final void Function(int chat, String title) onChat;

  static ChatLinks? of(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<ChatLinks>();

  @override
  bool updateShouldNotify(ChatLinks old) => old.chat != chat;
}

String originText(AppLocalizations l10n, Origin origin) => l10n
    .talkForwardedFrom(origin.name.isEmpty ? l10n.chatSomeone : origin.name);

/// «Переслано від…»; натиск веде до автора, коли туди можна.
Widget? forwardedFrom(BuildContext context, MessageScene scene) {
  final Origin? origin = scene.message.more.origin;
  if (origin == null) {
    return null;
  }
  final Look look = Look.of(context);
  final ChatLinks? links = ChatLinks.of(context);
  final Widget text = ExcludeSemantics(
    child: Text(
      originText(AppLocalizations.of(context), origin),
      maxLines: 2,
      overflow: TextOverflow.ellipsis,
      style: look.text(TextRole.author, ColorRole.bubbleService, scene.tone),
    ),
  );
  return origin.chat == 0 || links == null
      ? text
      : MouseRegion(
          cursor: SystemMouseCursors.click,
          child: GestureDetector(
            onTap: () => links.onChat(origin.chat, origin.name),
            child: text,
          ),
        );
}
