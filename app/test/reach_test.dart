import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/app.dart';
import 'package:kilogram/src/chats/hinting.dart';
import 'package:kilogram/src/content/deeds.dart';
import 'package:kilogram/src/content/keys.dart';
import 'package:kilogram/src/core/core_client.dart';
import 'package:kilogram/src/dev/fake_core_client.dart';
import 'package:kilogram/src/l10n/generated/app_localizations.dart';
import 'package:kilogram/src/screens/chat_list_view.dart';
import 'package:kilogram/src/screens/hoard_view.dart';
import 'package:kilogram/src/screens/inline_panel.dart';
import 'package:kilogram/src/screens/message_list.dart';
import 'package:kilogram/src/screens/peer_picker.dart';
import 'package:kilogram/src/screens/reach_sheets.dart';
import 'package:kilogram/src/screens/search_view.dart';
import 'package:kilogram/src/screens/tip_panel.dart';
import 'package:kilogram/src/widgets/entry_field.dart';
import 'package:kilogram/src/widgets/message_field.dart';
import 'package:kilogram/src/widgets/search_field.dart';
import 'package:kilogram/src/widgets/sheet_layer.dart';
import 'package:material_ui/material_ui.dart';

import 'support.dart';

const int _ann = 11;
const int _secret = -2000000000001;
const int _bot = 12;
const int _saved = 15;
const int _group = -13;
const int _news = -14;

final AppLocalizations _l10n = lookupAppLocalizations(const Locale('en'));

class _Core extends FakeCoreClient {
  _Core() : super(first: const SessionScreen());

  @override
  final HeardTalk talk = HeardTalk();

  @override
  final HeardDuty duty = HeardDuty();

  @override
  final HeardReach reach = HeardReach();

  final List<String> sent = <String>[];
  final List<int> opened = <int>[];

  @override
  void userActive() {}

  @override
  void showChats({
    required int first,
    required int count,
    ChatPlace place = ChatPlace.all,
  }) {}

  @override
  void openChat(int chat, {int at = 0}) => opened.add(chat);

  @override
  void closeChat() {}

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
    sent.add(text);
    return true;
  }
}

const Map<int, ChatKind> _kinds = <int, ChatKind>{
  _ann: ChatKind.person,
  _bot: ChatKind.bot,
  _saved: ChatKind.saved,
  _group: ChatKind.group,
  _secret: ChatKind.secret,
  _news: ChatKind.channel,
};
const Map<int, String> _titles = <int, String>{
  _ann: 'Ann',
  _bot: 'Helper',
  // Сервер каже тут ім'я самого акаунта.
  _saved: 'Me Myself',
  _group: 'Friends',
  _secret: 'Nameless',
  _news: 'News',
};

Message _message(
  int id, {
  String text = '',
  Content content = Content.text,
  MessageReach? reach,
  List<Mark> marks = const <Mark>[],
  String author = '',
}) => Message(
  id: id,
  date: 1000000,
  text: text.isEmpty ? 'text $id' : text,
  content: content,
  author: author,
  more: MessageMore(reach: reach, marks: marks),
);

Future<void> _settle(WidgetTester tester) async {
  await tester.pump();
  await tester.pump();
}

Future<void> _emit(WidgetTester tester, _Core core, CoreEvent event) async {
  core.emit(event);
  await _settle(tester);
}

Future<void> _tell(WidgetTester tester, _Core core, ReachNews news) =>
    _emit(tester, core, ReachChanged(news));

Future<_Core> _show(
  WidgetTester tester, {
  Size size = const Size(1200, 900),
  String language = 'en',
}) async {
  tester.view.devicePixelRatio = 1;
  tester.view.physicalSize = size;
  addTearDown(tester.view.reset);
  tester.platformDispatcher.localesTestValue = <Locale>[Locale(language)];
  addTearDown(tester.platformDispatcher.clearLocalesTestValue);
  final _Core core = _Core();
  await tester.pumpWidget(KilogramApp(core: core));
  await tester.pump();
  await _emit(tester, core, const AccountChanged('Me'));
  await _emit(
    tester,
    core,
    ChatsChanged(
      ChatList(
        total: _kinds.length,
        loading: false,
        rows: <ChatRow>[
          for (final int chat in _kinds.keys)
            ChatRow(
              chat: chat,
              kind: _kinds[chat]!,
              title: _titles[chat]!,
              date: 1,
              text: 'last',
            ),
        ],
      ),
    ),
  );
  core.talk.take();
  core.duty.take();
  core.reach.take();
  return core;
}

Future<void> _load(
  WidgetTester tester,
  _Core core,
  int chat,
  List<Message> messages, {
  ChatMore more = const ChatMore(),
  bool protected = false,
}) async {
  await _emit(
    tester,
    core,
    ChatChanged(
      ChatInfo(
        chat: chat,
        kind: _kinds[chat]!,
        title: _titles[chat]!,
        canWrite: chat != _news,
        protected: protected,
        more: more,
      ),
    ),
  );
  await _emit(
    tester,
    core,
    HistoryLoaded(
      History(
        chat: chat,
        part: HistoryPart.opened,
        start: true,
        end: true,
        messages: messages,
      ),
    ),
  );
}

