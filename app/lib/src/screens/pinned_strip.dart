import 'package:material_ui/material_ui.dart';

import '../chats/chats.dart';
import '../chats/marks.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/icon_action.dart';
import '../l10n/generated/app_localizations.dart';
import 'chat_texts.dart';

/// Смуга закріпленого: натиск веде до повідомлення й ставить у смугу старіше.
Widget? pinnedStrip(BuildContext context, OpenChat chat) {
  final PinsChanged? pins = chat.pins;
  if (pins == null || pins.messages.isEmpty || chat.pinsClosed) {
    return null;
  }
  return _PinnedStrip(chat: chat, pins: pins);
}

/// Повідомлення одним рядком: де відкрити сховане не можна, його й не видно.
String excerptOf(AppLocalizations l10n, Message message) {
  final String text = message.content == Content.oneTime
      ? ''
      : covered(message.text, message.more.marks);
  return contentText(
    l10n,
    message.content,
    name: message.author,
    detail: text.isEmpty ? message.detail : text,
  ).replaceAll('\n', ' ');
}

class _PinnedStrip extends StatelessWidget {
  const _PinnedStrip({required this.chat, required this.pins});

  static const double _height = 49;

  final OpenChat chat;
  final PinsChanged pins;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    final Message message = pins.messages[chat.pinAt];
    final String title = pins.total > 1
        // Від найстарішого: останнє закріплене має найбільший номер, як у зразка.
        ? l10n.talkPinnedNumber(pins.total - chat.pinAt)
        : l10n.talkPinned;
    final String text = excerptOf(l10n, message);
    return Material(
      color: look.color(ColorRole.windowBg),
      child: DecoratedBox(
        decoration: BoxDecoration(
          border: Border(bottom: BorderSide(color: look.color(ColorRole.line))),
        ),
        child: ConstrainedBox(
          constraints: const BoxConstraints(minHeight: _height),
          child: Row(
            children: <Widget>[
              Expanded(
                child: Semantics(
                  container: true,
                  button: true,
                  label: title,
                  value: text,
                  excludeSemantics: true,
                  onTap: chat.nextPin,
                  child: InkWell(
                    onTap: chat.nextPin,
                    child: Padding(
                      padding: const EdgeInsets.fromLTRB(17, 6, 8, 6),
                      child: Row(
                        spacing: 8,
                        children: <Widget>[
                          SizedBox(
                            width: 2,
                            height: 32,
                            child: ColoredBox(
                              color: look.color(ColorRole.linkFg),
                            ),
                          ),
                          Expanded(
                            child: Column(
                              crossAxisAlignment: CrossAxisAlignment.start,
                              spacing: 2,
                              children: <Widget>[
                                Text(
                                  title,
                                  maxLines: 1,
                                  overflow: TextOverflow.ellipsis,
                                  style: look.text(
                                    TextRole.author,
                                    ColorRole.linkFg,
                                  ),
                                ),
                                Text(
                                  text,
                                  maxLines: 1,
                                  overflow: TextOverflow.ellipsis,
                                  style: look.text(TextRole.message),
                                ),
                              ],
                            ),
                          ),
                        ],
                      ),
                    ),
                  ),
                ),
              ),
              IconAction(
                icon: AppIcon.close,
                tip: l10n.talkPinnedHide,
                size: const Size(44, _height),
                onPressed: chat.closePins,
              ),
            ],
          ),
        ),
      ),
    );
  }
}
