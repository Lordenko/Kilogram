import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart';

import '../rust/api/reach.dart' as rust show MessageReach;
import '../rust/api/talk.dart' as rust;
import 'bridge_act.dart';
import 'bridge_core_client.dart';
import 'bridge_duty.dart';
import 'bridge_reach.dart';
import 'talk.dart';

/// Команди розмов справжньому ядру.
class BridgeTalk implements TalkClient {
  const BridgeTalk();

  @override
  void showTopics(int chat, {required int first, required int count}) =>
      rust.showTopics(chat: chat, first: first, count: count);

  @override
  void openTopic(int chat, int topic, {int at = 0}) =>
      rust.openTopic(chat: chat, topic: topic, at: at);

  @override
  bool createTopic(int chat, String title, {int color = 0, int icon = 0}) =>
      rust.createTopic(chat: chat, title: title, color: color, icon: icon);

  @override
  bool renameTopic(int chat, int topic, String title, {int icon = 0}) =>
      rust.renameTopic(chat: chat, topic: topic, title: title, icon: icon);

  @override
  void closeTopic(int chat, int topic, {required bool on}) =>
      rust.closeTopic(chat: chat, topic: topic, on_: on);

  @override
  void pinTopic(int chat, int topic, {required bool on}) =>
      rust.pinTopic(chat: chat, topic: topic, on_: on);

  @override
  void hideTopic(int chat, int topic, {required bool on}) =>
      rust.hideTopic(chat: chat, topic: topic, on_: on);

  @override
  void deleteTopic(int chat, int topic) =>
      rust.deleteTopic(chat: chat, topic: topic);

  @override
  void watchFolders() => rust.watchFolders();

  @override
  void showFolder(int id) => rust.showFolder(id: id);

  @override
  bool saveFolder(FolderBody folder, {bool local = false}) => rust.saveFolder(
    folder: rust.FolderBodyInfo(
      id: folder.id,
      title: folder.title,
      emoticon: folder.emoticon,
      rules: rust.FolderRules(
        contacts: folder.rules.contacts,
        strangers: folder.rules.strangers,
        groups: folder.rules.groups,
        channels: folder.rules.channels,
        bots: folder.rules.bots,
        noMuted: folder.rules.noMuted,
        noRead: folder.rules.noRead,
        noArchived: folder.rules.noArchived,
      ),
      shared: folder.shared,
      chats: <rust.FolderChatInfo>[
        for (final FolderChat chat in folder.chats)
          rust.FolderChatInfo(
            chat: chat.chat,
            how: chat.how,
            title: chat.title,
          ),
      ],
    ),
    local: local,
  );

  @override
  void deleteFolder(int id) => rust.deleteFolder(id: id);

  @override
  bool orderFolders(List<int> ids) => rust.orderFolders(ids: ids);

  @override
  bool orderPinnedChats(ChatPlace place, List<int> chats) =>
      rust.orderPinnedChats(
        place: placeTo(place),
        chats: Int64List.fromList(chats),
      );

  @override
  void joinChat(int chat, {required bool on}) =>
      rust.joinChat(chat: chat, on_: on);

  @override
  void pinMessage(int chat, int id, {required bool loud, required bool both}) =>
      rust.pinMessage(chat: chat, id: id, loud: loud, both: both);

  @override
  void unpinMessage(int chat, int id) => rust.unpinMessage(chat: chat, id: id);

  @override
  void unpinAll(int chat) => rust.unpinAll(chat: chat);

  @override
  bool forward(
    List<int> ids, {
    required int from,
    required int to,
    int topic = 0,
    ForwardLook look = ForwardLook.whole,
  }) => rust.forwardMessages(
    from: from,
    to: to,
    topic: topic,
    ids: Int64List.fromList(ids),
    look: lookTo(look),
  );

  @override
  bool saveDraft(Draft draft) => rust.saveDraft(
    chat: draft.chat,
    topic: draft.topic,
    reply: replyTo(draft.reply),
    text: draft.text,
    marks: marksTo(draft.marks),
  );

