import 'package:flutter/gestures.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/actions/action.dart';
import 'package:kilogram/src/actions/chat_acts.dart';
import 'package:kilogram/src/actions/folder_acts.dart';
import 'package:kilogram/src/actions/message_acts.dart';
import 'package:kilogram/src/app.dart';
import 'package:kilogram/src/chats/marks.dart';
import 'package:kilogram/src/chats/picks.dart';
import 'package:kilogram/src/chats/text_pick.dart';
import 'package:kilogram/src/content/pickable_text.dart';
import 'package:kilogram/src/core/core_client.dart';
import 'package:kilogram/src/dev/fake_core_client.dart';
import 'package:kilogram/src/l10n/generated/app_localizations.dart';
import 'package:kilogram/src/motion/pick_mark.dart';
import 'package:kilogram/src/screens/chat_list_view.dart';
import 'package:kilogram/src/screens/folder_places.dart';
import 'package:kilogram/src/screens/folder_tags.dart';
import 'package:kilogram/src/screens/link_panel.dart';
import 'package:kilogram/src/screens/message_list.dart';
import 'package:kilogram/src/widgets/message_field.dart';
import 'package:material_ui/material_ui.dart';

import 'support.dart';

const int _ann = 11;
const int _bob = 12;
const int _group = -13;
const int _channel = -14;
const int _secret = 15;

final AppLocalizations _l10n = lookupAppLocalizations(const Locale('en'));

class _Core extends FakeCoreClient {
  _Core() : super(first: const SessionScreen());

  final List<String> commands = <String>[];

  @override
  final HeardTalk talk = HeardTalk();

  @override
  final HeardAct acts = HeardAct();

  @override
  final HeardScene scene = HeardScene();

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
  }) {}

  @override
  void openChat(int chat, {int at = 0}) {}

  @override
  void closeChat() {}

  @override
  void readChat(int chat, int id) => commands.add('read $chat $id');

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
    commands.add('send $chat $text to $reply');
    return true;
  }

  @override
  void deleteMessage(int chat, int id, {required bool forAll}) =>
      commands.add('delete $id $forAll');
}

const ChatActs _all = ChatActs(
  clear: true,
  clearBoth: true,
  delete: true,
  deleteBoth: true,
  mute: true,
  mark: true,
  lives: true,
);
const ChatActs _shared = ChatActs(
  clear: true,
  delete: true,
  leave: true,
  mute: true,
  mark: true,
  report: true,
  link: true,
);

ChatRow _chat(
  int chat,
  ChatKind kind,
  String title, {
  int unread = 0,
  bool pinned = false,
  bool archived = false,
  bool muted = false,
  ChatActs acts = _all,
  List<int> tags = const <int>[],
}) => ChatRow(
  chat: chat,
  kind: kind,
  title: title,
  date: 1,
  text: 'last',
  unread: unread,
  pinned: pinned,
  archived: archived,
  more: ChatRowMore(acts: acts, muted: muted, tags: tags),
);

final List<ChatRow> _rows = <ChatRow>[
  _chat(_ann, ChatKind.person, 'Ann', unread: 3, pinned: true),
  _chat(_bob, ChatKind.person, 'Bob', pinned: true),
  _chat(_group, ChatKind.group, 'Group', acts: _shared),
  _chat(
    _channel,
    ChatKind.channel,
    'Channel',
    acts: const ChatActs(delete: true, leave: true, mute: true),
    muted: true,
  ),
  _chat(_secret, ChatKind.secret, 'Zoe'),
];

Message _message(
  int id,
  String text, {
  bool out = false,
  bool protected = false,
  bool canRevoke = true,
  MessageMore more = const MessageMore(canForward: true),
}) => Message(
  id: id,
  date: 1000000,
  text: text,
  out: out,
  protected: protected,
  canRevoke: canRevoke,
  canDelete: true,
  more: more,
);

const Size _wide = Size(1200, 800);

Future<void> _settle(WidgetTester tester) async {
  await tester.pump();
  await tester.pump();
}

Future<void> _emit(WidgetTester tester, _Core core, CoreEvent event) async {
  core.emit(event);
  await _settle(tester);
}

Future<void> _act(WidgetTester tester, _Core core, ActNews news) =>
    _emit(tester, core, ActChanged(news));

