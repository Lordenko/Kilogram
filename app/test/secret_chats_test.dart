import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/app.dart';
import 'package:kilogram/src/core/core_client.dart';
import 'package:kilogram/src/design/generated.dart';
import 'package:kilogram/src/dev/fake_core_client.dart';
import 'package:kilogram/src/l10n/generated/app_localizations.dart';
import 'package:kilogram/src/screens/chat_texts.dart';
import 'package:kilogram/src/screens/chat_view.dart';
import 'package:kilogram/src/screens/message_list.dart';
import 'package:kilogram/src/screens/secret_key_view.dart';
import 'package:kilogram/src/widgets/message_field.dart';
import 'package:kilogram/src/widgets/window_layer.dart';
import 'package:material_ui/material_ui.dart';

import 'support.dart';

const int _person = 900001;
const int _other = 900002;
const int _secret = -900003;
final AppLocalizations _l10n = lookupAppLocalizations(const Locale('en'));

/// Фейк, що записує команди про секретні чати: відповіді шле тест.
class _Core extends FakeCoreClient {
  _Core(SessionScreen screen) : super(first: screen);

  final List<String> commands = <String>[];

  List<String> take() {
    final List<String> taken = commands.toList();
    commands.clear();
    return taken;
  }

  @override
  void showChats({
    required int first,
    required int count,
    ChatPlace place = ChatPlace.all,
  }) {}

  @override
  void openChat(int chat, {int at = 0}) => commands.add('open $chat');

  @override
  void closeChat() => commands.add('leave');

  @override
  void loadHistory(int chat, {required int from, required bool newer}) {}

  @override
  void readChat(int chat, int id) {}

  @override
  bool sendText(
    int chat,
    String text, {
    int topic = 0,
    ReplySpot reply = ReplySpot.none,
    List<Mark> marks = const <Mark>[],
    bool quiet = false,
  }) {
    commands.add(
      <String>[
        'send $text',
        for (final Mark mark in marks)
          '${mark.kind.name} ${mark.start} ${mark.len}',
      ].join(' '),
    );
    return true;
  }

  @override
  void unpickFiles() => commands.add('unpick');

  @override
  void startSecret(int chat) => commands.add('start $chat');

  @override
  void acceptSecret(int chat) => commands.add('accept $chat');

  @override
  void closeSecret(int chat, {required bool forget, required bool forAll}) =>
      commands.add('close $chat $forget $forAll');

  @override
  void setSecretTimer(int chat, int seconds) =>
      commands.add('timer $chat $seconds');
}

/// 0, 1, 2 … — у кожному байті інші чотири точки.
final List<int> _print = List<int>.generate(
  SecretInfo.printLength,
  (int n) => n,
);

ChatChanged _header(
  SecretStage stage, {
  int timer = 0,
  List<int> print = const <int>[],
}) => ChatChanged(
  ChatInfo(
    chat: _secret,
    kind: ChatKind.secret,
    title: 'Оля',
    canWrite: stage == SecretStage.open,
    secret: SecretInfo(stage: stage, timer: timer, keyPrint: print),
  ),
);

HistoryLoaded _history(
  int chat, [
  List<Message> messages = const <Message>[],
]) => HistoryLoaded(
  History(
    chat: chat,
    part: HistoryPart.opened,
    start: true,
    end: true,
    messages: messages,
  ),
);

Future<void> _emit(WidgetTester tester, _Core core, CoreEvent event) async {
  core.emit(event);
  await tester.pump();
  await tester.pump();
}

Future<void> _tap(WidgetTester tester, Finder what) async {
  // Низ чату, який щойно став нижчим, ще докочується й дотиків не бере.
  await tester.pump(const Duration(milliseconds: 500));
  await tester.ensureVisible(what);
  await tester.pump(const Duration(milliseconds: 500));
  await tester.tap(what);
  await tester.pump();
  await tester.pump();
}

Future<_Core> _show(
  WidgetTester tester, {
  Size size = const Size(1000, 700),
  String locale = 'en',
  String title = 'Оля',
  Set<SecurityWarning> warnings = const <SecurityWarning>{},
}) async {
  tester.view.devicePixelRatio = 1;
  tester.view.physicalSize = size;
  addTearDown(tester.view.reset);
  tester.platformDispatcher.localesTestValue = <Locale>[Locale(locale)];
  addTearDown(tester.platformDispatcher.clearLocalesTestValue);
  final _Core core = _Core(SessionScreen(warnings: warnings));
  await tester.pumpWidget(KilogramApp(core: core));
  await tester.pump();
  await _emit(tester, core, const AccountChanged('Я'));
  await _emit(
    tester,
    core,
    ChatsChanged(
      ChatList(
        total: 3,
        loading: false,
        rows: <ChatRow>[
          ChatRow(chat: _secret, kind: ChatKind.secret, title: title),
          ChatRow(chat: _person, kind: ChatKind.person, title: title),
          const ChatRow(chat: _other, kind: ChatKind.person, title: 'Петро'),
        ],
      ),
    ),
  );
  return core;
}

