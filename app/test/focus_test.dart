import 'dart:math' as math;

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/app.dart';
import 'package:kilogram/src/content/reactions.dart';
import 'package:kilogram/src/core/core_client.dart';
import 'package:kilogram/src/design/parts/service_pill.dart';
import 'package:kilogram/src/dev/fake_core_client.dart';
import 'package:kilogram/src/l10n/generated/app_localizations.dart';
import 'package:kilogram/src/motion/lift.dart';
import 'package:kilogram/src/motion/mover.dart';
import 'package:kilogram/src/screens/chat_list_view.dart';
import 'package:kilogram/src/screens/chat_view.dart';
import 'package:kilogram/src/screens/message_bubble.dart';
import 'package:kilogram/src/screens/message_list.dart';
import 'package:kilogram/src/screens/quote_bar.dart';
import 'package:kilogram/src/widgets/message_field.dart';
import 'package:kilogram/src/widgets/sheet_layer.dart';
import 'package:material_ui/material_ui.dart';

import 'support.dart';

const int _ann = 11;
const int _bob = 12;
const int _group = -13;
const Size _window = Size(1200, 900);

final AppLocalizations _l10n = lookupAppLocalizations(const Locale('en'));

class _Core extends FakeCoreClient {
  _Core() : super(first: const SessionScreen());

  @override
  final HeardTalk talk = HeardTalk();

  @override
  final HeardDuty duty = HeardDuty();

  final List<int> read = <int>[];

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
  void loadHistory(int chat, {required int from, required bool newer}) {}

  @override
  void readChat(int chat, int id) => read.add(id);

  @override
  void showPicture(
    int chat,
    int id, {
    required bool full,
    required int side,
    PictureNeed need = PictureNeed.seen,
  }) {}
}

Message _message(
  int id, {
  String? text,
  bool out = false,
  int album = 0,
  int was = 0,
  Media? media,
  MessageMore more = const MessageMore(),
  Delivery delivery = Delivery.sent,
}) => Message(
  id: id,
  was: was,
  date: 1000000 + id.abs(),
  text: text ?? (media == null ? 'text $id' : ''),
  content: media == null ? Content.text : Content.photo,
  media: media,
  album: album,
  out: out,
  canDelete: true,
  delivery: delivery,
  more: more,
);

const Media _photo = Media(
  width: 800,
  height: 600,
  size: 1000,
  picture: true,
  save: true,
  kind: MediaKind.picture,
);

List<Message> _range(int first, int last) => <Message>[
  for (int id = first; id <= last; id++) _message(id, out: id.isEven),
];

/// Вище за будь-яке вікно.
final Message _tall = _message(
  1,
  text: <String>[for (int n = 1; n <= 120; n++) 'line $n'].join('\n'),
);

Future<void> _settle(WidgetTester tester) async {
  await tester.pump();
  await tester.pump();
  await tester.pump(const Duration(milliseconds: 400));
}

Future<void> _emit(WidgetTester tester, _Core core, CoreEvent event) async {
  core.emit(event);
  await tester.pump();
  await tester.pump();
}

ChatInfo _info(
  int chat, {
  ChatKind? kind,
  int readIn = 1000,
  bool isProtected = false,
}) => ChatInfo(
  protected: isProtected,
  chat: chat,
  kind: kind ?? (chat < 0 ? ChatKind.group : ChatKind.person),
  title: 'Chat $chat',
  readIn: readIn,
  secret: kind == ChatKind.secret
      ? const SecretInfo(stage: SecretStage.open)
      : null,
);

Finder _inList(int chat) => find.descendant(
  of: find.byType(ChatListView),
  matching: find.byKey(ValueKey<int>(chat)),
);

