import 'dart:math' as math;

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/app.dart';
import 'package:kilogram/src/chats/chat_window.dart';
import 'package:kilogram/src/core/core_client.dart';
import 'package:kilogram/src/design/generated.dart';
import 'package:kilogram/src/dev/fake_core_client.dart';
import 'package:kilogram/src/l10n/generated/app_localizations.dart';
import 'package:kilogram/src/screens/chat_list_view.dart';
import 'package:kilogram/src/screens/chat_texts.dart';
import 'package:kilogram/src/screens/chat_view.dart';
import 'package:kilogram/src/screens/chats_view.dart';
import 'package:kilogram/src/screens/message_list.dart';
import 'package:kilogram/src/widgets/message_field.dart';
import 'package:material_ui/material_ui.dart';

import 'support.dart';

const int _chat = 900001;
final AppLocalizations _l10n = lookupAppLocalizations(const Locale('en'));

/// Фейк, що записує команди чатів: відповіді шле тест.
class _Core extends FakeCoreClient {
  _Core() : super(first: const SessionScreen());

  final List<String> commands = <String>[];

  /// Команди, крім списку чатів: він питає сам собою.
  List<String> take() {
    final List<String> taken = commands
        .where((String command) => !command.startsWith('chats'))
        .toList();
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
  }) => commands.add('chats $first $count');

  @override
  void openChat(int chat, {int at = 0}) => commands.add('open $chat $at');

  @override
  void closeChat() => commands.add('close chat');

  @override
  void loadHistory(int chat, {required int from, required bool newer}) =>
      commands.add('${newer ? 'newer' : 'older'} $from');

  @override
  bool sendText(
    int chat,
    String text, {
    int topic = 0,
    ReplySpot reply = ReplySpot.none,
    List<Mark> marks = const <Mark>[],
    bool quiet = false,
  }) {
    commands.add('send $reply $text');
    return true;
  }

  @override
  bool editText(
    int chat,
    int id,
    String text, {
    List<Mark> marks = const <Mark>[],
  }) {
    commands.add('edit $id $text');
    return true;
  }

  @override
  void deleteMessage(int chat, int id, {required bool forAll}) =>
      commands.add('delete $id $forAll');

  @override
  void retryMessage(int chat, int id) => commands.add('retry $id');

  @override
  void readChat(int chat, int id) => commands.add('read $id');

  @override
  void typing(int chat) => commands.add('typing');
}

ChatRow _row(int chat, {String title = 'Оля', bool archived = false}) =>
    ChatRow(
      chat: chat,
      kind: ChatKind.person,
      title: title,
      date: 1,
      text: 'preview',
      archived: archived,
    );

/// Висоти різні: на однакових зсув на одне повідомлення не помітити.
Message _message(
  int id, {
  bool out = false,
  int was = 0,
  Reply? reply,
  bool protected = false,
  bool canDelete = true,
  Delivery delivery = Delivery.sent,
}) => Message(
  id: id,
  was: was,
  date: 1000000,
  out: out,
  text: 'm$id${'\nline' * (id.abs() * 7 % 5)}',
  reply: reply,
  canEdit: out && id > 0,
  canRevoke: out && id > 0,
  canDelete: canDelete,
  protected: protected,
  delivery: delivery,
);

List<Message> _range(int first, int last) => <Message>[
  for (int id = first; id <= last; id++) _message(id),
];

HistoryLoaded _history(
  HistoryPart part,
  List<Message> messages, {
  bool start = false,
  bool end = false,
  int at = 0,
}) => HistoryLoaded(
  History(
    chat: _chat,
    part: part,
    start: start,
    end: end,
    at: at,
    messages: messages,
  ),
);

ChatChanged _info({
  ChatKind kind = ChatKind.person,
  bool canWrite = true,
  bool protected = false,
  int unread = 0,
  int readIn = 0,
  int readOut = 0,
}) => ChatChanged(
  ChatInfo(
    chat: _chat,
    kind: kind,
    title: 'Оля',
    canWrite: canWrite,
    protected: protected,
    unread: unread,
    readIn: readIn,
    readOut: readOut,
  ),
);

Future<void> _emit(WidgetTester tester, _Core core, CoreEvent event) async {
  core.emit(event);
  await tester.pump();
  await tester.pump();
}

Future<_Core> _show(
  WidgetTester tester, {
  Size size = const Size(1000, 700),
  String locale = 'en',
}) async {
  tester.view.devicePixelRatio = 1;
  tester.view.physicalSize = size;
  addTearDown(tester.view.reset);
  tester.platformDispatcher.localesTestValue = <Locale>[Locale(locale)];
  addTearDown(tester.platformDispatcher.clearLocalesTestValue);
  final _Core core = _Core();
  await tester.pumpWidget(KilogramApp(core: core));
  await tester.pump();
  await _emit(tester, core, const AccountChanged('Я'));
  await _emit(
    tester,
    core,
    ChatsChanged(
      ChatList(total: 1, loading: false, rows: <ChatRow>[_row(_chat)]),
    ),
  );
  return core;
}

/// Відкритий чат, у якому ядро вже все сказало.
Future<_Core> _open(
  WidgetTester tester,
  HistoryLoaded history, {
  ChatChanged? info,
  Size size = const Size(1000, 700),
  String locale = 'en',
}) async {
  final _Core core = await _show(tester, size: size, locale: locale);
  await tester.tap(find.byKey(const ValueKey<int>(_chat)));
  await tester.pump();
  expect(core.take(), <String>['open $_chat 0']);
  await _emit(tester, core, info ?? _info());
  await _emit(tester, core, history);
  return core;
}

/// Рядок списку чатів у вбудованому дизайні й місце під останнім повідомленням.
const int _rowHeight = 62;
const double _underLast = 8;

Finder _at(int id) => find.descendant(
  of: find.byType(MessageList),
  matching: find.byKey(ValueKey<int>(id)),
);

double _top(WidgetTester tester, int id) => tester.getTopLeft(_at(id)).dy;

Rect _area(WidgetTester tester) => tester.getRect(find.byType(MessageList));