Future<_Core> _show(
  WidgetTester tester, {
  Size size = _wide,
  List<ChatRow>? rows,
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
  await _emit(tester, core, TalkChanged(folders));
  final List<ChatRow> all = rows ?? _rows;
  await _emit(
    tester,
    core,
    ChatsChanged(ChatList(total: all.length, loading: false, rows: all)),
  );
  _forget(core);
  return core;
}

void _forget(_Core core) {
  core.take();
  core.talk.take();
  core.acts.take();
}

Finder _row(int chat) => find.descendant(
  of: find.byType(ChatListView),
  matching: find.byKey(ValueKey<int>(chat)),
);

Finder _at(int id) => find.descendant(
  of: find.byType(MessageList),
  matching: find.byKey(ValueKey<int>(id)),
);

Future<_Core> _open(
  WidgetTester tester, {
  int chat = _ann,
  List<Message>? messages,
  ChatMore? more,
}) async {
  final _Core core = await _show(tester);
  await tester.tap(_row(chat));
  await _settle(tester);
  final ChatRow row = _rows.firstWhere((ChatRow one) => one.chat == chat);
  await _emit(
    tester,
    core,
    ChatChanged(
      ChatInfo(
        chat: chat,
        kind: row.kind,
        title: row.title,
        canWrite: true,
        more: more ?? ChatMore(acts: row.more.acts),
      ),
    ),
  );
  await _emit(
    tester,
    core,
    HistoryLoaded(
      History(
        chat: chat,
        topic: 0,
        part: HistoryPart.opened,
        start: true,
        end: true,
        at: 0,
        messages:
            messages ??
            <Message>[
              _message(1, 'one two three'),
              _message(2, 'second'),
              _message(3, 'third'),
            ],
      ),
    ),
  );
  _forget(core);
  return core;
}

/// Чат, відкритий на перегляд, з одним непрочитаним.
Future<_Core> _peeked(WidgetTester tester) async {
  final _Core core = await _show(tester);
  await _menuOf(tester, _row(_ann));
  await _choose(tester, _l10n.actPeek);
  expect(core.acts.take(), <String>['peek(room $_ann, at: 0)']);
  await _emit(
    tester,
    core,
    ChatChanged(
      ChatInfo(
        chat: _ann,
        kind: ChatKind.person,
        title: 'Ann',
        canWrite: true,
        unread: 1,
      ),
    ),
  );
  await _emit(
    tester,
    core,
    HistoryLoaded(
      History(
        chat: _ann,
        topic: 0,
        part: HistoryPart.opened,
        start: true,
        end: true,
        at: 0,
        messages: <Message>[_message(1, 'hush')],
      ),
    ),
  );
  await tester.pump(const Duration(seconds: 1));
  return core;
}

Future<void> _menuOf(WidgetTester tester, Finder row) async {
  await tester.tapAt(tester.getCenter(row), buttons: kSecondaryMouseButton);
  await _settle(tester);
}

Future<void> _choose(WidgetTester tester, String item) async {
  final Finder one = find.widgetWithText(MenuItemButton, item);
  await tester.ensureVisible(one);
  await _settle(tester);
  await tester.tap(one);
  await _settle(tester);
}

Future<void> _press(WidgetTester tester, Finder target) async {
  await tester.ensureVisible(target);
  await _settle(tester);
  await tester.tap(target);
  await _settle(tester);
}

Future<void> _ctrl(WidgetTester tester, LogicalKeyboardKey key) async {
  await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
  await tester.sendKeyEvent(key);
  await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
  await _settle(tester);
}

Finder get _field => find.descendant(
  of: find.byType(MessageField),
  matching: find.byType(EditableText),
);

/// Що лежить у буфері.
List<String> _clipboard(WidgetTester tester) {
  final List<String> copied = <String>[];
  tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
    SystemChannels.platform,
    (MethodCall call) async {
      if (call.method == 'Clipboard.setData') {
        copied.add(
          (call.arguments as Map<Object?, Object?>)['text']! as String,
        );
      }
      return null;
    },
  );
  addTearDown(
    () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      null,
    ),
  );
  return copied;
}

Finder _words(int id) =>
    find.descendant(of: _at(id), matching: find.byType(PickableText));

/// Точка на літері [at] тексту повідомлення [id].
Offset _letter(WidgetTester tester, int id, int at) {
  final RenderParagraph text = tester.renderObject<RenderParagraph>(
    find
        .descendant(
          of: find.descendant(of: _at(id), matching: find.byType(PickableText)),
          matching: find.byType(RichText),
        )
        .first,
  );
  final Rect box = text
      .getBoxesForSelection(TextSelection(baseOffset: at, extentOffset: at + 1))
      .first
      .toRect();
  return text.localToGlobal(box.centerLeft + const Offset(1, 0));
}

/// Виділяє мишею літери [from]–[to].
Future<void> _drag(WidgetTester tester, int id, int from, int to) async {
  final TestGesture mouse = await tester.startGesture(
    _letter(tester, id, from),
    kind: PointerDeviceKind.mouse,
  );
  await tester.pump();
  await mouse.moveTo(_letter(tester, id, from + 1));
  await mouse.moveTo(_letter(tester, id, to));
  await tester.pump();
  await mouse.up();
  await _settle(tester);
}