Finder _row(int chat) => find.byKey(ValueKey<int>(chat)).first;

Future<void> _openChat(WidgetTester tester, _Core core, int chat) async {
  await _tap(tester, _row(chat));
  expect(core.take(), contains('open $chat'));
}

/// Відкритий секретний чат на кроці [stage].
Future<_Core> _openSecret(
  WidgetTester tester,
  SecretStage stage, {
  int timer = 0,
  List<int> print = const <int>[],
  List<Message> messages = const <Message>[],
  Set<SecurityWarning> warnings = const <SecurityWarning>{},
}) async {
  final _Core core = await _show(tester, warnings: warnings);
  await _openChat(tester, core, _secret);
  await _emit(tester, core, _header(stage, timer: timer, print: print));
  await _emit(tester, core, _history(_secret, messages));
  return core;
}

/// Відкритий звичайний чат із людиною.
Future<_Core> _openPerson(WidgetTester tester) async {
  final _Core core = await _show(tester);
  await _openChat(tester, core, _person);
  await _emit(
    tester,
    core,
    const ChatChanged(
      ChatInfo(chat: _person, kind: ChatKind.person, title: 'Оля'),
    ),
  );
  await _emit(tester, core, _history(_person));
  return core;
}

Finder _menuButton([AppLocalizations? l10n]) =>
    find.byTooltip((l10n ?? _l10n).chatActions);

List<String> _items(WidgetTester tester) => <String>[
  for (final MenuItemButton item in tester.widgetList<MenuItemButton>(
    find.byType(MenuItemButton),
  ))
    (item.child! as Text).data!,
];

Future<List<String>> _menu(WidgetTester tester) async {
  await _tap(tester, _menuButton());
  return _items(tester);
}

Future<void> _choose(WidgetTester tester, String action) async {
  await _tap(tester, _menuButton());
  await _tap(tester, find.widgetWithText(MenuItemButton, action));
}

Finder _filled(String label) => find.widgetWithText(FilledButton, label);

int _opened(WidgetTester tester) =>
    tester.widget<ChatView>(find.byType(ChatView)).chat.chat;

/// Поле повідомлення: над списком чатів є ще поле пошуку.
final Finder _field = find.descendant(
  of: find.byType(MessageField),
  matching: find.byType(TextField),
);

