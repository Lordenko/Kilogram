import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/app.dart';
import 'package:kilogram/src/core/core_client.dart';
import 'package:kilogram/src/design/generated.dart';
import 'package:kilogram/src/dev/fake_core_client.dart';
import 'package:kilogram/src/l10n/generated/app_localizations.dart';
import 'package:kilogram/src/screens/chat_list_view.dart';
import 'package:kilogram/src/screens/chat_row_tile.dart';
import 'package:kilogram/src/screens/folder_places.dart';
import 'package:kilogram/src/screens/message_list.dart';
import 'package:kilogram/src/screens/search_view.dart';
import 'package:kilogram/src/screens/topic_face.dart';
import 'package:kilogram/src/screens/topics_view.dart';
import 'package:kilogram/src/widgets/entry_field.dart';
import 'package:kilogram/src/widgets/message_field.dart';
import 'package:kilogram/src/widgets/search_field.dart';
import 'package:material_ui/material_ui.dart';

import 'support.dart';

const int _ann = 11;
const int _forum = -12;
const int _news = -13;

final AppLocalizations _l10n = lookupAppLocalizations(const Locale('en'));

class _Core extends FakeCoreClient {
  _Core() : super(first: const SessionScreen());

  final List<String> commands = <String>[];
  final List<Mark> marks = <Mark>[];

  @override
  final HeardTalk talk = HeardTalk();

  @override
  final HeardAct acts = HeardAct();

  List<String> take() {
    final List<String> taken = <String>[...commands];
    commands.clear();
    return taken;
  }

  @override
  void userActive() {}

  @override
  void showChats({
    required int first,
    required int count,
    ChatPlace place = ChatPlace.all,
  }) => commands.add('chats ${Heard.wordOf(place)}');

  @override
  void openChat(int chat, {int at = 0}) => commands.add('open $chat $at');

  @override
  void closeChat() => commands.add('close');

  @override
  void readChat(int chat, int id) {}

  @override
  void typing(int chat) {}

  @override
  bool sendText(
    int chat,
    String text, {
    int topic = 0,
    ReplySpot reply = ReplySpot.none,
    List<Mark> marks = const <Mark>[],
    bool quiet = false,
  }) {
    commands.add('send $chat/$topic $text');
    this.marks
      ..clear()
      ..addAll(marks);
    return true;
  }

  @override
  void deleteMessage(int chat, int id, {required bool forAll}) =>
      commands.add('delete $id $forAll');
}

const ChatRow _annRow = ChatRow(
  chat: _ann,
  kind: ChatKind.person,
  title: 'Ann',
  date: 1,
  text: 'hello',
);
const ChatRow _forumRow = ChatRow(
  chat: _forum,
  kind: ChatKind.group,
  title: 'Forum',
  date: 1,
  text: 'topics',
  more: ChatRowMore(forum: true, muted: true),
);

const FoldersChanged _folders = FoldersChanged(
  folders: <Folder>[
    Folder(id: 0),
    Folder(id: 2, title: 'Work', emoticon: '💼', unread: 3),
    Folder(id: -1, title: 'Mine'),
  ],
  archived: 1,
);

ChatInfo _info(int chat, {ChatMore more = const ChatMore()}) => ChatInfo(
  chat: chat,
  kind: chat > 0 ? ChatKind.person : ChatKind.group,
  title: chat > 0 ? 'Ann' : 'Forum',
  canWrite: true,
  more: more,
);

Message _message(
  int id,
  String text, {
  MessageMore more = const MessageMore(canForward: true, canPin: true),
  bool out = false,
}) => Message(
  id: id,
  date: 1000000,
  text: text,
  out: out,
  canRevoke: true,
  canDelete: true,
  more: more,
);

HistoryLoaded _history(int chat, List<Message> messages, {int topic = 0}) =>
    HistoryLoaded(
      History(
        chat: chat,
        topic: topic,
        part: HistoryPart.opened,
        start: true,
        end: true,
        at: 0,
        messages: messages,
      ),
    );

const Size _wide = Size(1200, 800);
const Size _narrow = Size(420, 800);

Future<void> _settle(WidgetTester tester) async {
  await tester.pump();
  await tester.pump();
}

Future<void> _emit(WidgetTester tester, _Core core, CoreEvent event) async {
  core.emit(event);
  await _settle(tester);
}

Future<void> _tell(WidgetTester tester, _Core core, TalkNews news) =>
    _emit(tester, core, TalkChanged(news));