Future<_Core> _open(
  WidgetTester tester,
  int chat, {
  List<Message>? messages,
  bool protected = false,
  Size size = const Size(1200, 900),
  String language = 'en',
}) async {
  final _Core core = await _show(tester, size: size, language: language);
  await tester.tap(
    find.descendant(
      of: find.byType(ChatListView),
      matching: find.byKey(ValueKey<int>(chat)),
    ),
  );
  await _settle(tester);
  await _load(
    tester,
    core,
    chat,
    messages ?? <Message>[_message(1), _message(2)],
    protected: protected,
  );
  core.duty.take();
  core.reach.take();
  return core;
}

Finder _at(int id) => find.descendant(
  of: find.byType(MessageList),
  matching: find.byKey(ValueKey<int>(id)),
);

Finder get _field => find.descendant(
  of: find.byType(MessageField),
  matching: find.byType(EditableText),
);

Finder _entry(String label) => find.descendant(
  of: find.widgetWithText(EntryField, label),
  matching: find.byType(EditableText),
);

Finder _waits(int id) => find.descendant(
  of: _at(id),
  matching: find.byType(CircularProgressIndicator),
);

String _typed(WidgetTester tester) =>
    tester.widget<EditableText>(_field).controller.text;

Future<void> _press(WidgetTester tester, Finder target) async {
  await tester.ensureVisible(target);
  await _settle(tester);
  await tester.tap(target);
  await _settle(tester);
}

Future<void> _choose(WidgetTester tester, String item) async {
  await tester.tap(find.widgetWithText(MenuItemButton, item));
  await _settle(tester);
}

Future<void> _chatMenu(WidgetTester tester, String item) async {
  await tester.tap(find.byTooltip(_l10n.chatActions));
  await _settle(tester);
  await _choose(tester, item);
}

/// Набирає [text] у полі повідомлення й чекає, доки підказки спитають.
Future<void> _type(WidgetTester tester, String text) async {
  await tester.enterText(_field, text);
  await tester.pump(const Duration(milliseconds: 500));
}

/// Enter з методу вводу.
Future<void> _enter(WidgetTester tester) async {
  await tester.testTextInput.receiveAction(TextInputAction.send);
  await _settle(tester);
}

Future<void> _hit(WidgetTester tester, LogicalKeyboardKey key) async {
  await tester.sendKeyEvent(key);
  await _settle(tester);
}

/// Номер останнього прохання [name]. Питати до `take`: той забуває виклики.
int _number(_Core core, Symbol name) =>
    core.reach.calls
            .lastWhere((Invocation call) => call.memberName == name)
            .positionalArguments
            .first
        as int;

const BotKeys _keys = <List<BotKey>>[
  <BotKey>[BotKey('One'), BotKey('Two')],
  <BotKey>[BotKey('Site', kind: KeyKind.url), BotKey('Off', kind: KeyKind.off)],
];

Message _keyed() => _message(2, reach: const MessageReach(keys: _keys));

KeyPressed _pressed(
  PressStep step, {
  int key = 0,
  String text = '',
  KeyKind? later,
  PeerWanted? whom,
  bool choose = false,
  bool write = false,
  bool phone = false,
}) => KeyPressed(
  chat: _bot,
  id: 2,
  key: key,
  step: step,
  text: text,
  bot: 'Helper',
  later: later,
  whom: whom,
  choose: choose,
  write: write,
  phone: phone,
);