void main() {
  setUp(
    () => TestWidgetsFlutterBinding.ensureInitialized()
        .handleAppLifecycleStateChanged(AppLifecycleState.resumed),
  );

  test('the registry has one meaning for each name and key', () {
    final List<List<AppAction<Object>>> all = <List<AppAction<Object>>>[
      messageActs,
      pickedActs,
      chatActs,
      folderActs,
    ];
    final List<String> ids = <String>[
      for (final List<AppAction<Object>> some in all)
        for (final AppAction<Object> one in some) one.id,
    ];
    expect(ids.toSet().length, ids.length);
    // Ctrl+C має двох власників навмисне: виділене, а без нього — усе повідомлення.
    expect(
      <String>[
        for (final AppAction<MessageScope> one in messageActs)
          if (one.keys.any(
            (SingleActivator key) => key.trigger == LogicalKeyboardKey.keyC,
          ))
            one.id,
      ],
      <String>['message.copySelected', 'message.copy'],
    );
    for (final List<AppAction<Object>> some in <List<AppAction<Object>>>[
      pickedActs,
      chatActs,
      folderActs,
    ]) {
      final List<String> keys = <String>[
        for (final AppAction<Object> one in some)
          for (final SingleActivator key in one.keys)
            '${key.control} ${key.shift} ${key.trigger.keyLabel}',
      ];
      expect(keys.toSet().length, keys.length);
    }
  });

  group('a part of a text', () {
    test('is dropped with the words under it', () {
      final TextPick pick = TextPick();
      addTearDown(pick.dispose);
      final Message message = _message(1, 'one two');
      pick.select(message, 4, 99);
      expect(pick.of(1)!.text, 'two');
      expect(pick.of(1)!.spot, const ReplySpot(1, start: 4, len: 3));
      expect(pick.of(2), isNull);
      pick.settle((int id) => message);
      expect(pick.now, isNotNull);
      pick.settle((int id) => _message(1, 'one two!'));
      expect(pick.now, isNull);
      pick
        ..select(message, 0, 3)
        ..settle((int id) => null);
      expect(pick.now, isNull);
    });

    test('too long or empty is not a quote', () {
      expect(PickedText(_message(1, 'a' * 2000), 0, quoteMax + 1).spot, isNull);
      // Пропуски з країв ядро однаково відкине.
      expect(
        PickedText(_message(1, '${'a' * quoteMax}  '), 0, quoteMax + 2).spot,
        isNotNull,
      );
      expect(PickedText(_message(1, 'a   b'), 1, 3).spot, isNull);
    });

    test('has the same place whether an emoji is a picture or not', () {
      const Marked text = Marked('ab🙂cd', <Mark>[Mark(MarkKind.emoji, 2, 2)]);
      final TextPlaces drawn = TextPlaces(text, <InlineSpan>[
        const TextSpan(text: 'ab'),
        const WidgetSpan(child: SizedBox()),
        const TextSpan(text: 'cd'),
      ]);
      expect(
        <int>[for (int i = 0; i <= 5; i++) drawn.toText(i)],
        <int>[0, 1, 2, 4, 5, 6],
      );
      expect(
        <int>[
          for (final int i in <int>[0, 1, 2, 4, 5, 6]) drawn.toPlace(i),
        ],
        <int>[0, 1, 2, 3, 4, 5],
      );
    });

    testWidgets('is copied and quoted', (WidgetTester tester) async {
      final List<String> copied = _clipboard(tester);
      final _Core core = await _open(tester);
      await _drag(tester, 1, 4, 7);
      await _ctrl(tester, LogicalKeyboardKey.keyC);
      expect(copied, <String>['two']);
      await _menuOf(tester, _words(1));
      expect(
        find.widgetWithText(MenuItemButton, _l10n.actCopySelected),
        findsOneWidget,
      );
      await _choose(tester, _l10n.actQuote);
      expect(find.text(_l10n.actQuoteTo('Ann')), findsOneWidget);
      expect(find.text('two'), findsOneWidget);
      await tester.enterText(_field, 'yes');
      await tester.pump();
      core.take();
      await tester.tap(find.byTooltip(_l10n.composerSend));
      await _settle(tester);
      expect(core.take(), <String>['send $_ann yes to 1:4+3']);
    });

    testWidgets('is a word by two clicks and all by three', (
      WidgetTester tester,
    ) async {
      final List<String> copied = _clipboard(tester);
      await _open(tester);
      final Offset at = _letter(tester, 1, 5);
      for (final String text in <String>['two', 'one two three']) {
        await tester.pump(const Duration(seconds: 1));
        final int clicks = text == 'two' ? 2 : 3;
        for (int i = 0; i < clicks; i++) {
          await tester.tapAt(at, kind: PointerDeviceKind.mouse);
          await tester.pump(const Duration(milliseconds: 40));
        }
        await _ctrl(tester, LogicalKeyboardKey.keyC);
        expect(copied.last, text);
      }
      // Клац деінде знімає виділене.
      await tester.tapAt(
        tester.getRect(find.byType(MessageList)).topLeft + const Offset(20, 5),
        kind: PointerDeviceKind.mouse,
      );
      await _settle(tester);
      copied.clear();
      await _ctrl(tester, LogicalKeyboardKey.keyC);
      expect(copied, isEmpty);
    });

    testWidgets('cannot be taken where copying is forbidden', (
      WidgetTester tester,
    ) async {
      final List<String> copied = _clipboard(tester);
      await _open(
        tester,
        messages: <Message>[_message(1, 'one two three', protected: true)],
      );
      expect(find.byType(PickableText), findsNothing);
      await tester.dragFrom(
        tester.getCenter(find.text('one two three', findRichText: true)),
        const Offset(40, 0),
        kind: PointerDeviceKind.mouse,
      );
      await _ctrl(tester, LogicalKeyboardKey.keyC);
      expect(copied, isEmpty);
      await _menuOf(tester, _at(1));
      expect(find.text(_l10n.messageCopy), findsNothing);
      expect(find.text(_l10n.actCopySelected), findsNothing);
    });
  });

  group('messages are picked', () {
    test('no more than the core takes, and only what was sent', () {
      final MessagePicks picks = MessagePicks()..start();
      addTearDown(picks.dispose);
      final List<Message> many = <Message>[
        for (int i = 1; i <= pickedMessagesMax + 5; i++) _message(i, 'x'),
      ];
      picks
        ..toggle(<Message>[many.first])
        ..upTo(many, <Message>[many.last]);
      expect(picks.ids!.length, pickedMessagesMax);
      picks
        ..stop()
        ..start(first: <Message>[_message(-1, 'waits')]);
      expect(picks.ids, isEmpty);
    });

    testWidgets('and go to two chats at once', (WidgetTester tester) async {
      final _Core core = await _open(tester);
      await _menuOf(tester, _at(1));
      await _choose(tester, _l10n.actSelect);
      expect(find.text(_l10n.actPicked(1)), findsOneWidget);
      expect(find.byType(PickMark), findsNWidgets(3));
      await tester.tap(_at(3));
      await _settle(tester);
      expect(find.text(_l10n.actPicked(2)), findsOneWidget);
      await tester.tap(find.byTooltip(_l10n.talkForward));
      await _settle(tester);
      expect(find.text(_l10n.talkFoundMessages(2)), findsOneWidget);
      await tester.tap(find.text(_l10n.actForwardMany));
      await _settle(tester);
      await tester.tap(_row(_bob));
      await _settle(tester);
      await tester.tap(_row(_group));
      await _settle(tester);
      // У секретний чат чужого не несуть.
      await tester.tap(_row(_secret));
      await _settle(tester);
      _forget(core);
      await tester.tap(find.text(_l10n.actForwardTo(2)));
      await _settle(tester);
      expect(core.acts.take(), <String>[
        'spread([1, 3], from: $_ann, look: whole, to: [room $_bob, room $_group])',
      ]);
      expect(find.text(_l10n.talkForwardPick), findsNothing);
    });

    testWidgets('by Shift, copied with their authors and deleted by a key', (
      WidgetTester tester,
    ) async {
      final List<String> copied = _clipboard(tester);
      final _Core core = await _open(tester);
      await _menuOf(tester, _at(1));
      await _choose(tester, _l10n.actSelect);
      await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
      await tester.tap(_at(3));
      await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
      await _settle(tester);
      expect(find.text(_l10n.actPicked(3)), findsOneWidget);
      await tester.sendKeyEvent(LogicalKeyboardKey.delete);
      await _settle(tester);
      expect(find.text(_l10n.actDeleteMany(3)), findsOneWidget);
      await _press(
        tester,
        find.widgetWithText(FilledButton, _l10n.messageDeleteForAll),
      );
      expect(core.acts.take(), <String>[
        'deleteMessages($_ann, [1, 2, 3], forAll: true)',
      ]);
      expect(find.text(_l10n.actPicked(3)), findsNothing);

      await _menuOf(tester, _at(1));
      await _choose(tester, _l10n.actSelect);
      await tester.tap(_at(2));
      await _settle(tester);
      await _ctrl(tester, LogicalKeyboardKey.keyC);
      expect(copied.single, matches(r'^Ann, \[.*\]\none two three\n\nAnn, '));
      expect(find.byType(PickMark), findsNothing);
    });

    testWidgets('and Escape puts them all down', (WidgetTester tester) async {
      await _open(tester);
      await _menuOf(tester, _at(2));
      await _choose(tester, _l10n.actSelect);
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await _settle(tester);
      expect(find.byType(PickMark), findsNothing);
      // Чат лишився відкритим.
      expect(find.byType(MessageList), findsOneWidget);
    });

    testWidgets('to be reported', (WidgetTester tester) async {
      final _Core core = await _open(tester, chat: _group);
      await tester.tap(find.byTooltip(_l10n.chatActions));
      await _settle(tester);
      await _choose(tester, _l10n.actReport);
      expect(find.text(_l10n.actReportPick), findsOneWidget);
      await tester.tap(_at(2));
      await _settle(tester);
      // Коли скаржаться, інших дій немає.
      expect(find.byTooltip(_l10n.talkForward), findsNothing);
      await tester.tap(find.byTooltip(_l10n.actReport));
      await _settle(tester);
      expect(core.acts.take(), <String>['report($_group, [2])']);
      await _act(
        tester,
        core,
        const ReportChanged(
          chat: _group,
          step: ReportStep.choose,
          title: 'What is it?',
          options: <String>['Spam', 'Other'],
        ),
      );
      expect(find.text('What is it?'), findsOneWidget);
      await _press(tester, find.text('Other'));
      expect(core.acts.take(), <String>[
        'goOnReport($_group, comment: , option: 1)',
      ]);
      await _act(
        tester,
        core,
        const ReportChanged(chat: _group, step: ReportStep.mustExplain),
      );
      final Finder send = find.widgetWithText(
        FilledButton,
        _l10n.actReportSend,
      );
      expect(tester.widget<FilledButton>(send).onPressed, isNull);
      await tester.enterText(find.byType(EditableText).last, ' rude ');
      await _settle(tester);
      await _press(tester, send);
      expect(core.acts.take(), <String>[
        'goOnReport($_group, comment: rude, option: 0)',
      ]);
      await _act(
        tester,
        core,
        const ReportChanged(chat: _group, step: ReportStep.done),
      );
      expect(find.text(_l10n.actReported), findsOneWidget);
    });
  });

  group('chats', () {
    testWidgets('are picked and muted together', (WidgetTester tester) async {
      final _Core core = await _show(tester);
      await _menuOf(tester, _row(_ann));
      await _choose(tester, _l10n.actSelect);
      await tester.tap(_row(_group));
      await _settle(tester);
      expect(find.text(_l10n.actPicked(2)), findsOneWidget);
      expect(find.byType(MessageList), findsNothing);
      await _menuOf(tester, _row(_bob));
      await _choose(tester, _l10n.actMute);
      await _press(tester, find.text(_l10n.actMuteForever));
      expect(core.acts.take(), <String>[
        'mute([$_ann, $_group], until: $muteForever)',
      ]);
      expect(find.byType(PickMark), findsNothing);
    });

    testWidgets('are unmuted, read and marked from their menu', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(tester);
      await _menuOf(tester, _row(_channel));
      await _choose(tester, _l10n.actUnmute);
      await _menuOf(tester, _row(_ann));
      expect(find.text(_l10n.actUnread), findsNothing);
      await _choose(tester, _l10n.actRead);
      await _menuOf(tester, _row(_bob));
      expect(find.text(_l10n.actRead), findsNothing);
      await _choose(tester, _l10n.actUnread);
      expect(core.acts.take(), <String>[
        'mute([$_channel], until: 0)',
        'onChats(read, [$_ann])',
        'onChats(unread, [$_bob])',
      ]);
    });

    testWidgets('are erased only after a second consent', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(tester);
      await _menuOf(tester, _row(_ann));
      await _choose(tester, _l10n.actClear);
      expect(core.acts.take(), isEmpty);
      expect(find.text(_l10n.actClearAsk('Ann')), findsOneWidget);
      await _press(tester, find.text(_l10n.actForToo('Ann')));
      await _press(tester, find.widgetWithText(FilledButton, _l10n.actClear));
      expect(core.acts.take(), <String>['onChats(clearBoth, [$_ann])']);

      await _menuOf(tester, _row(_bob));
      await _choose(tester, _l10n.actDelete);
      await _press(tester, find.widgetWithText(FilledButton, _l10n.actDelete));
      expect(core.acts.take(), <String>['onChats(delete, [$_bob])']);

      // З групи виходять: у решти вона лишається, тож і питати про них нема чого.
      await _menuOf(tester, _row(_group));
      await _choose(tester, _l10n.talkLeaveGroup);
      expect(find.byType(CheckboxListTile), findsNothing);
      await _press(tester, find.widgetWithText(FilledButton, _l10n.talkLeave));
      expect(core.acts.take(), <String>['onChats(delete, [$_group])']);
    });

    testWidgets('leave the screen when they are deleted', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester);
      await tester.tap(find.byTooltip(_l10n.chatActions));
      await _settle(tester);
      await _choose(tester, _l10n.actDelete);
      expect(find.text(_l10n.actDeleteAsk('Ann')), findsOneWidget);
      await _press(tester, find.widgetWithText(FilledButton, _l10n.actDelete));
      expect(core.acts.take(), <String>['onChats(delete, [$_ann])']);
      expect(find.byType(MessageList), findsNothing);
    });

    testWidgets('that are secret can be pinned and archived', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(tester);
      await _menuOf(tester, _row(_secret));
      await _choose(tester, _l10n.talkPin);
      await _menuOf(tester, _row(_secret));
      // Переглянути, не прочитавши, там не можна: «прочитано» запускає таймери.
      expect(find.text(_l10n.actPeek), findsNothing);
      await _choose(tester, _l10n.talkArchive);
      expect(core.acts.take(), <String>[
        'pin(main, [$_secret], on: true)',
        'onChats(archive, [$_secret])',
      ]);
    });

    testWidgets('are ordered among the pinned by mouse and by menu', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(tester);
      final TestGesture mouse = await tester.startGesture(
        tester.getCenter(_row(_bob)),
        kind: PointerDeviceKind.mouse,
      );
      await mouse.moveBy(const Offset(0, -12));
      await tester.pump();
      await mouse.moveTo(tester.getCenter(_row(_ann)));
      await tester.pump();
      await mouse.up();
      await _settle(tester);
      final List<String> dragged = core.talk.take();
      expect(dragged.single, contains('[$_bob, $_ann]'));
      await _menuOf(tester, _row(_ann));
      expect(find.text(_l10n.actRaise), findsNothing);
      await _choose(tester, _l10n.actLower);
      expect(core.talk.take(), dragged);
    });

    testWidgets('of the archive keep their own order', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(
        tester,
        rows: <ChatRow>[
          _chat(_group, ChatKind.group, 'Group', pinned: true),
          _chat(_ann, ChatKind.person, 'Ann', pinned: true, archived: true),
          _chat(_bob, ChatKind.person, 'Bob', pinned: true, archived: true),
        ],
      );
      final TestGesture mouse = await tester.startGesture(
        tester.getCenter(_row(_bob)),
        kind: PointerDeviceKind.mouse,
      );
      await mouse.moveBy(const Offset(0, -12));
      await mouse.moveTo(tester.getCenter(_row(_ann)));
      await tester.pump();
      await mouse.up();
      await _settle(tester);
      expect(core.talk.take(), <String>[
        'orderPinnedChats(archive, [$_bob, $_ann])',
      ]);
    });

    testWidgets('are previewed without a word to the sender', (
      WidgetTester tester,
    ) async {
      final _Core core = await _peeked(tester);
      expect(core.take(), isEmpty);
      expect(find.text(_l10n.actPeekNote), findsOneWidget);
      await _press(tester, find.widgetWithText(TextButton, _l10n.actPeekStop));
      expect(find.text(_l10n.actPeekNote), findsNothing);
      // Показане під час перегляду прочитано тепер, а не з наступним повідомленням.
      expect(core.take(), <String>['read $_ann 1']);
    });

    testWidgets('are read once the person answers', (
      WidgetTester tester,
    ) async {
      final _Core core = await _peeked(tester);
      expect(core.take(), isEmpty);
      await tester.enterText(_field, 'yes');
      await tester.testTextInput.receiveAction(TextInputAction.send);
      await _settle(tester);
      expect(core.take(), <String>[
        'read $_ann 1',
        'send $_ann yes to ${ReplySpot.none}',
      ]);
      expect(find.text(_l10n.actPeekNote), findsNothing);
    });
  });

  group('in an open chat', () {
    testWidgets('each new reaction is seen anew', (WidgetTester tester) async {
      Message reacted({required bool stirs}) => _message(
        1,
        'mine',
        out: true,
        more: MessageMore(canForward: true, stirs: stirs),
      );
      final _Core core = await _open(
        tester,
        messages: <Message>[reacted(stirs: true)],
      );
      Future<void> change({required bool stirs}) => _emit(
        tester,
        core,
        MessagesChanged(_ann, <Message>[reacted(stirs: stirs)]),
      );
      core.scene.take();
      await change(stirs: false);
      await change(stirs: true);
      await tester.pump(const Duration(seconds: 1));
      expect(core.scene.take(), <String>['sawStir($_ann, 1)']);
    });

    testWidgets('a mention and a reaction are found', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        chat: _group,
        more: const ChatMore(mentions: 2, reactions: 1, acts: _shared),
      );
      await tester.tap(find.byTooltip(_l10n.actToMention(2)));
      await _settle(tester);
      await tester.tapAt(
        tester.getCenter(find.byTooltip(_l10n.actToReaction(1))),
        buttons: kSecondaryMouseButton,
      );
      await _settle(tester);
      await _choose(tester, _l10n.actAllSeen);
      expect(core.acts.take(), <String>[
        'seek(room $_group, mention)',
        'seek(room $_group, reactionsSeen)',
      ]);
      await _act(tester, core, const PlaceFound(Room(_group), 0));
      expect(find.text(_l10n.actNothingThere), findsOneWidget);
      await tester.pump(const Duration(seconds: 5));
    });

    testWidgets('a date is chosen in the calendar', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester);
      await tester.tap(find.byTooltip(_l10n.chatActions));
      await _settle(tester);
      await _choose(tester, _l10n.actGoToDate);
      await _press(tester, find.text('1'));
      await _press(tester, find.widgetWithText(FilledButton, _l10n.actGo));
      final DateTime now = DateTime.now();
      final int first =
          DateTime(now.year, now.month).millisecondsSinceEpoch ~/ 1000;
      expect(core.acts.take(), <String>['seekDate(room $_ann, $first)']);
    });

    testWidgets('the life of messages is set', (WidgetTester tester) async {
      final _Core core = await _open(tester);
      await tester.tap(find.byTooltip(_l10n.chatActions));
      await _settle(tester);
      await _choose(tester, _l10n.actLives);
      await _press(tester, find.text(_l10n.durationWeeks(1)));
      expect(core.acts.take(), <String>['setLives($_ann, ${7 * 86400})']);
    });

    testWidgets('it is seen who has read a message', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        chat: _group,
        messages: <Message>[_message(1, 'mine', out: true)],
      );
      await _menuOf(tester, _at(1));
      await _choose(tester, _l10n.actWho);
      expect(core.acts.take(), <String>['askWho($_group, 1)']);
      await _act(
        tester,
        core,
        const WhoChanged(
          chat: _group,
          id: 1,
          all: <Someone>[
            Someone(peer: 5, name: 'Eve', date: 1000000),
            Someone(peer: 6, name: 'Dan', mark: ReactionMark.emoji('👍')),
          ],
        ),
      );
      expect(find.text('Eve'), findsOneWidget);
      expect(find.text('👍'), findsOneWidget);
    });

    testWidgets('a link to a message is copied', (WidgetTester tester) async {
      final List<String> copied = _clipboard(tester);
      final _Core core = await _open(tester, chat: _group);
      await _menuOf(tester, _at(2));
      await _choose(tester, _l10n.actCopyLink);
      expect(core.acts.take(), <String>['askLink($_group, 2)']);
      await _act(
        tester,
        core,
        const LinkFound(chat: _group, id: 2, url: 'https://t.me/c/13/2'),
      );
      expect(copied, <String>['https://t.me/c/13/2']);
      expect(find.text(_l10n.actLinkCopied), findsOneWidget);
      // Сервер посилання не дав: скопійоване раніше лишається.
      await _act(tester, core, const LinkFound(chat: _group, id: 2, url: ''));
      expect(copied, hasLength(1));
      expect(find.text(_l10n.actLinkFailed), findsOneWidget);
      await tester.pump(const Duration(seconds: 5));
    });

    testWidgets('a word in the field becomes a link', (
      WidgetTester tester,
    ) async {
      await _open(tester);
      await tester.enterText(_field, 'see here');
      final EditableTextState field = tester.state<EditableTextState>(_field);
      field.userUpdateTextEditingValue(
        field.textEditingValue.copyWith(
          selection: const TextSelection(baseOffset: 4, extentOffset: 8),
        ),
        SelectionChangedCause.keyboard,
      );
      await _settle(tester);
      await _ctrl(tester, LogicalKeyboardKey.keyK);
      final Finder address = find.descendant(
        of: find.byType(LinkPanel),
        matching: find.byType(EditableText),
      );
      await tester.enterText(address, 'not an address');
      await _press(
        tester,
        find.widgetWithText(FilledButton, _l10n.composerSave),
      );
      expect(find.text(_l10n.actLinkWordBad), findsOneWidget);
      await tester.enterText(address, 'example.org/a');
      await _press(
        tester,
        find.widgetWithText(FilledButton, _l10n.composerSave),
      );
      final MessageField now = tester.widget<MessageField>(
        find.byType(MessageField),
      );
      final Mark link = now.controller.value.marks.single;
      expect(
        (link.kind, link.start, link.len, link.detail),
        (MarkKind.link, 4, 4, 'https://example.org/a'),
      );
    });
  });

  group('links on words', () {
    test('take only web addresses', () {
      expect(webAddress('  example.org '), 'https://example.org');
      expect(webAddress('http://example.org'), 'http://example.org');
      for (final String bad in <String>[
        '',
        'word',
        'two words.org',
        'javascript://a.b/%0aalert(1)',
        'file:///etc/passwd',
        'https://name:pass@example.org',
      ]) {
        expect(webAddress(bad), isNull, reason: bad);
      }
    });

    test('replace what was under them', () {
      const List<Mark> old = <Mark>[
        Mark(MarkKind.link, 0, 10, detail: 'https://a.b'),
        Mark(MarkKind.bold, 2, 3),
      ];
      expect(linkOn(old, 3, 4), 'https://a.b');
      expect(linkOn(old, 10, 12), '');
      final List<Mark> now = withLink(old, 'https://c.d', 4, 6);
      expect(
        <(int, int, String)>[
          for (final Mark mark in now)
            if (mark.kind == MarkKind.link) (mark.start, mark.len, mark.detail),
        ],
        <(int, int, String)>[
          (0, 4, 'https://a.b'),
          (6, 4, 'https://a.b'),
          (4, 2, 'https://c.d'),
        ],
      );
      expect(withLink(now, null, 0, 10).single.kind, MarkKind.bold);
      expect(sameMarks(old, withLink(old, 'https://c.d', 0, 10)), isFalse);
    });
  });

  group('folders', () {
    const FoldersChanged folders = FoldersChanged(
      folders: <Folder>[
        Folder(id: 0),
        Folder(id: 2, title: 'Work', unread: 3),
        Folder(id: 3, title: 'Home'),
      ],
      archived: 1,
    );

    Finder place(String title) => find.descendant(
      of: find.byType(FoldersColumn),
      matching: find.text(title),
    );

    testWidgets('are read, shared and ordered', (WidgetTester tester) async {
      final _Core core = await _show(tester, folders: folders);
      await _menuOf(tester, place('Work'));
      await _choose(tester, _l10n.actReadAll);
      expect(find.text(_l10n.actReadFolderAsk('Work')), findsOneWidget);
      await _press(tester, find.widgetWithText(FilledButton, _l10n.actRead));
      expect(core.acts.take(), <String>['readAll(folder 2)']);

      await _menuOf(tester, place('Home'));
      expect(find.text(_l10n.actReadAll), findsNothing);
      await _choose(tester, _l10n.actFolderShare);
      expect(core.acts.take(), <String>['showInvites(3)']);
      await _act(
        tester,
        core,
        const InvitesChanged(
          folder: 3,
          invites: <Invite>[Invite('https://t.me/addlist/abc')],
          chats: <InviteChat>[
            InviteChat(_group, title: 'Group', on: true),
            InviteChat(_ann, title: 'Ann'),
          ],
        ),
      );
      expect(find.text('https://t.me/addlist/abc'), findsOneWidget);
      await _press(
        tester,
        find.widgetWithText(FilledButton, _l10n.actInviteNew),
      );
      expect(core.acts.take(), <String>['createInvite(3, [$_group])']);
      await tester.tap(find.byTooltip(_l10n.actionClose).last);
      await _settle(tester);

      final TestGesture mouse = await tester.startGesture(
        tester.getCenter(place('Home')),
        kind: PointerDeviceKind.mouse,
      );
      await mouse.moveBy(const Offset(0, -12));
      await tester.pump();
      await mouse.moveTo(tester.getCenter(place('Work')));
      await tester.pump();
      await mouse.up();
      await _settle(tester);
      expect(core.talk.take(), <String>['orderFolders([0, 3, 2])']);
    });

    testWidgets('take a chat dropped on them', (WidgetTester tester) async {
      final _Core core = await _show(tester, folders: folders);
      // Закріплений угору й униз переставляють, а вбік він теж іде в папку.
      for (final int chat in <int>[_group, _bob]) {
        final TestGesture mouse = await tester.startGesture(
          tester.getCenter(_row(chat)),
          kind: PointerDeviceKind.mouse,
        );
        await mouse.moveBy(const Offset(-12, 0));
        await tester.pump();
        await mouse.moveTo(tester.getCenter(place('Home')));
        await tester.pump();
        await mouse.up();
        await _settle(tester);
        expect(core.talk.take(), <String>['showFolder(3)']);
      }
    });

    testWidgets('of someone else are added only when agreed', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(tester, folders: folders);
      await _act(
        tester,
        core,
        const InvitedFound(
          title: 'Friends',
          chats: <InviteChat>[
            InviteChat(_group, title: 'Group', on: true),
            InviteChat(-77, title: 'New'),
            InviteChat(-78, title: 'Other'),
          ],
        ),
      );
      expect(find.text(_l10n.actInvitedAsk('Friends')), findsOneWidget);
      expect(core.acts.take(), isEmpty);
      await _press(tester, find.widgetWithText(CheckboxListTile, 'Other'));
      await _press(
        tester,
        find.widgetWithText(FilledButton, _l10n.actInvitedTake),
      );
      expect(core.acts.take(), <String>['acceptInvite([-77])']);
    });

    testWidgets('show their tags beside the chats', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(
        tester,
        folders: folders,
        rows: <ChatRow>[
          _chat(_ann, ChatKind.person, 'Ann', tags: <int>[2, 3]),
        ],
      );
      expect(find.byType(TagPill), findsNothing);
      await _act(
        tester,
        core,
        const TagsChanged(
          on: true,
          allowed: true,
          tags: <FolderTag>[FolderTag(2, 5)],
        ),
      );
      // Папка без кольору тегу не має.
      expect(tester.widget<TagPill>(find.byType(TagPill)).tag, (
        title: 'Work',
        color: 5,
      ));
    });
  });
}
