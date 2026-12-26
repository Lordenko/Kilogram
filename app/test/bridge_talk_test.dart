import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/core/bridge_core_client.dart';
import 'package:kilogram/src/core/bridge_talk.dart';
import 'package:kilogram/src/core/core_client.dart';
import 'package:kilogram/src/rust/api.dart' as api;
import 'package:kilogram/src/rust/api/act.dart' as act;
import 'package:kilogram/src/rust/api/duty.dart' as duty;
import 'package:kilogram/src/rust/api/talk.dart' as rust;

T _news<T extends TalkNews>(rust.TalkInfo info) =>
    (coreEvent(api.FromCore(talk: info), setup: false) as TalkChanged).news
        as T;

List<String> _names(List<Enum> values) => <String>[
  for (final Enum value in values) value.name,
];

const rust.TopicInfo _topic = rust.TopicInfo(
  topic: 7,
  title: 'title',
  color: 0x6FB9F0,
  icon: 1 << 60,
  closed: true,
  hidden: false,
  pinned: true,
  muted: false,
  canEdit: true,
);

void _isTopic(Topic topic) {
  expect(
    (topic.topic, topic.title, topic.color, topic.icon),
    (7, 'title', 0x6FB9F0, 1 << 60),
  );
  expect(
    (topic.closed, topic.hidden, topic.pinned, topic.muted, topic.canEdit),
    (true, false, true, false, true),
  );
}