  @override
  bool search(
    int search,
    String query, {
    int chat = 0,
    int topic = 0,
    SearchFilter filter = SearchFilter.all,
  }) => rust.search(
    number: search,
    chat: chat,
    topic: topic,
    filter: filterTo(filter),
    query: query,
  );

  @override
  void moreFound(int search) => rust.moreFound(number: search);

  @override
  void stopSearch() => rust.stopSearch();

  @override
  void askChatPrefs() => rust.askChatPrefs();

  @override
  void setChatPrefs(ChatPrefs prefs) => rust.setChatPrefs(
    prefs: rust.ChatPrefsInfo(
      confirm: prefs.confirm,
      forAll: prefs.forAll,
      previews: prefs.previews,
    ),
  );
}

/// Новина мосту для екранів; `null` — міст не сказав нічого.
TalkNews? talkNews(rust.TalkInfo info) {
  if (info.topics case final rust.TopicListInfo list) {
    return TopicsChanged(
      chat: list.chat,
      first: list.first,
      total: list.total,
      loading: list.loading,
      canCreate: list.canCreate,
      canManage: list.canManage,
      rows: list.rows.map(_topicRow).toList(growable: false),
    );
  }
  if (info.folders case final rust.FolderListInfo list) {
    return FoldersChanged(
      folders: <Folder>[
        for (final rust.FolderInfo folder in list.folders)
          Folder(
            id: folder.id,
            title: folder.title,
            emoticon: folder.emoticon,
            unread: folder.unread,
          ),
      ],
      archived: list.archived,
      archivedUnread: list.archivedUnread,
    );
  }
  if (info.folder case final rust.FolderBodyInfo folder) {
    return FolderShown(_folder(folder));
  }
  if (info.pins case final rust.PinListInfo pins) {
    return PinsChanged(
      chat: pins.chat,
      topic: pins.topic,
      total: pins.total,
      messages: pins.messages.map(messageFrom).toList(growable: false),
    );
  }
  if (info.draft case final rust.DraftInfo draft) {
    return DraftChanged(
      Draft(
        chat: draft.chat,
        topic: draft.topic,
        reply: replyFrom(draft.reply),
        text: draft.text,
        marks: marksFrom(draft.marks),
      ),
    );
  }
  if (info.typing case final rust.TypingInfo typing) {
    return TypingChanged(
      chat: typing.chat,
      topic: typing.topic,
      who: typing.who,
      name: typing.name,
      act: _act(typing.act),
    );
  }
  if (info.notice case final rust.NoticeInfo notice) {
    return NoticeArrived(
      notice.text,
      marks: marksFrom(notice.marks),
      popup: notice.popup,
    );
  }
  if (info.found case final rust.FoundInfo found) {
    return _found(found);
  }
  if (info.prefs case final rust.ChatPrefsInfo prefs) {
    return ChatPrefsChanged(
      ChatPrefs(
        confirm: prefs.confirm,
        forAll: prefs.forAll,
        previews: prefs.previews,
      ),
    );
  }
  return null;
}

rust.SearchFilter filterTo(SearchFilter filter) => switch (filter) {
  SearchFilter.all => rust.SearchFilter.all,
  SearchFilter.media => rust.SearchFilter.media,
  SearchFilter.files => rust.SearchFilter.files,
  SearchFilter.links => rust.SearchFilter.links,
  SearchFilter.voice => rust.SearchFilter.voice,
  SearchFilter.music => rust.SearchFilter.music,
};

ChatPlace placeFrom(rust.ChatPlace place) => ChatPlace(switch (place.kind) {
  rust.ChatPlaceKind.all => ChatPlaceKind.all,
  rust.ChatPlaceKind.main => ChatPlaceKind.main,
  rust.ChatPlaceKind.archive => ChatPlaceKind.archive,
  rust.ChatPlaceKind.folder => ChatPlaceKind.folder,
}, folder: place.folder);