Future<_Core> _open(
  WidgetTester tester, {
  int chat = _ann,
  ChatKind? kind,
  List<Message>? messages,
  int readIn = 1000,
  bool isProtected = false,
  Size size = _window,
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
  await _emit(
    tester,
    core,
    ChatsChanged(
      ChatList(
        total: 3,
        loading: false,
        rows: <ChatRow>[
          for (final int one in <int>[_ann, _bob, _group])
            ChatRow(
              chat: one,
              kind: one == chat && kind != null
                  ? kind
                  : one < 0
                  ? ChatKind.group
                  : ChatKind.person,
              title: 'Chat $one',
              date: 1,
            ),
        ],
      ),
    ),
  );
  await tester.tap(_inList(chat));
  await tester.pump();
  await _emit(
    tester,
    core,
    ChatChanged(
      _info(chat, kind: kind, readIn: readIn, isProtected: isProtected),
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
        messages: messages ?? _range(1, 5),
      ),
    ),
  );
  await _settle(tester);
  core.duty.take();
  core.talk.take();
  return core;
}

Finder _at(int id) => find.descendant(
  of: find.byType(MessageList),
  matching: find.byKey(ValueKey<int>(id)),
);

/// Текст рядка: сам рядок ширший за бульбашку.
Finder _words(String text) =>
    find.descendant(of: find.byType(MessageList), matching: _text(text));

Finder _text(String text) => find.textContaining(text, findRichText: true);

final Finder _layer = find.byType(Lift);
final Finder _lifted = find.descendant(
  of: _layer,
  matching: find.byType(MessageBubble),
);
final Finder _marks = find.descendant(
  of: _layer,
  matching: find.byType(ReactionFace),
);

/// Чи малює список рядок, що починається з [id].
bool _isShown(WidgetTester tester, int id) => !tester
    .renderObject<RenderMovingRow>(
      find.ancestor(of: _at(id), matching: find.byType(MovingRow)).first,
    )
    .isAbsent;

/// Тримає мишею; відпускає, коли шар уже є.
Future<void> _hold(WidgetTester tester, Finder target) async {
  final TestGesture mouse = await tester.startGesture(
    tester.getCenter(target),
    kind: PointerDeviceKind.mouse,
  );
  await tester.pump(kLongPressTimeout + const Duration(milliseconds: 20));
  await mouse.up();
  await _settle(tester);
}

List<String> _items(WidgetTester tester) => <String>[
  for (final MenuItemButton item in tester.widgetList<MenuItemButton>(
    find.byType(MenuItemButton),
  ))
    (item.child! as Text).data!,
];

Future<void> _choose(WidgetTester tester, String item) async {
  await tester.tap(find.widgetWithText(MenuItemButton, item));
  await tester.pump();
}

Future<void> _escape(WidgetTester tester) async {
  await tester.sendKeyEvent(LogicalKeyboardKey.escape);
  await _settle(tester);
}

ReactionChoice _choice(int id, List<String> marks, {int chat = _ann}) =>
    ReactionChoice(
      chat: chat,
      id: id,
      limit: 1,
      marks: <ReactionMark>[
        for (final String mark in marks) ReactionMark.emoji(mark),
      ],
    );

bool _typing(WidgetTester tester) => tester
    .widget<EditableText>(
      find.descendant(
        of: find.byType(MessageField),
        matching: find.byType(EditableText),
      ),
    )
    .focusNode
    .hasFocus;

