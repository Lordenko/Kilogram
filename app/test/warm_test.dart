import 'dart:typed_data';

import 'package:flutter/gestures.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/app.dart';
import 'package:kilogram/src/chats/wardrobe.dart';
import 'package:kilogram/src/core/core_client.dart';
import 'package:kilogram/src/dev/fake_core_client.dart';
import 'package:kilogram/src/screens/chat_view.dart';
import 'package:kilogram/src/screens/message_list.dart';

/// Повернення після пароля (F446, F447) і закриті чати, про які каже ядро.
const int _chat = 1;
const int _other = 2;

typedef _Place = ({int chat, int topic, int id, int shift});

class _Core extends FakeCoreClient {
  _Core() : super(first: const SessionScreen());

  final List<String> commands = <String>[];
  final List<_Place> places = <_Place>[];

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
  void standAt(int chat, {required int topic, required int id, int shift = 0}) {
    commands.add('stand $chat');
    places.add((chat: chat, topic: topic, id: id, shift: shift));
  }

  @override
  void closeChat() => commands.add('close');

  @override
  void loadHistory(int chat, {required int from, required bool newer}) {}

  @override
  void readChat(int chat, int id) {}
}

Message _message(int id) => Message(
  id: id,
  date: 1000000,
  content: Content.text,
  // Висоти різні: на однакових зсув на одне повідомлення не помітити.
  text: 'm$id${'\nline' * (id * 7 % 5)}',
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

ChatChanged _info(int chat) => ChatChanged(
  ChatInfo(chat: chat, kind: ChatKind.person, title: 'Чат $chat'),
);

Future<void> _emit(WidgetTester tester, _Core core, CoreEvent event) async {
  core.emit(event);
  await tester.pump();
  await tester.pump();
}

/// Вікно після пароля: ядро сказало акаунт і список, а чату ще не відкрито.
Future<_Core> _start(WidgetTester tester) async {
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
    const ChatsChanged(
      ChatList(
        total: 2,
        loading: false,
        rows: <ChatRow>[
          ChatRow(chat: _chat, kind: ChatKind.person, title: 'Чат $_chat'),
          ChatRow(chat: _other, kind: ChatKind.person, title: 'Чат $_other'),
        ],
      ),
    ),
  );
  return core;
}

Future<void> _tap(WidgetTester tester, int chat) async {
  await tester.tap(find.byKey(ValueKey<int>(chat)).first);
  await tester.pump();
}

Future<_Core> _open(WidgetTester tester, List<Message> messages) async {
  final _Core core = await _start(tester);
  await _tap(tester, _chat);
  await _emit(tester, core, _info(_chat));
  await _emit(tester, core, _history(messages));
  core.commands.clear();
  return core;
}

