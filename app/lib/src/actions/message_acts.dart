import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

import '../chats/acts.dart';
import '../chats/chats.dart';
import '../chats/picks.dart';
import '../chats/text_pick.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../l10n/generated/app_localizations.dart';
import 'action.dart';

/// Що дії просять в екрана: поле вводу, питання й перехід — його.
abstract interface class ChatHost {
  /// Відповісти на [message], а з [spot] — на його фрагмент.
  void replyTo(Message message, {ReplySpot? spot});
  void edit(Message message);
  void replaceFile(Message message);
  void askDelete(List<Message> messages);
  void askPin(Message message);
  void goTo(int id);
  void forward(List<Message> messages);
  void copy(String text);
  void copyPicture(Message message);

  /// Текст кількох повідомлень: хто, коли й що.
  String quoted(List<Message> messages);
}

/// Повідомлення відкритого чату.
class MessageScope {
  const MessageScope({
    required this.chats,
    required this.chat,
    required this.message,
    required this.host,
  });

  final Chats chats;
  final OpenChat chat;
  final Message message;
  final ChatHost host;

  bool get isSent => message.id > 0;
  bool get isService => message.content.isService;
  Media? get file => message.sentFile;

  /// Виділене мишею саме в ньому.
  PickedText? get picked => chat.texts.of(message.id);

  bool get canReply => isSent && !isService && chat.canWrite;
}

const SingleActivator _copyKey = SingleActivator(
  LogicalKeyboardKey.keyC,
  control: true,
);
const SingleActivator _deleteKey = SingleActivator(LogicalKeyboardKey.delete);

