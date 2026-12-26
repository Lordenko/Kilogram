import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

import '../chats/acts.dart';
import '../chats/chats.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../l10n/generated/app_localizations.dart';
import 'action.dart';

/// Чати, з якими щось роблять: рядок списку, кілька вибраних або відкритий.
class ChatScope {
  const ChatScope(this.chats, this.targets, {this.open, this.row});

  final Chats chats;
  final List<ChatTarget> targets;

  /// Відкритий чат, із меню якого кличуть; `null` — зі списку.
  final OpenChat? open;

  /// Рядок, на якому відкрили меню; `null` — вибрано кілька або кличуть із чату.
  final ChatRow? row;

  bool all(bool Function(ChatTarget one) ok) =>
      targets.isNotEmpty && targets.every(ok);

  bool any(bool Function(ChatTarget one) ok) => targets.any(ok);

  ChatTarget? get only => targets.length == 1 ? targets.first : null;

  /// Чого з котримось не можна, того ядро з ним і не робить: досить, щоб можна було з одним.
  bool _may(bool Function(ChatActs acts) act) =>
      any((ChatTarget one) => act(one.acts));
}

/// Відкритий чат очима дій.
ChatTarget targetOf(OpenChat chat, {ChatRow? row}) => ChatTarget(
  chat: chat.chat,
  kind: chat.kind,
  title: chat.title,
  acts: chat.info?.more.acts ?? const ChatActs(),
  muted: chat.info?.more.muted ?? false,
  pinned: row?.pinned ?? false,
  archived: row?.archived ?? false,
  unread: (chat.info?.unread ?? 0) > 0 || (row?.marked ?? false),
  lives: chat.info?.more.lives ?? 0,
);

/// Відкрито чат, у якому є що шукати.
bool _hasHistory(ChatScope of) => of.open?.window.messages.isNotEmpty ?? false;

bool _isForum(ChatScope of) =>
    of.row?.more.forum ?? of.open?.info?.more.forum ?? false;

/// Рядок чату, про який ідеться: у меню відкритого його шукаємо серед показаних.
ChatRow? _rowOf(ChatScope of) =>
    of.row ??
    switch (of.open) {
      null => null,
      final OpenChat open =>
        of.chats.list.rows
                .where((ChatRow row) => row.chat == open.chat)
                .firstOrNull ??
            ChatRow(chat: open.chat, kind: open.kind, title: open.title),
    };

/// Закріплений поруч із рядком: вище ([by] −1) чи нижче.
ChatRow? _neighbour(ChatScope of, int by) {
  final ChatRow? row = of.row;
  if (row == null || !of.chats.canOrder(row)) {
    return null;
  }
  final List<ChatRow> pins = of.chats.pinsWith(row);
  final int at = pins.indexWhere((ChatRow one) => one.chat == row.chat) + by;
  return at < 0 ? null : pins.elementAtOrNull(at);
}

