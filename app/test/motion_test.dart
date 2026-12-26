import 'package:flutter/gestures.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/app.dart';
import 'package:kilogram/src/core/bridge_scene.dart';
import 'package:kilogram/src/core/core_client.dart';
import 'package:kilogram/src/design/dressed.dart';
import 'package:kilogram/src/design/generated.dart';
import 'package:kilogram/src/design/look.dart';
import 'package:kilogram/src/design/parts/avatar.dart';
import 'package:kilogram/src/design/parts/badge.dart';
import 'package:kilogram/src/dev/fake_core_client.dart';
import 'package:kilogram/src/l10n/generated/app_localizations.dart';
import 'package:kilogram/src/motion/dust.dart';
import 'package:kilogram/src/motion/motion.dart';
import 'package:kilogram/src/motion/pop.dart';
import 'package:kilogram/src/motion/slide.dart';
import 'package:kilogram/src/motion/sparks.dart';
import 'package:kilogram/src/rust/api/scene.dart' as rust;
import 'package:kilogram/src/screens/chat_row_tile.dart';
import 'package:kilogram/src/screens/chat_status.dart';
import 'package:kilogram/src/screens/devices_view.dart';
import 'package:kilogram/src/screens/main_menu.dart';
import 'package:kilogram/src/screens/message_bubble.dart';
import 'package:kilogram/src/screens/message_list.dart';
import 'package:kilogram/src/screens/motion_panel.dart';
import 'package:kilogram/src/screens/notice_strip.dart';
import 'package:material_ui/material_ui.dart';

import 'support.dart';

const int _chat = 5;
const int _other = 6;
final AppLocalizations _l10n = lookupAppLocalizations(const Locale('en'));

class _Core extends FakeCoreClient {
  _Core() : super(first: const SessionScreen());

  final List<String> commands = <String>[];

  @override
  final HeardScene scene = HeardScene();
  @override
  final HeardTalk talk = HeardTalk();
  @override
  final HeardDuty duty = HeardDuty();

  @override
  void userActive() {}

  @override
  void showChats({
    required int first,
    required int count,
    ChatPlace place = ChatPlace.all,
  }) {}

  @override
  void openChat(int chat, {int at = 0}) => commands.add('open $chat');

  @override
  void closeChat() {}

  @override
  void loadHistory(int chat, {required int from, required bool newer}) {}

  @override
  void readChat(int chat, int id) {}

  @override
  void showPicture(
    int chat,
    int id, {
    required bool full,
    required int side,
    PictureNeed need = PictureNeed.seen,
  }) {}

  @override
  bool sendText(
    int chat,
    String text, {
    int topic = 0,
    ReplySpot reply = ReplySpot.none,
    List<Mark> marks = const <Mark>[],
    bool quiet = false,
  }) => true;
}

Message _message(
  int id, {
  bool out = false,
  String? text,
  Content content = Content.text,
  MessageMore more = const MessageMore(),
}) => Message(
  id: id,
  date: 1000000,
  out: out,
  text: text ?? 'm$id',
  content: content,
  more: more,
);

Future<void> _emit(WidgetTester tester, _Core core, CoreEvent event) async {
  core.emit(event);
  await tester.pump();
  await tester.pump();
}

ChatList _rows(List<ChatRow> rows) =>
    ChatList(total: rows.length, loading: false, rows: rows);