Future<_Core> _show(
  WidgetTester tester, {
  Size size = _wide,
  FoldersChanged folders = const FoldersChanged(),
}) async {
  tester.view.devicePixelRatio = 1;
  tester.view.physicalSize = size;
  addTearDown(tester.view.reset);
  tester.platformDispatcher.localesTestValue = const <Locale>[Locale('en')];
  addTearDown(tester.platformDispatcher.clearLocalesTestValue);
  final _Core core = _Core();
  await tester.pumpWidget(KilogramApp(core: core));
  await tester.pump();
  await _emit(tester, core, const AccountChanged('Me'));
  await _tell(tester, core, folders);
  await _emit(
    tester,
    core,
    const ChatsChanged(
      ChatList(total: 2, loading: false, rows: <ChatRow>[_annRow, _forumRow]),
    ),
  );
  core.take();
  core.talk.take();
  return core;
}

Finder _row(int chat) => find.descendant(
  of: find.byType(ChatListView),
  matching: find.byKey(ValueKey<int>(chat)),
);

Finder _at(int id) => find.descendant(
  of: find.byType(MessageList),
  matching: find.byKey(ValueKey<int>(id)),
);

/// Чат з Ann, у якому ядро вже все сказало.
Future<_Core> _open(
  WidgetTester tester, {
  Size size = _wide,
  List<Message>? messages,
  ChatMore more = const ChatMore(canPin: true),
}) async {
  final _Core core = await _show(tester, size: size);
  await tester.tap(_row(_ann));
  await _settle(tester);
  await _emit(tester, core, ChatChanged(_info(_ann, more: more)));
  await _emit(
    tester,
    core,
    _history(
      _ann,
      messages ?? <Message>[_message(1, 'one'), _message(2, 'two')],
    ),
  );
  core.take();
  core.talk.take();
  return core;
}

Future<void> _press(WidgetTester tester, Finder target) async {
  await tester.ensureVisible(target);
  await _settle(tester);
  await tester.tap(target);
  await _settle(tester);
}

Future<void> _menuOf(WidgetTester tester, Finder row) async {
  await tester.tapAt(tester.getCenter(row), buttons: kSecondaryMouseButton);
  await _settle(tester);
}

Future<void> _choose(WidgetTester tester, String item) async {
  await tester.tap(find.widgetWithText(MenuItemButton, item));
  await _settle(tester);
}

Finder get _field => find.descendant(
  of: find.byType(MessageField),
  matching: find.byType(EditableText),
);

Finder get _query => find.descendant(
  of: find.byType(SearchField),
  matching: find.byType(EditableText),
);

Future<void> _ctrl(WidgetTester tester, LogicalKeyboardKey key) async {
  await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
  await tester.sendKeyEvent(key);
  await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
  await tester.pump();
}