void main() {
  setUp(
    () => TestWidgetsFlutterBinding.ensureInitialized()
        .handleAppLifecycleStateChanged(AppLifecycleState.resumed),
  );

  group('buttons under a message', () {
    testWidgets('are named by their number and wait for the bot', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        _bot,
        messages: <Message>[_message(1), _keyed()],
      );
      final Finder two = find.descendant(
        of: _at(2),
        matching: find.text('Two'),
      );
      await _press(tester, two);
      expect(core.reach.take(), <String>['press($_bot, 2, 1, how: )']);
      expect(_waits(2), findsOneWidget);
      // Друге натискання бот зрозумів би як іще одне.
      await _press(tester, two);
      expect(core.reach.take(), isEmpty);
      await _tell(
        tester,
        core,
        _pressed(PressStep.toast, key: 1, text: 'Saved!'),
      );
      expect(_waits(2), findsNothing);
      expect(find.text('Saved!'), findsOneWidget);
      await _press(tester, find.text('Off'));
      expect(core.reach.take(), isEmpty);
    });

    testWidgets('open a site only after a consent', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        _bot,
        messages: <Message>[_keyed()],
      );
      await _press(tester, find.text('Site'));
      expect(core.reach.take(), <String>['press($_bot, 2, 2, how: )']);
      expect(_waits(2), findsNothing, reason: 'the bot does not learn of it');
      await _emit(
        tester,
        core,
        const DutyChanged(
          LinkFollowed(step: LinkStep.confirm, url: 'https://site.example/'),
        ),
      );
      expect(find.text('https://site.example/'), findsOneWidget);
      await _press(
        tester,
        find.widgetWithText(FilledButton, _l10n.dutyLinkOpen),
      );
      expect(core.reach.take(), <String>['press($_bot, 2, 2, how: sure)']);
    });

    testWidgets('are reached with the keyboard from the menu', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        _bot,
        messages: <Message>[_keyed()],
      );
      await tester.tapAt(
        tester.getTopLeft(_at(2)) + const Offset(60, 12),
        buttons: kSecondaryMouseButton,
      );
      await _settle(tester);
      await _choose(tester, _l10n.reachKeysTitle);
      final Finder key = find.descendant(
        of: find.byType(SheetLayer),
        matching: find.text('Two'),
      );
      await _press(tester, key);
      expect(core.reach.take(), <String>['press($_bot, 2, 1, how: )']);
      expect(find.byType(SheetLayer), findsNothing);
    });

    testWidgets('that pay, play or need a password say so', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        _bot,
        messages: <Message>[_keyed()],
      );
      final Map<KeyKind, String> texts = <KeyKind, String>{
        KeyKind.pay: _l10n.reachLaterPay,
        KeyKind.app: _l10n.reachLaterApp,
        KeyKind.game: _l10n.reachLaterGame,
        KeyKind.data: _l10n.reachLaterPassword,
        KeyKind.login: _l10n.reachLaterLogin,
      };
      for (final MapEntry<KeyKind, String>(key: kind, value: text)
          in texts.entries) {
        await _tell(tester, core, _pressed(PressStep.later, later: kind));
        expect(find.text(text), findsOneWidget);
        await _hit(tester, LogicalKeyboardKey.escape);
        expect(find.byType(SheetLayer), findsNothing);
      }
      expect(core.reach.take(), isEmpty);
    });
  });

  group('what a bot asks for', () {
    testWidgets('a phone goes only after a yes', (WidgetTester tester) async {
      final _Core core = await _open(tester, _bot);
      await _tell(tester, core, _pressed(PressStep.askPhone));
      expect(find.text(_l10n.reachPhoneAsk('Helper')), findsOneWidget);
      await _hit(tester, LogicalKeyboardKey.escape);
      expect(core.reach.take(), isEmpty);
      await _tell(tester, core, _pressed(PressStep.askPhone));
      await _press(
        tester,
        find.widgetWithText(FilledButton, _l10n.reachPhoneGive),
      );
      expect(core.reach.take(), <String>['givePhone($_bot, 2, 0)']);
      expect(find.byType(SheetLayer), findsNothing);
    });

    testWidgets('a place is only what the person wrote', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, _bot);
      await _tell(tester, core, _pressed(PressStep.askPlace));
      expect(find.text(_l10n.reachSpotAsk('Helper')), findsOneWidget);
      final Finder give = find.widgetWithText(
        FilledButton,
        _l10n.reachSpotGive,
      );
      expect(tester.widget<FilledButton>(give).onPressed, isNull);
      await tester.enterText(_entry(_l10n.reachSpotField), 'nowhere');
      await _settle(tester);
      expect(find.text(_l10n.reachSpotBad), findsOneWidget);
      core.reach.spot = const Spot(50450100, -30523400);
      await tester.enterText(_entry(_l10n.reachSpotField), '50.4501 -30.5234');
      await _settle(tester);
      expect(find.text('50.4501, -30.5234'), findsOneWidget);
      await _press(tester, give);
      expect(core.reach.take().single, startsWith('giveSpot($_bot, 2, 0, '));
      expect(find.byType(SheetLayer), findsNothing);
    });

    testWidgets('signing in to a site names it and gives nothing by default', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, _bot);
      final KeyPressed login = _pressed(
        PressStep.askLogin,
        key: 2,
        text: 'site.example',
        write: true,
        phone: true,
      );
      await _tell(tester, core, login);
      expect(find.text('site.example'), findsOneWidget);
      expect(
        find.text(_l10n.reachLoginAsk('site.example', 'Helper')),
        findsOneWidget,
      );
      await _press(tester, find.text(_l10n.reachLoginGo));
      expect(core.reach.take(), <String>['press($_bot, 2, 2, how: sure)']);

      await _tell(tester, core, login);
      await _press(tester, find.text(_l10n.reachLoginPhone('site.example')));
      await _press(tester, find.text(_l10n.reachLoginGo));
      expect(core.reach.take(), <String>[
        'press($_bot, 2, 2, how: sure+phone)',
      ]);

      await _tell(tester, core, login);
      await _press(tester, find.text(_l10n.reachLoginPlain));
      expect(core.reach.take(), <String>['press($_bot, 2, 2, how: plain)']);
    });

    testWidgets('a chat is chosen and then confirmed', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, _bot);
      await _tell(
        tester,
        core,
        _pressed(PressStep.askPeer, whom: PeerWanted.group),
      );
      final Finder rows = find.descendant(
        of: find.byType(PeerPicker),
        matching: find.byType(PeerRow),
      );
      expect(rows, findsOneWidget, reason: 'only groups');
      await _press(tester, rows);
      expect(core.reach.take(), isEmpty);
      expect(
        find.text(_l10n.reachPeerSure('Helper', 'Friends')),
        findsOneWidget,
      );
      await _press(
        tester,
        find.widgetWithText(FilledButton, _l10n.reachPeerGive),
      );
      expect(core.reach.take(), <String>['givePeer($_bot, 2, 0, $_group)']);
    });

    testWidgets('words are put into the field, not sent', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, _bot);
      await _tell(tester, core, _pressed(PressStep.fill, text: '@gif cats'));
      expect(_typed(tester), '@gif cats');
      expect(core.sent, isEmpty);
    });
  });

  group('the keyboard of a bot', () {
    const BoardChanged board = BoardChanged(
      chat: _bot,
      id: 2,
      hint: 'Pick a size',
      keys: <List<BotKey>>[
        <BotKey>[BotKey('Small', kind: KeyKind.text)],
        <BotKey>[BotKey('My phone', kind: KeyKind.phone)],
      ],
    );

    testWidgets('stands under the field, folds and hides', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, _bot);
      expect(find.byTooltip(_l10n.reachBoardHide), findsNothing);
      await _tell(tester, core, board);
      expect(
        tester.getTopLeft(find.text('Small')).dy,
        greaterThan(tester.getBottomLeft(_field).dy),
      );
      // Кому людина пише, видно й тоді, коли бот підказує своє.
      expect(
        find.text('${_l10n.composerTo('Helper')} · Pick a size'),
        findsOneWidget,
      );
      await _press(tester, find.text('Small'));
      expect(core.reach.take(), <String>['press($_bot, 2, 0, how: )']);
      await _press(tester, find.byTooltip(_l10n.reachBoardHide));
      expect(find.text('Small'), findsNothing);
      await _press(tester, find.byTooltip(_l10n.reachBoardShow));
      expect(find.text('Small'), findsOneWidget);
      await _tell(tester, core, const BoardChanged(chat: _bot));
      expect(find.text('Small'), findsNothing);
      expect(find.byTooltip(_l10n.reachBoardShow), findsNothing);
    });

    testWidgets('of another chat is not shown', (WidgetTester tester) async {
      final _Core core = await _open(tester, _ann);
      await _tell(tester, core, board);
      expect(find.text('Small'), findsNothing);
    });

    for (final Locale locale in AppLocalizations.supportedLocales) {
      testWidgets('leaves room in a small window (${locale.languageCode})', (
        WidgetTester tester,
      ) async {
        final _Core core = await _open(
          tester,
          _bot,
          size: const Size(700, 420),
          language: locale.languageCode,
          messages: <Message>[_keyed()],
        );
        await _tell(
          tester,
          core,
          BoardChanged(
            chat: _bot,
            id: 2,
            keys: <List<BotKey>>[
              for (int i = 0; i < 12; i++)
                <BotKey>[
                  BotKey('A long name of a button number $i' * 3),
                  const BotKey('B'),
                ],
            ],
          ),
        );
        expect(tester.getRect(_field).bottom, lessThan(420));
        expect(_at(2), findsOneWidget);
        await _tell(tester, core, _pressed(PressStep.askLogin, text: 'a.b'));
        await _hit(tester, LogicalKeyboardKey.escape);
        await _tell(tester, core, _pressed(PressStep.askPlace));
      });
    }
  });

  group('commands', () {
    const CommandsChanged commands = CommandsChanged(
      chat: _bot,
      menu: MenuKind.commands,
      commands: <BotCommand>[
        BotCommand('start', about: 'Begin', bot: 'helper_bot'),
        BotCommand('stop', about: 'End', bot: 'helper_bot'),
      ],
    );

    testWidgets('are listed by the button and sent with Enter', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, _bot);
      await _tell(tester, core, commands);
      await _press(tester, find.byTooltip(_l10n.reachCommands));
      await tester.pump(const Duration(milliseconds: 500));
      expect(_typed(tester), '/');
      expect(find.text('Begin'), findsOneWidget);
      expect(find.text('End'), findsOneWidget);
      await _hit(tester, LogicalKeyboardKey.arrowDown);
      await _enter(tester);
      expect(core.sent, <String>['/stop']);
      expect(_typed(tester), isEmpty);
    });

    testWidgets('are completed with Tab and left alone when typed whole', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, _bot);
      await _tell(tester, core, commands);
      await _type(tester, '/sta');
      expect(find.text('End'), findsNothing);
      await _hit(tester, LogicalKeyboardKey.tab);
      expect(_typed(tester), '/start ');
      expect(core.sent, isEmpty);
      await _type(tester, '/start');
      await _enter(tester);
      expect(core.sent, <String>['/start']);
    });

    testWidgets('typed whole are not taken for a longer one', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, _bot);
      await _tell(
        tester,
        core,
        const CommandsChanged(
          chat: _bot,
          commands: <BotCommand>[
            BotCommand('setname', about: 'Rename', bot: 'helper_bot'),
            BotCommand('set', about: 'Change', bot: 'helper_bot'),
          ],
        ),
      );
      await tester.tap(_field);
      await _settle(tester);
      await _type(tester, '/set');
      expect(tester.testTextInput.hasAnyClients, isTrue, reason: 'has focus');
      expect(find.text('Rename'), findsOneWidget);
      await _enter(tester);
      expect(core.sent, <String>['/set']);
    });

    testWidgets('in a message are sent and keep what is being written', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        _group,
        messages: <Message>[
          _message(
            1,
            text: '/start',
            marks: const <Mark>[Mark(MarkKind.command, 0, 6)],
          ),
        ],
      );
      await _tell(
        tester,
        core,
        CommandsChanged(chat: _group, commands: commands.commands),
      );
      await _type(tester, 'half a thought');
      await tester.tapAt(tester.getCenter(find.text('/start')));
      await _settle(tester);
      // Кілька ботів почули б її всі.
      expect(core.sent, <String>['/start@helper_bot']);
      expect(_typed(tester), 'half a thought');
    });
  });

  // Слова секретного чату сервер не чує (`AUDIT.md` S223).
  testWidgets('a hashtag of a secret chat leads nowhere', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(
      tester,
      _secret,
      messages: <Message>[
        _message(
          1,
          text: '#plan',
          marks: const <Mark>[Mark(MarkKind.hashtag, 0, 5)],
        ),
      ],
    );
    core.talk.take();
    await tester.tapAt(tester.getCenter(find.text('#plan')));
    await tester.pump(const Duration(seconds: 1));
    expect(find.byType(SearchView), findsNothing);
    expect(core.talk.take(), isEmpty);
    expect(core.reach.take(), isEmpty);
  });

  group('hints', () {
    testWidgets('name people and can be closed', (WidgetTester tester) async {
      final _Core core = await _open(tester, _group);
      await _type(tester, 'hi @an');
      expect(core.reach.asked.single, contains('room $_group, people, an'));
      await _tell(
        tester,
        core,
        HintsFound(_number(core, #askHints), const <Hint>[
          Hint('Ann Smith', chat: _ann, name: 'ann'),
          Hint('Andy', chat: 16),
        ]),
      );
      expect(find.text('Ann Smith'), findsOneWidget);
      await _enter(tester);
      expect(core.sent, isEmpty, reason: 'Enter takes the hint');
      expect(_typed(tester), 'hi @ann ');
      expect(find.text('Ann Smith'), findsNothing);

      core.reach.take();
      await _type(tester, 'hi @ann and @an');
      await _tell(
        tester,
        core,
        HintsFound(_number(core, #askHints), const <Hint>[
          Hint('Andy', chat: 16),
        ]),
      );
      await _hit(tester, LogicalKeyboardKey.escape);
      expect(find.text('Andy'), findsNothing);
      await _type(tester, 'hi @ann and @and');
      expect(
        find.byWidgetPredicate((Widget it) => it is TipPanel),
        findsOneWidget,
      );
      expect(find.text('Andy'), findsNothing, reason: 'closed for this word');
      await _enter(tester);
      expect(core.sent, <String>['hi @ann and @and']);
    });

    testWidgets('of the previous letter are not taken by Enter', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, _group);
      await _type(tester, '@a');
      await _tell(
        tester,
        core,
        HintsFound(_number(core, #askHints), const <Hint>[
          Hint('Ann Smith', chat: _ann, name: 'ann'),
          Hint('Andy', chat: 16),
        ]),
      );
      // Відповіді про нове слово ще немає.
      await _type(tester, '@and');
      expect(find.text('Ann Smith'), findsNothing);
      expect(find.text('Andy'), findsOneWidget);
      await _type(tester, '@andx');
      expect(find.text('Andy'), findsNothing);
      await _enter(tester);
      expect(core.sent, <String>['@andx']);
    });

    testWidgets('without a name carry the number', (WidgetTester tester) async {
      final _Core core = await _open(tester, _group);
      await _type(tester, '@a');
      final int asked = core.reach.calls
          .where(
            (Invocation call) =>
                call.memberName == #askHints &&
                call.positionalArguments[2] == HintKind.people,
          )
          .map((Invocation call) => call.positionalArguments.first as int)
          .last;
      await _tell(
        tester,
        core,
        HintsFound(asked, const <Hint>[Hint('Andy', chat: 16)]),
      );
      await _hit(tester, LogicalKeyboardKey.tab);
      expect(_typed(tester), 'Andy ');
      final Mark mark = tester
          .widget<MessageField>(find.byType(MessageField))
          .controller
          .value
          .marks
          .single;
      expect((mark.kind, mark.start, mark.end), (MarkKind.person, 0, 4));
    });

    testWidgets('of emoji need no answer', (WidgetTester tester) async {
      await _open(tester, _ann);
      await _type(tester, 'ok :tada');
      expect(
        find.descendant(of: find.byType(TipPanel), matching: find.text('🎉')),
        findsOneWidget,
      );
      await _hit(tester, LogicalKeyboardKey.tab);
      expect(_typed(tester), startsWith('ok 🎉'));
    });

    test('see only a word before the caret', () {
      expect(Hinting.tokenAt('a @bob', 6)?.word, 'bob');
      expect(Hinting.tokenAt('mail a@bob', 10), isNull);
      expect(Hinting.tokenAt('/st', 3)?.sign, '/');
      expect(Hinting.tokenAt('go /st', 6), isNull);
      expect(Hinting.tokenAt('#тег', 4)?.word, 'тег');
      expect(Hinting.tokenAt('a @bob c', 8), isNull);
      expect(Hinting.tokenAt('@${'a' * 100}', 101), isNull);
    });
  });

  group('an inline bot', () {
    const InlineFound asks = InlineFound(
      number: 0,
      step: InlineStep.ask,
      bot: 'gif',
    );
    InlineFound with_(int number, InlineFound of, {InlineStep? step}) =>
        InlineFound(
          number: number,
          step: step ?? of.step,
          bot: of.bot,
          items: const <InlineItem>[
            InlineItem(title: 'First', about: 'one'),
            InlineItem(title: 'Second', seconds: 65),
          ],
        );

    testWidgets('is asked only after a consent, then sends one thing', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, _ann);
      await _type(tester, '@gif cats');
      final int number = _number(core, #askInline);
      expect(core.reach.take(), <String>[
        'askInline($number, $_ann, @gif cats)',
      ]);
      await _tell(
        tester,
        core,
        InlineFound(number: number, step: asks.step, bot: asks.bot),
      );
      expect(find.text(_l10n.reachInlineAsk('gif')), findsOneWidget);
      await _press(
        tester,
        find.widgetWithText(FilledButton, _l10n.reachInlineTrust),
      );
      expect(core.reach.take(), <String>['actInline($number, trust)']);
      await _tell(tester, core, with_(number, asks, step: InlineStep.ready));
      expect(find.text('First'), findsOneWidget);
      expect(find.textContaining('1:05'), findsOneWidget);
      await _press(tester, find.text('Second'));
      expect(
        core.reach.take().first,
        startsWith('pickInline($number, 1, room $_ann'),
      );
      expect(_typed(tester), isEmpty);
      expect(core.sent, isEmpty, reason: 'the query itself is not a message');
      expect(
        find.descendant(
          of: find.byType(InlinePanel),
          matching: find.text('First'),
        ),
        findsNothing,
      );
    });

    testWidgets('is not asked while an old message is edited', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, _ann);
      await _type(tester, 'gif cats');
      expect(core.reach.take(), isEmpty);
      await _type(tester, '@ab cats');
      expect(core.reach.take(), isEmpty, reason: 'too short a name');
    });
  });

  // Лише на настільних системах клац поза полем знімає з нього фокус (`AUDIT.md` U222).
  testWidgets('buttons, tips and a consent leave the field at work', (
    WidgetTester tester,
  ) async {
    Future<void> click(Finder target) async {
      await tester.tapAt(
        tester.getCenter(target),
        kind: PointerDeviceKind.mouse,
      );
      await _settle(tester);
    }

    bool works() => tester.testTextInput.hasAnyClients;
    final _Core core = await _open(tester, _bot, messages: <Message>[_keyed()]);
    await click(_field);
    expect(works(), isTrue);
    await click(find.text('One'));
    expect(works(), isTrue, reason: 'a button under a message');
    await _tell(
      tester,
      core,
      const BoardChanged(
        chat: _bot,
        id: 2,
        keys: <List<BotKey>>[
          <BotKey>[BotKey('Small', kind: KeyKind.text)],
        ],
      ),
    );
    await click(find.text('Small'));
    expect(works(), isTrue, reason: 'the keyboard of the bot');
    await click(find.byTooltip(_l10n.reachBoardHide));
    expect(works(), isTrue, reason: 'folding the keyboard');
    await _tell(
      tester,
      core,
      const CommandsChanged(
        chat: _bot,
        commands: <BotCommand>[
          BotCommand('start', about: 'Begin', bot: 'helper_bot'),
        ],
      ),
    );
    await _type(tester, '/st');
    await click(find.text('Begin'));
    expect(works(), isTrue, reason: 'a hint');
    await _type(tester, '@gif cats');
    await _tell(
      tester,
      core,
      InlineFound(
        number: _number(core, #askInline),
        step: InlineStep.ask,
        bot: 'gif',
      ),
    );
    await click(find.widgetWithText(FilledButton, _l10n.reachInlineTrust));
    expect(works(), isTrue, reason: 'a consent');
    // Поза ними поле, як і завжди, відпускає.
    await click(find.byType(ChatListView));
    expect(works(), isFalse);
  }, variant: TargetPlatformVariant.only(TargetPlatform.linux));

  group('things in a message', () {
    testWidgets('a link card, a place and comments open by their number', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        _news,
        messages: <Message>[
          _message(
            1,
            reach: const MessageReach(
              card: WebCard(
                site: 'Example',
                title: 'An article',
                text: 'About it',
                url: 'example.org/a',
              ),
              comments: Comments(3, fresh: true),
            ),
          ),
          _message(
            2,
            content: Content.location,
            reach: const MessageReach(
              spot: Spot(1, 2, title: 'Cafe', address: 'Main st.'),
            ),
          ),
        ],
      );
      await _press(tester, find.text('An article'));
      expect(core.reach.take(), <String>['open($_news, 1, card, sure: false)']);
      await _press(tester, find.textContaining(_l10n.reachComments(3)));
      expect(core.reach.take(), <String>[
        'open($_news, 1, comments, sure: false)',
      ]);
      expect(
        find.textContaining('Cafe\nMain st.', findRichText: true),
        findsOneWidget,
      );
      await _press(tester, find.bySemanticsLabel(_l10n.reachSpotOpen));
      expect(core.reach.take(), <String>[
        'open($_news, 2, place, sure: false)',
      ]);
    });

    testWidgets('comments name their group and lead back to the post', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, _news);
      expect(find.byTooltip(_l10n.actionBack), findsNothing);
      await _emit(
        tester,
        core,
        const DutyChanged(
          LinkFollowed(step: LinkStep.chat, chat: _group, topic: 9),
        ),
      );
      await _load(tester, core, _group, <Message>[
        _message(9),
      ], more: const ChatMore(topic: Topic(topic: 9, title: '')));
      expect(find.text(_l10n.reachToComments), findsOneWidget);
      expect(find.text(_l10n.reachCommentIn(_titles[_group]!)), findsOneWidget);
      await _press(tester, find.byTooltip(_l10n.actionBack));
      expect(find.text(_l10n.reachToComments), findsNothing);
      expect(find.byTooltip(_l10n.actionBack), findsNothing);
      expect(core.opened.last, _news);
    });

    testWidgets('a contact is written to and added', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        _ann,
        messages: <Message>[
          _message(
            1,
            content: Content.contact,
            reach: const MessageReach(
              contact: ContactCard(name: 'Bob', phone: '+1 23', user: 16),
            ),
          ),
        ],
      );
      expect(find.text('+1 23'), findsOneWidget);
      await _press(tester, find.text(_l10n.reachContactAdd));
      expect(core.reach.take(), <String>[
        'open($_ann, 1, contact, sure: false)',
      ]);
      core.opened.clear();
      await _press(tester, find.text(_l10n.reachContactOpen));
      expect(core.opened, <int>[16]);
    });

    testWidgets('a hashtag searches, a phone asks what to do with it', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        _ann,
        messages: <Message>[
          _message(
            1,
            text: '#cats',
            marks: const <Mark>[Mark(MarkKind.hashtag, 0, 5)],
          ),
          _message(
            2,
            text: '+380441234567',
            marks: const <Mark>[Mark(MarkKind.phone, 0, 13)],
          ),
        ],
      );
      await tester.tapAt(tester.getCenter(find.text('+380441234567')));
      await _settle(tester);
      expect(find.text(_l10n.reachPhoneFindHint), findsOneWidget);
      expect(core.duty.take(), isEmpty, reason: 'not looked up by itself');
      await _press(tester, find.text(_l10n.reachPhoneFind));
      expect(core.duty.take().single, contains('$_ann, 2, 0'));
      await tester.tapAt(tester.getCenter(find.text('#cats')));
      await _settle(tester);
      await tester.pump(const Duration(milliseconds: 500));
      expect(find.byType(SearchView), findsOneWidget);
      expect(
        tester
            .widget<EditableText>(
              find.descendant(
                of: find.byType(SearchField),
                matching: find.byType(EditableText),
              ),
            )
            .controller
            .text,
        '#cats',
      );
      core.reach.take();
      await _press(tester, find.text(_l10n.reachFindPublic));
      await tester.pump(const Duration(milliseconds: 500));
      expect(core.reach.take().single, contains('chat 0/0 all public, #cats'));
    });

    testWidgets('a place and a contact are sent from the menu', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, _ann);
      await _chatMenu(tester, _l10n.reachSpotTitle);
      core.reach.spot = const Spot(1000000, 2000000);
      await tester.enterText(_entry(_l10n.reachSpotField), '1, 2');
      await _settle(tester);
      await _press(
        tester,
        find.widgetWithText(FilledButton, _l10n.reachSpotGive),
      );
      final int sent = _number(core, #sendSpot);
      expect(find.byType(SpotSender), findsOneWidget, reason: 'waits');
      await _emit(
        tester,
        core,
        DutyChanged(PostAnswered(sent, reason: ChatRefusal.offline)),
      );
      expect(find.text(_l10n.chatFailedOffline), findsOneWidget);
      await _press(
        tester,
        find.widgetWithText(FilledButton, _l10n.reachSpotGive),
      );
      await _emit(
        tester,
        core,
        DutyChanged(PostAnswered(_number(core, #sendSpot))),
      );
      expect(find.byType(SheetLayer), findsNothing);

      core.reach.take();
      await _chatMenu(tester, _l10n.reachContactTitle);
      await _press(tester, find.text(_l10n.reachContactMine));
      expect(core.reach.take(), isEmpty);
      expect(
        find.text(_l10n.reachContactSure(_l10n.reachContactMine, 'Ann')),
        findsOneWidget,
      );
      await _press(
        tester,
        find.widgetWithText(FilledButton, _l10n.composerSend),
      );
      expect(core.reach.take().single, contains('room $_ann, 0'));
    });

    test('events say who did what', () {
      expect(
        deedText(
          _l10n,
          const Deed(DeedKind.added, names: <String>['Bob', 'Eve']),
          who: 'Ann',
          out: false,
        ),
        allOf(contains('Ann'), contains('Bob, Eve')),
      );
      for (final DeedKind kind in DeedKind.values) {
        for (final bool out in const <bool>[true, false]) {
          expect(
            deedText(
              _l10n,
              Deed(kind, number: 5, text: 'x', names: const <String>['Bob']),
              who: 'Ann',
              out: out,
            ),
            isNotEmpty,
            reason: '$kind $out',
          );
        }
      }
    });

    testWidgets('the list of chats says it too', (WidgetTester tester) async {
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
                content: Content.service,
                more: ChatRowMore(deed: Deed(DeedKind.theme, text: '🎄')),
              ),
            ],
          ),
        ),
      );
      expect(
        find.textContaining(_l10n.deedTheme('Ann', '🎄'), findRichText: true),
        findsOneWidget,
      );
      expect(
        find.textContaining(_l10n.contentService, findRichText: true),
        findsNothing,
      );
    });

    test('numbers of keys and degrees are exact', () {
      expect(keyAt(_keys, 0, 1), 1);
      expect(keyAt(_keys, 1, 1), 3);
      expect(const Spot(-500, 30000000).degrees, '-0.0005, 30');
      expect(keyLabel(_l10n, _keys[1][0]), _l10n.reachKeyUrl('Site'));
    });
  });

  group('an invitation', () {
    testWidgets('shows the chat before joining', (WidgetTester tester) async {
      final _Core core = await _open(tester, _ann);
      await _tell(
        tester,
        core,
        const JoinAsked(
          number: 7,
          title: 'Book club',
          about: 'We read',
          members: 21,
          names: <String>['Bob'],
          trust: Trust.scam,
        ),
      );
      expect(find.byType(InviteSheet), findsOneWidget);
      expect(find.text('Book club'), findsOneWidget);
      expect(find.text('We read'), findsOneWidget);
      expect(find.text(_l10n.reachJoinMembers(21)), findsOneWidget);
      expect(find.text(_l10n.reachJoinKnown('Bob')), findsOneWidget);
      expect(core.reach.take(), isEmpty);
      await _press(
        tester,
        find.widgetWithText(FilledButton, _l10n.talkJoinGroup),
      );
      expect(core.reach.take(), <String>['answerJoin(7, yes: true)']);
      await _tell(
        tester,
        core,
        const JoinAsked(number: 7, step: JoinStep.requested),
      );
      expect(find.text(_l10n.reachJoinRequested), findsOneWidget);
    });

    testWidgets('may be left alone', (WidgetTester tester) async {
      final _Core core = await _open(tester, _ann);
      await _tell(
        tester,
        core,
        const JoinAsked(number: 8, title: 'Book club', channel: true),
      );
      await _hit(tester, LogicalKeyboardKey.escape);
      expect(find.byType(InviteSheet), findsNothing);
      expect(core.reach.take(), <String>['answerJoin(8, yes: false)']);
    });
  });

  group('Saved', () {
    const SavedChanged saved = SavedChanged(
      chat: _saved,
      tags: <SavedTag>[
        SavedTag(ReactionMark.emoji('🔥'), title: 'Hot', count: 4),
      ],
      chats: <SavedChat>[
        SavedChat(topic: 5, from: _ann, title: 'Ann', date: 1, text: 'note'),
        SavedChat(topic: 6, kind: ChatKind.saved, text: 'mine', date: 1),
      ],
    );

    testWidgets('is listed by chats and tags', (WidgetTester tester) async {
      final _Core core = await _open(tester, _saved);
      await _chatMenu(tester, _l10n.reachSaved);
      expect(core.reach.take(), <String>['showSaved(on: true)']);
      await _tell(tester, core, saved);
      expect(find.byType(HoardView), findsOneWidget);
      expect(find.text(_l10n.reachSavedPremium), findsOneWidget);
      await _press(tester, find.text('Hot'));
      expect(core.reach.take(), isEmpty, reason: 'only with Premium');
      expect(find.text(_l10n.reachSavedMine), findsOneWidget);
      await _press(
        tester,
        find.descendant(of: find.byType(HoardView), matching: find.text('Ann')),
      );
      await _tell(
        tester,
        core,
        const SavedChanged(
          chat: _saved,
          premium: true,
          tags: <SavedTag>[
            SavedTag(ReactionMark.emoji('🔥'), title: 'Hot', count: 4),
          ],
        ),
      );
      await _press(tester, find.text('Hot'));
      await tester.pump(const Duration(milliseconds: 500));
      expect(
        core.reach.take(),
        contains(contains('chat $_saved/0 all tag 🔥0')),
      );
      expect(find.byType(SearchView), findsOneWidget);
    });

    testWidgets('gives the list back', (WidgetTester tester) async {
      final _Core core = await _open(tester, _saved);
      await _chatMenu(tester, _l10n.reachSaved);
      await _tell(tester, core, saved);
      core.reach.take();
      await _press(
        tester,
        find.descendant(
          of: find.byType(HoardView),
          matching: find.byTooltip(_l10n.actionBack),
        ),
      );
      expect(find.byType(HoardView), findsNothing);
      expect(core.reach.take(), <String>['showSaved(on: false)']);
      await _press(tester, find.byTooltip(_l10n.talkSearchHere));
      expect(find.text(_l10n.talkSearchIn(_l10n.chatSaved)), findsOneWidget);
      expect(find.textContaining('Me Myself'), findsNothing);
    });
  });

  group('search', () {
    testWidgets('is narrowed to a person and a day', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, _group);
      await _press(tester, find.byTooltip(_l10n.talkSearchHere));
      await _press(tester, find.text(_l10n.reachFindFrom));
      expect(core.reach.asked.single, contains('room $_group, people, '));
      await _tell(
        tester,
        core,
        HintsFound(_number(core, #askHints), const <Hint>[
          Hint('Bob', chat: 16, name: 'bob'),
        ]),
      );
      core.reach.take();
      await _press(tester, find.text('Bob'));
      await tester.pump(const Duration(milliseconds: 500));
      expect(
        core.reach.take().single,
        contains('chat $_group/0 all from 16, '),
      );
      expect(find.text(_l10n.reachFindFromWho('Bob')), findsOneWidget);
      await _press(tester, find.text(_l10n.reachFindDay));
      await _press(tester, find.widgetWithText(FilledButton, _l10n.talkSearch));
      await tester.pump(const Duration(milliseconds: 500));
      expect(core.reach.take().single, contains('from 16 since '));
      await _press(tester, find.text(_l10n.reachFindFromWho('Bob')));
      await tester.pump(const Duration(milliseconds: 500));
      expect(core.reach.take().single, isNot(contains('from 16')));
    });
  });

  testWidgets('a group with topics is shown as one chat and back', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester, _group);
    await _load(tester, core, _group, <Message>[
      _message(1),
    ], more: const ChatMore(forum: true));
    await _chatMenu(tester, _l10n.reachFlat);
    expect(core.reach.take(), contains('showFlat($_group, on: true)'));
    await _load(tester, core, _group, <Message>[
      _message(1),
    ], more: const ChatMore(flat: true));
    await _chatMenu(tester, _l10n.reachForum);
    expect(core.reach.take(), contains('showFlat($_group, on: false)'));
  });
}