void main() {
  setUp(() {
    TestWidgetsFlutterBinding.ensureInitialized()
        .handleAppLifecycleStateChanged(AppLifecycleState.resumed);
    // Решта тестів іде без руху; тут він — частина того, що перевіряємо.
    moves(on: true);
  });

  testWidgets('holding lifts the message with the menu of the right button', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester);
    await tester.tapAt(
      tester.getCenter(_words('text 3')),
      buttons: kSecondaryMouseButton,
    );
    await _settle(tester);
    expect(_layer, findsNothing);
    final List<String> menu = _items(tester);
    expect(menu, contains(_l10n.messageReply));
    await _escape(tester);
    expect(core.duty.take(), isEmpty);

    await _hold(tester, _words('text 3'));
    expect(_lifted, findsOneWidget);
    expect(tester.widget<MessageBubble>(_lifted).message.id, 3);
    expect(_items(tester), menu);
    expect(find.byType(BackdropFilter), findsNothing);
    expect(core.duty.take(), <String>['askReactions($_ann, 3)']);
    // Під шаром рядок лише тримає місце: інакше довкола чіткого стояла б його тінь.
    expect(_isShown(tester, 3), isFalse);
    await _escape(tester);
    expect(_layer, findsNothing);
    expect(_isShown(tester, 3), isTrue);
  });

  testWidgets('the keyboard opens the usual menu', (WidgetTester tester) async {
    await _open(tester);
    await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
    await tester.sendKeyEvent(LogicalKeyboardKey.tab);
    await tester.sendKeyEvent(LogicalKeyboardKey.tab);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowUp);
    await tester.pump();
    final FocusNode? list = FocusManager.instance.primaryFocus;
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await _settle(tester);
    expect(_items(tester), contains(_l10n.messageReply));
    expect(_layer, findsNothing);
    await _escape(tester);
    expect(FocusManager.instance.primaryFocus, list);

    // Затиснули пальцем, коли клавіатура стояла у списку: туди вона й вернеться.
    await tester.longPress(_words('text 4'));
    await _settle(tester);
    expect(_layer, findsOneWidget);
    expect(FocusManager.instance.primaryFocus, isNot(list));
    await _escape(tester);
    expect(FocusManager.instance.primaryFocus, list);

    // Дія, що ставить питання, клавіш не віддає.
    await tester.longPress(_words('text 4'));
    await _settle(tester);
    await _choose(tester, _l10n.messageDelete);
    await _settle(tester);
    expect(FocusManager.instance.primaryFocus, isNot(list));
    await _escape(tester);

    // І вибір кількох теж: далі Delete і Ctrl+C — про вибране.
    list!.requestFocus();
    await tester.pump();
    await tester.longPress(_words('text 4'));
    await _settle(tester);
    await _choose(tester, _l10n.actSelect);
    await _settle(tester);
    expect(find.text(_l10n.actPicked(1)), findsOneWidget);
    expect(FocusManager.instance.primaryFocus, isNot(list));
    await _escape(tester);
    expect(find.text(_l10n.actPicked(1)), findsNothing);

    // А дія, якій потрібне поле, веде туди.
    await tester.longPress(_words('text 4'));
    await _settle(tester);
    await _choose(tester, _l10n.messageReply);
    await _settle(tester);
    expect(_typing(tester), isTrue);
  });

  testWidgets('a click aside and Esc close it and bring the focus back', (
    WidgetTester tester,
  ) async {
    await _open(tester);
    expect(_typing(tester), isTrue);
    for (final int buttons in <int>[kPrimaryButton, kSecondaryButton]) {
      await _hold(tester, _words('text 3'));
      expect(_typing(tester), isFalse);
      await tester.tapAt(const Offset(700, 860), buttons: buttons);
      await _settle(tester);
      expect(_layer, findsNothing);
      expect(_items(tester), isEmpty);
      expect(_typing(tester), isTrue);
    }
    await _hold(tester, _words('text 3'));
    // Саме повідомлення — не «повз».
    await tester.tap(_lifted, warnIfMissed: false);
    await _settle(tester);
    expect(_layer, findsNothing, reason: 'центр рядка — повз бульбашку');
    await _hold(tester, _words('text 3'));
    await tester.tap(
      find.descendant(of: _layer, matching: _text('text 3')),
      warnIfMissed: false,
    );
    await _settle(tester);
    expect(_layer, findsOneWidget);
    await _escape(tester);
    expect(_layer, findsNothing);
    expect(_typing(tester), isTrue);
  });

  testWidgets('reactions have their place before the core answers', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester);
    await _hold(tester, _words('text 3'));
    expect(_marks, findsNothing);
    final Rect menu = tester.getRect(
      find.widgetWithText(MenuItemButton, _l10n.messageReply),
    );
    final Rect bubble = tester.getRect(_lifted);
    // Чужа відповідь — ні до чого.
    await _emit(tester, core, DutyChanged(_choice(2, <String>['👍'])));
    await _settle(tester);
    expect(_marks, findsNothing);
    await _emit(
      tester,
      core,
      DutyChanged(_choice(3, <String>['👍', '🔥', '🎉'])),
    );
    await _settle(tester);
    expect(_marks, findsNWidgets(3));
    expect(
      tester.getRect(find.widgetWithText(MenuItemButton, _l10n.messageReply)),
      menu,
    );
    expect(tester.getRect(_lifted), bubble);
    expect(tester.getBottomLeft(_marks.first).dy, lessThan(bubble.top));
    core.duty.take();
    await tester.tap(_marks.at(1));
    await _settle(tester);
    expect(core.duty.take(), <String>['setReaction($_ann, 3, 🔥, on: true)']);
    expect(_layer, findsNothing);
    expect(find.byType(SheetLayer), findsNothing);
    await tester.pump(const Duration(seconds: 4));

    await _hold(tester, _words('text 3'));
    await _emit(tester, core, DutyChanged(_choice(3, <String>[])));
    await _settle(tester);
    expect(_marks, findsNothing);
    await _escape(tester);
  });

  testWidgets('what does not fit is one button away', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(
      tester,
      messages: <Message>[
        _message(
          1,
          more: const MessageMore(
            reactions: <Reaction>[
              Reaction(ReactionMark.emoji('19'), count: 1, mine: true),
            ],
          ),
        ),
      ],
    );
    await _hold(tester, _words('text 1'));
    await _emit(
      tester,
      core,
      DutyChanged(_choice(1, <String>[for (int n = 0; n < 20; n++) '$n'])),
    );
    await _settle(tester);
    // Своя — перша, хоч у переліку вона й остання.
    final List<ReactionFace> shown = tester
        .widgetList<ReactionFace>(
          find.descendant(
            of: _layer,
            matching: find.byWidgetPredicate(
              (Widget one) => one is ReactionFace && one.style.fontSize! > 14,
            ),
          ),
        )
        .toList();
    expect(shown.length, inInclusiveRange(4, 8));
    expect(shown.first.mark.emoji, '19');
    core.duty.take();
    await tester.tap(find.byTooltip(_l10n.dutyReact));
    await _settle(tester);
    expect(_layer, findsNothing);
    expect(find.byType(SheetLayer), findsOneWidget);
    expect(core.duty.take(), <String>['askReactions($_ann, 1)']);
  });

  testWidgets('a secret chat and an unsent message have no reactions', (
    WidgetTester tester,
  ) async {
    _Core core = await _open(tester, kind: ChatKind.secret);
    await _hold(tester, _words('text 3'));
    expect(_lifted, findsOneWidget);
    expect(core.duty.take(), isEmpty);
    expect(tester.widget<Lift>(_layer).above, isNull);
    await _escape(tester);
    await tester.pumpWidget(const SizedBox.shrink());

    core = await _open(
      tester,
      messages: <Message>[
        _message(1),
        _message(-1, out: true, delivery: Delivery.pending),
      ],
    );
    await _hold(tester, _words('text -1'));
    expect(core.duty.take(), isEmpty);
    // Дійшло: те саме повідомлення, лише з номером.
    await _emit(
      tester,
      core,
      MessagesChanged(_ann, <Message>[
        _message(2, was: -1, out: true, text: 'text -1'),
      ]),
    );
    await _settle(tester);
    expect(tester.widget<MessageBubble>(_lifted).message.id, 2);
    await _escape(tester);
    expect(_layer, findsNothing);
  });

  testWidgets('dragging still picks the text', (WidgetTester tester) async {
    await _open(
      tester,
      messages: <Message>[_message(1, text: 'a rather long line of words')],
    );
    final Rect words = tester.getRect(_words('a rather long'));
    final TestGesture mouse = await tester.startGesture(
      words.centerLeft + const Offset(2, 0),
      kind: PointerDeviceKind.mouse,
    );
    await tester.pump(const Duration(milliseconds: 120));
    await mouse.moveBy(const Offset(30, 0));
    await mouse.moveBy(const Offset(30, 0));
    // Веде поволі: тримати довго — ще не затискати на місці.
    await tester.pump(kLongPressTimeout * 2);
    await mouse.up();
    await _settle(tester);
    expect(_layer, findsNothing);
    await tester.tapAt(words.center, buttons: kSecondaryMouseButton);
    await _settle(tester);
    expect(_items(tester).first, _l10n.actCopySelected);
    await _escape(tester);
    // Клац без руху фокуса не відкриває.
    await tester.tapAt(words.center, kind: PointerDeviceKind.mouse);
    await _settle(tester);
    expect(_layer, findsNothing);
  });

  testWidgets('a message edited meanwhile gets its new place', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester, size: const Size(1000, 480));
    await _hold(tester, _words('text 3'));
    final double before = tester.getSize(_lifted).height;
    await _emit(
      tester,
      core,
      MessagesChanged(_ann, <Message>[
        _message(3, text: 'text 3\nand\nmore\nof\nit\nall'),
      ]),
    );
    await _settle(tester);
    expect(tester.getSize(_lifted).height, greaterThan(before + 60));
    // Клац у нове внизу — все ще в повідомлення.
    final Rect bubble = tester.getRect(
      find.descendant(of: _layer, matching: _text('and')),
    );
    final Rect view = tester.getRect(
      find
          .ancestor(of: _lifted, matching: find.byType(SingleChildScrollView))
          .first,
    );
    expect(view.height, greaterThan(before + 20));
    await tester.tapAt(
      Offset(bubble.left + 4, math.min(bubble.bottom, view.bottom) - 4),
    );
    await _settle(tester);
    expect(_layer, findsOneWidget);
    await _escape(tester);
    expect(_layer, findsNothing);
  });

  testWidgets('the lifted copy takes no keys', (WidgetTester tester) async {
    await _open(
      tester,
      isProtected: true,
      messages: const <Message>[
        Message(id: 1, date: 1000001, content: Content.guardAsked),
      ],
    );
    final Finder allow = find.descendant(
      of: _at(1),
      matching: find.widgetWithText(TextButton, _l10n.dutyGuardAllow),
    );
    await _hold(
      tester,
      find.descendant(of: _at(1), matching: find.byType(ServicePill)),
    );
    // У бульбашці є кнопки, але її копію лише видно.
    expect(allow, findsOneWidget);
    expect(_layer, findsOneWidget);
    for (int n = 0; n < 12; n++) {
      await tester.sendKeyEvent(LogicalKeyboardKey.tab);
      await tester.pump();
      final BuildContext at = FocusManager.instance.primaryFocus!.context!;
      expect(at.findAncestorWidgetOfExactType<MessageBubble>(), isNull);
    }
    await _escape(tester);
  });

  testWidgets('choosing several messages leaves holding alone', (
    WidgetTester tester,
  ) async {
    await _open(tester);
    await _hold(tester, _words('text 3'));
    await _choose(tester, _l10n.actSelect);
    await _settle(tester);
    expect(_layer, findsNothing);
    expect(find.text(_l10n.actPicked(1)), findsOneWidget);
    await _hold(tester, _words('text 4'));
    expect(_layer, findsNothing);
  });

  testWidgets('a message taller than the window scrolls to its end', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(
      tester,
      messages: <Message>[_tall, _message(2)],
    );
    await tester.sendEventToBinding(
      PointerScrollEvent(
        position: tester.getCenter(find.byType(MessageList)),
        scrollDelta: const Offset(0, -900),
      ),
    );
    await _settle(tester);
    final double before = tester.getTopLeft(_words('line 1')).dy;
    await tester.longPressAt(
      tester.getCenter(find.byType(MessageList)) +
          Offset(
            tester.getTopLeft(_words('line 1')).dx -
                tester.getCenter(find.byType(MessageList)).dx +
                10,
            0,
          ),
    );
    await _settle(tester);
    await _emit(tester, core, DutyChanged(_choice(1, <String>['👍'])));
    await _settle(tester);
    final Finder copy = find.descendant(of: _layer, matching: _text('line 1'));
    // Читане лишилось на місці.
    expect(tester.getTopLeft(copy).dy, moreOrLessEquals(before, epsilon: 1));
    final Rect view = tester.getRect(
      find
          .ancestor(of: _lifted, matching: find.byType(SingleChildScrollView))
          .first,
    );
    final Rect menu = tester.getRect(
      find.widgetWithText(MenuItemButton, _l10n.messageReply),
    );
    final Rect mark = tester.getRect(_marks);
    expect(mark.top, greaterThanOrEqualTo(0));
    expect(view.top, greaterThanOrEqualTo(mark.bottom));
    expect(menu.top, greaterThanOrEqualTo(view.bottom));
    expect(menu.bottom, lessThanOrEqualTo(_window.height));
    expect(view.height, greaterThan(300));
    for (int n = 0; n < 20; n++) {
      await tester.sendEventToBinding(
        PointerScrollEvent(
          position: const Offset(500, 20),
          scrollDelta: const Offset(0, 300),
        ),
      );
    }
    await _settle(tester);
    expect(
      tester.getBottomLeft(_lifted).dy,
      moreOrLessEquals(view.bottom, epsilon: 1),
    );
    for (int n = 0; n < 20; n++) {
      await tester.sendKeyEvent(LogicalKeyboardKey.pageUp);
    }
    await _settle(tester);
    expect(
      tester.getTopLeft(_lifted).dy,
      moreOrLessEquals(view.top, epsilon: 1),
    );
    await _escape(tester);
    expect(_layer, findsNothing);
  });

  for (final Size size in const <Size>[
    _window,
    Size(1000, 480),
    Size(420, 700),
  ]) {
    testWidgets('all of it is in a window of $size', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        messages: _range(1, 40),
        size: size,
      );
      for (final int id in <int>[40, 36, 39]) {
        final Finder row = _words('text $id');
        await _hold(tester, row);
        await _emit(
          tester,
          core,
          DutyChanged(_choice(id, <String>[for (int n = 0; n < 9; n++) '$n'])),
        );
        await _settle(tester);
        final Rect whole = Offset.zero & size;
        for (final Finder part in <Finder>[
          _lifted,
          _marks.first,
          _marks.last,
          find
              .ancestor(
                of: find.byType(MenuItemButton).first,
                matching: find.byType(Material),
              )
              .last,
        ]) {
          final Rect rect = tester.getRect(part);
          expect(
            whole.contains(rect.topLeft) &&
                whole.contains(rect.bottomRight - const Offset(1, 1)),
            isTrue,
            reason: '$id: $rect',
          );
        }
        expect(tester.takeException(), isNull);
        await _escape(tester);
      }
    });
  }

  testWidgets('an album rises whole, the menu is about the part', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(
      tester,
      messages: <Message>[
        for (int id = 1; id <= 3; id++) _message(id, album: 7, media: _photo),
      ],
    );
    final Rect album = tester.getRect(_at(1));
    await _hold(tester, _at(1));
    // Рядок ширший за альбом, тож тиснемо в самі фото: перше — вгорі ліворуч.
    await _escape(tester);
    final TestGesture mouse = await tester.startGesture(
      album.bottomLeft + const Offset(60, -30),
      kind: PointerDeviceKind.mouse,
    );
    await tester.pump(kLongPressTimeout + const Duration(milliseconds: 20));
    await mouse.up();
    await _settle(tester);
    final MessageBubble bubble = tester.widget<MessageBubble>(_lifted);
    expect(bubble.album, hasLength(3));
    final int part = bubble.album.singleWhere((one) => one.selected).message.id;
    expect(part, isNot(1));
    // Реакція на альбом одна, і стоїть вона на першому.
    expect(core.duty.take().last, 'askReactions($_ann, 1)');
    expect(_isShown(tester, 1), isFalse);
    // Перше стерли — альбом той самий, а рядок у списку вже інший.
    await _emit(tester, core, const MessagesGone(_ann, <int>[1]));
    await tester.pump();
    expect(tester.widget<MessageBubble>(_lifted).album, hasLength(2));
    expect(_isShown(tester, 2), isFalse);
    // Реакція на альбом тепер стоїть на другому.
    expect(core.duty.take(), <String>['askReactions($_ann, 2)']);
    await _emit(tester, core, DutyChanged(_choice(2, <String>['👍'])));
    await _settle(tester);
    expect(_marks, findsOneWidget);
    await _choose(tester, _l10n.messageDelete);
    await _settle(tester);
    expect(_layer, findsNothing);
    await tester.tap(find.text(_l10n.messageDeleteForMe));
    await _settle(tester);
  });

  group('goes at once', () {
    testWidgets('with the message', (WidgetTester tester) async {
      for (final ChatKind kind in <ChatKind>[
        ChatKind.person,
        ChatKind.secret,
      ]) {
        final _Core core = await _open(tester, kind: kind);
        await _hold(tester, _words('text 3'));
        core.emit(const MessagesGone(_ann, <int>[3]));
        await tester.pump();
        expect(_layer, findsNothing);
        expect(_text('text 3'), findsNothing);
        await _settle(tester);
        expect(_typing(tester), isTrue);

        // І тоді, коли шар уже закривається.
        await _hold(tester, _words('text 4'));
        await tester.sendKeyEvent(LogicalKeyboardKey.escape);
        await tester.pump();
        await tester.pump(const Duration(milliseconds: 40));
        expect(_layer, findsOneWidget);
        core.emit(const MessagesGone(_ann, <int>[4]));
        await tester.pump();
        expect(_layer, findsNothing);
        await _settle(tester);
        await tester.pumpWidget(const SizedBox.shrink());
      }
    });

    testWidgets('with the chat', (WidgetTester tester) async {
      final _Core core = await _open(tester);
      await _hold(tester, _words('text 3'));
      core.emit(const NoteOpened(_bob));
      await tester.pump();
      expect(tester.widget<ChatView>(find.byType(ChatView)).chat.chat, _bob);
      expect(_layer, findsNothing);
      await _settle(tester);
      expect(tester.takeException(), isNull);
    });

    testWidgets('with the size of the window', (WidgetTester tester) async {
      await _open(tester);
      await _hold(tester, _words('text 3'));
      tester.view.physicalSize = const Size(1100, 800);
      await tester.pump();
      await tester.pump();
      expect(_layer, findsNothing);
      await _settle(tester);
      expect(_typing(tester), isTrue);
      // Чат більше не накрито: затиснути можна знову.
      await _hold(tester, _words('text 3'));
      expect(_layer, findsOneWidget);
    });
  });

  testWidgets('what comes under the haze is not read', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester, readIn: 5);
    core.read.clear();
    await _hold(tester, _words('text 3'));
    await _emit(tester, core, MessagesChanged(_ann, <Message>[_message(7)]));
    await tester.pump(const Duration(seconds: 2));
    expect(core.read, isEmpty);
    expect(_layer, findsOneWidget);
    await _escape(tester);
    await tester.pump(const Duration(seconds: 2));
    expect(core.read, <int>[7]);
  });

  testWidgets('starts where the message stood and needs no motion', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester, messages: _range(1, 40));
    final Finder row = _words('text 40');
    final Rect stood = tester.getRect(_at(40));
    final TestGesture mouse = await tester.startGesture(
      tester.getCenter(row),
      kind: PointerDeviceKind.mouse,
    );
    await tester.pump(kLongPressTimeout + const Duration(milliseconds: 20));
    await mouse.up();
    await tester.pump();
    expect(_layer, findsOneWidget);
    // Розкладено вже начисто: меню під останнім повідомленням інакше не влізло б.
    expect(tester.getRect(_lifted).bottom, lessThan(stood.top));
    final double begun = tester.widget<Haze>(find.byType(Haze)).place.value;
    expect(begun, lessThan(0.2));
    await _settle(tester);
    await _escape(tester);

    await _emit(tester, core, const MotionChanged(MotionOff(chat: true)));
    final TestGesture still = await tester.startGesture(
      tester.getCenter(row),
      kind: PointerDeviceKind.mouse,
    );
    await tester.pump(kLongPressTimeout + const Duration(milliseconds: 20));
    await still.up();
    await tester.pump();
    expect(tester.widget<Haze>(find.byType(Haze)).place.value, 1);
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pump();
    expect(_layer, findsNothing);
  });

  testWidgets('an action does its work and takes the focus where it needs', (
    WidgetTester tester,
  ) async {
    await _open(tester);
    await _hold(tester, _words('text 3'));
    await _choose(tester, _l10n.messageReply);
    await _settle(tester);
    expect(_layer, findsNothing);
    expect(find.byType(QuoteBar), findsOneWidget);
    expect(_typing(tester), isTrue);
    // З клавіатури теж: перша дія вже у фокусі, а стрілка веде до наступної.
    await _hold(tester, _words('text 4'));
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowDown);
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowUp);
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await _settle(tester);
    expect(_layer, findsNothing);
    expect(_typing(tester), isTrue);
  });
}