void main() {
  setUp(
    () => TestWidgetsFlutterBinding.ensureInitialized()
        .handleAppLifecycleStateChanged(AppLifecycleState.resumed),
  );

  group('folders', () {
    testWidgets('stand in a column and change the list', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(tester, folders: _folders);
      expect(find.byType(FoldersColumn), findsOneWidget);
      expect(find.byType(FoldersStrip), findsNothing);
      expect(byAppIcon(AppIcon.folderWork), findsOneWidget);
      await _press(tester, find.text('Work'));
      expect(core.take(), contains('chats folder 2'));
      // Рядки попередньої папки під новою назвою не стоять.
      expect(find.byType(ChatRowTile), findsNothing);
      await _press(tester, find.text(_l10n.chatArchive));
      expect(core.take(), contains('chats archive'));
      // Архів спорожнів: дивитись там більше нема на що.
      await _tell(tester, core, FoldersChanged(folders: _folders.folders));
      expect(core.take(), contains('chats all'));
    });

    testWidgets('become a strip in a narrow window', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(tester, size: _narrow, folders: _folders);
      expect(find.byType(FoldersColumn), findsNothing);
      await _press(
        tester,
        find.descendant(
          of: find.byType(FoldersStrip),
          matching: find.text('Mine'),
        ),
      );
      expect(core.take(), contains('chats folder -1'));
    });

    testWidgets('are not shown while there is nothing to choose', (
      WidgetTester tester,
    ) async {
      await _show(
        tester,
        folders: const FoldersChanged(folders: <Folder>[Folder(id: 0)]),
      );
      expect(find.byType(FoldersColumn), findsNothing);
      expect(find.byType(FoldersStrip), findsNothing);
    });

    testWidgets('take and lose a chat from its menu', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(tester, folders: _folders);
      await _menuOf(tester, _row(_ann));
      await tester.tap(find.widgetWithText(SubmenuButton, _l10n.talkToFolder));
      await _settle(tester);
      await _choose(tester, 'Work');
      expect(core.talk.take(), <String>['showFolder(2)']);
      const FolderBody body = FolderBody(
        id: 2,
        title: 'Work',
        chats: <FolderChat>[FolderChat(_forum, how: 1)],
      );
      await _tell(tester, core, const FolderShown(body));
      expect(core.talk.take(), <String>[
        'saveFolder(body 2 "Work" $_forum/1 $_ann/0, local: false)',
      ]);

      await _press(tester, find.text('Work'));
      await _emit(
        tester,
        core,
        const ChatsChanged(
          ChatList(
            place: ChatPlace.folder(2),
            total: 1,
            loading: false,
            rows: <ChatRow>[_forumRow],
          ),
        ),
      );
      core.talk.take();
      await _menuOf(tester, _row(_forum));
      await _choose(tester, _l10n.talkFromFolder);
      await _tell(tester, core, const FolderShown(body));
      expect(core.talk.take(), <String>[
        'showFolder(2)',
        'saveFolder(body 2 "Work" $_forum/-1, local: false)',
      ]);
    });

    testWidgets('keep a pinned chat where it was', (WidgetTester tester) async {
      final _Core core = await _show(tester, folders: _folders);
      Future<List<String>> addTo(int how) async {
        await _menuOf(tester, _row(_ann));
        await tester.tap(
          find.widgetWithText(SubmenuButton, _l10n.talkToFolder),
        );
        await _settle(tester);
        await _choose(tester, 'Work');
        core.talk.take();
        await _tell(
          tester,
          core,
          FolderShown(
            FolderBody(
              id: 2,
              title: 'Work',
              chats: <FolderChat>[FolderChat(_ann, how: how)],
            ),
          ),
        );
        return core.talk.take();
      }

      expect(await addTo(2), isEmpty);
      // Вилучений — інша річ: його саме повертають.
      expect(await addTo(-1), <String>[
        'saveFolder(body 2 "Work" $_ann/0, local: false)',
      ]);
    });

    testWidgets('are made, changed and ordered on their page', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(tester, folders: _folders);
      await _press(tester, find.text(_l10n.talkFoldersEdit));
      expect(find.text(_l10n.talkTitle), findsOneWidget);
      await _press(tester, find.byTooltip(_l10n.talkFolderUp('Mine')));
      expect(core.talk.take(), <String>['orderFolders([0, -1, 2])']);

      await _press(tester, find.text(_l10n.talkFolderNewLocal));
      expect(find.text(_l10n.talkFolderLocalHint), findsOneWidget);
      await tester.enterText(
        find.descendant(
          of: find.byType(EntryField),
          matching: find.byType(EditableText),
        ),
        'Home',
      );
      await _settle(tester);
      final Finder save = find.widgetWithText(FilledButton, _l10n.composerSave);
      // Порожньої папки сервер не бере.
      expect(tester.widget<FilledButton>(save).onPressed, isNull);
      await _press(tester, find.text(_l10n.talkRuleGroups));
      final Finder name = find.descendant(
        of: find.byType(EntryField),
        matching: find.byType(EditableText),
      );
      await tester.enterText(name, 'Home and work');
      await _settle(tester);
      await _press(tester, save);
      // Довшої сервер не бере, а сторінка тоді вже закрилась би.
      expect(find.text(_l10n.talkNameTooLong), findsOneWidget);
      expect(core.talk.take(), isEmpty);
      await tester.enterText(name, 'Home');
      await _settle(tester);
      await _press(tester, save);
      expect(find.text(_l10n.talkFolderLocalHint), findsNothing);
      // Відмова вертає складене на екран, і далі воно так само місцеве.
      await _emit(tester, core, const ChatRefused(0, ChatRefusal.tooMany));
      expect(find.text(_l10n.chatFailedTooMany), findsOneWidget);
      expect(find.text(_l10n.talkFolderLocalHint), findsOneWidget);
      expect(find.text('Home'), findsOneWidget);
      core.talk.take();
      await _press(tester, save);
      final Invocation call = core.talk.calls.single;
      final FolderBody saved = call.positionalArguments.single! as FolderBody;
      expect((saved.id, saved.title, saved.rules.groups), (0, 'Home', true));
      expect(call.namedArguments[#local], isTrue);

      core.talk.take();
      await _press(tester, find.text('Work'));
      expect(core.talk.take(), <String>['showFolder(2)']);
      await _tell(
        tester,
        core,
        const FolderShown(
          FolderBody(
            id: 2,
            title: 'Work',
            chats: <FolderChat>[FolderChat(_ann, title: 'Ann')],
          ),
        ),
      );
      // Поле назви взяло фокус і прокручує до себе: доти сторінка дотиків не бере.
      await tester.pump(const Duration(milliseconds: 300));
      await _press(tester, find.text(_l10n.talkFolderDelete));
      expect(core.talk.take(), isEmpty);
      await _press(
        tester,
        find.widgetWithText(FilledButton, _l10n.talkFolderDelete),
      );
      expect(core.talk.take(), <String>['deleteFolder(2)']);
    });
  });

  testWidgets('a chat is pinned and archived, and a refusal is told', (
    WidgetTester tester,
  ) async {
    final _Core core = await _show(tester);
    await _menuOf(tester, _row(_ann));
    await _choose(tester, _l10n.talkPin);
    await _menuOf(tester, _row(_ann));
    await _choose(tester, _l10n.talkArchive);
    expect(core.acts.take(), <String>[
      'pin(main, [$_ann], on: true)',
      'onChats(archive, [$_ann])',
    ]);
    await _emit(tester, core, const ChatRefused(_ann, ChatRefusal.tooMany));
    expect(find.text(_l10n.chatFailedTooMany), findsOneWidget);
    await _press(tester, find.byTooltip(_l10n.actionClose));
    expect(find.text(_l10n.chatFailedTooMany), findsNothing);
  });

  testWidgets('the words of Telegram itself wait to be closed', (
    WidgetTester tester,
  ) async {
    final _Core core = await _show(tester);
    await _tell(tester, core, const NoticeArrived('Terms changed'));
    expect(find.text('Terms changed'), findsOneWidget);
    await _press(tester, find.byTooltip(_l10n.actionClose));
    expect(find.text('Terms changed'), findsNothing);
  });

  group('topics', () {
    const TopicsChanged topics = TopicsChanged(
      chat: _forum,
      total: 2,
      canCreate: true,
      canManage: true,
      rows: <TopicRow>[
        TopicRow(
          info: Topic(topic: 1, title: ''),
          text: 'first',
          date: 1,
        ),
        TopicRow(
          info: Topic(topic: 7, title: 'Plans', closed: true, canEdit: true),
          author: 'Bob',
          text: 'later',
          date: 1,
          draft: 'unsent',
        ),
      ],
    );

    testWidgets('open instead of the chat, and the talk is about one', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(tester);
      await tester.tap(_row(_forum));
      await _settle(tester);
      expect(core.take(), isEmpty);
      expect(core.talk.take().first, startsWith('showTopics($_forum, '));
      await _tell(tester, core, topics);
      expect(find.text(_l10n.talkGeneral), findsOneWidget);
      // Чернетка — замість останнього повідомлення.
      expect(find.textContaining('unsent', findRichText: true), findsOneWidget);
      expect(find.textContaining('later', findRichText: true), findsNothing);

      // Стрілки — одразу по темах, а не по списку під ними.
      await tester.sendKeyEvent(LogicalKeyboardKey.arrowDown);
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await _settle(tester);
      expect(core.talk.take(), <String>['openTopic($_forum, 7, at: 0)']);
      const Topic open = Topic(topic: 7, title: 'Plans');
      await _emit(
        tester,
        core,
        ChatChanged(
          _info(_forum, more: const ChatMore(forum: true, topic: open)),
        ),
      );
      await _emit(
        tester,
        core,
        _history(_forum, <Message>[
          _message(5, 'in topic', more: const MessageMore(topic: 7)),
        ], topic: 7),
      );
      // Сусідня тема тієї самої групи в цю розмову не потрапляє.
      await _emit(
        tester,
        core,
        MessagesChanged(_forum, <Message>[
          _message(6, 'elsewhere', more: const MessageMore(topic: 8)),
        ]),
      );
      expect(_at(5), findsOneWidget);
      expect(_at(6), findsNothing);
      await tester.enterText(_field, 'hi');
      await tester.pump();
      await tester.tap(find.byTooltip(_l10n.composerSend));
      await _settle(tester);
      expect(core.take(), contains('send $_forum/7 hi'));

      core.talk.take();
      await tester.tap(find.byTooltip(_l10n.actionBack));
      await _settle(tester);
      expect(find.byType(TopicsView), findsNothing);
      expect(core.talk.take(), <String>[
        'showTopics($_forum, count: 0, first: 0)',
      ]);
      core.take();
      await tester.sendKeyEvent(LogicalKeyboardKey.arrowUp);
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await _settle(tester);
      expect(core.take(), contains('open $_ann 0'));
    });

    testWidgets('are made, closed and deleted by those who may', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(tester);
      await tester.tap(_row(_forum));
      await _settle(tester);
      await _tell(tester, core, topics);
      core.talk.take();
      await tester.tap(find.byTooltip(_l10n.talkTopicCreate));
      await _settle(tester);
      await tester.enterText(
        find.descendant(
          of: find.byType(EntryField),
          matching: find.byType(EditableText),
        ),
        'New',
      );
      await _settle(tester);
      await _press(
        tester,
        find.widgetWithText(FilledButton, _l10n.talkTopicCreate),
      );
      expect(core.talk.take(), <String>[
        'createTopic($_forum, New, color: ${topicColors.first}, icon: 0)',
      ]);
      // Відмову видно тут, а набрана назва нікуди не зникла.
      expect(find.byType(EntryField), findsNothing);
      await _emit(tester, core, const ChatRefused(_forum, ChatRefusal.tooMany));
      expect(find.text(_l10n.chatFailedTooMany), findsOneWidget);
      expect(find.text('New'), findsOneWidget);
      await _press(
        tester,
        find.widgetWithText(FilledButton, _l10n.talkTopicCreate),
      );
      expect(core.talk.take(), <String>[
        'createTopic($_forum, New, color: ${topicColors.first}, icon: 0)',
      ]);
      expect(find.text(_l10n.chatFailedTooMany), findsNothing);

      final Finder plans = find.byKey(const ValueKey<int>(7));
      await _menuOf(tester, plans);
      expect(find.text(_l10n.talkTopicHide), findsNothing);
      await _choose(tester, _l10n.talkTopicReopen);
      await _menuOf(tester, plans);
      await _choose(tester, _l10n.talkTopicDelete);
      expect(core.talk.take(), <String>['closeTopic($_forum, 7, on: false)']);
      expect(find.text(_l10n.talkTopicDeleteAsk('Plans')), findsOneWidget);
      await _press(
        tester,
        find.widgetWithText(FilledButton, _l10n.talkTopicDelete),
      );
      expect(core.talk.take(), <String>['deleteTopic($_forum, 7)']);

      // «General» не видаляють, а ховають.
      await _menuOf(tester, find.byKey(const ValueKey<int>(1)));
      expect(find.text(_l10n.talkTopicDelete), findsNothing);
      await _choose(tester, _l10n.talkTopicHide);
      expect(core.talk.take(), <String>['hideTopic($_forum, 1, on: true)']);
    });

    testWidgets('do not load for ever when they are refused', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(tester);
      await tester.tap(_row(_forum));
      await _settle(tester);
      expect(find.byType(LinearProgressIndicator), findsOneWidget);
      await _emit(tester, core, const ChatRefused(_forum, ChatRefusal.gone));
      expect(find.byType(LinearProgressIndicator), findsNothing);
      expect(find.text(_l10n.chatFailedGone), findsOneWidget);
      await _tell(tester, core, topics);
      expect(find.text(_l10n.talkGeneral), findsOneWidget);
    });
  });

  group('search', () {
    const FoundMessage found = FoundMessage(
      chat: _forum,
      topic: 7,
      id: 42,
      kind: ChatKind.group,
      title: 'Forum',
      author: 'Bob',
      text: 'needle here',
      date: 1,
    );

    /// Набрати запит і дочекатись, доки його спитають. Повертає номер пошуку.
    Future<int> ask(WidgetTester tester, _Core core, String text) async {
      await tester.tap(_query);
      await tester.pump();
      await tester.enterText(_query, text);
      await tester.pump(const Duration(milliseconds: 400));
      return core.talk.calls
              .lastWhere((Invocation call) => call.memberName == #search)
              .positionalArguments
              .first!
          as int;
    }

    testWidgets('asks after a pause and leads to the message', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(tester);
      final int number = await ask(tester, core, 'needle');
      await _tell(
        tester,
        core,
        Found(
          search: number,
          total: 9,
          more: true,
          chats: const <FoundChat>[
            FoundChat(chat: 77, kind: ChatKind.channel, title: 'Needles'),
            FoundChat(
              chat: _ann,
              kind: ChatKind.person,
              title: 'Ann',
              known: true,
            ),
          ],
          messages: const <FoundMessage>[found],
        ),
      );
      expect(find.byType(SearchView), findsOneWidget);
      expect(find.text(_l10n.talkFoundMessages(9)), findsOneWidget);
      // Видно кінець — просимо далі.
      expect(core.talk.take(), contains('moreFound($number)'));
      // Свої — перед чужими.
      double top(int chat) => tester
          .getTopLeft(
            find.descendant(
              of: find.byType(SearchView),
              matching: find.byKey(ValueKey<int>(chat)),
            ),
          )
          .dy;
      expect(top(_ann), lessThan(top(77)));
      // Запізніла відповідь на минулий запит нічого не додає.
      await _tell(
        tester,
        core,
        Found(search: number - 1, messages: const <FoundMessage>[found]),
      );
      await tester.tap(find.byKey(const ValueKey<(int, int)>((_forum, 42))));
      await _settle(tester);
      expect(core.talk.take(), contains('openTopic($_forum, 7, at: 42)'));

      await tester.tap(find.byTooltip(_l10n.talkSearchClose));
      await _settle(tester);
      expect(find.byType(SearchView), findsNothing);
      expect(core.talk.take(), contains('stopSearch()'));
    });

    testWidgets('by keys alone', (WidgetTester tester) async {
      final _Core core = await _show(tester);
      final int number = await ask(tester, core, 'a');
      await _tell(
        tester,
        core,
        Found(
          search: number,
          chats: const <FoundChat>[
            FoundChat(chat: 77, kind: ChatKind.channel, title: 'Public'),
          ],
          messages: const <FoundMessage>[found],
        ),
      );
      core.take();
      await tester.sendKeyEvent(LogicalKeyboardKey.arrowDown);
      await _settle(tester);
      // Курсор минає заголовок над чужими чатами й над повідомленнями.
      await tester.sendKeyEvent(LogicalKeyboardKey.arrowDown);
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await _settle(tester);
      expect(core.talk.take(), contains('openTopic($_forum, 7, at: 42)'));
    });

    testWidgets('in one chat of a narrow window', (WidgetTester tester) async {
      final _Core core = await _open(tester, size: _narrow);
      await tester.tap(find.byTooltip(_l10n.talkSearchHere));
      await _settle(tester);
      expect(find.text(_l10n.talkSearchIn('Ann')), findsOneWidget);
      final int number = await ask(tester, core, 'one');
      expect(
        core.talk.take(),
        contains('search($number, one, chat: $_ann, filter: all, topic: 0)'),
      );
      await _tell(
        tester,
        core,
        Found(
          search: number,
          messages: const <FoundMessage>[
            FoundMessage(
              chat: _ann,
              id: 1,
              kind: ChatKind.person,
              title: 'Ann',
              text: 'one',
              date: 1,
            ),
          ],
        ),
      );
      await tester.tap(find.byKey(const ValueKey<(int, int)>((_ann, 1))));
      await _settle(tester);
      // Чат знову попереду, а не за списком.
      expect(_at(1).hitTestable(), findsOneWidget);
    });
  });

  group('a draft', () {
    testWidgets('is kept, comes from elsewhere and leaves with the message', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester);
      await tester.enterText(_field, 'half');
      await tester.pump(const Duration(milliseconds: 100));
      expect(core.talk.take(), isEmpty);
      await tester.pump(const Duration(milliseconds: 700));
      expect(core.talk.take(), <String>['saveDraft(draft 0 0 "half")']);
      await _tell(
        tester,
        core,
        const DraftChanged(
          Draft(chat: _ann, reply: ReplySpot(1), text: 'from the phone'),
        ),
      );
      expect(find.text('from the phone'), findsOneWidget);
      expect(find.text(_l10n.messageReplyTo('Ann')), findsOneWidget);
      await tester.tap(find.byTooltip(_l10n.composerSend));
      await _settle(tester);
      await tester.pump(const Duration(seconds: 1));
      // Чернетку прибирає ядро, коли бере повідомлення: окремого прохання немає.
      expect(core.take(), <String>['send $_ann/0 from the phone']);
      expect(core.talk.take(), isEmpty);
    });

    testWidgets('is there even when it comes before the field', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(tester);
      await tester.tap(_row(_ann));
      // Ядро відповідає швидше, ніж застосунок малює кадр.
      core.emit(
        const TalkChanged(DraftChanged(Draft(chat: _ann, text: 'half'))),
      );
      await _settle(tester);
      await _emit(tester, core, ChatChanged(_info(_ann)));
      expect(find.text('half'), findsOneWidget);
      core.talk.take();
      await tester.enterText(_field, 'half more');
      await tester.pump(const Duration(seconds: 1));
      expect(core.talk.take(), <String>['saveDraft(draft 0 0 "half more")']);
    });

    testWidgets('does not replace what is being typed', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester);
      await tester.enterText(_field, 'mine');
      await tester.pump();
      await _tell(
        tester,
        core,
        const DraftChanged(Draft(chat: _ann, text: 'other')),
      );
      expect(find.text('mine'), findsOneWidget);
      await tester.pump(const Duration(seconds: 1));
    });

    testWidgets('is seen in the list', (WidgetTester tester) async {
      final _Core core = await _show(tester);
      await _emit(
        tester,
        core,
        const ChatsChanged(
          ChatList(
            total: 1,
            loading: false,
            rows: <ChatRow>[
              ChatRow(
                chat: _ann,
                kind: ChatKind.person,
                title: 'Ann',
                date: 1,
                text: 'hello',
                more: ChatRowMore(draft: 'unsent'),
              ),
            ],
          ),
        ),
      );
      expect(
        find.textContaining(_l10n.talkDraft, findRichText: true),
        findsOneWidget,
      );
      expect(find.textContaining('hello', findRichText: true), findsNothing);
    });
  });

  testWidgets('selected text is made bold and goes so', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester);
    await tester.enterText(_field, 'a word');
    await tester.pump();
    final EditableText field = tester.widget<EditableText>(_field);
    field.controller.selection = const TextSelection(
      baseOffset: 2,
      extentOffset: 6,
    );
    await tester.pump();
    await _ctrl(tester, LogicalKeyboardKey.keyB);
    await tester.tap(find.byTooltip(_l10n.composerSend));
    await _settle(tester);
    expect(
      <(MarkKind, int, int)>[
        for (final Mark mark in core.marks) (mark.kind, mark.start, mark.len),
      ],
      <(MarkKind, int, int)>[(MarkKind.bold, 2, 4)],
    );
  });

  testWidgets('hidden text is opened by a touch and is not said aloud', (
    WidgetTester tester,
  ) async {
    final SemanticsHandle semantics = tester.ensureSemantics();
    final _Core core = await _open(
      tester,
      messages: <Message>[
        _message(
          1,
          'the killer is John',
          more: const MessageMore(marks: <Mark>[Mark(MarkKind.spoiler, 14, 4)]),
        ),
      ],
    );
    expect(find.bySemanticsLabel(RegExp('John')), findsNothing);
    expect(find.bySemanticsLabel(RegExp('killer is ▒▒▒▒')), findsOneWidget);
    semantics.dispose();

    /// Чи видно літери слова [word].
    bool seen(String word) {
      double? alpha;
      tester
          .widget<RichText>(find.textContaining(word, findRichText: true).last)
          .text
          .visitChildren((InlineSpan span) {
            if (span is TextSpan && (span.text ?? '').contains(word)) {
              alpha = span.style?.color?.a;
            }
            return true;
          });
      return alpha! > 0;
    }

    expect((seen('killer'), seen('John')), (true, false));
    await tester.tapOnText(find.textRange.ofSubstring('John'));
    await _settle(tester);
    expect(seen('John'), isTrue);
    // Автор сховав ще одне слово того самого тексту: відкритим воно не показується.
    await _emit(
      tester,
      core,
      MessagesChanged(_ann, <Message>[
        _message(
          1,
          'the killer is John',
          more: const MessageMore(
            marks: <Mark>[
              Mark(MarkKind.spoiler, 4, 6),
              Mark(MarkKind.spoiler, 14, 4),
            ],
          ),
        ),
      ]),
    );
    expect((seen('killer'), seen('John')), (false, false));
  });

  group('a message is forwarded', () {
    testWidgets('to a chosen chat, with or without its author', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, size: _narrow);
      await _menuOf(tester, _at(1));
      await _choose(tester, _l10n.talkForward);
      expect(find.text(_l10n.talkForwardPick), findsOneWidget);
      await tester.tap(_row(_ann).hitTestable());
      await _settle(tester);
      expect(find.text(_l10n.talkForwardFrom('Ann')), findsOneWidget);
      await tester.tap(find.byTooltip(_l10n.talkForwardLook));
      await _settle(tester);
      await _choose(tester, _l10n.talkForwardHide);
      await tester.enterText(_field, 'look');
      await tester.pump();
      core.take();
      await tester.tap(find.byTooltip(_l10n.composerSend));
      await _settle(tester);
      expect(core.take(), <String>['send $_ann/0 look']);
      expect(core.talk.take(), <String>[
        'forward([1], from: $_ann, look: noAuthor, to: $_ann, topic: 0)',
      ]);
      expect(find.text(_l10n.talkForwardBare), findsNothing);
    });

    testWidgets('at once to the saved ones', (WidgetTester tester) async {
      final _Core core = await _open(tester);
      await _menuOf(tester, _at(2));
      await _choose(tester, _l10n.talkKeep);
      expect(core.talk.take().single, startsWith('forward([2], '));
      expect(find.text(_l10n.talkKept), findsOneWidget);
      await tester.pump(const Duration(seconds: 5));
      expect(find.text(_l10n.talkKept), findsNothing);
    });
  });

  testWidgets('pinned messages are gone through and hidden', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester);
    await _menuOf(tester, _at(1));
    await _choose(tester, _l10n.talkPin);
    expect(core.talk.take(), isEmpty);
    // У чаті удвох — типово в обох.
    await _press(tester, find.widgetWithText(FilledButton, _l10n.talkPin));
    expect(core.talk.take(), <String>[
      'pinMessage($_ann, 1, both: true, loud: false)',
    ]);
    await _tell(
      tester,
      core,
      PinsChanged(
        chat: _ann,
        total: 2,
        messages: <Message>[_message(2, 'two'), _message(1, 'one')],
      ),
    );
    expect(find.text(_l10n.talkPinnedNumber(2)), findsOneWidget);
    await tester.tap(find.text(_l10n.talkPinnedNumber(2)));
    await _settle(tester);
    expect(find.text(_l10n.talkPinnedNumber(1)), findsOneWidget);
    await _press(tester, find.byTooltip(_l10n.talkPinnedHide));
    expect(find.text(_l10n.talkPinnedNumber(1)), findsNothing);
    await tester.pump(const Duration(seconds: 2));
  });

  testWidgets('a new question does not remember the last answer', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester);
    await _menuOf(tester, _at(1));
    await _choose(tester, _l10n.talkPin);
    await _press(tester, find.byType(Checkbox));
    await _menuOf(tester, _at(2));
    await _choose(tester, _l10n.talkPin);
    await _press(tester, find.widgetWithText(FilledButton, _l10n.talkPin));
    expect(core.talk.take(), <String>[
      'pinMessage($_ann, 2, both: true, loud: false)',
    ]);
  });

  testWidgets('sending waits for a second consent only when asked to', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester);
    await _tell(
      tester,
      core,
      const ChatPrefsChanged(ChatPrefs(confirm: true, forAll: false)),
    );
    await tester.enterText(_field, 'sure?');
    await tester.pump();
    await tester.tap(find.byTooltip(_l10n.composerSend));
    await _settle(tester);
    expect(core.take(), isEmpty);
    await _press(tester, find.widgetWithText(FilledButton, _l10n.composerSend));
    expect(core.take(), <String>['send $_ann/0 sure?']);

    // Головна кнопка — та, яку вибрано: тут не «в усіх».
    await _menuOf(tester, _at(1));
    await _choose(tester, _l10n.messageDelete);
    expect(
      find.widgetWithText(OutlinedButton, _l10n.messageDeleteForAll),
      findsOneWidget,
    );
    await _press(
      tester,
      find.widgetWithText(FilledButton, _l10n.messageDeleteForMe),
    );
    expect(core.take(), <String>['delete 1 false']);
  });

  testWidgets('who is typing is seen above the chat and in the list', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester);
    await _tell(
      tester,
      core,
      const TypingChanged(chat: _ann, who: _ann, act: TypingAct.voice),
    );
    expect(
      find.textContaining(_l10n.talkTypingVoice, findRichText: true),
      findsNWidgets(2),
    );
    // Написане замість «набирає»: воно вже тут.
    await _emit(
      tester,
      core,
      MessagesChanged(_ann, <Message>[_message(3, 'three')]),
    );
    expect(
      find.textContaining(_l10n.talkTypingVoice, findRichText: true),
      findsNothing,
    );
  });

  testWidgets('a found channel is joined, and a joined one is left', (
    WidgetTester tester,
  ) async {
    final _Core core = await _show(tester);
    await _emit(
      tester,
      core,
      const ChatsChanged(
        ChatList(
          total: 1,
          loading: false,
          rows: <ChatRow>[
            ChatRow(
              chat: _news,
              kind: ChatKind.channel,
              title: 'News',
              date: 1,
            ),
          ],
        ),
      ),
    );
    await tester.tap(_row(_news));
    await _settle(tester);
    core.talk.take();
    ChatChanged info({required bool inside}) => ChatChanged(
      ChatInfo(
        chat: _news,
        kind: ChatKind.channel,
        title: 'News',
        more: ChatMore(
          canJoin: !inside,
          acts: ChatActs(delete: inside, leave: inside),
        ),
      ),
    );
    await _emit(tester, core, info(inside: false));
    await _emit(tester, core, _history(_news, <Message>[_message(1, 'post')]));
    await _press(tester, find.text(_l10n.talkJoinChannel));
    expect(core.talk.take(), <String>['joinChat($_news, on: true)']);
    await _emit(tester, core, info(inside: true));
    await tester.tap(find.byTooltip(_l10n.chatActions));
    await _settle(tester);
    await _choose(tester, _l10n.talkLeaveChannel);
    expect(core.acts.take(), isEmpty);
    await _press(tester, find.widgetWithText(FilledButton, _l10n.talkLeave));
    expect(core.acts.take(), <String>['onChats(delete, [$_news])']);
    expect(find.byType(MessageField), findsNothing);
    expect(find.text(_l10n.chatFailedGone), findsNothing);
    expect(find.text(_l10n.chatNothingOpen), findsOneWidget);
  });
}
