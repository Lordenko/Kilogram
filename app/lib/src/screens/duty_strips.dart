import 'package:material_ui/material_ui.dart';

import '../chats/chats.dart';
import '../chats/duties.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/app_icon.dart';
import '../design/parts/icon_action.dart';
import '../design/parts/menu_entry.dart';
import '../l10n/generated/app_localizations.dart';
import '../motion/motion.dart';
import '../widgets/screen_body.dart';

/// «Чатом керує бот» (F315): видно, доки він тут, і закрити смугу не можна — лише спинити чи
/// прибрати самого бота.
Widget? managerStrip(BuildContext context, OpenChat chat) {
  final BotBar? bot = chat.duties.bot;
  if (bot == null) {
    return null;
  }
  final AppLocalizations l10n = AppLocalizations.of(context);
  final Look look = Look.of(context);
  return Material(
    color: look.color(ColorRole.windowBg),
    child: Padding(
      padding: const EdgeInsets.fromLTRB(17, 6, 4, 6),
      child: Row(
        spacing: 8,
        children: <Widget>[
          AppIconView(AppIcon.bot, color: look.color(ColorRole.linkFg)),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: <Widget>[
                Text(
                  l10n.dutyBotManages(
                    bot.name.isEmpty ? l10n.chatDeleted : bot.name,
                  ),
                  style: look.text(TextRole.author, ColorRole.windowBoldFg),
                ),
                Text(
                  bot.paused
                      ? l10n.dutyBotPaused
                      : bot.canReply
                      ? l10n.dutyBotReplies
                      : l10n.dutyBotReads,
                  style: look.text(TextRole.small, ColorRole.windowSubFg),
                ),
              ],
            ),
          ),
          TextButton(
            onPressed: () => chat.duties.pauseBot(on: !bot.paused),
            child: Text(bot.paused ? l10n.dutyBotResume : l10n.dutyBotPause),
          ),
          MenuAnchor(
            animated: Motion.of(context).chat,
            consumeOutsideTap: true,
            semanticLabel: l10n.dutyBotMenu,
            menuChildren: <Widget>[
              MenuEntry(
                icon: AppIcon.settings,
                label: l10n.dutyBotManage,
                onPressed: () => chat.following.manageBot(chat.chat),
              ),
              MenuEntry(
                icon: AppIcon.remove,
                label: l10n.dutyBotRemove,
                danger: true,
                onPressed: () => chat.openSheet(const BotRemoveSheet()),
              ),
            ],
            builder: (_, MenuController menu, _) => IconAction(
              icon: AppIcon.more,
              tip: l10n.dutyBotMenu,
              onPressed: () => menu.isOpen ? menu.close() : menu.open(),
            ),
          ),
        ],
      ),
    ),
  );
}

/// Попередження, яке сама позначка не пояснить: шахрай, підробка, небезпечний застосунок (F304).
Widget? riskStrip(BuildContext context, OpenChat chat) {
  final AppLocalizations l10n = AppLocalizations.of(context);
  final String text = <String>[
    ?trustWarning(l10n, chat.info?.more.trust ?? Trust.none),
    if (chat.duties.card?.risk ?? false) l10n.dutyRisk,
  ].join('\n');
  return text.isEmpty
      ? null
      : Material(
          color: Look.of(context).color(ColorRole.windowBg),
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 17, vertical: 6),
            child: ErrorNote(text),
          ),
        );
}

/// Чим небезпечний чат із такою позначкою; `null` — нічим.
String? trustWarning(AppLocalizations l10n, Trust trust) => switch (trust) {
  Trust.scam => l10n.dutyScamHint,
  Trust.fake => l10n.dutyFakeHint,
  Trust.none || Trust.verified => null,
};

/// Кнопка «Почати»: параметр посилання бот дістає лише з неї (п. 1.4 умов).
Widget? startPanel(BuildContext context, OpenChat chat) => chat.duties.starts
    ? Center(
        child: FilledButton(
          onPressed: chat.duties.start,
          child: Text(AppLocalizations.of(context).dutyBotStart),
        ),
      )
    : null;