/// Повідомлення, яке зараз посередині екрана.
int _middle(WidgetTester tester) {
  final Offset center = _area(tester).center;
  for (int id = 1; id < 5000; id++) {
    final Finder row = _at(id);
    if (row.evaluate().isNotEmpty && tester.getRect(row).contains(center)) {
      return id;
    }
  }
  throw StateError('nothing in the middle');
}

Future<void> _wheel(WidgetTester tester, double by) async {
  final TestPointer mouse = TestPointer(7, PointerDeviceKind.mouse);
  final Offset at = _area(tester).center;
  await tester.sendEventToBinding(mouse.hover(at));
  await tester.sendEventToBinding(mouse.scroll(Offset(0, by)));
  await tester.pump();
  await tester.pump();
}

Future<void> _menu(WidgetTester tester, int id) async {
  await tester.tapAt(tester.getCenter(_at(id)), buttons: kSecondaryMouseButton);
  await tester.pump();
  await tester.pump();
}

Future<void> _choose(WidgetTester tester, String action) async {
  await tester.tap(find.widgetWithText(MenuItemButton, action));
  await tester.pump();
  await tester.pump();
}

/// Enter у полі, як його веде рушій: спершу клавіша, а незайнята — дія методу вводу.
Future<void> _enter(WidgetTester tester) async {
  if (!await tester.sendKeyDownEvent(LogicalKeyboardKey.enter)) {
    await tester.testTextInput.receiveAction(TextInputAction.send);
  }
  await tester.sendKeyUpEvent(LogicalKeyboardKey.enter);
  await tester.pump();
  await tester.pump();
}

void _state(WidgetTester tester, AppLifecycleState state) =>
    tester.binding.handleAppLifecycleStateChanged(state);

/// Поле повідомлення: над списком чатів є ще поле пошуку.
final Finder _field = find.descendant(
  of: find.byType(MessageField),
  matching: find.byType(TextField),
);