void main() {
  test('both sides name the same things', () {
    expect(_names(ChatPlaceKind.values), _names(rust.ChatPlaceKind.values));
    expect(_names(SearchFilter.values), _names(rust.SearchFilter.values));
    expect(_names(ForwardLook.values), _names(rust.ForwardLook.values));
    for (final rust.TypingAct act in rust.TypingAct.values) {
      final TypingChanged typing = _news(
        rust.TalkInfo(
          typing: rust.TypingInfo(
            chat: 1,
            topic: 2,
            who: 3,
            name: 'name',
            act: act,
          ),
        ),
      );
      expect(typing.act.name, act.name);
      expect(
        (typing.chat, typing.topic, typing.who, typing.name),
        (1, 2, 3, 'name'),
      );
    }
  });

  test('formatting survives the way to the core and back', () {
    final List<Mark> marks = <Mark>[
      for (final MarkKind kind in MarkKind.values)
        Mark(kind, kind.index, 2, detail: kind.name, number: -kind.index),
    ];
    final List<rust.MarkInfo> sent = marksTo(marks);
    expect(<String>[
      for (final rust.MarkInfo mark in sent) mark.kind.name,
    ], _names(rust.MarkKind.values));
    final NoticeArrived notice = _news(
      rust.TalkInfo(
        notice: rust.NoticeInfo(popup: true, text: 'text', marks: sent),
      ),
    );
    expect((notice.popup, notice.text), (true, 'text'));
    for (final (int n, Mark mark) in notice.marks.indexed) {
      expect(
        (mark.kind, mark.start, mark.len, mark.detail, mark.number),
        (marks[n].kind, n, 2, marks[n].detail, -n),
      );
    }
    expect(notice.marks.length, marks.length);
  });

  test('a list of chats is named the same way back', () {
    for (final ChatPlace place in const <ChatPlace>[
      ChatPlace.all,
      ChatPlace.main,
      ChatPlace.archive,
      ChatPlace.folder(-3),
    ]) {
      expect(placeFrom(placeTo(place)), place);
    }
    expect(const ChatPlace.folder(1) == const ChatPlace.folder(2), isFalse);
  });

  test('what is special about a message and its chat keeps its fields', () {
    final MessageMore message = messageMoreFrom(
      const rust.MessageMore(
        topic: 5,
        stirs: true,
        marks: <rust.MarkInfo>[],
        origin: rust.OriginInfo(name: 'name', chat: -9),
        pinned: true,
        canForward: false,
        canPin: true,
        rank: 'rank',
        reactions: <duty.ReactionInfo>[
          duty.ReactionInfo(
            mark: duty.ReactionMarkInfo(emoji: 'x', custom: 0, paid: false),
            count: 3,
            mine: true,
          ),
          duty.ReactionInfo(
            mark: duty.ReactionMarkInfo(emoji: '', custom: 9, paid: false),
            count: 2,
            mine: false,
          ),
          duty.ReactionInfo(
            mark: duty.ReactionMarkInfo(emoji: '', custom: 0, paid: true),
            count: 1,
            mine: false,
          ),
        ],
      ),
    );
    expect(message.topic, 5);
    expect(message.stirs, isTrue);
    expect(message.marks, isEmpty);
    expect((message.origin!.name, message.origin!.chat), ('name', -9));
    expect(
      (message.pinned, message.canForward, message.canPin),
      (true, false, true),
    );
    expect(message.rank, 'rank');
    expect(
      <(ReactionMark, int, bool)>[
        for (final Reaction one in message.reactions)
          (one.mark, one.count, one.mine),
      ],
      const <(ReactionMark, int, bool)>[
        (ReactionMark.emoji('x'), 3, true),
        (ReactionMark.custom(9), 2, false),
        (ReactionMark.star(), 1, false),
      ],
    );
    expect(message.poll, isNull);
    final ChatMore chat = chatMoreFrom(
      const rust.ChatMore(
        forum: true,
        flat: false,
        topic: _topic,
        canPin: false,
        muted: true,
        canJoin: false,
        canLeave: true,
        trust: duty.TrustKind.scam,
        photo: 5,
        mentions: 2,
        reactions: 3,
        lives: 86400,
        acts: act.ChatActs(
          clear: true,
          clearBoth: false,
          delete: true,
          deleteBoth: false,
          leave: false,
          destroy: true,
          lives: false,
          mute: true,
          report: false,
          link: true,
          mark: false,
        ),
      ),
    );
    expect(chat.trust, Trust.scam);
    expect((chat.mentions, chat.reactions, chat.lives), (2, 3, 86400));
    expect((chat.acts.clear, chat.acts.clearBoth), (true, false));
    _isTopic(chat.topic!);
    expect(
      (chat.forum, chat.canPin, chat.muted, chat.canJoin, chat.canLeave),
      (true, false, true, false, true),
    );
  });

  test('topics keep their fields', () {
    final TopicsChanged topics = _news(
      const rust.TalkInfo(
        topics: rust.TopicListInfo(
          chat: -1,
          first: 2,
          total: 3,
          loading: true,
          canCreate: false,
          canManage: true,
          rows: <rust.TopicRowInfo>[
            rust.TopicRowInfo(
              info: _topic,
              author: 'author',
              out: true,
              read: false,
              delivery: api.DeliveryState.failed,
              content: api.ContentKind.voice,
              text: 'text',
              date: 4,
              unread: 5,
              mentions: 6,
              reactions: 7,
              draft: 'draft',
            ),
          ],
        ),
      ),
    );
    expect((topics.chat, topics.first, topics.total), (-1, 2, 3));
    expect(
      (topics.loading, topics.canCreate, topics.canManage),
      (true, false, true),
    );
    final TopicRow row = topics.rows.single;
    _isTopic(row.info);
    expect((row.author, row.text, row.draft), ('author', 'text', 'draft'));
    expect((row.out, row.read, row.date, row.unread), (true, false, 4, 5));
    expect((row.delivery, row.content), (Delivery.failed, Content.voice));
  });

  test('folders keep their fields', () {
    final FoldersChanged folders = _news(
      const rust.TalkInfo(
        folders: rust.FolderListInfo(
          folders: <rust.FolderInfo>[
            rust.FolderInfo(id: -2, title: 'title', emoticon: '🐱', unread: 3),
          ],
          archived: 4,
          archivedUnread: 5,
        ),
      ),
    );
    final Folder folder = folders.folders.single;
    expect(
      (folder.id, folder.title, folder.emoticon, folder.unread),
      (-2, 'title', '🐱', 3),
    );
    expect((folders.archived, folders.archivedUnread), (4, 5));
    for (int on = 0; on < 8; on++) {
      final FolderBody body = (_news<FolderShown>(
        rust.TalkInfo(
          folder: rust.FolderBodyInfo(
            id: 1,
            title: 'title',
            emoticon: '',
            rules: rust.FolderRules(
              contacts: on == 0,
              strangers: on == 1,
              groups: on == 2,
              channels: on == 3,
              bots: on == 4,
              noMuted: on == 5,
              noRead: on == 6,
              noArchived: on == 7,
            ),
            shared: true,
            chats: const <rust.FolderChatInfo>[
              rust.FolderChatInfo(chat: 6, how: -1, title: 'chat'),
            ],
          ),
        ),
      )).folder;
      final FolderRules rules = body.rules;
      expect(
        <bool>[
          rules.contacts,
          rules.strangers,
          rules.groups,
          rules.channels,
          rules.bots,
          rules.noMuted,
          rules.noRead,
          rules.noArchived,
        ].indexed.where(((int, bool) rule) => rule.$2).single.$1,
        on,
      );
      expect((body.id, body.title, body.shared), (1, 'title', true));
      final FolderChat chat = body.chats.single;
      expect((chat.chat, chat.how, chat.title), (6, -1, 'chat'));
    }
  });

  test('a draft, pins, found things and settings keep their fields', () {
    final Draft draft = _news<DraftChanged>(
      const rust.TalkInfo(
        draft: rust.DraftInfo(
          chat: 1,
          topic: 2,
          reply: act.ReplySpot(id: 3, start: 4, len: 5),
          text: 'text',
          marks: <rust.MarkInfo>[],
        ),
      ),
    ).draft;
    expect(
      (draft.chat, draft.topic, draft.reply, draft.text),
      (1, 2, const ReplySpot(3, start: 4, len: 5), 'text'),
    );
    final PinsChanged pins = _news(
      const rust.TalkInfo(
        pins: rust.PinListInfo(
          chat: 1,
          topic: 2,
          total: 3,
          messages: <api.MessageInfo>[],
        ),
      ),
    );
    expect((pins.chat, pins.topic, pins.total), (1, 2, 3));
    final ChatPrefs prefs = _news<ChatPrefsChanged>(
      const rust.TalkInfo(
        prefs: rust.ChatPrefsInfo(confirm: true, forAll: false, previews: true),
      ),
    ).prefs;
    expect((prefs.confirm, prefs.forAll, prefs.previews), (true, false, true));
    final Found found = _news(
      const rust.TalkInfo(
        found: rust.FoundInfo(
          search: 1,
          loading: true,
          more: false,
          total: 2,
          trouble: api.ChatRefusedWhy.tooMany,
          chats: <rust.FoundChatInfo>[
            rust.FoundChatInfo(
              chat: 3,
              kind: api.ChatKind.channel,
              title: 'title',
              name: 'name',
              known: true,
              trust: duty.TrustKind.scam,
              photo: 6,
            ),
          ],
          messages: <rust.FoundMessageInfo>[
            rust.FoundMessageInfo(
              chat: 4,
              topic: 5,
              id: 6,
              kind: api.ChatKind.group,
              title: 'title',
              author: 'author',
              out: true,
              content: api.ContentKind.photo,
              text: 'text',
              date: 7,
            ),
          ],
        ),
      ),
    );
    expect(
      (found.search, found.loading, found.more, found.total, found.trouble),
      (1, true, false, 2, ChatRefusal.tooMany),
    );
    final FoundChat chat = found.chats.single;
    expect(
      (chat.chat, chat.kind, chat.title, chat.name, chat.known, chat.trust),
      (3, ChatKind.channel, 'title', 'name', true, Trust.scam),
    );
    final FoundMessage message = found.messages.single;
    expect((message.chat, message.topic, message.id), (4, 5, 6));
    expect(
      (message.kind, message.title, message.author, message.text),
      (ChatKind.group, 'title', 'author', 'text'),
    );
    expect(
      (message.out, message.content, message.date),
      (true, Content.photo, 7),
    );
  });
}