/// Усе, що можна зробити з чатами, — у порядку меню.
final List<AppAction<ChatScope>> chatActs = <AppAction<ChatScope>>[
  AppAction<ChatScope>(
    'chat.peek',
    icon: AppIcon.views,
    name: (AppLocalizations l10n, _) => l10n.actPeek,
    when: (ChatScope of) =>
        of.row != null &&
        !of.row!.more.forum &&
        of.row!.kind != ChatKind.secret &&
        of.only!.unread,
    run: (ChatScope of) => of.chats.openChat(of.row!, peeks: true),
  ),
  AppAction<ChatScope>(
    'chat.pin',
    icon: AppIcon.pin,
    name: (AppLocalizations l10n, _) => l10n.talkPin,
    when: (ChatScope of) =>
        of.open == null && of.any((ChatTarget one) => !one.pinned),
    run: (ChatScope of) => of.chats.pin(of.targets, on: true),
  ),
  AppAction<ChatScope>(
    'chat.unpin',
    icon: AppIcon.unpin,
    name: (AppLocalizations l10n, _) => l10n.talkUnpin,
    when: (ChatScope of) =>
        of.open == null && of.all((ChatTarget one) => one.pinned),
    run: (ChatScope of) => of.chats.pin(of.targets, on: false),
  ),
  AppAction<ChatScope>(
    'chat.raise',
    icon: AppIcon.pin,
    name: (AppLocalizations l10n, _) => l10n.actRaise,
    // Те саме, що перетягнути мишею, — з клавіатури.
    when: (ChatScope of) => _neighbour(of, -1) != null,
    run: (ChatScope of) => of.chats.movePin(of.row!, _neighbour(of, -1)!),
  ),
  AppAction<ChatScope>(
    'chat.lower',
    icon: AppIcon.down,
    name: (AppLocalizations l10n, _) => l10n.actLower,
    when: (ChatScope of) => _neighbour(of, 1) != null,
    run: (ChatScope of) => of.chats.movePin(of.row!, _neighbour(of, 1)!),
  ),
  AppAction<ChatScope>(
    'chat.mute',
    icon: AppIcon.mute,
    name: (AppLocalizations l10n, _) => l10n.actMute,
    when: (ChatScope of) =>
        of._may((ChatActs acts) => acts.mute) &&
        of.any((ChatTarget one) => !one.muted),
    run: (ChatScope of) => of.chats.acts.open(MuteSheet(of.targets)),
  ),
  AppAction<ChatScope>(
    'chat.unmute',
    icon: AppIcon.unmute,
    name: (AppLocalizations l10n, _) => l10n.actUnmute,
    when: (ChatScope of) =>
        of._may((ChatActs acts) => acts.mute) &&
        of.all((ChatTarget one) => one.muted),
    run: (ChatScope of) => of.chats.mute(of.targets, until: 0),
  ),
  AppAction<ChatScope>(
    'chat.read',
    icon: AppIcon.read,
    name: (AppLocalizations l10n, _) => l10n.actRead,
    keys: const <SingleActivator>[
      SingleActivator(LogicalKeyboardKey.keyR, control: true),
    ],
    when: (ChatScope of) =>
        of._may((ChatActs acts) => acts.mark) &&
        of.any((ChatTarget one) => one.unread),
    run: (ChatScope of) => of.chats.run(RowAct.read, of.targets),
  ),
  AppAction<ChatScope>(
    'chat.unread',
    icon: AppIcon.unread,
    name: (AppLocalizations l10n, _) => l10n.actUnread,
    when: (ChatScope of) =>
        of.open == null &&
        of._may((ChatActs acts) => acts.mark) &&
        of.all((ChatTarget one) => !one.unread),
    run: (ChatScope of) => of.chats.run(RowAct.unread, of.targets),
  ),
  AppAction<ChatScope>(
    'chat.archive',
    icon: AppIcon.archive,
    name: (AppLocalizations l10n, _) => l10n.talkArchive,
    when: (ChatScope of) =>
        of.open == null && of.any((ChatTarget one) => !one.archived),
    run: (ChatScope of) => of.chats.run(RowAct.archive, of.targets),
  ),
  AppAction<ChatScope>(
    'chat.unarchive',
    icon: AppIcon.unarchive,
    name: (AppLocalizations l10n, _) => l10n.talkUnarchive,
    when: (ChatScope of) =>
        of.open == null && of.all((ChatTarget one) => one.archived),
    run: (ChatScope of) => of.chats.run(RowAct.unarchive, of.targets),
  ),
  AppAction<ChatScope>(
    'chat.select',
    icon: AppIcon.select,
    name: (AppLocalizations l10n, _) => l10n.actSelect,
    when: (ChatScope of) => of.row != null,
    run: (ChatScope of) => of.chats.picks.start(of.row),
  ),
  AppAction<ChatScope>(
    'chat.goToDate',
    icon: AppIcon.calendar,
    name: (AppLocalizations l10n, _) => l10n.actGoToDate,
    when: _hasHistory,
    run: (ChatScope of) => of.chats.acts.open(DateSheet(of.open!.room)),
  ),
  AppAction<ChatScope>(
    'chat.goToStart',
    icon: AppIcon.showInChat,
    name: (AppLocalizations l10n, _) => l10n.actGoToStart,
    // Початку секретного чату ядро не шукає: історія там коротка й уся тут.
    when: (ChatScope of) => _hasHistory(of) && of.open!.kind != ChatKind.secret,
    run: (ChatScope of) => of.open!.seek(SeekTo.start),
  ),
  AppAction<ChatScope>(
    'chat.selectMessages',
    icon: AppIcon.select,
    name: (AppLocalizations l10n, _) => l10n.actSelectMessages,
    when: _hasHistory,
    run: (ChatScope of) => of.open!.picks.start(),
  ),
  AppAction<ChatScope>(
    'chat.flat',
    icon: AppIcon.group,
    name: (AppLocalizations l10n, _) => l10n.reachFlat,
    when: (ChatScope of) => _isForum(of) && _rowOf(of) != null,
    run: (ChatScope of) => of.chats.showFlat(_rowOf(of)!, on: true),
  ),
  AppAction<ChatScope>(
    'chat.forum',
    icon: AppIcon.topics,
    name: (AppLocalizations l10n, _) => l10n.reachForum,
    when: (ChatScope of) =>
        (of.open?.info?.more.flat ?? false) && _rowOf(of) != null,
    run: (ChatScope of) => of.chats.showFlat(_rowOf(of)!, on: false),
  ),
  AppAction<ChatScope>(
    'chat.savedParts',
    icon: AppIcon.saved,
    name: (AppLocalizations l10n, _) => l10n.reachSaved,
    when: (ChatScope of) =>
        of.only?.kind == ChatKind.saved && _rowOf(of) != null,
    run: (ChatScope of) => of.chats.openHoard(_rowOf(of)!),
  ),
  AppAction<ChatScope>(
    'chat.lives',
    icon: AppIcon.ttl,
    name: (AppLocalizations l10n, _) => l10n.actLives,
    when: (ChatScope of) =>
        of.open != null && of._may((ChatActs acts) => acts.lives),
    run: (ChatScope of) => of.chats.acts.open(LivesSheet(of.only!)),
  ),
  AppAction<ChatScope>(
    'chat.report',
    icon: AppIcon.report,
    name: (AppLocalizations l10n, _) => l10n.actReport,
    danger: true,
    when: (ChatScope of) =>
        of.open != null && of._may((ChatActs acts) => acts.report),
    // Скаржаться на повідомлення: спершу — на котрі.
    run: (ChatScope of) => of.open!.picks.start(reports: true),
  ),
  AppAction<ChatScope>(
    'chat.clear',
    icon: AppIcon.clear,
    name: (AppLocalizations l10n, _) => l10n.actClear,
    danger: true,
    when: (ChatScope of) => of._may((ChatActs acts) => acts.clear),
    run: (ChatScope of) => of.chats.acts.open(
      EraseSheet(RowAct.clear, <ChatTarget>[
        for (final ChatTarget one in of.targets)
          if (one.acts.clear) one,
      ]),
    ),
  ),
  AppAction<ChatScope>(
    'chat.delete',
    icon: AppIcon.delete,
    name: (AppLocalizations l10n, ChatScope of) => switch (of.only) {
      ChatTarget(kind: ChatKind.channel) => l10n.talkLeaveChannel,
      ChatTarget(kind: ChatKind.group, acts: ChatActs(leave: true)) =>
        l10n.talkLeaveGroup,
      _ => l10n.actDelete,
    },
    danger: true,
    when: (ChatScope of) => of._may((ChatActs acts) => acts.delete),
    run: (ChatScope of) => of.chats.acts.open(
      EraseSheet(RowAct.delete, <ChatTarget>[
        for (final ChatTarget one in of.targets)
          if (one.acts.delete) one,
      ]),
    ),
  ),
  AppAction<ChatScope>(
    'chat.destroy',
    icon: AppIcon.delete,
    name: (AppLocalizations l10n, ChatScope of) =>
        of.only?.kind == ChatKind.channel
        ? l10n.actDestroyChannel
        : l10n.actDestroyGroup,
    danger: true,
    // Для всіх назавжди: лише по одному.
    when: (ChatScope of) => of.only?.acts.destroy ?? false,
    run: (ChatScope of) =>
        of.chats.acts.open(EraseSheet(RowAct.destroy, of.targets)),
  ),
];