void main() {
  setUp(
    () => TestWidgetsFlutterBinding.ensureInitialized()
        .handleAppLifecycleStateChanged(AppLifecycleState.resumed),
  );

  group('what is read stays in place', () {
    testWidgets('opens at the end and follows new messages there', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        _history(HistoryPart.opened, _range(1, 60), end: true),
      );
      double gap(int id) =>
          _area(tester).bottom - _underLast - tester.getBottomLeft(_at(id)).dy;
      expect(gap(60), closeTo(0, 0.01));
      await _emit(tester, core, MessagesChanged(_chat, _range(61, 64)));
      expect(gap(64), closeTo(0, 0.01));
      expect(find.byTooltip(_l10n.chatToEnd(0)), findsNothing);
      // Низ лишається низом і тоді, коли вікно меншає.
      tester.view.physicalSize = const Size(900, 500);
      await tester.pump();
      await tester.pump();
      expect(gap(64), closeTo(0, 0.01));
    });

    testWidgets('older messages', (WidgetTester tester) async {
      final _Core core = await _open(
        tester,
        _history(HistoryPart.opened, _range(400, 460), end: true),
      );
      core.take();
      await _wheel(tester, -700);
      final int read = _middle(tester);
      final double top = _top(tester, read);
      await _emit(tester, core, _history(HistoryPart.older, _range(350, 399)));
      expect(_top(tester, read), closeTo(top, 0.01));
    });

    testWidgets('new messages, one by one and in a burst', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        _history(HistoryPart.opened, _range(1, 60), start: true, end: true),
      );
      await _wheel(tester, -900);
      final int read = _middle(tester);
      final double top = _top(tester, read);
      for (int id = 61; id < 66; id++) {
        await _emit(
          tester,
          core,
          MessagesChanged(_chat, <Message>[_message(id)]),
        );
        expect(_top(tester, read), closeTo(top, 0.01));
      }
      await _emit(tester, core, MessagesChanged(_chat, _range(66, 100)));
      await _emit(tester, core, _info(unread: 40));
      expect(_top(tester, read), closeTo(top, 0.01));
      expect(find.text('40'), findsOneWidget);
      await tester.tap(find.byTooltip(_l10n.chatToEnd(40)));
      await tester.pump();
      await tester.pump();
      expect(
        tester.getBottomLeft(_at(100)).dy,
        closeTo(_area(tester).bottom - _underLast, 0.01),
      );
    });

    testWidgets('a change, a gap filled and a loss above it', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        _history(
          HistoryPart.opened,
          _range(1, 80)..removeAt(39),
          start: true,
          end: true,
          at: 30,
        ),
      );
      // Гортаємо вниз від опори: змінене опиняється між нею й тим, що читають.
      await _wheel(tester, 1500);
      final int read = _middle(tester);
      expect(read, greaterThan(45));
      final double top = _top(tester, read);
      await _emit(
        tester,
        core,
        MessagesChanged(_chat, <Message>[
          _message(40),
          const Message(id: 35, date: 1000000, text: 'a\nb\nc\nd\ne\nf\ng'),
        ]),
      );
      expect(_top(tester, read), closeTo(top, 0.01));
      await _emit(tester, core, const MessagesGone(_chat, <int>[33, 34]));
      expect(_top(tester, read), closeTo(top, 0.01));
    });

    testWidgets('another width', (WidgetTester tester) async {
      await _open(
        tester,
        _history(
          HistoryPart.opened,
          <Message>[
            for (int id = 1; id <= 80; id++)
              Message(id: id, date: 1000000, text: 'word ' * (10 + id % 30)),
          ],
          start: true,
          end: true,
          at: 30,
        ),
      );
      await _wheel(tester, 1500);
      final Rect area = _area(tester);
      int first = 30;
      while (_at(first).evaluate().isEmpty ||
          tester.getRect(_at(first)).bottom <= area.top) {
        first++;
      }
      expect(first, greaterThan(32));
      final double top = _top(tester, first);
      tester.view.physicalSize = const Size(760, 700);
      await tester.pump();
      await tester.pump();
      expect(_top(tester, first), closeTo(top, 0.01));
    });

    // Довантажене під час гортання не міняє ні місця, ні швидкості.
    testWidgets('everything at once, in the middle of a fling', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        _history(HistoryPart.opened, _range(400, 700), end: true),
      );
      const Duration frame = Duration(milliseconds: 16);
      await tester.fling(find.byType(MessageList), const Offset(0, 300), 5000);
      await tester.pump(frame);
      await tester.pump(frame);
      Map<int, double> tops() => <int, double>{
        for (int id = 300; id <= 720; id++)
          if (_at(id).evaluate().isNotEmpty) id: _top(tester, id),
      };
      double step(Map<int, double> before, Map<int, double> after) {
        final int both = before.keys.firstWhere(after.containsKey);
        return after[both]! - before[both]!;
      }

      Map<int, double> before = tops();
      await tester.pump(frame);
      Map<int, double> after = tops();
      double last = step(before, after);
      expect(last, greaterThan(20), reason: 'it does move');
      for (int n = 0; n < 10; n++) {
        before = after;
        core
          ..emit(
            _history(HistoryPart.older, _range(390 - n * 10, 399 - n * 10)),
          )
          ..emit(MessagesChanged(_chat, _range(701 + n, 701 + n)));
        await tester.idle();
        await tester.pump(frame);
        after = tops();
        final double now = step(before, after);
        expect(now, closeTo(last, 8), reason: 'frame $n');
        last = now;
      }
    });

    testWidgets('cutting the far edge', (WidgetTester tester) async {
      final _Core core = await _open(
        tester,
        _history(HistoryPart.opened, _range(2950, 3000), end: true),
      );
      int oldest = 2950;
      int asked = 0;
      for (int n = 0; n < 80; n++) {
        await _wheel(tester, -600);
        if (core.take().contains('older $oldest')) {
          asked++;
          final int read = _middle(tester);
          final double top = _top(tester, read);
          await _emit(
            tester,
            core,
            _history(HistoryPart.older, _range(oldest - 50, oldest - 1)),
          );
          expect(_top(tester, read), closeTo(top, 0.01));
          oldest -= 50;
        }
      }
      expect(asked, greaterThan(6));
      final ChatWindow window = tester
          .widget<ChatView>(find.byType(ChatView))
          .chat
          .window;
      expect(
        window.messages.length,
        lessThanOrEqualTo(2 * ChatWindow.side + 1),
      );
      expect(window.end, isFalse);
      // Обрізане просять знову, коли до нього доходять.
      final int newest = window.messages.last.id;
      for (int n = 0; n < 80; n++) {
        await _wheel(tester, 600);
      }
      expect(core.take(), contains('newer $newest'));
    });
  });

  testWidgets('history is asked once a side, and again later after a refusal', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(
      tester,
      _history(HistoryPart.opened, _range(400, 405), at: 402),
    );
    List<String> asked() => core
        .take()
        .where((String c) => c.startsWith('older') || c.startsWith('newer'))
        .toList();
    expect(asked(), <String>['older 400', 'newer 405']);
    await _wheel(tester, -10);
    await _wheel(tester, 10);
    expect(asked(), isEmpty);
    await _emit(tester, core, const ChatRefused(_chat, ChatRefusal.offline));
    expect(find.text(_l10n.chatFailedOffline), findsOneWidget);
    expect(asked(), isEmpty, reason: 'not at once');
    await tester.pump(const Duration(seconds: 3));
    await tester.pump();
    expect(asked(), <String>['older 400', 'newer 405']);
  });

  // Сторінок просити ще нема від чого, навіть якщо своє ненадіслане вже видно.
  for (final (String what, List<Message> shown) in <(String, List<Message>)>[
    ('empty', <Message>[]),
    ('unsent', <Message>[_message(-1, out: true, delivery: Delivery.pending)]),
  ]) {
    testWidgets('a chat whose first page was refused opens again: $what', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        _history(HistoryPart.opened, shown),
      );
      expect(core.take(), isEmpty);
      await _emit(tester, core, const ChatRefused(_chat, ChatRefusal.offline));
      expect(core.take(), isEmpty, reason: 'not at once');
      await tester.pump(const Duration(seconds: 3));
      expect(core.take(), <String>['open $_chat 0']);
      await _emit(
        tester,
        core,
        _history(HistoryPart.opened, _range(1, 5), start: true, end: true),
      );
      expect(_at(5), findsOneWidget);
      await tester.pump(const Duration(seconds: 5));
      expect(core.take().where((String c) => c.startsWith('open')), isEmpty);
    });
  }

  testWidgets('events of another chat change nothing', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(
      tester,
      _history(HistoryPart.opened, _range(1, 5), start: true, end: true),
    );
    await _emit(tester, core, MessagesChanged(5, _range(6, 7)));
    await _emit(tester, core, const MessagesGone(5, <int>[1, 2]));
    await _emit(tester, core, const ChatRefused(5, ChatRefusal.other));
    expect(_at(6), findsNothing);
    expect(_at(1), findsOneWidget);
    expect(find.text(_l10n.chatFailedOther), findsNothing);
  });

  group('reading', () {
    testWidgets('only what is on the screen counts', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        _history(
          HistoryPart.opened,
          _range(1, 100),
          start: true,
          end: true,
          at: 20,
        ),
        info: _info(readIn: 19, unread: 81),
      );
      int read() => core
          .take()
          .where((String c) => c.startsWith('read'))
          .map((String c) => int.parse(c.split(' ').last))
          .fold(0, math.max);
      int lastVisible() {
        final double bottom = _area(tester).bottom;
        return <int>[
          for (int id = 1; id <= 100; id++)
            if (_at(id).evaluate().isNotEmpty &&
                tester.getRect(_at(id)).bottom <= bottom + 1)
              id,
        ].last;
      }

      final int first = lastVisible();
      expect(first, lessThan(60));
      expect(read(), first);
      await tester.pump(const Duration(milliseconds: 200));
      await _wheel(tester, 300);
      final int second = lastVisible();
      expect(second, greaterThan(first));
      expect(read(), 0, reason: 'not more often than once in 300 ms');
      await tester.pump(const Duration(milliseconds: 100));
      expect(read(), second);
      await _wheel(tester, -300);
      await tester.pump(const Duration(milliseconds: 300));
      expect(read(), 0, reason: 'never back');
    });

    testWidgets('what was read before is not told again', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        _history(
          HistoryPart.opened,
          _range(1, 100),
          start: true,
          end: true,
          at: 20,
        ),
        info: _info(readIn: 90),
      );
      expect(core.take(), isEmpty);
    });

    testWidgets('only in a focused window with the chat in view', (
      WidgetTester tester,
    ) async {
      addTearDown(() => _state(tester, AppLifecycleState.resumed));
      _state(tester, AppLifecycleState.inactive);
      final _Core core = await _open(
        tester,
        _history(HistoryPart.opened, _range(1, 5), start: true, end: true),
      );
      expect(core.take(), isEmpty);
      _state(tester, AppLifecycleState.resumed);
      await tester.pump();
      expect(core.take(), <String>['read 5']);
      await tester.pump(const Duration(seconds: 1));

      await openPage(tester, _l10n, _l10n.securityOpen(0));
      await tester.pump();
      await _emit(tester, core, MessagesChanged(_chat, _range(6, 6)));
      await tester.pump(const Duration(seconds: 1));
      expect(core.take(), isEmpty);
      await tester.ensureVisible(find.text(_l10n.actionBack));
      await tester.tap(find.text(_l10n.actionBack));
      await tester.pump();
      await tester.pump();
      expect(core.take(), <String>['read 6']);
    });

    testWidgets('a page over the chat takes the keyboard away from it', (
      WidgetTester tester,
    ) async {
      await _open(
        tester,
        _history(HistoryPart.opened, _range(1, 5), start: true, end: true),
      );
      await tester.enterText(_field, 'draft');
      await tester.pump();
      expect(tester.testTextInput.hasAnyClients, isTrue);
      await openPage(tester, _l10n, _l10n.securityOpen(0));
      await tester.pump();
      // Інакше набране на екрані «Безпека» пішло б у чат, якого не видно.
      expect(tester.testTextInput.hasAnyClients, isFalse);
      final BuildContext? focused = FocusManager.instance.primaryFocus?.context;
      expect(focused?.findAncestorWidgetOfExactType<ChatsView>(), isNull);
    });

    testWidgets('own and unsent messages are not read', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        _history(
          HistoryPart.opened,
          <Message>[
            _message(1),
            _message(2, out: true),
            _message(-1, out: true, delivery: Delivery.pending),
          ],
          start: true,
          end: true,
        ),
      );
      expect(core.take(), <String>['read 1']);
    });
  });

  group('writing', () {
    Future<void> type(WidgetTester tester, String text) async {
      await tester.enterText(_field, text);
      await tester.pump();
    }

    testWidgets('the field says who gets the message', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        _history(HistoryPart.opened, _range(1, 5), start: true, end: true),
      );
      final SemanticsHandle handle = tester.ensureSemantics();
      Finder label() =>
          find.bySemanticsLabel(RegExp(RegExp.escape(_l10n.composerTo('Оля'))));
      expect(find.text(_l10n.composerTo('Оля')), findsOneWidget);
      expect(label(), findsOneWidget);
      // Підказка зникає з першою літерою, а сказати, в який чат піде набране, треба й далі.
      final Rect field = tester.getRect(find.byType(MessageField));
      await type(tester, 'hello');
      expect(find.text(_l10n.composerTo('Оля')), findsOneWidget);
      expect(find.text(_l10n.composerTo('Оля')).hitTestable(), findsOneWidget);
      expect(tester.getRect(find.byType(MessageField)), field);
      expect(label(), findsOneWidget);
      handle.dispose();
      core.take();
      await _enter(tester);
      expect(core.take(), <String>['send 0 hello']);
      expect(tester.widget<TextField>(_field).controller!.text, '');
      // Можна одразу писати далі.
      expect(tester.testTextInput.isVisible, isTrue);
      await _emit(tester, core, _info(kind: ChatKind.channel, canWrite: false));
      expect(_field, findsNothing);
      expect(find.text(_l10n.chatReadOnlyChannel), findsOneWidget);
    });

    testWidgets('a message sent from the middle first goes to the end', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        _history(HistoryPart.opened, _range(1, 60), start: true, at: 5),
      );
      await type(tester, 'hello');
      core.take();
      await _enter(tester);
      expect(core.take(), <String>['open $_chat 0', 'send 0 hello']);
    });

    testWidgets('an own message brings the reader to the end', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        _history(HistoryPart.opened, _range(1, 60), start: true, end: true),
      );
      await _wheel(tester, -900);
      await type(tester, 'hello');
      await _enter(tester);
      await _emit(
        tester,
        core,
        MessagesChanged(_chat, <Message>[
          _message(-1, out: true, delivery: Delivery.pending),
        ]),
      );
      double gap(int id) =>
          _area(tester).bottom - _underLast - tester.getBottomLeft(_at(id)).dy;
      expect(gap(-1), closeTo(0, 0.01));
      await _emit(
        tester,
        core,
        MessagesChanged(_chat, <Message>[_message(61, out: true, was: -1)]),
      );
      expect(_at(-1), findsNothing);
      expect(gap(61), closeTo(0, 0.01));
    });

    testWidgets('typing is told once in five seconds, not for an edit', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        _history(
          HistoryPart.opened,
          <Message>[_message(5, out: true)],
          start: true,
          end: true,
        ),
      );
      core.take();
      await type(tester, 'a');
      await tester.pump(const Duration(milliseconds: 4900));
      await type(tester, 'ab');
      expect(core.take(), <String>['typing']);
      await tester.pump(const Duration(milliseconds: 100));
      expect(core.take(), isEmpty);
      await type(tester, 'abc');
      expect(core.take(), <String>['typing']);
      await tester.pump(const Duration(seconds: 5));

      await _menu(tester, 5);
      await _choose(tester, _l10n.messageEdit);
      expect(find.text(_l10n.composerEditing), findsOneWidget);
      await type(tester, 'fixed');
      expect(core.take(), isEmpty);
      await _enter(tester);
      expect(core.take(), <String>['edit 5 fixed']);
      // Набране до редагування повернулось.
      expect(find.text('abc'), findsOneWidget);
    });

    testWidgets('a refused edit gives the text back', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        _history(
          HistoryPart.opened,
          <Message>[_message(5, out: true), _message(6, out: true)],
          start: true,
          end: true,
        ),
      );
      Future<void> edit(int id, String text) async {
        await _menu(tester, id);
        await _choose(tester, _l10n.messageEdit);
        await type(tester, text);
        await _enter(tester);
        expect(core.take(), contains('edit $id $text'));
      }

      ChatRefused refused(int id) =>
          ChatRefused(_chat, ChatRefusal.offline, edit: id);
      await edit(5, 'fixed');
      expect(find.text('fixed'), findsNothing);
      await _emit(tester, core, refused(5));
      expect(find.text(_l10n.composerEditing), findsOneWidget);
      expect(find.text('fixed'), findsOneWidget);
      await _enter(tester);
      expect(core.take(), contains('edit 5 fixed'));

      // Людина вже пише інше: поля в неї не відбираємо.
      await type(tester, 'new');
      await _emit(tester, core, refused(5));
      expect(find.text('new'), findsOneWidget);
      expect(find.text(_l10n.composerEditing), findsNothing);
      await _menu(tester, 5);
      await _choose(tester, _l10n.messageEdit);
      expect(find.text('fixed'), findsOneWidget);
      await _enter(tester);
      expect(find.text('new'), findsOneWidget);
      await type(tester, '');

      // Прийняте не повертається.
      await edit(6, 'done');
      await _emit(
        tester,
        core,
        MessagesChanged(_chat, <Message>[_message(6, out: true)]),
      );
      await _emit(tester, core, refused(6));
      expect(find.text(_l10n.composerEditing), findsNothing);
    });

    testWidgets('a reply goes with the message', (WidgetTester tester) async {
      final _Core core = await _open(
        tester,
        _history(HistoryPart.opened, _range(1, 5), start: true, end: true),
      );
      await _menu(tester, 4);
      await _choose(tester, _l10n.messageReply);
      expect(find.textContaining(_l10n.messageReplyTo('Оля')), findsOneWidget);
      await type(tester, 'yes');
      core.take();
      await _enter(tester);
      expect(core.take(), <String>['send 4 yes']);
      await type(tester, 'more');
      await _enter(tester);
      expect(core.take().last, 'send 0 more');
    });
  });

  group('actions', () {
    List<String> items(WidgetTester tester) => <String>[
      for (final MenuItemButton item in tester.widgetList<MenuItemButton>(
        find.byType(MenuItemButton),
      ))
        (item.child! as Text).data!,
    ];

    testWidgets('copying is there, but not from a protected place', (
      WidgetTester tester,
    ) async {
      final List<Object?> copied = <Object?>[];
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        (MethodCall call) async {
          if (call.method == 'Clipboard.setData') {
            copied.add((call.arguments as Map<Object?, Object?>)['text']);
          }
          return null;
        },
      );
      final _Core core = await _open(
        tester,
        _history(
          HistoryPart.opened,
          <Message>[
            _message(1),
            _message(2, protected: true),
            const Message(
              id: 3,
              date: 1000000,
              content: Content.oneTime,
              text: 'hidden',
              detail: 'hidden',
              once: OnceStage.viewed,
            ),
          ],
          start: true,
          end: true,
        ),
      );
      expect(find.textContaining('hidden'), findsNothing);
      expect(find.text(_l10n.contentOneTime), findsOneWidget);
      expect(find.text(_l10n.onceViewed), findsOneWidget);
      await _menu(tester, 1);
      await _choose(tester, _l10n.messageCopy);
      expect(copied, <String>[_message(1).text]);
      for (final int id in <int>[2, 3]) {
        await _menu(tester, id);
        expect(items(tester), isNot(contains(_l10n.messageCopy)));
        expect(items(tester), contains(_l10n.messageReply));
        await tester.sendKeyEvent(LogicalKeyboardKey.escape);
        await tester.pump();
      }
      await _emit(tester, core, _info(protected: true));
      await _menu(tester, 1);
      expect(items(tester), isNot(contains(_l10n.messageCopy)));
    });

    testWidgets('deleting needs a second consent', (WidgetTester tester) async {
      final _Core core = await _open(
        tester,
        _history(
          HistoryPart.opened,
          <Message>[_message(1), _message(2, out: true)],
          start: true,
          end: true,
        ),
      );
      core.take();
      await _menu(tester, 1);
      await _choose(tester, _l10n.messageDelete);
      expect(core.take(), isEmpty);
      expect(find.text(_l10n.messageDeleteForAll), findsNothing);
      // Фокус — на «Скасувати»: випадковий Enter нічого не видаляє.
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await tester.pump();
      expect(find.text(_l10n.messageDeleteConfirm), findsNothing);

      await _menu(tester, 1);
      await _choose(tester, _l10n.messageDelete);
      await tester.tap(find.text(_l10n.messageDeleteForMe));
      await tester.pump();
      expect(core.take(), <String>['delete 1 false']);
      await _menu(tester, 2);
      await _choose(tester, _l10n.messageDelete);
      await tester.tap(find.text(_l10n.messageDeleteForAll));
      await tester.pump();
      expect(core.take(), <String>['delete 2 true']);
    });

    testWidgets('deleting for oneself is offered only where it is possible', (
      WidgetTester tester,
    ) async {
      await _open(
        tester,
        _history(
          HistoryPart.opened,
          <Message>[_message(1, out: true, canDelete: false)],
          start: true,
          end: true,
        ),
      );
      await _menu(tester, 1);
      await _choose(tester, _l10n.messageDelete);
      expect(find.text(_l10n.messageDeleteForAll), findsOneWidget);
      expect(find.text(_l10n.messageDeleteForMe), findsNothing);
    });

    testWidgets('a refused message is sent again or removed', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        _history(
          HistoryPart.opened,
          <Message>[
            _message(1),
            _message(-1, out: true, delivery: Delivery.failed),
          ],
          start: true,
          end: true,
        ),
      );
      core.take();
      expect(find.text(_l10n.messageFailed), findsOneWidget);
      await _menu(tester, -1);
      expect(items(tester), <String>[
        _l10n.messageRetry,
        _l10n.messageCopy,
        _l10n.messageDiscard,
      ]);
      await _choose(tester, _l10n.messageRetry);
      expect(core.take(), <String>['retry -1']);
      await _menu(tester, -1);
      await _choose(tester, _l10n.messageDiscard);
      expect(core.take(), isEmpty);
      await tester.tap(find.widgetWithText(FilledButton, _l10n.messageDiscard));
      await tester.pump();
      expect(core.take(), <String>['delete -1 false']);
    });

    testWidgets('a long press and the keyboard open the menu too', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        _history(HistoryPart.opened, _range(1, 60), start: true, end: true),
      );
      await tester.longPress(_at(60));
      await tester.pump();
      expect(items(tester), contains(_l10n.messageReply));
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pump();
      expect(items(tester), isEmpty);

      // З поля — назад до повідомлень, угору на одне й меню.
      await tester.tap(_field);
      await tester.pump();
      await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
      // Перша зупинка — кнопка вкладення.
      await tester.sendKeyEvent(LogicalKeyboardKey.tab);
      await tester.sendKeyEvent(LogicalKeyboardKey.tab);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.arrowUp);
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await tester.pump();
      await tester.pump();
      expect(items(tester), contains(_l10n.messageReply));
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await tester.pump();
      await tester.pump();
      await tester.enterText(_field, 'x');
      core.take();
      await _enter(tester);
      expect(core.take(), <String>['send 59 x']);
    });

    testWidgets('the keyboard reaches messages above the screen', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        _history(HistoryPart.opened, _range(1, 60), start: true, end: true),
      );
      await _menu(tester, 60);
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pump();
      for (int n = 0; n < 59; n++) {
        await tester.sendKeyEvent(LogicalKeyboardKey.arrowUp);
        await tester.pump();
      }
      expect(_top(tester, 1), greaterThanOrEqualTo(_area(tester).top - 0.01));
      expect(core.take(), isNot(contains(startsWith('open'))));
    });
  });

  testWidgets('messages of one author in a row stand as one group', (
    WidgetTester tester,
  ) async {
    Message said(int id, int author, int date, {bool out = false}) => Message(
      id: id,
      date: date,
      out: out,
      authorId: author,
      author: out ? '' : 'Автор $author',
      text: 'm$id',
    );
    const int day = 1000000;
    await _open(
      tester,
      _history(
        HistoryPart.opened,
        <Message>[
          said(1, 1, day),
          said(2, 1, day + 60),
          said(3, 2, day + 61),
          // Той самий автор, але за чверть години.
          said(4, 2, day + 1000),
          said(5, 9, day + 1001, out: true),
          said(6, 9, day + 1002, out: true),
          said(7, 0, day + 1003, out: true),
        ],
        start: true,
        end: true,
      ),
      info: _info(kind: ChatKind.group),
    );
    double between(int id) =>
        tester.getTopLeft(find.textContaining('m$id')).dy -
        tester.getBottomLeft(find.textContaining('m${id - 1}')).dy;
    expect(between(2), lessThan(between(5)));
    expect(between(6), between(2));
    // Поки повідомлення в черзі, номера автора в нього немає; прийняте його має.
    expect(between(7), between(2));
    // Хвіст — в останнього з групи, ім'я — у першого.
    expect(byAppIcon(AppIcon.bubbleTail), findsNWidgets(4));
    expect(find.textContaining('Автор 1'), findsOneWidget);
    expect(find.textContaining('Автор 2'), findsNWidgets(2));
  });

  test('a day is a day of the calendar, also when the clock changes', () {
    // Київ, Лондон, Нью-Йорк: переведення 08/03 і 29/03. У часовому поясі без нього тест нічого
    // не доводить.
    for (final (int month, int day) in <(int, int)>[(3, 8), (3, 29)]) {
      final DateTime changed = DateTime(2026, month, day, 23, 59);
      expect(daysBetween(changed, DateTime(2026, month, day + 1)), 1);
      expect(daysBetween(changed, DateTime(2026, month, day + 7, 12)), 7);
    }
  });

  testWidgets('a refused message is marked in the list too', (
    WidgetTester tester,
  ) async {
    final _Core core = await _show(tester);
    ChatsChanged last(Delivery delivery) => ChatsChanged(
      ChatList(
        total: 1,
        loading: false,
        rows: <ChatRow>[
          ChatRow(
            chat: _chat,
            kind: ChatKind.person,
            title: 'Оля',
            text: 'hi',
            date: 1,
            out: true,
            delivery: delivery,
          ),
        ],
      ),
    );
    await _emit(tester, core, last(Delivery.sent));
    expect(find.textContaining(_l10n.messageFailed), findsNothing);
    await _emit(tester, core, last(Delivery.failed));
    expect(find.textContaining(_l10n.messageFailed), findsOneWidget);
  });

  group('a quote', () {
    HistoryLoaded history(int quoted) => _history(HistoryPart.opened, <Message>[
      ..._range(200, 299),
      _message(
        300,
        reply: Reply(id: quoted, author: 'Хтось', text: 'q'),
      ),
    ], end: true);

    testWidgets('in the window is scrolled to and marked', (
      WidgetTester tester,
    ) async {
      moves(on: true);
      final _Core core = await _open(tester, history(210));
      core.take();
      await tester.tap(find.textContaining('Хтось'));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 16));
      await tester.pump(const Duration(milliseconds: 200));
      expect(_at(210), findsOneWidget);
      final double onTheWay = _top(tester, 210);
      await tester.pump(const Duration(seconds: 1));
      final Rect area = _area(tester);
      expect(_top(tester, 210), isNot(onTheWay), reason: 'not at once');
      expect(_top(tester, 210), inInclusiveRange(area.top, area.center.dy));
      expect(core.take(), isNot(contains(startsWith('open'))));
      // Довантажене посеред переходу його не збиває.
      await tester.pump(const Duration(seconds: 2));
      final double top = _top(tester, 210);
      await _emit(tester, core, _history(HistoryPart.older, _range(150, 199)));
      expect(_top(tester, 210), closeTo(top, 0.01));
    });

    testWidgets('outside the window opens the chat there', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, history(7));
      core.take();
      await tester.tap(find.textContaining('Хтось'));
      await tester.pump();
      expect(core.take(), <String>['open $_chat 7']);
      await _emit(
        tester,
        core,
        _history(HistoryPart.opened, _range(1, 50), start: true, at: 7),
      );
      expect(_top(tester, 7), closeTo(_area(tester).top, 0.01));
      await tester.pump(const Duration(seconds: 2));
    });
  });

  group('panes', () {
    testWidgets('a wide window shows both, a narrow one shows one', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        _history(HistoryPart.opened, _range(1, 60), start: true, end: true),
      );
      expect(find.byType(ChatListView), findsOneWidget);
      expect(find.byTooltip(_l10n.actionBack), findsNothing);
      await tester.enterText(_field, 'draft');

      tester.view.physicalSize = const Size(689, 700);
      await tester.pump();
      await tester.pump();
      expect(find.byType(ChatListView), findsNothing);
      expect(find.text('draft'), findsOneWidget);
      core.take();
      await tester.tap(find.byTooltip(_l10n.actionBack));
      await tester.pump();
      await tester.pump();
      expect(core.take(), <String>['close chat']);
      expect(find.byType(ChatListView), findsOneWidget);
      expect(find.byType(ChatView), findsNothing);
      tester.view.physicalSize = const Size(690, 700);
      await tester.pump();
      expect(find.text(_l10n.chatNothingOpen), findsOneWidget);
    });

    testWidgets('a new account starts with no chat open', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        _history(HistoryPart.opened, _range(1, 5), start: true, end: true),
      );
      await _emit(tester, core, const LoginPhone());
      expect(find.byType(MessageList), findsNothing);
      await _emit(tester, core, const AccountChanged('Інша'));
      expect(find.byType(MessageList), findsNothing);
      expect(find.text('Оля'), findsNothing);
    });
  });

  group('the chat list', () {
    ChatsChanged part(int first, int count, {int total = 1000}) => ChatsChanged(
      ChatList(
        first: first,
        total: total,
        loading: false,
        rows: <ChatRow>[
          for (int n = first; n < first + count; n++)
            _row(5000 + n, title: 'chat $n', archived: n >= 500),
        ],
      ),
    );

    testWidgets('asks for what is seen, without a flood', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(tester);
      await _emit(tester, core, part(0, 40));
      core.commands.clear();
      final Finder list = find.byType(CustomScrollView).first;
      final Offset at = tester.getCenter(list);
      final TestPointer mouse = TestPointer(7, PointerDeviceKind.mouse);
      await tester.sendEventToBinding(mouse.hover(at));
      for (int n = 0; n < 50; n++) {
        await tester.sendEventToBinding(mouse.scroll(const Offset(0, 300)));
        await tester.pump(const Duration(milliseconds: 10));
      }
      await tester.pump(const Duration(milliseconds: 100));
      expect(core.commands, hasLength(lessThan(8)));
      final List<int> last = core.commands.last
          .split(' ')
          .skip(1)
          .map(int.parse)
          .toList();
      final int seen = 50 * 300 ~/ _rowHeight;
      expect(last.first, lessThanOrEqualTo(seen));
      expect(last.first + last.last, greaterThan(seen + 9));
      expect(last.last, lessThanOrEqualTo(chatRowsMax));
      // Заглушки, доки рядків немає, а потім — вони самі.
      expect(find.textContaining('chat '), findsNothing);
      await _emit(tester, core, part(last.first, last.last));
      expect(find.textContaining('chat '), findsWidgets);
    });

    // Інваріант 15: рядок показує лише назву, хоч би що прислало ядро.
    testWidgets('a one-time message is only named', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(tester);
      await _emit(
        tester,
        core,
        const ChatsChanged(
          ChatList(
            first: 0,
            total: 1,
            loading: false,
            rows: <ChatRow>[
              ChatRow(
                chat: _chat,
                kind: ChatKind.person,
                title: 'Оля',
                content: Content.oneTime,
                text: 'hidden',
                date: 1,
              ),
            ],
          ),
        ),
      );
      expect(find.textContaining('hidden'), findsNothing);
      expect(find.text(_l10n.contentOneTime), findsOneWidget);
    });

    testWidgets('keeps its place behind a chat in a narrow window', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(tester, size: const Size(600, 700));
      await _emit(tester, core, part(0, 40));
      ScrollController scroll() => tester
          .widget<CustomScrollView>(find.byType(CustomScrollView).first)
          .controller!;
      scroll().jumpTo(640);
      await tester.pump();
      await tester.tap(find.text('chat 12'));
      await tester.pump();
      await tester.pump();
      expect(find.byType(ChatListView), findsNothing);
      await tester.tap(find.byTooltip(_l10n.actionBack));
      await tester.pump();
      await tester.pump();
      expect(find.byType(ChatListView), findsOneWidget);
      expect(scroll().offset, 640);
      await tester.pump(const Duration(seconds: 1));
    });

    testWidgets('the archive heading does not move what is below it', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(tester);
      await _emit(tester, core, part(0, 40));
      final Finder list = find.byType(CustomScrollView).first;
      final ScrollController scroll = tester
          .widget<CustomScrollView>(list)
          .controller!;
      scroll.jumpTo(scroll.position.maxScrollExtent * 0.6);
      await tester.pump();
      await _emit(tester, core, part(590, 40));
      final Finder row = find.text('chat 603');
      final double top = tester.getTopLeft(row).dy;
      expect(find.text(_l10n.chatArchive), findsNothing);
      await _emit(tester, core, part(490, 140));
      expect(tester.getTopLeft(row).dy, closeTo(top, 0.01));
      scroll.jumpTo(scroll.offset - 103 * _rowHeight);
      await tester.pump();
      expect(find.text(_l10n.chatArchive), findsOneWidget);
    });

    testWidgets('the keyboard opens the chat it stands on, even if moved', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(tester);
      ChatsChanged rows(List<int> chats) => ChatsChanged(
        ChatList(
          total: chats.length,
          loading: false,
          rows: <ChatRow>[for (final int chat in chats) _row(chat)],
        ),
      );
      await _emit(tester, core, rows(<int>[11, 12, 13]));
      await tester.tap(find.byTooltip(_l10n.sessionLock), buttons: 0);
      // Меню, пошук, замок і список.
      for (int n = 0; n < 4; n++) {
        await tester.sendKeyEvent(LogicalKeyboardKey.tab);
        await tester.pump();
      }
      await tester.sendKeyEvent(LogicalKeyboardKey.arrowDown);
      await tester.pump();
      core.commands.clear();
      await _emit(tester, core, rows(<int>[13, 11, 12]));
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await tester.pump();
      expect(core.take(), <String>['open 12 0']);
    });
  });

  testWidgets('a screen reader gets one node with everything', (
    WidgetTester tester,
  ) async {
    final SemanticsHandle handle = tester.ensureSemantics();
    final int date =
        DateTime(2026, 12, 22, 9, 5).millisecondsSinceEpoch ~/ 1000;
    await _open(
      tester,
      _history(
        HistoryPart.opened,
        <Message>[
          Message(
            id: 1,
            date: date,
            author: 'Петро',
            text: 'hello',
            reply: const Reply(id: 0, author: 'Хтось', text: 'q'),
          ),
          for (final (int id, Content? content) in <(int, Content?)>[
            (4, null),
            (5, Content.photo),
            (6, Content.oneTime),
          ])
            Message(
              id: id,
              date: date,
              text: 'r$id',
              reply: Reply(
                id: 1,
                author: 'Хтось',
                content: content,
                text: content == Content.oneTime ? 'hidden' : '',
              ),
            ),
          Message(id: 2, date: date, out: true, text: 'hi', edited: true),
          Message(id: 3, date: date, out: true, text: 'later'),
        ],
        start: true,
        end: true,
      ),
      info: _info(readOut: 2),
      // Вище вікно: інакше рядок із датою вже за верхнім краєм.
      size: const Size(1000, 800),
    );
    expect(find.text('22/12/2026'), findsOneWidget);
    expect(
      find.bySemanticsLabel('Петро, Reply to Хтось: q, hello, 09:05'),
      findsOneWidget,
    );
    expect(
      find.bySemanticsLabel('You, hi, 09:05, edited, Read'),
      findsOneWidget,
    );
    expect(find.bySemanticsLabel('You, later, 09:05, Sent'), findsOneWidget);
    expect(find.bySemanticsLabel('hello'), findsNothing);
    for (final String quote in <String>[
      _l10n.messageReplyMissing,
      _l10n.contentPhoto,
      _l10n.contentOneTime,
    ]) {
      expect(find.text(quote), findsOneWidget);
    }
    expect(find.textContaining('hidden'), findsNothing);
    handle.dispose();
  });

  for (final String locale in <String>['en', 'uk', 'ru']) {
    final AppLocalizations l10n = lookupAppLocalizations(Locale(locale));

    testWidgets('$locale: nothing overflows in a small window', (
      WidgetTester tester,
    ) async {
      tester.platformDispatcher.textScaleFactorTestValue = 2;
      addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
      final _Core core = await _open(
        tester,
        _history(
          HistoryPart.opened,
          <Message>[
            for (final Content content in Content.values)
              Message(
                id: content.index + 1,
                date: 1000000,
                author: 'щ' * 60,
                content: content,
                text: 'щ' * 60,
                detail: 'щ' * 60,
                reply: Reply(id: 1, author: 'щ' * 60),
                canRevoke: true,
                canDelete: true,
              ),
            const Message(
              id: -1,
              date: 1000000,
              out: true,
              edited: true,
              delivery: Delivery.failed,
              text: 'x',
            ),
          ],
          start: true,
          end: true,
        ),
        size: const Size(320, 240),
        locale: locale,
      );
      for (final ChatRefusal reason in ChatRefusal.values) {
        await _emit(tester, core, ChatRefused(_chat, reason));
      }
      await _emit(
        tester,
        core,
        const ChatRefused(_chat, ChatRefusal.tooMany, wait: Duration(hours: 9)),
      );
      expect(find.text(l10n.chatFailedTooManyWait('9:00:00')), findsOneWidget);
      await _wheel(tester, -5000);
      await _wheel(tester, 5000);
      await _emit(tester, core, _info(kind: ChatKind.group, canWrite: false));
      expect(find.text(l10n.chatReadOnly), findsOneWidget);
      await tester.tap(find.byTooltip(l10n.actionBack));
      await tester.pump();
      await _emit(
        tester,
        core,
        ChatsChanged(
          ChatList(
            total: 3,
            rows: <ChatRow>[
              ChatRow(
                chat: 1,
                kind: ChatKind.group,
                title: 'щ' * 60,
                author: 'щ' * 60,
                text: 'щ' * 60,
                date: 1,
                unread: 1234567,
                pinned: true,
              ),
              const ChatRow(
                chat: 2,
                kind: ChatKind.person,
                title: '',
                out: true,
                date: 1,
                content: Content.photo,
                marked: true,
                archived: true,
              ),
            ],
          ),
        ),
      );
      for (final String text in <String>[l10n.chatArchive, l10n.chatDeleted]) {
        expect(find.text(text, skipOffstage: false), findsOneWidget);
      }
    });
  }

  // Уся історія справжнім шляхом: фейкове ядро відповідає частинами й не одразу.
  testWidgets('a long chat is read to the start and answered', (
    WidgetTester tester,
  ) async {
    tester.view.devicePixelRatio = 1;
    tester.view.physicalSize = const Size(1000, 700);
    addTearDown(tester.view.reset);
    final FakeCoreClient core = FakeCoreClient(
      first: const SessionScreen(),
      stepDelay: const Duration(milliseconds: 20),
    );
    await tester.pumpWidget(KilogramApp(core: core));
    core.emit(const AccountChanged('Я'));
    for (int n = 0; n < 5; n++) {
      await tester.pump(const Duration(milliseconds: 50));
    }
    await tester.tap(find.text('Велика група'));
    for (int n = 0; n < 5; n++) {
      await tester.pump(const Duration(milliseconds: 50));
    }
    final ChatWindow window = tester
        .widget<ChatView>(find.byType(ChatView))
        .chat
        .window;
    expect(window.messages, isNotEmpty);
    int turns = 0;
    while (!(window.start && _at(1).evaluate().isNotEmpty)) {
      expect(turns++, lessThan(1500), reason: 'never reached the start');
      await _wheel(tester, -1200);
      await tester.pump(const Duration(milliseconds: 30));
      expect(
        window.messages.length,
        lessThanOrEqualTo(2 * ChatWindow.side + 1),
      );
    }
    await tester.enterText(_field, 'hello from the start');
    await _enter(tester);
    for (int n = 0; n < 10; n++) {
      await tester.pump(const Duration(milliseconds: 50));
    }
    expect(window.end, isTrue);
    expect(window.messages.last.id, 2501);
    expect(_at(2501), findsOneWidget);
    await tester.pumpWidget(const SizedBox());
    await tester.pump(const Duration(seconds: 1));
  });
}