Future<_Core> _show(
  WidgetTester tester, {
  List<ChatRow>? rows,
  MotionOff? off,
}) async {
  tester.view.devicePixelRatio = 1;
  tester.view.physicalSize = const Size(1000, 700);
  addTearDown(tester.view.reset);
  tester.platformDispatcher.localesTestValue = <Locale>[const Locale('en')];
  addTearDown(tester.platformDispatcher.clearLocalesTestValue);
  final _Core core = _Core();
  await tester.pumpWidget(KilogramApp(core: core));
  await tester.pump();
  if (off != null) {
    await _emit(tester, core, MotionChanged(off));
  }
  // Коло «з'єднуємось» крутилось би без кінця.
  await _emit(tester, core, const LinkChanged(LinkState.online));
  await _emit(tester, core, const AccountChanged('Я'));
  await _emit(
    tester,
    core,
    ChatsChanged(
      _rows(
        rows ??
            const <ChatRow>[
              ChatRow(chat: _chat, kind: ChatKind.person, title: 'Оля'),
              ChatRow(chat: _other, kind: ChatKind.person, title: 'Ян'),
            ],
      ),
    ),
  );
  return core;
}

Future<void> _openChat(
  WidgetTester tester,
  _Core core,
  List<Message> messages, {
  int chat = _chat,
  ChatKind kind = ChatKind.person,
  int unread = 0,
  int readIn = 0,
}) async {
  await tester.tap(_row(chat));
  await tester.pump();
  await _emit(
    tester,
    core,
    ChatChanged(
      ChatInfo(
        chat: chat,
        kind: kind,
        title: 'Оля',
        canWrite: true,
        unread: unread,
        readIn: readIn,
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

Finder _row(int chat) => find.byKey(ValueKey<int>(chat));

Finder _at(int id) => find.descendant(
  of: find.byType(MessageList),
  matching: find.byKey(ValueKey<int>(id)),
);

int _dust(WidgetTester tester) =>
    tester.widget<DustLayer>(find.byType(DustLayer)).dust.length;

/// Чи є десь на екрані шар із цим текстом: стерте тримали б саме шари.
int _layers(WidgetTester tester) {
  int count = 0;
  void walk(Layer? layer) {
    for (Layer? next = layer; next != null; next = next.nextSibling) {
      count++;
      if (next is ContainerLayer) {
        walk(next.firstChild);
      }
    }
  }

  walk(tester.binding.renderViews.first.debugLayer);
  return count;
}

void main() {
  setUp(() => moves(on: true));

  group('a deleted message', () {
    final List<Message> three = <Message>[
      _message(1),
      _message(2),
      _message(3),
    ];

    testWidgets('falls to dust and is gone within a second', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(tester);
      await _openChat(tester, core, three);
      await tester.pumpAndSettle();
      final int before = _layers(tester);
      await _emit(tester, core, const MessagesGone(_chat, <int>[2]));
      expect(find.text('m2'), findsNothing);
      expect(_dust(tester), 1);
      // Решта з'їжджається на своє місце, а не стрибає.
      await tester.pump(const Duration(milliseconds: 100));
      expect(_dust(tester), 1);
      await tester.pump(const Duration(milliseconds: 600));
      expect(_dust(tester), 0);
      await tester.pumpAndSettle();
      expect(_layers(tester), lessThanOrEqualTo(before));
    });

    testWidgets('is let go by the clock, not by frames', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(tester);
      await _openChat(tester, core, three);
      core.emit(const MessagesGone(_chat, <int>[2]));
      await tester.pump();
      expect(_dust(tester), 1);
      final Dust dust = tester.widget<DustLayer>(find.byType(DustLayer)).dust;
      // Вікно згорнули: кадрів більше немає, а стертий текст однаково мусить піти.
      await tester.binding.delayed(const Duration(milliseconds: 999));
      expect(dust.length, 0);
    });

    testWidgets('leaves nothing when the chat is closed or the core locks', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(tester);
      await _openChat(tester, core, three);
      await _emit(tester, core, const MessagesGone(_chat, <int>[2]));
      expect(_dust(tester), 1);
      await _emit(tester, core, const LockScreen());
      expect(find.byType(DustLayer), findsNothing);
      await tester.pumpAndSettle();
    });

    testWidgets('of a secret chat is not kept for a moment', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(
        tester,
        rows: const <ChatRow>[
          ChatRow(chat: _chat, kind: ChatKind.secret, title: 'Оля'),
        ],
      );
      await _openChat(tester, core, three, kind: ChatKind.secret);
      core.emit(const MessagesGone(_chat, <int>[2]));
      await tester.pump();
      expect(_dust(tester), 0);
    });

    testWidgets('that was to be seen once is not kept either', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(tester);
      await _openChat(tester, core, <Message>[
        _message(1),
        _message(2, text: '', content: Content.oneTime),
      ]);
      core.emit(const MessagesGone(_chat, <int>[2]));
      await tester.pump();
      expect(_dust(tester), 0);
    });

    for (final (String why, MotionOff off) in <(String, MotionOff)>[
      ('everything', const MotionOff(all: true)),
      ('the chats', const MotionOff(chat: true)),
    ]) {
      testWidgets('goes at once when $why must not move', (
        WidgetTester tester,
      ) async {
        final _Core core = await _show(tester, off: off);
        await _openChat(tester, core, three);
        core.emit(const MessagesGone(_chat, <int>[2]));
        await tester.pump();
        expect(_dust(tester), 0);
        expect(find.text('m2'), findsNothing);
        final int layers = _layers(tester);
        await tester.pump(const Duration(milliseconds: 50));
        expect(_layers(tester), layers);
      });
    }
  });

  group('the switch', () {
    testWidgets('a chat is in its place in the first frame', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(tester);
      await _openChat(tester, core, <Message>[_message(1)]);
      await tester.pumpAndSettle();
      final double top = tester.getTopLeft(_at(1)).dy;
      await _openChat(tester, core, <Message>[_message(1)], chat: _other);
      await tester.pumpAndSettle();
      await tester.tap(_row(_chat));
      await tester.pump();
      expect(find.text('m1'), findsOneWidget);
      expect(tester.getTopLeft(_at(1)).dy, closeTo(top, 0.5));
      expect(tester.hasRunningAnimations, isTrue);
      await tester.pumpAndSettle();
    });

    testWidgets('nothing is built anew while it moves', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(tester);
      await _openChat(tester, core, <Message>[
        for (int id = 1; id <= 40; id++) _message(id),
      ]);
      await tester.pumpAndSettle();
      await _openChat(tester, core, <Message>[
        for (int id = 100; id <= 140; id++) _message(id),
      ], chat: _other);
      await tester.pump(const Duration(milliseconds: 16));
      final List<String> built = <String>[];
      debugOnRebuildDirtyWidget = (Element element, _) =>
          built.add('${element.widget.runtimeType}');
      for (int frame = 0; frame < 8; frame++) {
        await tester.pump(const Duration(milliseconds: 16));
      }
      debugOnRebuildDirtyWidget = null;
      expect(built, isEmpty);
      await tester.pumpAndSettle();
    });

    testWidgets('a wave runs from any place of the row', (
      WidgetTester tester,
    ) async {
      await _show(tester);
      final Finder wave = find.descendant(
        of: _row(_chat),
        matching: find.byType(PressWave),
      );
      final TestGesture hand = await tester.startGesture(
        tester.getTopRight(wave) - const Offset(3, -3),
      );
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 50));
      expect(
        tester.renderObject(
          find.descendant(of: wave, matching: find.byType(CustomPaint)).first,
        ),
        paints..circle(),
      );
      await hand.up();
      await tester.pumpAndSettle();
    });

    testWidgets('nothing slides when the system asks for less motion', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(tester);
      await _emit(tester, core, const CalmChanged(calm: true));
      await _openChat(tester, core, <Message>[_message(1)]);
      await _openChat(tester, core, <Message>[_message(1)], chat: _other);
      await tester.pump(const Duration(milliseconds: 20));
      final int layers = _layers(tester);
      await tester.pump(const Duration(seconds: 1));
      expect(_layers(tester), layers);
    });

    Widget slide(Object id, {bool keeps = true}) => MaterialApp(
      builder: (BuildContext context, _) => MotionScope.over(
        context,
        motion: const Motion(),
        child: SlideSwitch(
          id: id,
          keeps: keeps,
          child: ColoredBox(
            color: Look.safe.light.color(ColorRole.windowBg),
            child: Text('$id'),
          ),
        ),
      ),
    );

    testWidgets('the old one is painted only while the new one comes', (
      WidgetTester tester,
    ) async {
      await tester.pumpWidget(slide('a'));
      final int before = _layers(tester);
      await tester.pumpWidget(slide('b'));
      await tester.pump();
      expect(_layers(tester), greaterThan(before));
      await tester.pumpAndSettle();
      expect(_layers(tester), before);
      // Секретний: на екрані лише новий.
      await tester.pumpWidget(slide('c', keeps: false));
      await tester.pumpAndSettle();
      await tester.pumpWidget(slide('d'));
      await tester.pump();
      final int alone = _layers(tester);
      await tester.pumpAndSettle();
      expect(alone, lessThanOrEqualTo(before + 2));
    });
  });

  group('who is online', () {
    final int now = DateTime.now().millisecondsSinceEpoch ~/ 1000;

    testWidgets('is seen in the header, and the word gets old by itself', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(tester);
      await _emit(
        tester,
        core,
        SceneChanged(
          PeopleSeen(<int, Seen>{_chat: Seen(PresenceKind.online, now + 300)}),
        ),
      );
      await _openChat(tester, core, <Message>[_message(1)]);
      expect(find.text(_l10n.presenceOnline), findsOneWidget);
      await _emit(
        tester,
        core,
        SceneChanged(
          PeopleSeen(<int, Seen>{_chat: Seen(PresenceKind.offline, now - 125)}),
        ),
      );
      expect(find.text(_l10n.presenceMinutes(2)), findsOneWidget);
      await _emit(
        tester,
        core,
        const SceneChanged(
          PeopleSeen(<int, Seen>{_chat: Seen(PresenceKind.recently)}),
        ),
      );
      expect(find.text(_l10n.presenceRecently), findsOneWidget);
      // «У мережі» з минулого вже не правда, хоч би нового слова й не було.
      await _emit(
        tester,
        core,
        SceneChanged(
          PeopleSeen(<int, Seen>{_chat: Seen(PresenceKind.online, now - 1)}),
        ),
      );
      expect(find.text(_l10n.presenceNow), findsOneWidget);
      await _emit(tester, core, const LockScreen());
    });
  });

  testWidgets('the menu shows the own photo', (WidgetTester tester) async {
    final _Core core = await _show(tester);
    await _emit(tester, core, const SceneChanged(MeKnown(9, 77)));
    await openMenu(tester, _l10n);
    final AvatarFace face = tester
        .widget<Avatar>(
          find.descendant(
            of: find.byType(MainMenu),
            matching: find.byType(Avatar),
          ),
        )
        .face;
    expect((face.chat, face.photo), (9, 77));
    await tester.pumpAndSettle();
  });

  test('a mark of danger is seen on any bubble', () {
    for (final Look look in <Look>[Look.safe.light, Look.safe.dark]) {
      for (final bool out in <bool>[false, true]) {
        final Tone tone = Tone(out: out);
        Color on(ColorRole ground) => look.seen(
          ColorRole.dangerFg,
          on: ground,
          or: ColorRole.bubbleDate,
          tone: tone,
        );
        final Color danger = look.color(ColorRole.dangerFg, tone);
        expect(on(ColorRole.bubbleBg), danger);
        // Бульбашка того самого кольору, що й напис на ній.
        expect(on(ColorRole.dangerFg), look.color(ColorRole.bubbleDate, tone));
      }
    }
  });

  group('the look of a chat', () {
    const Wall green = Wall(id: 4, colors: <int>[0x336633]);
    const Coat coat = Coat(accent: 0x112233, wall: green);
    const ChatTheme theme = ChatTheme(emoji: '🎄', light: coat, dark: coat);

    testWidgets('dresses the messages and nothing around them', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(tester);
      await _emit(
        tester,
        core,
        const SceneChanged(
          PeopleSeen(<int, Seen>{_chat: Seen(PresenceKind.recently)}),
        ),
      );
      await _openChat(tester, core, <Message>[_message(1)]);
      await _emit(
        tester,
        core,
        const SceneChanged(DressChanged(_chat, theme: theme)),
      );
      expect(
        WallScope.of(tester.element(find.byType(MessageBubble)))?.wall,
        same(green),
      );
      // Список, шапка й поле — в кольорах дизайну.
      expect(
        WallScope.of(tester.element(find.byType(ChatRowTile).first)),
        isNull,
      );
      expect(WallScope.of(tester.element(find.byType(ChatStatus))), isNull);
      await _emit(tester, core, const SceneChanged(DressChanged(_chat)));
      expect(
        WallScope.of(tester.element(find.byType(MessageBubble)))?.wall,
        isNull,
      );
      await tester.pumpAndSettle();
    });

    testWidgets('is chosen from what the server offers', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(tester);
      await _openChat(tester, core, <Message>[_message(1)]);
      await tester.pumpAndSettle();
      await tester.tap(find.byTooltip(_l10n.chatActions));
      await tester.pumpAndSettle();
      await tester.tap(find.text(_l10n.dressTitle));
      await tester.pump();
      await tester.pump(const Duration(seconds: 1));
      expect(core.scene.asked, contains('askOutfits()'));
      await _emit(
        tester,
        core,
        const SceneChanged(
          OutfitsChanged(themes: <ChatTheme>[theme], walls: <Wall>[green]),
        ),
      );
      core.scene.asked.clear();
      await tester.tap(find.bySemanticsLabel(_l10n.dressTheme('🎄')));
      await tester.tap(find.bySemanticsLabel(_l10n.dressWall(1)));
      expect(core.scene.asked, <String>[
        'wearTheme($_chat, 🎄)',
        'hangWall($_chat, 4, both: false)',
      ]);
      await tester.pumpAndSettle();
    });
  });

  testWidgets('a mention and a reaction stand next to the count', (
    WidgetTester tester,
  ) async {
    await _show(
      tester,
      rows: const <ChatRow>[
        ChatRow(
          chat: _chat,
          kind: ChatKind.group,
          title: 'Група',
          unread: 3,
          more: ChatRowMore(mentions: 1, reactions: 2),
        ),
      ],
    );
    expect(find.byType(StirBadge), findsNWidgets(2));
    expect(
      find.bySemanticsLabel(RegExp(RegExp.escape(_l10n.chatMentions(1)))),
      findsOneWidget,
    );
  });

  testWidgets('a stir is told as seen once', (WidgetTester tester) async {
    final _Core core = await _show(tester);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
    await _openChat(tester, core, <Message>[
      _message(1, more: const MessageMore(stirs: true)),
    ]);
    await tester.pump(const Duration(seconds: 1));
    expect(core.scene.asked, contains('sawStir($_chat, 1)'));
    await tester.pump(const Duration(seconds: 1));
    expect(
      core.scene.asked.where((String one) => one.startsWith('sawStir')),
      hasLength(1),
    );
  });

  testWidgets('the line stands under the last read message', (
    WidgetTester tester,
  ) async {
    final _Core core = await _show(tester);
    await _openChat(
      tester,
      core,
      <Message>[for (int id = 1; id <= 4; id++) _message(id)],
      unread: 2,
      readIn: 2,
    );
    final Finder line = find.text(_l10n.chatUnreadLine);
    expect(line, findsOneWidget);
    final double at = tester.getCenter(line).dy;
    expect(at, greaterThan(tester.getCenter(find.text('m2')).dy));
    expect(at, lessThan(tester.getCenter(find.text('m3')).dy));
    await tester.pumpAndSettle();
  });

  group('sparks', () {
    test('only a few emoji alone make a storm', () {
      expect(soleEmoji('🎉'), '🎉');
      expect(soleEmoji(' 👨‍👩‍👧‍👦🇺🇦 '), '👨‍👩‍👧‍👦');
      expect(soleEmoji('🎉🎉🎉🎉'), isNull);
      expect(soleEmoji('🎉 так'), isNull);
      expect(soleEmoji('12'), isNull);
      expect(soleEmoji(''), isNull);
    });

    for (final bool on in <bool>[true, false]) {
      testWidgets('a pressed emoji ${on ? 'flies' : 'stands still'}', (
        WidgetTester tester,
      ) async {
        final _Core core = await _show(tester, off: MotionOff(emoji: !on));
        await _openChat(tester, core, <Message>[_message(1, text: '🎉')]);
        await tester.pumpAndSettle();
        await tester.tap(
          find.descendant(
            of: find.byType(MessageBubble),
            matching: find.text('🎉'),
          ),
        );
        await tester.pump(const Duration(milliseconds: 20));
        await tester.pump(const Duration(milliseconds: 20));
        expect(tester.hasRunningAnimations, on);
        await tester.pump(const Duration(seconds: 3));
        await tester.pumpAndSettle();
        expect(tester.hasRunningAnimations, isFalse);
      });
    }
  });

  group('pinned chats', () {
    ChatRow pin(int chat) => ChatRow(
      chat: chat,
      kind: ChatKind.person,
      title: 'p$chat',
      pinned: true,
    );

    testWidgets('are moved by the mouse, and the core hears the order', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(
        tester,
        rows: <ChatRow>[
          pin(1),
          pin(2),
          pin(3),
          const ChatRow(chat: 4, kind: ChatKind.person, title: 'p4'),
        ],
      );
      core.talk.asked.clear();
      final double height =
          tester.getTopLeft(_row(2)).dy - tester.getTopLeft(_row(1)).dy;
      final TestGesture hand = await tester.startGesture(
        tester.getCenter(_row(1)),
        kind: PointerDeviceKind.mouse,
      );
      for (int i = 0; i < 10; i++) {
        await hand.moveBy(Offset(0, height / 5));
        await tester.pump(const Duration(milliseconds: 16));
      }
      await hand.up();
      await tester.pumpAndSettle();
      expect(core.talk.asked, hasLength(1));
      expect(core.talk.asked.single, contains('[2, 3, 1]'));
      double top(int chat) => tester.getTopLeft(_row(chat)).dy;
      expect(top(2), lessThan(top(3)));
      expect(top(3), lessThan(top(1)));
      expect(top(1), lessThan(top(4)));
      // Сервер промовчав: порядок знову той, що в ядра.
      await tester.pump(const Duration(seconds: 6));
      await tester.pumpAndSettle();
      expect(top(1), lessThan(top(2)));
    });

    testWidgets('stay while not all of them are known', (
      WidgetTester tester,
    ) async {
      final _Core core = await _show(tester);
      // Закріплених більше, ніж ядро дало рядків: не названі воно відкріпило б.
      await _emit(
        tester,
        core,
        ChatsChanged(
          ChatList(
            total: 60,
            loading: false,
            rows: <ChatRow>[for (int chat = 1; chat <= 9; chat++) pin(chat)],
          ),
        ),
      );
      core.talk.asked.clear();
      final TestGesture hand = await tester.startGesture(
        tester.getCenter(_row(1)),
        kind: PointerDeviceKind.mouse,
      );
      for (int i = 0; i < 10; i++) {
        await hand.moveBy(const Offset(0, 30));
        await tester.pump(const Duration(milliseconds: 16));
      }
      await hand.up();
      await tester.pumpAndSettle();
      expect(core.talk.asked, isEmpty);
      expect(
        tester.getTopLeft(_row(1)).dy,
        lessThan(tester.getTopLeft(_row(2)).dy),
      );
    });

    testWidgets('are found by the keyboard where they were put', (
      WidgetTester tester,
    ) async {
      await _show(tester, rows: <ChatRow>[pin(1), pin(2), pin(3)]);
      await tester.sendKeyEvent(LogicalKeyboardKey.arrowDown);
      await tester.sendKeyEvent(LogicalKeyboardKey.arrowUp);
      await tester.pump();
      int focused() => tester
          .widgetList<ChatRowTile>(find.byType(ChatRowTile))
          .singleWhere((ChatRowTile tile) => tile.focused)
          .row
          .chat;
      expect(focused(), 1);
      final TestGesture hand = await tester.startGesture(
        tester.getCenter(_row(1)),
        kind: PointerDeviceKind.mouse,
      );
      final double height =
          tester.getTopLeft(_row(2)).dy - tester.getTopLeft(_row(1)).dy;
      for (int i = 0; i < 10; i++) {
        await hand.moveBy(Offset(0, height / 5));
        await tester.pump(const Duration(milliseconds: 16));
      }
      await hand.up();
      await tester.pump(const Duration(milliseconds: 500));
      // Ядро ще не відповіло, а рамка й Enter — вже про той самий чат.
      expect(focused(), 1);
      await tester.sendKeyEvent(LogicalKeyboardKey.arrowUp);
      await tester.pump();
      expect(focused(), 3);
      await tester.pump(const Duration(seconds: 6));
      await tester.pumpAndSettle();
    });
  });

  testWidgets('what flickers ends as it was last asked', (
    WidgetTester tester,
  ) async {
    Future<void> show(bool visible) => tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: Builder(
          builder: (BuildContext context) => MotionScope.over(
            context,
            motion: const Motion(),
            child: Appearing(visible: visible, child: const Text('x')),
          ),
        ),
      ),
    );
    for (final bool last in <bool>[true, false]) {
      await show(last);
      await tester.pumpAndSettle();
      // Рух назад ще не встиг зрушити з місця.
      await show(!last);
      await show(last);
      await tester.pumpAndSettle();
      expect(find.text('x'), last ? findsOneWidget : findsNothing);
      if (last) {
        final FadeTransition fade = tester.widget(find.byType(FadeTransition));
        expect(fade.opacity.value, 1);
      }
    }
  });

  group('notices', () {
    Future<void> show(WidgetTester tester, List<Notice> notices) =>
        tester.pumpWidget(
          MaterialApp(
            localizationsDelegates: AppLocalizations.localizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            home: LookScope(
              look: Look.safe.light,
              child: Align(
                alignment: Alignment.topCenter,
                child: NoticeStrip(notices: notices, maxHeight: 300),
              ),
            ),
          ),
        );

    testWidgets('take little room, and what waits is counted', (
      WidgetTester tester,
    ) async {
      final String long = 'word ' * 120;
      bool closed = false;
      await show(tester, <Notice>[
        Notice(text: long, onClose: () => closed = true),
        const Notice(text: 'second'),
        const Notice(text: 'must', must: true),
        const Notice(text: 'fourth'),
      ]);
      expect(find.text('second'), findsNothing);
      expect(find.text('must'), findsOneWidget);
      expect(tester.getSize(find.text(long)).height, lessThan(50));
      await tester.tap(find.text(long));
      await tester.pumpAndSettle();
      expect(tester.getSize(find.text(long)).height, greaterThan(50));
      await tester.tap(find.text(_l10n.noticeMore(2)));
      await tester.pumpAndSettle();
      expect(find.text('second'), findsOneWidget);
      expect(find.text('fourth'), findsOneWidget);
      await tester.tap(find.byTooltip(_l10n.actionClose));
      expect(closed, isTrue);
    });

    testWidgets('a new login is never cut, and hidden danger shows', (
      WidgetTester tester,
    ) async {
      final String long = 'word ' * 120;
      await show(tester, <Notice>[
        Notice(text: long, urgent: true, must: true),
        const Notice(text: 'attempts', urgent: true),
      ]);
      expect(tester.getSize(find.text(long)).height, greaterThan(50));
      final Finder more = find.widgetWithText(TextButton, _l10n.noticeMore(1));
      final Color? colour = tester
          .widget<TextButton>(more)
          .style
          ?.foregroundColor
          ?.resolve(<WidgetState>{});
      expect(colour, Look.safe.light.color(ColorRole.dangerFg));
    });

    test('a long device name does not push out where the login is from', () {
      final String text = newLoginText(
        _l10n,
        Device(
          id: 9,
          name: 'x' * 128,
          place: 'Kyiv, Ukraine',
          address: '203.0.113.7',
        ),
      );
      expect(text, contains('Kyiv, Ukraine, 203.0.113.7, xxx'));
      expect(text, isNot(contains('x' * 41)));
    });
  });

  testWidgets('motion is turned off whole and by parts', (
    WidgetTester tester,
  ) async {
    final List<MotionOff> asked = <MotionOff>[];
    Future<void> show(Motion motion) => tester.pumpWidget(
      MaterialApp(
        localizationsDelegates: AppLocalizations.localizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        builder: (BuildContext context, Widget? child) =>
            MotionScope.over(context, motion: motion, child: child!),
        home: LookScope(
          look: Look.safe.light,
          child: SingleChildScrollView(
            child: Material(child: MotionPanel(onChanged: asked.add)),
          ),
        ),
      ),
    );
    await show(const Motion());
    await tester.tap(find.text(_l10n.motionStickers));
    expect(asked.removeLast(), const MotionOff(stickers: true));
    await tester.tap(find.text(_l10n.motionAll));
    expect(asked.removeLast(), const MotionOff(all: true));
    // Стоїть усе: частини нічого не міняють, а вибране в них не губиться.
    await show(const Motion(off: MotionOff(all: true, calls: true)));
    await tester.pumpAndSettle();
    await tester.tap(find.text(_l10n.motionChat));
    expect(asked, isEmpty);
    await tester.tap(find.text(_l10n.motionAll));
    expect(asked.removeLast(), const MotionOff(calls: true));
    await show(const Motion(calm: true));
    await tester.pumpAndSettle();
    expect(find.text(_l10n.motionCalm), findsOneWidget);
    await tester.tap(find.text(_l10n.motionAll));
    expect(asked, isEmpty);
  });

  test('the bridge says the same as the core', () {
    for (int bits = 0; bits < 32; bits++) {
      expect(motionBits(motionFrom(bits)), bits);
    }
    expect(motionFrom(2 | 16), const MotionOff(stickers: true, calls: true));
    expect(
      sceneEvent(const rust.SceneInfo(calm: true)),
      isA<CalmChanged>().having((CalmChanged e) => e.calm, 'calm', isTrue),
    );
    final CoreEvent? seen = sceneEvent(
      const rust.SceneInfo(
        presence: <rust.PresenceInfo>[
          rust.PresenceInfo(user: 7, kind: rust.PresenceKind.online, at: 9),
        ],
      ),
    );
    final Seen one = ((seen! as SceneChanged).news as PeopleSeen).seen[7]!;
    expect((one.kind, one.at), (PresenceKind.online, 9));
    final CoreEvent? dress = sceneEvent(
      const rust.SceneInfo(dress: rust.DressInfo(chat: 3, theirs: true)),
    );
    final DressChanged worn = (dress! as SceneChanged).news as DressChanged;
    expect((worn.chat, worn.isPlain, worn.theirs), (3, true, true));
    expect(sceneEvent(const rust.SceneInfo()), isNull);
  });
}
