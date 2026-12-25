import 'package:flutter/widgets.dart';

import '../chats/chats.dart';
import '../chats/people.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../l10n/generated/app_localizations.dart';
import '../motion/activity.dart';
import 'chat_texts.dart';

/// Що сказати під назвою чату: хто набирає, а як ніхто — чия це тема, чи людина в мережі, скільки
/// в групі учасників. `null` — сказати нема чого.
({String text, TypingAct? act, bool online})? chatStatus(
  AppLocalizations l10n,
  Chats chats,
  OpenChat chat,
) {
  final List<TypingChanged> typists = chats.typists.of(
    chat.chat,
    topic: chat.topic,
  );
  final String typing = typingText(l10n, typists);
  if (typing.isNotEmpty) {
    return (text: typing, act: typists.first.act, online: true);
  }
  final int members = chat.duties.card?.members ?? 0;
  final int crowd = chats.people.crowdOf(chat.chat);
  final Seen? seen = chats.people.of(chat.chat);
  final String text = switch (chat.kind) {
    _ when chat.topic != 0 => chat.title,
    ChatKind.person || ChatKind.secret => presenceText(l10n, seen),
    ChatKind.bot => l10n.presenceBot,
    // Один — це ми самі.
    ChatKind.group when members > 0 && crowd > 1 => l10n.presenceCrowd(
      l10n.presenceMembers(members),
      crowd,
    ),
    ChatKind.group when members > 0 => l10n.presenceMembers(members),
    ChatKind.channel when members > 0 => l10n.presenceSubscribers(members),
    _ => '',
  };
  return text.isEmpty
      ? null
      : (
          text: text,
          act: null,
          online: chat.topic == 0 && seen?.kind == PresenceKind.online,
        );
}

/// Рядок стану в шапці. Слухає людей сам: решті чату до цього діла немає.
class ChatStatus extends StatelessWidget {
  const ChatStatus({required this.chats, required this.chat, super.key});

  final Chats chats;
  final OpenChat chat;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: Listenable.merge(<Listenable>[
      chats.typists,
      chats.people,
      chat,
    ]),
    builder: (BuildContext context, _) {
      final Look look = Look.of(context);
      final ({String text, TypingAct? act, bool online})? status = chatStatus(
        AppLocalizations.of(context),
        chats,
        chat,
      );
      final ColorRole color = status?.online ?? false
          ? ColorRole.headerStatusActive
          : ColorRole.headerStatus;
      return ActivityLine(
        act: status?.act,
        color: look.color(color),
        child: Text(
          status?.text ?? '',
          maxLines: 1,
          overflow: TextOverflow.ellipsis,
          style: look.text(TextRole.headerStatus, color),
        ),
      );
    },
  );
}

/// Коли людину бачили в мережі, окремим рядком: для картки.
class PresenceLine extends StatelessWidget {
  const PresenceLine({required this.chat, super.key});

  final int chat;

  @override
  Widget build(BuildContext context) => switch (PeopleScope.of(context)) {
    null => const SizedBox.shrink(),
    final People people => ListenableBuilder(
      listenable: people,
      builder: (BuildContext context, _) {
        final String text = presenceText(
          AppLocalizations.of(context),
          people.of(chat),
        );
        return text.isEmpty
            ? const SizedBox.shrink()
            : Text(
                text,
                style: Look.of(context).text(
                  TextRole.body,
                  people.isOnline(chat)
                      ? ColorRole.linkFg
                      : ColorRole.windowSubFg,
                ),
              );
      },
    ),
  };
}