rust.ChatPlace placeTo(ChatPlace place) => rust.ChatPlace(
  kind: switch (place.kind) {
    ChatPlaceKind.all => rust.ChatPlaceKind.all,
    ChatPlaceKind.main => rust.ChatPlaceKind.main,
    ChatPlaceKind.archive => rust.ChatPlaceKind.archive,
    ChatPlaceKind.folder => rust.ChatPlaceKind.folder,
  },
  folder: place.folder,
);

ChatRowMore rowMoreFrom(rust.ChatRowMore more) => ChatRowMore(
  forum: more.forum,
  muted: more.muted,
  draft: more.draft,
  trust: trustFrom(more.trust),
  photo: more.photo,
  acts: chatActsFrom(more.acts),
  tags: more.tags.toList(growable: false),
  mentions: more.mentions,
  reactions: more.reactions,
  deed: deedFrom(more.deed),
);

ChatMore chatMoreFrom(rust.ChatMore more) => ChatMore(
  forum: more.forum,
  topic: switch (more.topic) {
    final rust.TopicInfo topic => _topic(topic),
    null => null,
  },
  canPin: more.canPin,
  muted: more.muted,
  canJoin: more.canJoin,
  canLeave: more.canLeave,
  trust: trustFrom(more.trust),
  photo: more.photo,
  acts: chatActsFrom(more.acts),
  mentions: more.mentions,
  reactions: more.reactions,
  lives: more.lives,
  flat: more.flat,
);

MessageMore messageMoreFrom(rust.MessageMore more) => MessageMore(
  topic: more.topic,
  marks: marksFrom(more.marks),
  origin: switch (more.origin) {
    final rust.OriginInfo origin => Origin(
      name: origin.name,
      chat: origin.chat,
    ),
    null => null,
  },
  pinned: more.pinned,
  canForward: more.canForward,
  canPin: more.canPin,
  rank: more.rank,
  reactions: reactionsFrom(more.reactions),
  poll: pollFrom(more.poll),
  stirs: more.stirs,
  reach: switch (more.reach) {
    final rust.MessageReach reach => messageReachFrom(reach),
    null => null,
  },
);

List<Mark> marksFrom(List<rust.MarkInfo> marks) => <Mark>[
  for (final rust.MarkInfo mark in marks)
    Mark(
      _markFrom(mark.kind),
      mark.start,
      mark.len,
      detail: mark.detail,
      number: mark.number,
    ),
];

List<rust.MarkInfo> marksTo(List<Mark> marks) => <rust.MarkInfo>[
  for (final Mark mark in marks)
    rust.MarkInfo(
      kind: _markTo(mark.kind),
      start: mark.start,
      len: mark.len,
      detail: mark.detail,
      number: mark.number,
    ),
];

Topic _topic(rust.TopicInfo topic) => Topic(
  topic: topic.topic,
  title: topic.title,
  color: topic.color,
  icon: topic.icon,
  closed: topic.closed,
  hidden: topic.hidden,
  pinned: topic.pinned,
  muted: topic.muted,
  canEdit: topic.canEdit,
);

TopicRow _topicRow(rust.TopicRowInfo row) => TopicRow(
  info: _topic(row.info),
  author: row.author,
  out: row.out,
  read: row.read,
  delivery: deliveryFrom(row.delivery),
  content: contentFrom(row.content),
  text: row.text,
  date: row.date,
  unread: row.unread,
  draft: row.draft,
  mentions: row.mentions,
  reactions: row.reactions,
  deed: deedFrom(row.deed),
);

FolderBody _folder(rust.FolderBodyInfo folder) => FolderBody(
  id: folder.id,
  title: folder.title,
  emoticon: folder.emoticon,
  rules: FolderRules(
    contacts: folder.rules.contacts,
    strangers: folder.rules.strangers,
    groups: folder.rules.groups,
    channels: folder.rules.channels,
    bots: folder.rules.bots,
    noMuted: folder.rules.noMuted,
    noRead: folder.rules.noRead,
    noArchived: folder.rules.noArchived,
  ),
  shared: folder.shared,
  chats: <FolderChat>[
    for (final rust.FolderChatInfo chat in folder.chats)
      FolderChat(chat.chat, how: chat.how, title: chat.title),
  ],
);

