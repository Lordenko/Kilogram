import 'dart:typed_data';

import 'package:flutter/gestures.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/app.dart';
import 'package:kilogram/src/chats/chat_window.dart';
import 'package:kilogram/src/chats/kept.dart';
import 'package:kilogram/src/chats/pictures.dart';
import 'package:kilogram/src/core/core_client.dart';
import 'package:kilogram/src/dev/fake_core_client.dart';
import 'package:kilogram/src/screens/chat_outlines.dart';
import 'package:kilogram/src/screens/chat_view.dart';
import 'package:kilogram/src/screens/message_list.dart';

/// Повернення в закритий чат (AUDIT.md U180): перший же кадр — той самий.
const int _chat = 1;
const int _other = 2;

/// Довкола якого повідомлення ядро відкрило б чат.
final RegExp _opened = RegExp('^open $_chat (\\d+)\$');

class _Core extends FakeCoreClient {
  _Core() : super(first: const SessionScreen());

  final List<String> commands = <String>[];

  List<String> take() {
    final List<String> taken = commands.toList();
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
  void openChat(int chat, {int at = 0}) => commands.add('open $chat $at');

  @override
  void closeChat() => commands.add('close');

  @override
  void loadHistory(int chat, {required int from, required bool newer}) =>
      commands.add('${newer ? 'newer' : 'older'} $from');

  @override
  void showPicture(
    int chat,
    int id, {
    required bool full,
    required int side,
    PictureNeed need = PictureNeed.seen,
  }) => commands.add('picture $id');

  @override
  void deleteMessage(int chat, int id, {required bool forAll}) {}

  @override
  void readChat(int chat, int id) {}
}

Message _message(int id, {bool photo = false, int size = 0}) => Message(
  id: id,
  date: 1000000,
  content: photo ? Content.photo : Content.text,
  // Висоти різні: на однакових зсув на одне повідомлення не помітити.
  text: photo ? '' : 'm$id${'\nline' * (id.abs() * 7 % 5)}',
  media: photo ? Media(width: 40, height: 40, picture: true, size: size) : null,
);

List<Message> _range(int first, int last) => <Message>[
  for (int id = first; id <= last; id++) _message(id),
];

HistoryLoaded _history(
  List<Message> messages, {
  int chat = _chat,
  bool start = true,
  bool end = true,
  int at = 0,
}) => HistoryLoaded(
  History(
    chat: chat,
    part: HistoryPart.opened,
    start: start,
    end: end,
    at: at,
    messages: messages,
  ),
);

ChatChanged _info(
  int chat, {
  ChatKind kind = ChatKind.person,
  bool fades = false,
}) => ChatChanged(
  ChatInfo(
    chat: chat,
    kind: kind,
    title: 'Чат $chat',
    more: ChatMore(fades: fades),
  ),
);

Future<void> _emit(WidgetTester tester, _Core core, CoreEvent event) async {
  core.emit(event);
  await tester.pump();
  await tester.pump();
}

Future<void> _tap(WidgetTester tester, int chat) =>
    tester.tap(find.byKey(ValueKey<int>(chat)).first);

/// Відкритий чат, у якому ядро вже все сказало.
Future<_Core> _open(
  WidgetTester tester,
  List<Message> messages, {
  ChatKind kind = ChatKind.person,
  bool fades = false,
}) async {
  tester.view.devicePixelRatio = 1;
  tester.view.physicalSize = const Size(1000, 700);
  addTearDown(tester.view.reset);
  tester.platformDispatcher.localesTestValue = const <Locale>[Locale('en')];
  addTearDown(tester.platformDispatcher.clearLocalesTestValue);
  final _Core core = _Core();
  await tester.pumpWidget(KilogramApp(core: core));
  await tester.pump();
  await _emit(tester, core, const AccountChanged('Я'));
  await _emit(
    tester,
    core,
    ChatsChanged(
      ChatList(
        total: 2,
        loading: false,
        rows: <ChatRow>[
          ChatRow(chat: _chat, kind: kind, title: 'Чат $_chat'),
          const ChatRow(
            chat: _other,
            kind: ChatKind.person,
            title: 'Чат $_other',
          ),
        ],
      ),
    ),
  );
  await _tap(tester, _chat);
  await tester.pump();
  await _emit(tester, core, _info(_chat, kind: kind, fades: fades));
  await _emit(tester, core, _history(messages));
  core.take();
  return core;
}

/// В інший чат, де ядро теж уже все сказало.
Future<void> _leave(WidgetTester tester, _Core core) async {
  await _tap(tester, _other);
  await tester.pump();
  await _emit(tester, core, _info(_other));
  await _emit(tester, core, _history(<Message>[_message(900)], chat: _other));
  core.take();
}

/// Назад — і рівно один кадр.
Future<int> _return(WidgetTester tester, _Core core) async {
  await _tap(tester, _chat);
  await tester.pump();
  final List<String> asked = core.take();
  final Iterable<RegExpMatch> opened = asked.expand(_opened.allMatches);
  expect(opened, hasLength(1), reason: '$asked');
  expect(asked.where((String c) => c.contains(RegExp('older|newer'))), isEmpty);
  return int.parse(opened.single.group(1)!);
}

Future<void> _wheel(WidgetTester tester, double by) async {
  final TestPointer mouse = TestPointer(7, PointerDeviceKind.mouse);
  await tester.sendEventToBinding(
    mouse.hover(tester.getCenter(find.byType(MessageList))),
  );
  await tester.sendEventToBinding(mouse.scroll(Offset(0, by)));
  await tester.pump();
  await tester.pump();
}

Finder _at(int id) => find.descendant(
  of: find.byType(MessageList),
  matching: find.byKey(ValueKey<int>(id)),
);

/// Що й де видно: номер повідомлення й верх.
Map<int, double> _seen(WidgetTester tester) {
  final Rect area = tester.getRect(find.byType(MessageList));
  return <int, double>{
    for (int id = 1; id < 400; id++)
      if (_at(id).evaluate().isNotEmpty &&
          tester.getRect(_at(id)).overlaps(area))
        id: tester.getTopLeft(_at(id)).dy,
  };
}

void _isSame(Map<int, double> now, Map<int, double> before) {
  expect(now.keys, before.keys);
  for (final int id in now.keys) {
    expect(now[id], closeTo(before[id]!, 0.01), reason: '$id');
  }
}

ChatView _view(WidgetTester tester) => tester.widget(find.byType(ChatView));

void main() {
  setUp(
    () => TestWidgetsFlutterBinding.ensureInitialized()
        .handleAppLifecycleStateChanged(AppLifecycleState.resumed),
  );

  testWidgets('the first frame is the one that was left', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester, _range(1, 200));
    await _wheel(tester, -2500);
    await _wheel(tester, 333);
    final Map<int, double> before = _seen(tester);
    await _leave(tester, core);
    final int at = await _return(tester, core);
    _isSame(_seen(tester), before);
    expect(before.keys, contains(at), reason: 'the middle of the screen');

    // Нове, поки ядро не відповіло, лишило б за собою пропуск.
    await _emit(tester, core, MessagesChanged(_chat, _range(210, 210)));
    expect(_view(tester).chat.window.messages.last.id, 200);

    // Відповідь — інша частина тієї самої історії: місце не рушає.
    await _emit(
      tester,
      core,
      _history(_range(at - 50, at + 50), start: false, end: false, at: at),
    );
    _isSame(_seen(tester), before);
    expect(_view(tester).chat.window.messages, hasLength(101));
    await _wheel(tester, -3000);
    expect(core.take(), contains('older ${at - 50}'));
  });

  testWidgets('a chat left at its end follows what came', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester, _range(1, 60));
    final Map<int, double> before = _seen(tester);
    await _leave(tester, core);
    expect(await _return(tester, core), 0);
    _isSame(_seen(tester), before);
    await _emit(tester, core, _history(_range(14, 63), start: false));
    expect(_seen(tester).keys.last, 63);

    // Є непрочитане — чат, як завжди, починається з першого з них.
    await _leave(tester, core);
    expect(await _return(tester, core), 0);
    await _emit(tester, core, _history(_range(20, 110), start: false, at: 70));
    expect(
      _seen(tester)[70],
      closeTo(tester.getTopLeft(find.byType(MessageList)).dy, 0.01),
    );
  });

  testWidgets('a chat left at its end is at its end after a long time', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester, _range(1, 60));
    await _leave(tester, core);
    await _return(tester, core);
    // Прочитане деінде: нового більше, ніж одна частина, і старого у відповіді немає.
    await _emit(tester, core, _history(_range(111, 160), start: false));
    expect(core.take(), isNot(contains(startsWith('open'))));
    expect(_seen(tester).keys.last, 160);
  });

  testWidgets('what is sent before the answer goes to the end', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester, _range(1, 200));
    await _wheel(tester, -2500);
    await _leave(tester, core);
    final int at = await _return(tester, core);
    expect(at, isNot(0));
    _view(tester).chat.send('ok');
    // Відповідь про старе місце повела б звідти, де стало надіслане.
    expect(core.take(), contains('open $_chat 0'));
    _view(tester).chat.openAt(0);
    expect(core.take(), isEmpty, reason: 'it is asked already');
    await _emit(tester, core, _history(_range(151, 201), start: false));
    expect(_seen(tester).keys.last, 201);
    await tester.pump(const Duration(seconds: 4));
  });

  testWidgets('a message that is gone does not take the chat along', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester, _range(1, 60));
    final Map<int, double> before = _seen(tester);
    await _leave(tester, core);
    await _return(tester, core);
    await _emit(tester, core, _info(_chat));
    await _emit(tester, core, const ChatRefused(_chat, ChatRefusal.gone));
    // Рядок із причиною забирає частину місця, тож звіряємо не місце, а що є.
    expect(_seen(tester).keys.last, before.keys.last);
    await tester.pump(const Duration(seconds: 4));
  });

  testWidgets('an empty draft erases only what the core had', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester, _range(1, 60));
    final Finder field = find.byType(EditableText).last;
    const CoreEvent nothing = TalkChanged(DraftChanged(Draft(chat: _chat)));
    await _emit(tester, core, nothing);
    // Ядро її не взяло: задовга.
    await tester.enterText(field, 'too long');
    await tester.pump(const Duration(seconds: 1));
    await _emit(tester, core, nothing);
    expect(find.text('too long'), findsOneWidget);
    await _emit(
      tester,
      core,
      const TalkChanged(DraftChanged(Draft(chat: _chat, text: 'half'))),
    );
    expect(find.text('half'), findsOneWidget);
    await _emit(tester, core, nothing);
    expect(find.text('half'), findsNothing);
  });

  testWidgets('what the server is still asked about erases nothing', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester, _range(1, 200));
    await _wheel(tester, -2500);
    final Map<int, double> before = _seen(tester);
    await _leave(tester, core);
    final int at = await _return(tester, core);
    await _emit(
      tester,
      core,
      _history(<Message>[_message(-1)], start: false, end: false, at: at),
    );
    _isSame(_seen(tester), before);

    // Сервер відмовив: спробуємо знову, а показане лишається.
    await _emit(tester, core, const ChatRefused(_chat, ChatRefusal.offline));
    await tester.pump(const Duration(seconds: 4));
    expect(core.take(), contains('open $_chat $at'));
    expect(_seen(tester).keys, containsAll(before.keys.take(5)));

    // Чату вже немає — немає й показаного.
    await _emit(tester, core, const ChatRefused(_chat, ChatRefusal.gone));
    expect(_seen(tester), isEmpty);
    await tester.pump(const Duration(seconds: 1));
    expect(find.byType(ChatOutlines), findsNothing);
  });

  testWidgets('what was erased meanwhile goes, and the rest stays', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester, _range(1, 200));
    await _wheel(tester, -2500);
    final Map<int, double> before = _seen(tester);
    final int first = before.keys.first;
    await _leave(tester, core);
    // Звістка була в дорозі, коли чат закрили.
    final int gone = before.keys.elementAt(3);
    await _emit(tester, core, MessagesGone(_chat, <int>[gone]));
    await _return(tester, core);
    expect(_seen(tester).keys, isNot(contains(gone)));
    expect(_seen(tester)[first], closeTo(before[first]!, 0.01));

    // Про опору сказала вже відповідь.
    await _emit(
      tester,
      core,
      _history(<Message>[
        for (final Message m in _range(1, 200))
          if (m.id != gone && m.id != first) m,
      ]),
    );
    final Map<int, double> after = _seen(tester);
    expect(after.keys, isNot(contains(first)));
    // Наступне стало на місце видаленого, а решта — за ним.
    expect(after.keys.first, lessThanOrEqualTo(first + 2));
  });

  testWidgets('one more question when the answer is about another place', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester, _range(1, 300));
    await _wheel(tester, -4000);
    await _leave(tester, core);
    final int at = await _return(tester, core);
    // Доки ядро відповідало, людина прогорнула далеко вгору.
    await _wheel(tester, -4000);
    final Map<int, double> before = _seen(tester);
    final HistoryLoaded far = _history(
      _range(at - 20, at + 20),
      start: false,
      end: false,
      at: at,
    );
    await _emit(tester, core, far);
    final String again = core.take().singleWhere(_opened.hasMatch);
    expect(before.keys, contains(int.parse(again.split(' ').last)));
    _isSame(_seen(tester), before);
    // Удруге про те саме не питаємо: показуємо, що є.
    await _emit(tester, core, far);
    expect(core.take().where(_opened.hasMatch), isEmpty);
    expect(_view(tester).chat.window.held, isFalse);
  });

  testWidgets('a place asked for wins over the place left', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester, _range(1, 200));
    await _wheel(tester, -2500);
    await _leave(tester, core);
    await _return(tester, core);
    _view(tester).chat.openAt(10);
    expect(core.take(), <String>['open $_chat 10']);
    await _emit(tester, core, _history(_range(1, 60), end: false, at: 10));
    expect(
      _seen(tester)[10],
      closeTo(tester.getTopLeft(find.byType(MessageList)).dy, 0.01),
    );
  });

  testWidgets('pictures are there at once and are not asked again', (
    WidgetTester tester,
  ) async {
    final List<Message> messages = <Message>[
      _message(1, photo: true, size: 5),
      _message(2, photo: true, size: 5),
    ];
    final _Core core = await _open(tester, messages);
    final Pixels pixels = Pixels(
      width: 4,
      height: 4,
      rgba: Uint8List(4 * 4 * 4),
    );
    for (final Message message in messages) {
      core.emit(PictureArrived(_chat, message.id, pixels, full: false));
    }
    await tester.pump();
    final Pictures pictures = _view(tester).chat.pictures;
    // Декодує рушій: скільки це кадрів, наперед не сказати.
    for (
      int turn = 0;
      pictures[(2, PictureSize.small)] == null && turn < 100;
      turn++
    ) {
      await tester.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 10)),
      );
      await tester.pump();
    }
    expect(pictures[(1, PictureSize.small)], isNotNull);
    expect(pictures[(2, PictureSize.small)], isNotNull);
    await _leave(tester, core);

    await _tap(tester, _chat);
    await tester.pump();
    expect(_view(tester).chat.pictures, same(pictures));
    expect(pictures[(1, PictureSize.small)], isNotNull);
    expect(core.take(), <String>['open $_chat 0']);

    // Файл другого змінили: стара картинка була б не його.
    await _emit(
      tester,
      core,
      _history(<Message>[messages.first, _message(2, photo: true, size: 6)]),
    );
    expect(pictures[(1, PictureSize.small)], isNotNull);
    expect(pictures[(2, PictureSize.small)], isNull);
    expect(core.take(), <String>['picture 2']);
  });

  testWidgets('the header, the pins and the draft are there at once', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester, _range(1, 60));
    await _emit(
      tester,
      core,
      TalkChanged(
        PinsChanged(chat: _chat, total: 1, messages: <Message>[_message(7)]),
      ),
    );
    await _emit(
      tester,
      core,
      const TalkChanged(DraftChanged(Draft(chat: _chat, text: 'half a word'))),
    );
    final Rect area = tester.getRect(find.byType(MessageList));
    await _leave(tester, core);
    expect(find.text('half a word'), findsNothing);
    await _return(tester, core);
    expect(find.text('half a word'), findsOneWidget);
    expect(tester.getRect(find.byType(MessageList)), area);
    expect(_view(tester).chat.info?.title, 'Чат $_chat');

    // Поки чату не було на екрані, усе це стерли деінде.
    await _emit(tester, core, const TalkChanged(PinsChanged(chat: _chat)));
    await _emit(
      tester,
      core,
      const TalkChanged(DraftChanged(Draft(chat: _chat))),
    );
    expect(find.text('half a word'), findsNothing);
    expect(tester.getRect(find.byType(MessageList)).top, lessThan(area.top));
  });

  testWidgets('what is not sent yet is not kept', (WidgetTester tester) async {
    Message unsent(int id, Delivery delivery) => Message(
      id: id,
      date: 1000000,
      out: true,
      text: 'unsent $id',
      delivery: delivery,
    );
    final _Core core = await _open(tester, <Message>[
      ..._range(1, 60),
      unsent(-1, Delivery.failed),
      unsent(-2, Delivery.pending),
    ]);
    expect(find.text('unsent -2'), findsOneWidget);
    await _leave(tester, core);
    await _return(tester, core);
    // Дійде воно, поки чат закрито, і чат може стерти його за строком.
    expect(find.text('unsent -2'), findsNothing);
    expect(find.text('unsent -1'), findsOneWidget);
    expect(_seen(tester), isNotEmpty);
  });

  test('only the last ten chats are kept', () {
    final KeptChats kept = KeptChats();
    addTearDown(kept.dispose);
    KeptChat left(int chat, {int topic = 0}) => KeptChat(
      chat: chat,
      topic: topic,
      window: ChatWindow()..add(_history(_range(1, 3)).history),
      pictures: Pictures(
        (
          int id, {
          required bool full,
          required int side,
          required PictureNeed need,
        }) {},
        room: kept.room,
      ),
      info: ChatInfo(chat: chat, kind: ChatKind.group, title: ''),
      spot: const ChatSpot(pixels: 0, follows: true, middle: 1),
    );
    KeptChat? take(int chat, int topic) {
      final KeptChat? taken = kept.take(chat, topic);
      taken?.pictures.dispose();
      return taken;
    }

    for (int chat = 1; chat <= KeptChats.most + 1; chat++) {
      kept.keep(left(chat));
    }
    expect(kept.length, KeptChats.most);
    expect(take(1, 0), isNull);
    // Той самий чат і його тема — різні розмови.
    kept.keep(left(2, topic: 7));
    expect(take(2, 0), isNull, reason: 'the oldest went');
    expect(take(2, 7), isNotNull);
    expect(take(2, 7), isNull, reason: 'it was given away');
    // Стерто все, що було показано, — нема чого й тримати.
    final int before = kept.length;
    kept.gone(5, <int>[1, 2, 3]);
    expect(kept.length, before - 1);
  });

  for (final (String name, ChatKind kind, bool fades)
      in const <(String, ChatKind, bool)>[
        ('a secret chat', ChatKind.secret, false),
        ('a chat where messages fade', ChatKind.person, true),
      ]) {
    testWidgets('$name is not kept', (WidgetTester tester) async {
      final _Core core = await _open(
        tester,
        _range(1, 60),
        kind: kind,
        fades: fades,
      );
      final Pictures pictures = _view(tester).chat.pictures;
      await _wheel(tester, -600);
      await _leave(tester, core);
      expect(await _return(tester, core), 0);
      expect(_seen(tester), isEmpty);
      expect(_view(tester).chat.pictures, isNot(same(pictures)));
      expect(_view(tester).chat.info, isNull);

      double outlines() => tester
          .widget<AnimatedOpacity>(
            find.descendant(
              of: find.byType(ChatOutlines),
              matching: find.byType(AnimatedOpacity),
            ),
          )
          .opacity;
      // Обриси — лише коли чекати доводиться довго.
      expect(outlines(), 0);
      await tester.pump(ChatOutlines.delay);
      await tester.pump();
      expect(outlines(), 1);
      await _emit(tester, core, _history(const <Message>[]));
      expect(find.byType(ChatOutlines), findsNothing);
    });
  }
}