/// Усе, що можна зробити з одним повідомленням, — у порядку меню.
final List<AppAction<MessageScope>> messageActs = <AppAction<MessageScope>>[
  AppAction<MessageScope>(
    'message.copySelected',
    icon: AppIcon.copy,
    name: (AppLocalizations l10n, _) => l10n.actCopySelected,
    // Перша зі скороченням Ctrl+C: виділене важить більше за все повідомлення.
    keys: const <SingleActivator>[_copyKey],
    when: (MessageScope of) => of.picked != null,
    run: (MessageScope of) => of.host.copy(of.picked!.text),
  ),
  AppAction<MessageScope>(
    'message.replyQuote',
    icon: AppIcon.reply,
    name: (AppLocalizations l10n, _) => l10n.actQuote,
    // Секретний чат фрагмента не передає: там відповідають на все повідомлення.
    when: (MessageScope of) =>
        of.canReply &&
        of.chat.kind != ChatKind.secret &&
        of.picked?.spot != null,
    run: (MessageScope of) =>
        of.host.replyTo(of.message, spot: of.picked!.spot),
  ),
  AppAction<MessageScope>(
    'message.openPicture',
    icon: AppIcon.image,
    name: (AppLocalizations l10n, _) => l10n.photoOpen,
    when: (MessageScope of) => of.file?.picture ?? false,
    run: (MessageScope of) => of.chat.commandsFor(of.message).open(),
  ),
  AppAction<MessageScope>(
    'message.play',
    icon: AppIcon.play,
    name: (AppLocalizations l10n, _) => l10n.filmPlay,
    when: (MessageScope of) => of.file?.kind.isFilm ?? false,
    run: (MessageScope of) => of.chat.commandsFor(of.message).open(),
  ),
  AppAction<MessageScope>(
    'message.openOnce',
    icon: AppIcon.image,
    name: (AppLocalizations l10n, _) => l10n.onceOpen,
    when: (MessageScope of) => of.message.canOpen,
    run: (MessageScope of) => of.chat.commandsFor(of.message).open(),
  ),
  AppAction<MessageScope>(
    'message.stopFile',
    icon: AppIcon.remove,
    name: (AppLocalizations l10n, _) => l10n.fileStop,
    when: (MessageScope of) => _moves(of) && !of.message.isLeaving,
    run: (MessageScope of) => of.chat.commandsFor(of.message).stop(),
  ),
  AppAction<MessageScope>(
    'message.saveFile',
    icon: AppIcon.download,
    name: (AppLocalizations l10n, _) => l10n.fileSave,
    when: (MessageScope of) => !_moves(of) && (of.file?.save ?? false),
    run: (MessageScope of) => of.chat.commandsFor(of.message).save(),
  ),
  AppAction<MessageScope>(
    'message.retry',
    icon: AppIcon.restart,
    name: (AppLocalizations l10n, _) => l10n.messageRetry,
    when: (MessageScope of) => of.message.delivery == Delivery.failed,
    run: (MessageScope of) => of.chat.retry(of.message.id),
  ),
  AppAction<MessageScope>(
    'message.reply',
    icon: AppIcon.reply,
    name: (AppLocalizations l10n, _) => l10n.messageReply,
    when: (MessageScope of) => of.canReply,
    run: (MessageScope of) => of.host.replyTo(of.message),
  ),
  AppAction<MessageScope>(
    'message.goToReply',
    icon: AppIcon.showInChat,
    name: (AppLocalizations l10n, _) => l10n.messageGoToReply,
    when: (MessageScope of) => (of.message.reply?.id ?? 0) != 0,
    run: (MessageScope of) => of.host.goTo(of.message.reply!.id),
  ),
  AppAction<MessageScope>(
    'message.copy',
    icon: AppIcon.copy,
    name: (AppLocalizations l10n, _) => l10n.messageCopy,
    keys: const <SingleActivator>[_copyKey],
    when: (MessageScope of) =>
        !of.isService &&
        of.message.text.isNotEmpty &&
        of.chat.canCopy(of.message),
    run: (MessageScope of) => of.host.copy(of.message.text),
  ),
  AppAction<MessageScope>(
    'message.copyPicture',
    icon: AppIcon.image,
    name: (AppLocalizations l10n, _) => l10n.actCopyPicture,
    when: (MessageScope of) =>
        of.isSent &&
        (of.file?.picture ?? false) &&
        !of.file!.isSticker &&
        // Файл, якого не можна зберегти, не можна й скопіювати.
        of.file!.save &&
        of.message.once == OnceStage.no &&
        of.chat.canCopy(of.message),
    run: (MessageScope of) => of.host.copyPicture(of.message),
  ),
  AppAction<MessageScope>(
    'message.copyLink',
    icon: AppIcon.link,
    name: (AppLocalizations l10n, _) => l10n.actCopyLink,
    when: (MessageScope of) =>
        of.isSent && !of.isService && (of.chat.info?.more.acts.link ?? false),
    run: (MessageScope of) => of.chat.acts.askLink(of.chat.chat, of.message.id),
  ),
  AppAction<MessageScope>(
    'message.edit',
    icon: AppIcon.edit,
    name: (AppLocalizations l10n, _) => l10n.messageEdit,
    when: _canEdit,
    run: (MessageScope of) => of.host.edit(of.message),
  ),
  AppAction<MessageScope>(
    'message.replaceFile',
    icon: AppIcon.attach,
    name: (AppLocalizations l10n, _) => l10n.actReplaceFile,
    when: (MessageScope of) =>
        _canEdit(of) &&
        of.chat.kind != ChatKind.secret &&
        of.chat.attachment.file == null &&
        switch (of.file?.kind) {
          MediaKind.file ||
          MediaKind.music ||
          MediaKind.picture ||
          MediaKind.video ||
          MediaKind.gif => true,
          _ => false,
        },
    run: (MessageScope of) => of.host.replaceFile(of.message),
  ),
  AppAction<MessageScope>(
    'message.forward',
    icon: AppIcon.forward,
    name: (AppLocalizations l10n, _) => l10n.talkForward,
    when: (MessageScope of) => of.message.more.canForward,
    run: (MessageScope of) => of.host.forward(<Message>[of.message]),
  ),
  AppAction<MessageScope>(
    'message.keep',
    icon: AppIcon.archive,
    name: (AppLocalizations l10n, _) => l10n.talkKeep,
    when: (MessageScope of) =>
        of.message.more.canForward && of.chat.kind != ChatKind.saved,
    run: (MessageScope of) => of.chats.keep(of.chat, <int>[of.message.id]),
  ),
  AppAction<MessageScope>(
    'message.unpin',
    icon: AppIcon.unpin,
    name: (AppLocalizations l10n, _) => l10n.talkUnpin,
    when: (MessageScope of) => _canPin(of) && of.message.more.pinned,
    run: (MessageScope of) => of.chat.unpinMessage(of.message.id),
  ),
  AppAction<MessageScope>(
    'message.pin',
    icon: AppIcon.pin,
    name: (AppLocalizations l10n, _) => l10n.talkPin,
    when: (MessageScope of) => _canPin(of) && !of.message.more.pinned,
    run: (MessageScope of) => of.host.askPin(of.message),
  ),
  AppAction<MessageScope>(
    'message.select',
    icon: AppIcon.select,
    name: (AppLocalizations l10n, _) => l10n.actSelect,
    when: (MessageScope of) => MessagePicks.can(of.message),
    run: (MessageScope of) => of.chat.picks.start(first: <Message>[of.message]),
  ),
  AppAction<MessageScope>(
    'message.who',
    icon: AppIcon.read,
    name: (AppLocalizations l10n, _) => l10n.actWho,
    when: (MessageScope of) =>
        of.isSent &&
        !of.isService &&
        switch (of.chat.kind) {
          ChatKind.person => of.message.out,
          ChatKind.group =>
            of.message.out || of.message.more.reactions.isNotEmpty,
          _ => false,
        },
    run: (MessageScope of) =>
        of.chat.acts.open(WhoSheet(of.chat.chat, of.message.id)),
  ),
  AppAction<MessageScope>(
    'message.report',
    icon: AppIcon.report,
    name: (AppLocalizations l10n, _) => l10n.actReport,
    danger: true,
    when: (MessageScope of) =>
        of.isSent &&
        !of.isService &&
        !of.message.out &&
        (of.chat.info?.more.acts.report ?? false),
    run: (MessageScope of) =>
        of.chat.acts.askReport(of.chat.chat, <int>[of.message.id]),
  ),
  AppAction<MessageScope>(
    'message.delete',
    icon: AppIcon.delete,
    name: (AppLocalizations l10n, MessageScope of) =>
        of.isSent ? l10n.messageDelete : l10n.messageDiscard,
    keys: const <SingleActivator>[_deleteKey],
    danger: true,
    when: (MessageScope of) =>
        !of.isSent || of.message.canRevoke || of.message.canDelete,
    run: (MessageScope of) => of.host.askDelete(<Message>[of.message]),
  ),
];