Found _found(rust.FoundInfo found) => Found(
  search: found.search,
  loading: found.loading,
  more: found.more,
  total: found.total,
  trouble: switch (found.trouble) {
    null => null,
    final why => refusalFrom(why),
  },
  chats: <FoundChat>[
    for (final rust.FoundChatInfo chat in found.chats)
      FoundChat(
        chat: chat.chat,
        kind: chatKindFrom(chat.kind),
        title: chat.title,
        name: chat.name,
        known: chat.known,
        trust: trustFrom(chat.trust),
        photo: chat.photo,
      ),
  ],
  messages: <FoundMessage>[
    for (final rust.FoundMessageInfo message in found.messages)
      FoundMessage(
        chat: message.chat,
        topic: message.topic,
        id: message.id,
        kind: chatKindFrom(message.kind),
        title: message.title,
        author: message.author,
        out: message.out,
        content: contentFrom(message.content),
        text: message.text,
        date: message.date,
      ),
  ],
);

TypingAct _act(rust.TypingAct act) => switch (act) {
  rust.TypingAct.nothing => TypingAct.nothing,
  rust.TypingAct.text => TypingAct.text,
  rust.TypingAct.voice => TypingAct.voice,
  rust.TypingAct.video => TypingAct.video,
  rust.TypingAct.round => TypingAct.round,
  rust.TypingAct.photo => TypingAct.photo,
  rust.TypingAct.file => TypingAct.file,
  rust.TypingAct.sticker => TypingAct.sticker,
  rust.TypingAct.game => TypingAct.game,
};

MarkKind _markFrom(rust.MarkKind kind) => switch (kind) {
  rust.MarkKind.bold => MarkKind.bold,
  rust.MarkKind.italic => MarkKind.italic,
  rust.MarkKind.underline => MarkKind.underline,
  rust.MarkKind.strike => MarkKind.strike,
  rust.MarkKind.spoiler => MarkKind.spoiler,
  rust.MarkKind.code => MarkKind.code,
  rust.MarkKind.pre => MarkKind.pre,
  rust.MarkKind.quote => MarkKind.quote,
  rust.MarkKind.foldedQuote => MarkKind.foldedQuote,
  rust.MarkKind.link => MarkKind.link,
  rust.MarkKind.person => MarkKind.person,
  rust.MarkKind.emoji => MarkKind.emoji,
  rust.MarkKind.mention => MarkKind.mention,
  rust.MarkKind.hashtag => MarkKind.hashtag,
  rust.MarkKind.command => MarkKind.command,
  rust.MarkKind.url => MarkKind.url,
  rust.MarkKind.email => MarkKind.email,
  rust.MarkKind.phone => MarkKind.phone,
  rust.MarkKind.cashtag => MarkKind.cashtag,
  rust.MarkKind.card => MarkKind.card,
};

rust.MarkKind _markTo(MarkKind kind) => switch (kind) {
  MarkKind.bold => rust.MarkKind.bold,
  MarkKind.italic => rust.MarkKind.italic,
  MarkKind.underline => rust.MarkKind.underline,
  MarkKind.strike => rust.MarkKind.strike,
  MarkKind.spoiler => rust.MarkKind.spoiler,
  MarkKind.code => rust.MarkKind.code,
  MarkKind.pre => rust.MarkKind.pre,
  MarkKind.quote => rust.MarkKind.quote,
  MarkKind.foldedQuote => rust.MarkKind.foldedQuote,
  MarkKind.link => rust.MarkKind.link,
  MarkKind.person => rust.MarkKind.person,
  MarkKind.emoji => rust.MarkKind.emoji,
  MarkKind.mention => rust.MarkKind.mention,
  MarkKind.hashtag => rust.MarkKind.hashtag,
  MarkKind.command => rust.MarkKind.command,
  MarkKind.url => rust.MarkKind.url,
  MarkKind.email => rust.MarkKind.email,
  MarkKind.phone => rust.MarkKind.phone,
  MarkKind.cashtag => rust.MarkKind.cashtag,
  MarkKind.card => rust.MarkKind.card,
};