void main() {
  testWidgets('the list tells a secret chat from an ordinary one', (
    WidgetTester tester,
  ) async {
    final SemanticsHandle handle = tester.ensureSemantics();
    await _show(tester);
    Finder lock(int chat) =>
        find.descendant(of: _row(chat), matching: byAppIcon(AppIcon.lock));
    expect(lock(_secret), findsOneWidget);
    expect(lock(_person), findsNothing);
    expect(find.bySemanticsLabel('${_l10n.secretChat}, Оля'), findsOneWidget);
    expect(find.bySemanticsLabel('Оля'), findsOneWidget);
    handle.dispose();
  });

  group('starting', () {
    testWidgets('is explained and needs a consent', (
      WidgetTester tester,
    ) async {
      final _Core core = await _openPerson(tester);
      expect(await _menu(tester), <String>[
        _l10n.dutyCard,
        _l10n.reachSpotTitle,
        _l10n.reachContactTitle,
        _l10n.dressTitle,
        _l10n.secretStart,
      ]);
      await _tap(tester, find.text(_l10n.secretStart));
      expect(find.text(_l10n.secretStartNote('Оля')), findsOneWidget);
      expect(core.take(), isEmpty);
      // Меню повернуло б фокус своїй кнопці: випадковий Enter відкрив би його знову.
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await tester.pump();
      await tester.pump();
      expect(find.text(_l10n.secretStartNote('Оля')), findsNothing);
      expect(core.take(), isEmpty);

      await _choose(tester, _l10n.secretStart);
      await _tap(tester, _filled(_l10n.secretInvite));
      expect(core.take(), <String>['start $_person']);
      expect(find.text(_l10n.secretStarting), findsOneWidget);
      expect(await _menu(tester), <String>[
        _l10n.dutyCard,
        _l10n.reachSpotTitle,
        _l10n.reachContactTitle,
        _l10n.dressTitle,
      ], reason: 'one at a time');
    });

    testWidgets('opens the new chat', (WidgetTester tester) async {
      final _Core core = await _openPerson(tester);
      await _choose(tester, _l10n.secretStart);
      await _tap(tester, _filled(_l10n.secretInvite));
      core.take();
      await _emit(
        tester,
        core,
        const SecretReady(from: _person, chat: _secret - 1),
      );
      expect(core.take(), <String>['open ${_secret - 1}']);
      expect(_opened(tester), _secret - 1);
      // Доки ядро не дало шапки, це вже секретний чат, а не звичайний.
      expect(
        find.descendant(
          of: find.byType(ChatView),
          matching: byAppIcon(AppIcon.lock),
        ),
        findsOneWidget,
      );
    });

    testWidgets('does not pull back a person who has left', (
      WidgetTester tester,
    ) async {
      final _Core core = await _openPerson(tester);
      await _choose(tester, _l10n.secretStart);
      await _tap(tester, _filled(_l10n.secretInvite));
      await _openChat(tester, core, _other);
      await _emit(
        tester,
        core,
        const SecretReady(from: _person, chat: _secret - 1),
      );
      expect(core.take(), isEmpty);
      expect(_opened(tester), _other);
    });

    testWidgets('may be refused', (WidgetTester tester) async {
      final _Core core = await _openPerson(tester);
      await _choose(tester, _l10n.secretStart);
      await _tap(tester, _filled(_l10n.secretInvite));
      await _emit(
        tester,
        core,
        const ChatRefused(_person, ChatRefusal.offline),
      );
      expect(find.text(_l10n.chatFailedOffline), findsOneWidget);
      expect(find.text(_l10n.secretStarting), findsNothing);
      expect(await _menu(tester), <String>[
        _l10n.dutyCard,
        _l10n.reachSpotTitle,
        _l10n.reachContactTitle,
        _l10n.dressTitle,
        _l10n.secretStart,
      ]);
    });

    testWidgets('is only for a person one can write to', (
      WidgetTester tester,
    ) async {
      final _Core core = await _openPerson(tester);
      for (final (ChatKind kind, bool canWrite) in <(ChatKind, bool)>[
        (ChatKind.person, false),
        (ChatKind.bot, true),
        (ChatKind.saved, true),
        (ChatKind.group, true),
        (ChatKind.channel, true),
      ]) {
        await _emit(
          tester,
          core,
          ChatChanged(
            ChatInfo(
              chat: _person,
              kind: kind,
              title: 'Оля',
              canWrite: canWrite,
            ),
          ),
        );
        expect(
          await _menu(tester),
          isNot(contains(_l10n.secretStart)),
          reason: kind.name,
        );
        await tester.sendKeyEvent(LogicalKeyboardKey.escape);
        await tester.pump();
      }
    });
  });

  group('each step', () {
    testWidgets('has its own words, and only an open chat has a field', (
      WidgetTester tester,
    ) async {
      final _Core core = await _openSecret(tester, SecretStage.waiting);
      for (final (SecretStage stage, String text) in <(SecretStage, String)>[
        (SecretStage.waiting, _l10n.secretWaiting('Оля')),
        (SecretStage.invited, _l10n.secretInvited('Оля')),
        (SecretStage.joining, _l10n.secretJoining),
        (SecretStage.closed, _l10n.secretClosed),
      ]) {
        await _emit(tester, core, _header(stage));
        expect(find.text(text), findsOneWidget, reason: stage.name);
        expect(_field, findsNothing, reason: stage.name);
        expect(find.text(_l10n.chatReadOnly), findsNothing);
      }
      await _emit(tester, core, _header(SecretStage.open));
      expect(_field, findsOneWidget);
      expect(find.text(_l10n.composerToSecret('Оля')), findsOneWidget);
    });

    // Оформлення їде запечатаним разом зі словами (AUDIT.md D122).
    testWidgets('sends words the way they are marked', (
      WidgetTester tester,
    ) async {
      final _Core core = await _openSecret(tester, SecretStage.open);
      await tester.enterText(_field, 'secret');
      await tester.pump();
      tester.widget<TextField>(_field).controller!.selection =
          const TextSelection(baseOffset: 0, extentOffset: 6);
      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.keyP);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      await tester.pump();
      core.take();
      await _tap(tester, find.byTooltip(_l10n.composerSend));
      expect(core.take().first, 'send secret spoiler 0 6');
    });

    testWidgets('keeps the way of the focus to itself', (
      WidgetTester tester,
    ) async {
      await _openSecret(
        tester,
        SecretStage.open,
        print: _print,
        messages: <Message>[const Message(id: 1, date: 1700000000, text: 'а')],
      );
      await _tap(tester, _field);
      await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
      // Повз вкладення й історію — до меню в шапці.
      for (int step = 0; step < 3; step++) {
        await tester.sendKeyEvent(LogicalKeyboardKey.tab);
        await tester.pump();
      }
      await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await tester.pump();
      await tester.pump();
      expect(_items(tester), contains(_l10n.secretKey));
    });

    testWidgets('has its own actions', (WidgetTester tester) async {
      final _Core core = await _openSecret(tester, SecretStage.waiting);
      for (final (SecretStage stage, List<int> print, List<String> items)
          in <(SecretStage, List<int>, List<String>)>[
            (SecretStage.waiting, <int>[], <String>[_l10n.secretClose]),
            (
              SecretStage.joining,
              _print,
              <String>[_l10n.secretKey, _l10n.secretClose],
            ),
            (
              SecretStage.open,
              _print,
              <String>[_l10n.secretKey, _l10n.secretTimer, _l10n.secretClose],
            ),
            // Неповний відбиток — як жодного.
            (
              SecretStage.open,
              _print.sublist(1),
              <String>[_l10n.secretTimer, _l10n.secretClose],
            ),
            (SecretStage.closed, _print, <String>[_l10n.secretKey]),
          ]) {
        await _emit(tester, core, _header(stage, print: print));
        expect(await _menu(tester), items, reason: stage.name);
        await tester.sendKeyEvent(LogicalKeyboardKey.escape);
        await tester.pump();
      }
      for (final SecretStage stage in <SecretStage>[
        SecretStage.invited,
        SecretStage.closed,
      ]) {
        await _emit(tester, core, _header(stage));
        expect(_menuButton(), findsNothing, reason: stage.name);
      }
    });

    testWidgets('an invitation is accepted once', (WidgetTester tester) async {
      final _Core core = await _openSecret(tester, SecretStage.invited);
      await _tap(tester, _filled(_l10n.secretAccept));
      await _tap(tester, _filled(_l10n.secretAccept));
      expect(core.take(), <String>['accept $_secret']);
      // Відмова — і можна спробувати знову.
      await _emit(
        tester,
        core,
        const ChatRefused(_secret, ChatRefusal.offline),
      );
      expect(find.text(_l10n.chatFailedOffline), findsOneWidget);
      await _tap(tester, _filled(_l10n.secretAccept));
      expect(core.take(), <String>['accept $_secret']);
      await _emit(tester, core, _header(SecretStage.joining));
      expect(find.text(_l10n.secretAccept), findsNothing);
    });

    testWidgets('a declined invitation closes with its chat', (
      WidgetTester tester,
    ) async {
      final _Core core = await _openSecret(tester, SecretStage.invited);
      await _tap(tester, find.text(_l10n.secretDecline));
      expect(core.take(), <String>['close $_secret false false']);
      // Не вийшло — людина лишається тут і бачить чому.
      await _emit(tester, core, const ChatRefused(_secret, ChatRefusal.other));
      expect(find.text(_l10n.chatFailedOther), findsOneWidget);
      await _tap(tester, find.text(_l10n.secretDecline));
      await _emit(tester, core, const ChatRefused(_secret, ChatRefusal.gone));
      expect(core.take(), <String>['close $_secret false false', 'leave']);
      expect(find.byType(ChatView), findsNothing);
      expect(tester.takeException(), isNull);
    });
  });

  testWidgets('a file of another chat and editing are not for here', (
    WidgetTester tester,
  ) async {
    final _Core core = await _openSecret(
      tester,
      SecretStage.open,
      messages: const <Message>[
        Message(id: 1, date: 1000000, out: true, text: 'hi', canRevoke: true),
      ],
    );
    expect(find.byTooltip(_l10n.attachPick), findsOneWidget);
    // Діалог із попереднього чату закрили вже тут.
    await _emit(tester, core, const FilePicked(name: 'cat.jpg', size: 1));
    expect(core.take(), <String>['unpick']);
    expect(find.text('cat.jpg'), findsNothing);

    await tester.longPress(
      find.descendant(
        of: find.byType(MessageList),
        matching: find.byKey(const ValueKey<int>(1)),
      ),
    );
    await tester.pump();
    await tester.pump();
    expect(_items(tester), <String>[
      _l10n.messageReply,
      _l10n.messageCopy,
      _l10n.actSelect,
      _l10n.messageDelete,
    ]);
    await _tap(tester, find.text(_l10n.messageDelete));
    expect(find.text(_l10n.messageDeleteForAll), findsOneWidget);
    expect(find.text(_l10n.messageDeleteForMe), findsNothing);
  });

  group('the key', () {
    test('is read by two bits, the lowest first', () {
      const Color white = Color(0xFFFFFFFF);
      const Color light = Color(0xFFD5E6F3);
      const Color dark = Color(0xFF2D5775);
      const Color blue = Color(0xFF2F99C9);
      final List<Color> colors = keyColors(<int>[
        // 0b11_10_01_00: молодші біти — перша точка.
        0xE4,
        0x01,
        0x80,
        ...List<int>.filled(SecretInfo.printLength - 3, 0xFF),
      ]);
      expect(colors, hasLength(KeyPicture.side * KeyPicture.side));
      expect(colors.take(13), <Color>[
        ...<Color>[white, light, dark, blue],
        ...<Color>[light, white, white, white],
        ...<Color>[white, white, white, dark],
        blue,
      ]);
      expect(
        keyText(_print),
        '00 01 02 03 04 05 06 07\n'
        '08 09 0a 0b 0c 0d 0e 0f\n'
        '10 11 12 13 14 15 16 17\n'
        '18 19 1a 1b 1c 1d 1e 1f',
      );
    });

    testWidgets('is drawn from left to right, from top to bottom', (
      WidgetTester tester,
    ) async {
      await tester.pumpWidget(
        Center(
          child: Directionality(
            textDirection: TextDirection.ltr,
            child: KeyPicture(
              keyPrint: <int>[
                0xE4,
                0,
                0,
                0x03,
                ...List<int>.filled(SecretInfo.printLength - 4, 0),
              ],
              label: 'key',
            ),
          ),
        ),
      );
      const double dot = 240 / 12;
      Rect at(int x, int y) => Rect.fromLTWH(x * dot, y * dot, dot, dot);
      expect(
        find.descendant(
          of: find.byType(KeyPicture),
          matching: find.byType(CustomPaint),
        ),
        paints
          ..rect(rect: at(0, 0), color: const Color(0xFFFFFFFF))
          ..rect(rect: at(1, 0), color: const Color(0xFFD5E6F3))
          ..rect(rect: at(2, 0), color: const Color(0xFF2D5775))
          ..rect(rect: at(3, 0), color: const Color(0xFF2F99C9))
          // Тринадцята точка — початок другого рядка.
          ..something(
            (Symbol method, List<dynamic> arguments) =>
                method == #drawRect &&
                arguments[0] == at(0, 1) &&
                (arguments[1] as Paint).color.toARGB32() == 0xFF2F99C9,
          ),
      );
    });

    testWidgets('is shown over the window until it is closed', (
      WidgetTester tester,
    ) async {
      final _Core core = await _openSecret(
        tester,
        SecretStage.open,
        print: _print,
      );
      await _choose(tester, _l10n.secretKey);
      expect(find.byType(WindowLayer), findsOneWidget);
      expect(find.byType(KeyPicture), findsOneWidget);
      expect(find.text(keyText(_print)), findsOneWidget);
      expect(find.text(_l10n.secretKeyNote('Оля')), findsOneWidget);
      expect(find.text(_l10n.secretKeyNotHere), findsOneWidget);
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pump();
      expect(find.byType(WindowLayer), findsNothing);

      // Відбитка не стало — показувати вже нема чого.
      await _choose(tester, _l10n.secretKey);
      await _emit(tester, core, _header(SecretStage.open));
      expect(find.byType(WindowLayer), findsNothing);
    });
  });

  group('the timer', () {
    test('is told by the largest unit that fits', () {
      expect(
        <String>[
          for (final int seconds in <int>[
            1,
            30,
            60,
            90,
            3600,
            86400,
            604800,
            1209600,
          ])
            timerText(_l10n, seconds),
        ],
        <String>[
          '1 second',
          '30 seconds',
          '1 minute',
          '90 seconds',
          '1 hour',
          '1 day',
          '1 week',
          '2 weeks',
        ],
      );
    });

    testWidgets('is chosen, and what is shown is what the core said', (
      WidgetTester tester,
    ) async {
      final _Core core = await _openSecret(tester, SecretStage.open);
      bool selected(String label) => tester
          .widget<ChoiceChip>(find.widgetWithText(ChoiceChip, label))
          .selected;
      final String five = _l10n.durationSeconds(5);
      await _choose(tester, _l10n.secretTimer);
      expect(find.text(_l10n.secretTimerNote), findsOneWidget);
      expect(find.byType(ChoiceChip), findsNWidgets(8));
      expect(selected(_l10n.secretTimerOff), isTrue);
      await _tap(tester, find.text(five));
      expect(core.take(), <String>['timer $_secret 5']);
      expect(find.byType(ChoiceChip), findsNothing);
      expect(find.text(_l10n.secretTimerNow(five)), findsNothing);

      await _emit(tester, core, _header(SecretStage.open, timer: 5));
      expect(find.text(_l10n.secretTimerNow(five)), findsOneWidget);
      await _choose(tester, _l10n.secretTimer);
      expect(selected(five), isTrue);
      // Те саме ще раз: співрозмовникові не потрібна звістка ні про що.
      await _tap(tester, find.widgetWithText(ChoiceChip, five));
      expect(core.take(), isEmpty);

      // Співрозмовник поставив те, чого тут не пропонують.
      await _emit(tester, core, _header(SecretStage.open, timer: 7));
      await _choose(tester, _l10n.secretTimer);
      expect(selected(_l10n.durationSeconds(7)), isTrue);
      await _tap(tester, find.text(_l10n.secretTimerOff));
      expect(core.take(), <String>['timer $_secret 0']);
    });

    testWidgets('leaves words in the history', (WidgetTester tester) async {
      await _openSecret(
        tester,
        SecretStage.open,
        messages: <Message>[
          for (final (int id, Content content, bool out, String detail)
              in <(int, Content, bool, String)>[
                (1, Content.secretInvite, true, ''),
                (2, Content.secretInvite, false, ''),
                (3, Content.timerChanged, true, '60'),
                (4, Content.timerChanged, false, '0'),
                (5, Content.timerChanged, false, ''),
                (6, Content.screenshot, false, ''),
              ])
            Message(
              id: id,
              date: 1000000,
              content: content,
              out: out,
              detail: detail,
            ),
        ],
      );
      for (final String text in <String>[
        _l10n.contentSecretInviteOut,
        _l10n.contentSecretInvite('Оля'),
        _l10n.contentTimerSet(_l10n.durationMinutes(1)),
        _l10n.contentTimerOff,
        _l10n.contentTimerChanged,
        _l10n.contentScreenshot('Оля'),
      ]) {
        expect(find.text(text), findsOneWidget);
      }
    });
  });

  group('closing', () {
    Future<_Core> asked(
      WidgetTester tester, [
      SecretStage stage = SecretStage.open,
    ]) async {
      final _Core core = await _openSecret(tester, stage);
      await _choose(tester, _l10n.secretClose);
      expect(core.take(), isEmpty);
      return core;
    }

    testWidgets('keeps the history unless asked otherwise', (
      WidgetTester tester,
    ) async {
      final _Core core = await asked(tester);
      // Стерти лише в співрозмовника — не те, чого хтось чекав би від «лише закрити».
      expect(
        tester.widget<CheckboxListTile>(find.byType(CheckboxListTile)).enabled,
        isNot(isTrue),
      );
      await _tap(tester, _filled(_l10n.secretClose));
      expect(core.take(), <String>['close $_secret false false']);
      await _emit(tester, core, _header(SecretStage.closed));
      expect(find.text(_l10n.secretClosed), findsOneWidget);
      expect(_opened(tester), _secret);
    });

    testWidgets('erases it here, and there too', (WidgetTester tester) async {
      final _Core core = await asked(tester);
      await _tap(tester, find.text(_l10n.secretCloseForget));
      await _tap(tester, _filled(_l10n.secretClose));
      expect(core.take(), <String>['close $_secret true false']);
      await _choose(tester, _l10n.secretClose);
      await _tap(tester, find.text(_l10n.secretCloseForget));
      await _tap(tester, find.text(_l10n.secretCloseForAll));
      // Передумали стирати — галочка більше не діє.
      await _tap(tester, find.text(_l10n.secretCloseKeep));
      expect(
        tester.widget<CheckboxListTile>(find.byType(CheckboxListTile)).value,
        isFalse,
      );
      await _tap(tester, find.text(_l10n.secretCloseForget));
      await _tap(tester, _filled(_l10n.secretClose));
      expect(core.take(), <String>['close $_secret true true']);
      await _emit(tester, core, const ChatRefused(_secret, ChatRefusal.gone));
      expect(core.take(), <String>['leave']);
      expect(find.byType(ChatView), findsNothing);
    });

    testWidgets('an unanswered invitation has nothing to erase there', (
      WidgetTester tester,
    ) async {
      final _Core core = await asked(tester, SecretStage.waiting);
      expect(find.text(_l10n.secretCloseForAll), findsNothing);
      await _tap(tester, _filled(_l10n.secretClose));
      expect(core.take(), <String>['close $_secret false false']);
      // Чат, який ще не почався, зникає весь.
      await _emit(tester, core, const ChatRefused(_secret, ChatRefusal.gone));
      expect(find.byType(ChatView), findsNothing);
    });

    testWidgets('by the other person takes the question away', (
      WidgetTester tester,
    ) async {
      final _Core core = await asked(tester);
      await _emit(tester, core, _header(SecretStage.closed));
      expect(find.text(_l10n.secretCloseNote), findsNothing);
      await _tap(tester, find.text(_l10n.secretForget));
      expect(core.take(), isEmpty);
      expect(find.text(_l10n.secretForgetNote), findsOneWidget);
      await _tap(tester, _filled(_l10n.secretForget));
      expect(core.take(), <String>['close $_secret true false']);
    });
  });

  group('a warning', () {
    testWidgets('that erasing is weaker is told in secret chats, once', (
      WidgetTester tester,
    ) async {
      final _Core core = await _openSecret(
        tester,
        SecretStage.open,
        warnings: <SecurityWarning>{SecurityWarning.softErase},
      );
      final Finder warning = find.text(_l10n.warningSoftErase);
      expect(warning, findsOneWidget);
      await _openChat(tester, core, _person);
      await _emit(
        tester,
        core,
        const ChatChanged(
          ChatInfo(chat: _person, kind: ChatKind.person, title: 'Оля'),
        ),
      );
      expect(warning, findsNothing);

      await _openChat(tester, core, _secret);
      await _emit(tester, core, _header(SecretStage.open));
      await _tap(tester, find.byTooltip(_l10n.actionClose));
      expect(warning, findsNothing);
      await _openChat(tester, core, _person);
      await _openChat(tester, core, _secret);
      await _emit(tester, core, _header(SecretStage.open));
      expect(warning, findsNothing);
      // У «Безпеці» збірки розробника — свій рядок (AUDIT.md D180), а тут застереження — правда.
      await openPage(tester, _l10n, _l10n.securityOpen(0));
      expect(find.text(_l10n.securityDevBuild), findsOneWidget);
    });

    testWidgets('that old chats are lost stands above the list', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(
        tester,
        warnings: <SecurityWarning>{SecurityWarning.secretsLost},
      );
      final Finder warning = find.text(_l10n.warningSecretsLost);
      expect(warning, findsOneWidget);
      await _tap(tester, find.byTooltip(_l10n.actionClose));
      expect(warning, findsNothing);
      await openPage(tester, _l10n, _l10n.securityOpen(1));
      expect(warning, findsOneWidget);
      // Без акаунта списку немає, а сказати треба однаково.
      await _tap(tester, find.text(_l10n.actionBack));
      await _emit(tester, core, const LoginPhone());
      expect(warning, findsOneWidget);
    });
  });

  for (final String locale in <String>['en', 'uk', 'ru']) {
    testWidgets('$locale: nothing overflows in a small window', (
      WidgetTester tester,
    ) async {
      tester.platformDispatcher.textScaleFactorTestValue = 2;
      addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
      final AppLocalizations l10n = lookupAppLocalizations(Locale(locale));
      final String name = 'щ' * 60;
      final _Core core = await _show(
        tester,
        size: const Size(320, 240),
        locale: locale,
        title: name,
        warnings: SecurityWarning.values.toSet(),
      );
      ChatChanged header(SecretStage stage) => ChatChanged(
        ChatInfo(
          chat: _secret,
          kind: ChatKind.secret,
          title: name,
          canWrite: stage == SecretStage.open,
          secret: SecretInfo(stage: stage, timer: 59, keyPrint: _print),
        ),
      );
      // Рядок вищий за те, що лишилось від списку: торкнутись можна лише його верху.
      Future<void> openChat(int chat) async {
        await tester.ensureVisible(_row(chat));
        await tester.pump();
        await tester.tapAt(
          tester.getTopLeft(_row(chat)) + const Offset(20, 10),
        );
        await tester.pump();
        await tester.pump();
      }

      Future<void> choose(String action) async {
        await _tap(tester, _menuButton(l10n));
        await _tap(tester, find.widgetWithText(MenuItemButton, action));
      }

      await openChat(_secret);
      await _emit(tester, core, _history(_secret));
      for (final SecretStage stage in SecretStage.values) {
        await _emit(tester, core, header(stage));
      }
      await _tap(tester, find.text(l10n.secretForget));
      expect(find.text(l10n.secretForgetNote), findsOneWidget);
      await _emit(tester, core, header(SecretStage.open));
      await choose(l10n.secretTimer);
      expect(find.byType(ChoiceChip), findsNWidgets(9));
      await choose(l10n.secretClose);
      // Підпис тут вищий за вікно: його середини не торкнутися.
      await _tap(tester, find.byType(Radio<bool>).last);
      await _tap(tester, find.byType(Checkbox));
      expect(tester.widget<Checkbox>(find.byType(Checkbox)).value, isTrue);
      await choose(l10n.secretKey);
      expect(find.byType(KeyPicture), findsOneWidget);
      await _tap(
        tester,
        find.descendant(
          of: find.byType(WindowLayer),
          matching: find.byTooltip(l10n.actionClose),
        ),
      );

      await _tap(tester, find.byTooltip(l10n.actionBack));
      // Другий рядок у таке вікно вже не влазить.
      await _emit(
        tester,
        core,
        ChatsChanged(
          ChatList(
            total: 1,
            loading: false,
            rows: <ChatRow>[
              ChatRow(chat: _person, kind: ChatKind.person, title: name),
            ],
          ),
        ),
      );
      await openChat(_person);
      await _emit(
        tester,
        core,
        ChatChanged(
          ChatInfo(chat: _person, kind: ChatKind.person, title: name),
        ),
      );
      await choose(l10n.secretStart);
      await _tap(tester, _filled(l10n.secretInvite));
      expect(find.text(l10n.secretStarting), findsOneWidget);
    });
  }

  // Увесь шлях справжніми відповідями фейкового ядра, а не тесту.
  testWidgets('the fake core starts, accepts and closes', (
    WidgetTester tester,
  ) async {
    tester.view.devicePixelRatio = 1;
    tester.view.physicalSize = const Size(1000, 700);
    addTearDown(tester.view.reset);
    final FakeCoreClient core = FakeCoreClient(
      first: const SessionScreen(),
      stepDelay: const Duration(milliseconds: 20),
    );
    Future<void> settle() async {
      for (int n = 0; n < 10; n++) {
        await tester.pump(const Duration(milliseconds: 25));
      }
    }

    await tester.pumpWidget(KilogramApp(core: core));
    core.emit(const AccountChanged('Я'));
    await settle();
    await tester.tap(find.text('Оля'));
    await settle();
    await _choose(tester, _l10n.secretStart);
    await _tap(tester, _filled(_l10n.secretInvite));
    await settle();
    expect(find.text(_l10n.composerToSecret('Оля')), findsOneWidget);
    await tester.enterText(_field, 'hello');
    await tester.testTextInput.receiveAction(TextInputAction.send);
    await settle();
    expect(find.textContaining('«hello»'), findsWidgets);
    await _choose(tester, _l10n.secretTimer);
    await _tap(tester, find.text(_l10n.durationHours(1)));
    await settle();
    expect(
      find.text(_l10n.secretTimerNow(_l10n.durationHours(1))),
      findsOneWidget,
    );
    await _choose(tester, _l10n.secretClose);
    await _tap(tester, _filled(_l10n.secretClose));
    await settle();
    await _tap(tester, find.text(_l10n.secretForget));
    await _tap(tester, _filled(_l10n.secretForget));
    await settle();
    expect(find.byType(ChatView), findsNothing);

    await tester.tap(find.text('Петро'));
    await settle();
    await _tap(tester, _filled(_l10n.secretAccept));
    await settle();
    expect(find.text(_l10n.composerToSecret('Петро')), findsOneWidget);
    await tester.pumpWidget(const SizedBox());
    await tester.pump(const Duration(seconds: 1));
  });
}