bool _moves(MessageScope of) => of.chat.movingOf(of.message.id) != null;

bool _canPin(MessageScope of) => of.isSent && of.message.more.canPin;

/// Довше за межу поле обрізало б, а з ним — і саме повідомлення.
bool _canEdit(MessageScope of) =>
    of.isSent &&
    of.chat.canWrite &&
    of.message.canEdit &&
    of.message.text.length <= messageMax;

/// Вибрані повідомлення.
class PicksScope {
  const PicksScope({
    required this.chats,
    required this.chat,
    required this.messages,
    required this.host,
  });

  final Chats chats;
  final OpenChat chat;

  /// Від найстарішого.
  final List<Message> messages;
  final ChatHost host;

  bool get _acts => messages.isNotEmpty && !chat.picks.reports;

  /// Прибрати можна, коли всі — однаково: у себе чи в усіх.
  bool get canDelete =>
      messages.every((Message one) => one.canDelete) ||
      messages.every((Message one) => one.canRevoke);
}

/// Усе, що можна зробити з кількома повідомленнями одразу.
final List<AppAction<PicksScope>> pickedActs = <AppAction<PicksScope>>[
  AppAction<PicksScope>(
    'picked.forward',
    icon: AppIcon.forward,
    name: (AppLocalizations l10n, _) => l10n.talkForward,
    when: (PicksScope of) =>
        of._acts && of.messages.every((Message one) => one.more.canForward),
    run: (PicksScope of) => of.host.forward(of.messages),
  ),
  AppAction<PicksScope>(
    'picked.copy',
    icon: AppIcon.copy,
    name: (AppLocalizations l10n, _) => l10n.messageCopy,
    keys: const <SingleActivator>[_copyKey],
    when: (PicksScope of) =>
        of._acts &&
        of.messages.every(of.chat.canCopy) &&
        of.messages.any((Message one) => one.text.isNotEmpty),
    run: (PicksScope of) {
      of.host.copy(of.host.quoted(of.messages));
      of.chat.picks.stop();
    },
  ),
  AppAction<PicksScope>(
    'picked.keep',
    icon: AppIcon.archive,
    name: (AppLocalizations l10n, _) => l10n.talkKeep,
    when: (PicksScope of) =>
        of._acts &&
        of.chat.kind != ChatKind.saved &&
        of.messages.every((Message one) => one.more.canForward),
    run: (PicksScope of) {
      of.chats.keep(of.chat, <int>[
        for (final Message one in of.messages) one.id,
      ]);
      of.chat.picks.stop();
    },
  ),
  AppAction<PicksScope>(
    'picked.report',
    icon: AppIcon.report,
    name: (AppLocalizations l10n, _) => l10n.actReport,
    danger: true,
    when: (PicksScope of) =>
        of.messages.isNotEmpty && (of.chat.info?.more.acts.report ?? false),
    run: (PicksScope of) {
      of.chat.acts.askReport(of.chat.chat, <int>[
        for (final Message one in of.messages) one.id,
      ]);
      of.chat.picks.stop();
    },
  ),
  AppAction<PicksScope>(
    'picked.delete',
    icon: AppIcon.delete,
    name: (AppLocalizations l10n, _) => l10n.messageDelete,
    keys: const <SingleActivator>[_deleteKey],
    danger: true,
    when: (PicksScope of) => of._acts && of.canDelete,
    run: (PicksScope of) => of.host.askDelete(of.messages),
  ),
];