Future<void> _leave(WidgetTester tester, _Core core) async {
  await _tap(tester, _other);
  await _emit(tester, core, _info(_other));
  await _emit(tester, core, _history(<Message>[_message(900)], chat: _other));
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

/// Що й де видно: номер повідомлення й верх відносно верху списку.
Map<int, double> _seen(WidgetTester tester) {
  final Rect area = tester.getRect(find.byType(MessageList));
  return <int, double>{
    for (int id = 1; id < 400; id++)
      if (_at(id).evaluate().isNotEmpty &&
          tester.getRect(_at(id)).overlaps(area))
        id: tester.getTopLeft(_at(id)).dy - area.top,
  };
}

ChatView _view(WidgetTester tester) => tester.widget(find.byType(ChatView));

const Duration _pause = Duration(milliseconds: 500);

void main() {
  setUp(
    () => TestWidgetsFlutterBinding.ensureInitialized()
        .handleAppLifecycleStateChanged(AppLifecycleState.resumed),
  );

  testWidgets('the place told before the lock is the place after it', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester, _range(1, 200));
    await _wheel(tester, -2500);
    await _wheel(tester, 333);
    core.places.clear();
    await tester.pump(_pause);
    final _Place place = core.places.single;
    final Map<int, double> before = _seen(tester);
    expect(place.id, before.keys.first);
    expect(place.shift, closeTo(-before.values.first, 0.5));

    // Після блокування процес новий і не знає нічого.
    await tester.pumpWidget(const SizedBox());
    final _Core next = await _start(tester);
    expect(find.byType(ChatView), findsNothing);
    await _emit(tester, next, const ChatResumed(_chat, 0));
    expect(next.commands, <String>['open $_chat 0']);
    await _emit(
      tester,
      next,
      ChatStood(_chat, 0, id: place.id, shift: place.shift),
    );
    await _emit(tester, next, _info(_chat));
    await _emit(
      tester,
      next,
      _history(
        _range(place.id - 50, place.id + 50),
        start: false,
        end: false,
        at: place.id,
      ),
    );
    final Map<int, double> after = _seen(tester);
    expect(after.keys, before.keys);
    for (final int id in after.keys) {
      expect(after[id], closeTo(before[id]!, 0.5), reason: '$id');
    }
  });

  testWidgets('the place is told once the list stands', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester, _range(1, 200));
    await tester.pump(_pause);
    expect(core.places.last.id, 0, reason: 'the chat is at its end');
    core.places.clear();
    await _wheel(tester, -900);
    await tester.pump(const Duration(milliseconds: 200));
    await _wheel(tester, -900);
    await tester.pump(const Duration(milliseconds: 200));
    expect(core.places, isEmpty, reason: 'it still moves');
    await tester.pump(_pause);
    expect(core.places, hasLength(1));
    // Те саме місце вдруге ядру ні до чого.
    await _wheel(tester, -10);
    await _wheel(tester, 10);
    await tester.pump(_pause);
    expect(core.places, hasLength(1));
  });

  testWidgets('leaving tells the place before the next chat is asked', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester, _range(1, 200));
    await _wheel(tester, -2500);
    core.commands.clear();
    await _tap(tester, _other);
    expect(core.commands.take(2), <String>['stand $_chat', 'open $_other 0']);
    expect(core.places.last.id, greaterThan(0));
  });

  testWidgets('a message that is gone gives its place to the next one', (
    WidgetTester tester,
  ) async {
    final _Core core = await _start(tester);
    await _emit(tester, core, const ChatResumed(_chat, 0));
    await _emit(tester, core, const ChatStood(_chat, 0, id: 100, shift: 9));
    await _emit(tester, core, _info(_chat));
    // У базі нічого довкола немає: ядро ще питає сервер.
    await _emit(
      tester,
      core,
      _history(const <Message>[], start: false, end: false, at: 100),
    );
    await _emit(tester, core, const ChatRefused(_chat, ChatRefusal.offline));
    core.commands.clear();
    await tester.pump(const Duration(seconds: 4));
    expect(core.commands, contains('open $_chat 100'));
    await _emit(
      tester,
      core,
      _history(<Message>[
        for (final Message m in _range(50, 150))
          if (m.id != 100) m,
      ], at: 100),
    );
    expect(_seen(tester)[101], closeTo(0, 0.01));
  });

  testWidgets('a person who was faster stays where they are', (
    WidgetTester tester,
  ) async {
    final _Core core = await _start(tester);
    await _tap(tester, _other);
    core.commands.clear();
    await _emit(tester, core, const ChatResumed(_chat, 0));
    expect(core.commands, isEmpty);
    expect(_view(tester).chat.chat, _other);
  });

  testWidgets('a jump asked for wins over the place', (
    WidgetTester tester,
  ) async {
    final _Core core = await _start(tester);
    await _tap(tester, _chat);
    _view(tester).chat.openAt(10);
    await _emit(tester, core, const ChatStood(_chat, 0, id: 100, shift: 9));
    await _emit(tester, core, _info(_chat));
    await _emit(tester, core, _history(_range(1, 60), end: false, at: 10));
    expect(_seen(tester)[10], closeTo(0, 0.01));
  });

  for (final (String name, CoreEvent event) in <(String, CoreEvent)>[
    ('a chat the core forgot', const ChatForgotten(_chat, 0)),
    // Ядро ще вважало чат відкритим, коли його вже закрили.
    (
      'a chat with a changed message',
      MessagesChanged(_chat, <Message>[_message(200)]),
    ),
  ]) {
    testWidgets('$name is not kept', (WidgetTester tester) async {
      final _Core core = await _open(tester, _range(1, 200));
      await _leave(tester, core);
      await _emit(tester, core, event);
      await _tap(tester, _chat);
      expect(_view(tester).chat.window.messages, isEmpty);
      expect(_view(tester).chat.info, isNull);
    });
  }

  testWidgets('a wallpaper photo goes with its chat', (
    WidgetTester tester,
  ) async {
    const Wall wall = Wall(id: 5, photo: true);
    final _Core core = await _open(tester, _range(1, 200));
    final Wardrobe wardrobe = _view(tester).chat.wardrobe;
    // Пікселі розбирає рушій, поза вдаваним часом: кілька обертів туди й назад.
    Future<void> arrive(CoreEvent event) async {
      core.emit(event);
      for (int turn = 0; turn < 20; turn++) {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 10)),
        );
        await tester.pump();
      }
    }

    final WallArrived photo = WallArrived(
      5,
      Pixels(width: 1, height: 1, rgba: Uint8List(4)),
    );
    await _emit(
      tester,
      core,
      const SceneChanged(DressChanged(_chat, wall: wall)),
    );
    await arrive(SceneChanged(photo));
    expect(wardrobe.pictureOf(wall), isNotNull);
    await _leave(tester, core);
    expect(wardrobe.pictureOf(wall), isNotNull);
    await _emit(tester, core, const ChatForgotten(_chat, 0));
    expect(wardrobe.pictureOf(wall), isNull);
    // Запізніле — теж нікуди.
    await arrive(SceneChanged(photo));
    expect(wardrobe.pictureOf(wall), isNull);
  });

  testWidgets('a chat forgotten while it opens is not kept again', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester, _range(1, 200));
    await _leave(tester, core);
    await _tap(tester, _chat);
    // Прохання відкрити ще в черзі, а чат уже змінився; далі людина йде з нього.
    await _emit(tester, core, const ChatForgotten(_chat, 0));
    expect(_view(tester).chat.window.messages, hasLength(200));
    await _tap(tester, _other);
    await _tap(tester, _chat);
    expect(_view(tester).chat.window.messages, isEmpty);

    // А відповідь ядра — уже правда, і її тримати можна.
    await _emit(tester, core, _info(_chat));
    await _emit(tester, core, _history(_range(1, 100)));
    await _tap(tester, _other);
    await _tap(tester, _chat);
    expect(_view(tester).chat.window.messages, hasLength(100));
  });

  testWidgets('a note opens what is new, not the place left', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester, _range(1, 200));
    await _wheel(tester, -2500);
    await _leave(tester, core);
    core.commands.clear();
    await _emit(tester, core, const NoteOpened(_chat));
    expect(core.commands, contains('open $_chat 0'));
    await _emit(tester, core, _info(_chat));
    await _emit(tester, core, _history(_range(150, 260), at: 201));
    expect(_seen(tester)[201], closeTo(0, 0.01));
  });

  testWidgets('news about other chats leaves the kept one', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester, _range(1, 200));
    await _leave(tester, core);
    await _emit(tester, core, const ChatForgotten(_chat, 7));
    await _emit(tester, core, const ChatForgotten(3, 0));
    await _emit(tester, core, MessagesChanged(_chat, <Message>[_message(201)]));
    await _tap(tester, _chat);
    expect(_view(tester).chat.window.messages, hasLength(200));
  });
}
