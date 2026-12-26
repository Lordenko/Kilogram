import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/app.dart';
import 'package:kilogram/src/chats/chats.dart';
import 'package:kilogram/src/chats/films.dart';
import 'package:kilogram/src/chats/library.dart';
import 'package:kilogram/src/content/emoji.dart';
import 'package:kilogram/src/content/emoji_list.dart';
import 'package:kilogram/src/content/emoji_names.dart';
import 'package:kilogram/src/core/core_client.dart';
import 'package:kilogram/src/dev/fake_core_client.dart';
import 'package:kilogram/src/l10n/generated/app_localizations.dart';
import 'package:kilogram/src/screens/stock_grid.dart';
import 'package:kilogram/src/screens/stock_panel.dart';
import 'package:kilogram/src/widgets/message_field.dart';
import 'package:kilogram/src/widgets/search_field.dart';
import 'package:material_ui/material_ui.dart';

import 'support.dart';

const int _chat = 5;
final AppLocalizations _l10n = lookupAppLocalizations(const Locale('en'));

class _Panel implements PanelClient {
  final List<String> said = <String>[];

  List<String> take() {
    final List<String> taken = said.toList();
    said.clear();
    return taken;
  }

  @override
  void show(PanelTab tab) => said.add('show ${tab.name}');

  @override
  void showSet(int id) => said.add('set $id');

  @override
  void showSetOf(int chat, int id) => said.add('set of $chat/$id');

  @override
  bool find(PanelTab tab, String text, {bool more = false}) {
    said.add('find ${tab.name} "$text"${more ? ' more' : ''}');
    return true;
  }

  @override
  void keep(KeepWhat what, int chat, int id, {required bool on}) => said.add(
    'keep ${what.name} ${chat == libraryChat ? '' : '$chat/'}$id $on',
  );

  @override
  void post(
    int chat,
    int doc, {
    int topic = 0,
    ReplySpot reply = ReplySpot.none,
    bool quiet = false,
  }) => said.add(
    'post $chat/$doc ${reply.id}${reply.len == 0 ? '' : ' +${reply.start}/${reply.len}'}${quiet ? ' quiet' : ''}',
  );

  @override
  void askEmoji(List<int> ids) => said.add('emoji $ids');

  @override
  void pastePicture() => said.add('paste');

  @override
  void used(List<Glyph> glyphs) => said.add(
    'used ${<Object>[for (final Glyph glyph in glyphs) switch (glyph) {
        TextGlyph(:final String text) => text,
        CustomGlyph(:final int id) => id,
      }]}',
  );
}

class _Core extends FakeCoreClient {
  _Core() : super(first: const SessionScreen());

  @override
  final _Panel panel = _Panel();

  /// Чого просили для документів панелі.
  final List<String> asked = <String>[];
  final List<String> sent = <String>[];
  List<Mark> marks = const <Mark>[];

  @override
  bool sendText(
    int chat,
    String text, {
    int topic = 0,
    ReplySpot reply = ReplySpot.none,
    List<Mark> marks = const <Mark>[],
    bool quiet = false,
  }) {
    sent.add('$text${quiet ? ' quiet' : ''}');
    this.marks = marks;
    return true;
  }

  @override
  void showPicture(
    int chat,
    int id, {
    required bool full,
    required int side,
    PictureNeed need = PictureNeed.seen,
  }) {
    if (chat == libraryChat) {
      asked.add('$id${need == PictureNeed.tapped ? ' tapped' : ''}');
    }
  }

  @override
  int? playSticker(
    int chat,
    int id, {
    required bool clip,
    required int side,
    bool tapped = false,
  }) {
    if (chat == libraryChat) {
      asked.add('move $id');
    }
    return 0;
  }

  @override
  void stopSticker(int chat, int id, {bool keep = false}) {
    if (chat == libraryChat) {
      asked.add('still $id');
    }
  }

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
  void readChat(int chat, int id) {}
}

StockDoc _doc(
  int id, {
  MediaKind kind = MediaKind.sticker,
  String emoji = '🐱',
  bool premium = false,
  bool kept = false,
}) => StockDoc(
  id: id,
  media: Media(width: 512, height: 512, size: 1024, kind: kind),
  emoji: emoji,
  premium: premium,
  kept: kept,
);

Future<void> _emit(WidgetTester tester, _Core core, CoreEvent event) async {
  core.emit(event);
  await tester.pump();
  await tester.pump();
}

Future<void> _news(WidgetTester tester, _Core core, PanelNews news) =>
    _emit(tester, core, PanelChanged(news));

Future<void> _tap(WidgetTester tester, Finder what) async {
  await tester.tap(what);
  await tester.pump();
  await tester.pump();
}

/// Картинка документа прийшла й розпакувалась.
Future<void> _picture(WidgetTester tester, _Core core, int id) async {
  final Pixels pixels = Pixels(width: 9, height: 9, rgba: Uint8List(9 * 9 * 4));
  core.emit(PictureArrived(libraryChat, id, pixels, full: false));
  // Рушій робить картинку поза підробленим часом тестів.
  final Finder ready = find.byWidgetPredicate(
    (Widget widget) => widget is RawImage && widget.image?.width == 9,
  );
  for (int i = 0; i < 100 && ready.evaluate().isEmpty; i++) {
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 20)),
    );
    await tester.pump();
  }
}

Future<_Core> _open(
  WidgetTester tester, {
  List<Message> messages = const <Message>[],
  ChatKind kind = ChatKind.person,
  Size size = const Size(1000, 900),
  Locale locale = const Locale('en'),
}) async {
  tester.view.devicePixelRatio = 1;
  tester.view.physicalSize = size;
  addTearDown(tester.view.reset);
  tester.platformDispatcher.localesTestValue = <Locale>[locale];
  addTearDown(tester.platformDispatcher.clearLocalesTestValue);
  final _Core core = _Core();
  await tester.pumpWidget(KilogramApp(core: core));
  await tester.pump();
  await _emit(tester, core, const AccountChanged('Я'));
  await _emit(tester, core, const LinkChanged(LinkState.online));
  await _emit(
    tester,
    core,
    ChatsChanged(
      ChatList(
        total: 1,
        loading: false,
        rows: <ChatRow>[ChatRow(chat: _chat, kind: kind, title: 'Оля')],
      ),
    ),
  );
  await tester.tap(find.byKey(const ValueKey<int>(_chat)));
  await tester.pump();
  await _emit(
    tester,
    core,
    ChatChanged(ChatInfo(chat: _chat, kind: kind, title: 'Оля')),
  );
  await _emit(
    tester,
    core,
    HistoryLoaded(
      History(
        chat: _chat,
        part: HistoryPart.opened,
        start: true,
        end: true,
        messages: messages,
      ),
    ),
  );
  return core;
}

/// Поле повідомлення: є ще пошук чатів і пошук у панелі.
final Finder _input = find.descendant(
  of: find.byType(MessageField),
  matching: find.byType(EditableText),
);

Finder _mark(String label) => find.byWidgetPredicate(
  (Widget widget) => widget is StockCell && widget.label == label,
);

Finder _plain(String emoji) => find.descendant(
  of: find.byType(StockPanel),
  matching: find.widgetWithText(EmojiCell, emoji),
);

MessageController _field(WidgetTester tester) =>
    tester.widget<MessageField>(find.byType(MessageField)).controller;

void main() {
  group('emoji', () {
    testWidgets('go where the cursor is, and the last ones are kept', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester);
      await tester.enterText(_input, 'ab');
      tester.widget<EditableText>(_input).controller.selection =
          const TextSelection.collapsed(offset: 1);
      await _tap(tester, find.byTooltip(_l10n.stockOpen));
      expect(core.panel.take(), <String>['show emoji']);
      await _tap(tester, _plain('😀'));
      await _tap(tester, _plain('😃'));
      expect(_field(tester).text, 'a😀😃b');
      // Останні ще ті самі, що й були: нове видно з наступного разу.
      await _tap(tester, find.byTooltip(_l10n.stockClose).first);
      expect(find.byType(StockPanel), findsNothing);
      expect(core.panel.take(), <String>['used [😃, 😀]']);
      await _tap(tester, find.byTooltip(_l10n.stockOpen));
      expect(_plain('😃'), findsOneWidget);
      // Удруге не взято нічого: про вже сказане не повторюємо, а що було раніше, пам'ятає ядро.
      await _tap(tester, find.byTooltip(_l10n.stockClose).first);
      expect(core.panel.take(), <String>['show emoji', 'used []']);
      await _tap(tester, find.byTooltip(_l10n.stockOpen));
      await _news(
        tester,
        core,
        const UsedShown(<Glyph>[TextGlyph('🐝')], premium: true),
      );
      expect(_plain('🐝'), findsOneWidget);
      // Узяте стане серед останніх, коли панель закриють: інакше все поїхало б під вказівником.
      await _tap(tester, _mark(_l10n.emojiSmileys));
      await _tap(tester, _plain('😀'));
      await _tap(tester, _mark(_l10n.stockRecent));
      expect(_plain('😀'), findsNothing);
    });

    testWidgets('of a set stand for a usual one and go with their number', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester);
      await _tap(tester, find.byTooltip(_l10n.stockOpen));
      await _news(
        tester,
        core,
        const SetsShown(PanelTab.emoji, <StickerSet>[
          StickerSet(id: 70, title: 'Cats', count: 2, added: true, emoji: true),
        ]),
      );
      core.panel.take();
      await _tap(tester, _mark('Cats'));
      expect(core.panel.take(), <String>['set 70']);
      await _news(
        tester,
        core,
        DocsShown(placeOfSet(70), <StockDoc>[
          _doc(1),
          _doc(2, emoji: '🐶', premium: true),
        ]),
      );
      await _news(tester, core, const UsedShown(<Glyph>[]));
      await tester.pump();
      expect(core.asked, <String>['1', '2']);
      await _tap(tester, find.byType(StockCell).at(1 + _setMarks));
      expect(_field(tester).text, isEmpty, reason: 'only with Premium');
      await _tap(tester, find.byType(StockCell).at(_setMarks));
      final Mark mark = _field(tester).value.marks.single;
      expect(_field(tester).text, '🐱');
      expect((mark.kind, mark.start, mark.len), (MarkKind.emoji, 0, 2));
      expect(mark.number, 1);
      await _tap(tester, find.byTooltip(_l10n.composerSend));
      expect(core.sent, <String>['🐱']);
      expect(core.marks.single.number, 1);
    });

    // Натиск мишею поза полем забирає в нього фокус, а людина пише далі. Знайшла жива перевірка.
    testWidgets('leave the cursor in the field', (WidgetTester tester) async {
      await _open(tester);
      Future<void> click(Finder what) async {
        await tester.tap(what, kind: PointerDeviceKind.mouse);
        await tester.pumpAndSettle();
        expect(tester.widget<EditableText>(_input).focusNode.hasFocus, isTrue);
      }

      await click(find.byTooltip(_l10n.stockOpen));
      await click(_plain('😀'));
    }, variant: TargetPlatformVariant.only(TargetPlatform.linux));

    testWidgets('are looked for here and on the server', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester);
      await _tap(tester, find.byTooltip(_l10n.stockOpen));
      core.panel.take();
      final Finder search = find.descendant(
        of: find.byType(StockPanel),
        matching: find.byType(EditableText),
      );
      await tester.enterText(search, 'pizza');
      await tester.pump();
      expect(_plain('🍕'), findsOneWidget);
      expect(core.panel.take(), isEmpty, reason: 'still typing');
      await tester.pump(const Duration(seconds: 1));
      expect(core.panel.take(), <String>['find emoji "pizza"']);
      await _news(
        tester,
        core,
        DocsShown(foundIn(PanelTab.emoji), <StockDoc>[_doc(5)]),
      );
      expect(find.byType(EmojiFace), findsOneWidget);
      await tester.enterText(search, '');
      await tester.pump();
      expect(core.panel.take(), <String>['find emoji ""']);
      expect(find.byType(EmojiFace), findsNothing);
    });

    testWidgets('of a secret chat are only the usual ones', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, kind: ChatKind.secret);
      await _tap(tester, find.byTooltip(_l10n.stockOpen));
      await _news(
        tester,
        core,
        const SetsShown(PanelTab.emoji, <StickerSet>[
          StickerSet(id: 70, title: 'Cats', added: true, emoji: true),
        ]),
      );
      expect(find.byTooltip(_l10n.stockStickers), findsNothing);
      expect(_mark('Cats'), findsNothing);
      expect(_plain('😀'), findsOneWidget);
    });

    testWidgets('of a message are pictures once they are known', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(
        tester,
        messages: const <Message>[
          Message(
            id: 1,
            date: 1000000,
            text: 'hi 🐱',
            more: MessageMore(
              marks: <Mark>[Mark(MarkKind.emoji, 3, 2, number: 900)],
            ),
          ),
        ],
      );
      await tester.pump(const Duration(milliseconds: 50));
      expect(core.panel.take(), <String>['emoji [900]']);
      expect(find.byType(EmojiFace), findsOneWidget);
      await _news(
        tester,
        core,
        DocsShown(
          const (kind: PlaceKind.emoji, tab: PanelTab.emoji, set: 0),
          <StockDoc>[_doc(900)],
        ),
      );
      await tester.pump();
      expect(core.asked, <String>['900']);
      final Finder picture = find.descendant(
        of: find.byType(EmojiFace),
        matching: find.byType(RawImage),
      );
      expect(picture, findsNothing);
      await _picture(tester, core, 900);
      expect(picture, findsOneWidget);
    });

    test('are found by every word, in the language and in English', () {
      expect(findEmoji('pizza', 'uk'), contains('🍕'));
      expect(findEmoji('піца', 'uk'), contains('🍕'));
      expect(findEmoji('ПІЦ', 'uk'), contains('🍕'));
      expect(findEmoji('піца серце', 'uk'), isEmpty);
      expect(findEmoji('  ', 'en'), isEmpty);
      expect(emojiName('🍕', 'ru'), isNot('🍕'));
      expect(emojiName('?', 'en'), '?');
    });

    test('have a name each in every language', () {
      final int count = <String>[
        for (final EmojiGroup group in EmojiGroup.values) ...emojiIn(group),
      ].length;
      for (final MapEntry<String, String>(key: String of, value: String words)
          in emojiWords.entries) {
        expect(words.split('\n'), hasLength(count), reason: of);
      }
    });
  });

  group('stickers', () {
    Future<_Core> shown(WidgetTester tester, List<StockDoc> docs) async {
      final _Core core = await _open(tester);
      await _tap(tester, find.byTooltip(_l10n.stockOpen));
      await _tap(tester, find.byTooltip(_l10n.stockStickers));
      expect(core.panel.take(), <String>['show emoji', 'show stickers']);
      await _news(tester, core, DocsShown(recentStickers, docs));
      await tester.pump();
      return core;
    }

    Finder cell(int id) => find.byKey(ValueKey<int>(id));

    testWidgets('go with one press', (WidgetTester tester) async {
      final _Core core = await shown(tester, <StockDoc>[_doc(1), _doc(2)]);
      expect(core.asked, <String>['1', '2']);
      await _tap(tester, cell(2));
      expect(core.panel.take(), <String>['post 5/2 0']);
      // Панель лишається: надсилають і по кілька.
      expect(find.byType(StockPanel), findsOneWidget);
    });

    testWidgets('answer the very fragment that was chosen', (
      WidgetTester tester,
    ) async {
      final _Core core = await shown(tester, <StockDoc>[_doc(1)]);
      final OpenChat chat = tester
          .widget<StockPanel>(find.byType(StockPanel))
          .chat;
      const Message said = Message(
        id: 7,
        date: 1000000,
        content: Content.text,
        text: 'о шостій біля парку',
      );
      chat.answer(said, spot: const ReplySpot(7, start: 2, len: 6));
      await _tap(tester, cell(1));
      expect(core.panel.take(), <String>['post 5/1 7 +2/6']);
      expect(chat.replySpot.isNone, isTrue);
    });

    testWidgets('are first loaded when nothing loads by itself', (
      WidgetTester tester,
    ) async {
      final _Core core = await shown(tester, <StockDoc>[_doc(1)]);
      core.asked.clear();
      await _emit(
        tester,
        core,
        const PictureFailed(libraryChat, 1, FileTrouble.off),
      );
      await _tap(tester, cell(1));
      expect(core.panel.take(), isEmpty);
      expect(core.asked, <String>['1 tapped']);
      await _picture(tester, core, 1);
      await _tap(tester, cell(1));
      expect(core.panel.take(), <String>['post 5/1 0']);
    });

    testWidgets('can be kept and sent without a sound from the menu', (
      WidgetTester tester,
    ) async {
      final _Core core = await shown(tester, <StockDoc>[_doc(1)]);
      await tester.tap(cell(1), buttons: kSecondaryButton);
      await tester.pumpAndSettle();
      await _tap(tester, find.text(_l10n.stockFave));
      expect(core.panel.take(), <String>['keep sticker 1 true']);
      await _news(
        tester,
        core,
        DocsShown(favedStickers, <StockDoc>[_doc(1, kept: true)]),
      );
      await tester.longPress(cell(1));
      await tester.pumpAndSettle();
      // Серед останніх він той самий, а отже, теж улюблений.
      expect(find.text(_l10n.stockUnfave), findsOneWidget);
      await _tap(tester, find.text(_l10n.composerQuiet));
      expect(core.panel.take(), <String>['post 5/1 0 quiet']);
    });

    testWidgets('move while they are pointed at', (WidgetTester tester) async {
      moves(on: true);
      final _Core core = await shown(tester, <StockDoc>[
        _doc(1, kind: MediaKind.vector),
        _doc(2),
      ]);
      core.asked.clear();
      final TestGesture mouse = await tester.createGesture(
        kind: PointerDeviceKind.mouse,
      );
      addTearDown(mouse.removePointer);
      await mouse.addPointer(location: Offset.zero);
      await mouse.moveTo(tester.getCenter(cell(1)));
      await tester.pump();
      expect(core.asked, <String>['move 1']);
      await mouse.moveTo(tester.getCenter(cell(2)));
      await tester.pump();
      expect(core.asked, <String>['move 1', 'still 1']);
      // Рух вимкнули: те, на що вказують, теж стоїть.
      await mouse.moveTo(tester.getCenter(cell(1)));
      await tester.pump();
      core.asked.clear();
      moves(on: false);
      await tester.pump();
      await tester.pump();
      expect(core.asked, <String>['still 1']);
    });

    testWidgets('that did not come say why and are asked for again', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester);
      await _tap(tester, find.byTooltip(_l10n.stockOpen));
      await _tap(tester, find.byTooltip(_l10n.stockStickers));
      core.panel.take();
      await _news(
        tester,
        core,
        const PanelFailed(recentStickers, ChatRefusal.other),
      );
      await _tap(tester, find.text(_l10n.stockRetry));
      expect(core.panel.take(), <String>['show stickers']);
      expect(find.text(_l10n.stockRetry), findsNothing);
    });

    testWidgets('that are found go on while there is more', (
      WidgetTester tester,
    ) async {
      final _Core core = await shown(tester, const <StockDoc>[]);
      expect(find.text(_l10n.stockEmpty), findsOneWidget);
      final Finder search = find.descendant(
        of: find.byType(StockPanel),
        matching: find.byType(EditableText),
      );
      await tester.enterText(search, 'cat');
      await tester.pump(const Duration(seconds: 1));
      core.panel.take();
      await _news(
        tester,
        core,
        DocsShown(foundIn(PanelTab.stickers), <StockDoc>[
          for (int id = 1; id < 100; id++) _doc(id),
        ], end: false),
      );
      await tester.drag(find.byType(StockGrid), const Offset(0, -9000));
      await tester.pumpAndSettle();
      expect(core.panel.take(), <String>['find stickers "cat" more']);
      await _news(
        tester,
        core,
        DocsShown(foundIn(PanelTab.stickers), <StockDoc>[
          _doc(500),
        ], start: false),
      );
      await tester.drag(find.byType(StockGrid), const Offset(0, -9000));
      await tester.pumpAndSettle();
      expect(cell(500), findsOneWidget);
      expect(core.panel.take(), isEmpty, reason: 'that was all');
    });

    testWidgets('of a message lead to their set', (WidgetTester tester) async {
      final _Core core = await _open(
        tester,
        messages: const <Message>[
          Message(
            id: 3,
            date: 1000000,
            content: Content.sticker,
            detail: '🐱',
            media: Media(
              width: 512,
              height: 512,
              size: 9,
              kind: MediaKind.sticker,
            ),
          ),
        ],
      );
      await tester.tap(
        find.byKey(const ValueKey<int>(3)),
        buttons: kSecondaryButton,
      );
      await tester.pumpAndSettle();
      await _tap(tester, find.text(_l10n.stockShowSet));
      expect(core.panel.take(), <String>['set of 5/3']);
      await _news(
        tester,
        core,
        const SetMet(StickerSet(id: 8, title: 'Cats', count: 1)),
      );
      expect(core.panel.take(), <String>['set 8']);
      await _news(tester, core, DocsShown(placeOfSet(8), <StockDoc>[_doc(1)]));
      await _tap(tester, find.text(_l10n.stockSetAdd));
      expect(core.panel.take(), <String>['keep set 8 true']);
      await _tap(
        tester,
        find.descendant(of: find.byType(StockGrid), matching: cell(1)),
      );
      expect(core.panel.take(), <String>['post 5/1 0']);
      expect(find.byType(StockGrid), findsNothing);
    });
  });

  // Стікер без набору — будь-яка картинка, а собі з такого чату не лишають нічого (інваріант 15).
  for (final bool closed in <bool>[false, true]) {
    testWidgets('a sticker of a ${closed ? 'closed' : 'usual'} chat is kept', (
      WidgetTester tester,
    ) async {
      await _open(
        tester,
        messages: <Message>[
          Message(
            id: 3,
            date: 1000000,
            content: Content.sticker,
            protected: closed,
            media: const Media(
              width: 512,
              height: 512,
              size: 9,
              kind: MediaKind.sticker,
            ),
          ),
        ],
      );
      await tester.tap(
        find.byKey(const ValueKey<int>(3)),
        buttons: kSecondaryButton,
      );
      await tester.pumpAndSettle();
      expect(find.text(_l10n.stockShowSet), findsOneWidget);
      expect(
        find.text(_l10n.stockFave),
        closed ? findsNothing : findsOneWidget,
      );
    });
  }

  testWidgets('a message goes without a sound from the menu of the button', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester);
    await tester.enterText(_input, 'hush');
    await tester.pump();
    await tester.tap(
      find.byTooltip(_l10n.composerSend),
      buttons: kSecondaryButton,
    );
    await tester.pumpAndSettle();
    await _tap(tester, find.text(_l10n.composerQuiet));
    expect(core.sent, <String>['hush quiet']);
  });

  group('files', () {
    testWidgets('are dropped into the open chat', (WidgetTester tester) async {
      final _Core core = await _open(tester);
      await _tap(tester, find.byTooltip(_l10n.stockOpen));
      await _news(tester, core, const DragMoved(DragStep.over));
      expect(find.text(_l10n.attachDrop), findsOneWidget);
      await _news(tester, core, const DragMoved(DragStep.dropped));
      expect(find.text(_l10n.attachDrop), findsNothing);
      await _emit(tester, core, const FilePicked(name: 'a.zip', size: 1));
      expect(find.text('a.zip'), findsOneWidget);
      expect(find.byType(StockPanel), findsNothing);
      // Поки щось вибрано, кидати нікуди.
      await _news(tester, core, const DragMoved(DragStep.over));
      expect(find.text(_l10n.attachDrop), findsNothing);
    });

    for (final (bool words, List<String> said) in <(bool, List<String>)>[
      (true, <String>[]),
      (false, <String>['paste']),
    ]) {
      testWidgets('from the clipboard, ${words ? 'text' : 'a picture'}', (
        WidgetTester tester,
      ) async {
        tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
          SystemChannels.platform,
          (MethodCall call) async => switch (call.method) {
            'Clipboard.hasStrings' => <String, bool>{'value': words},
            _ => null,
          },
        );
        addTearDown(
          () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
            SystemChannels.platform,
            null,
          ),
        );
        final _Core core = await _open(tester);
        await tester.sendKeyDownEvent(LogicalKeyboardKey.control);
        await tester.sendKeyEvent(LogicalKeyboardKey.keyV);
        await tester.sendKeyUpEvent(LogicalKeyboardKey.control);
        await tester.pump();
        expect(core.panel.take(), said);
      });
    }
  });

  group('the library', () {
    (_Core, Library) made() {
      final _Core core = _Core();
      final Films films = Films(core, (_, _) {});
      final Library library = Library(core, films);
      addTearDown(library.dispose);
      addTearDown(films.dispose);
      return (core, library);
    }

    testWidgets('asks about an unknown emoji once', (
      WidgetTester tester,
    ) async {
      final (_Core core, Library library) = made();
      library
        ..hold(1)
        ..hold(2)
        ..hold(1);
      await tester.pump(const Duration(milliseconds: 50));
      expect(core.panel.take(), <String>['emoji [1, 2]']);
      library
        ..release(1)
        ..hold(1);
      await tester.pump(const Duration(milliseconds: 50));
      expect(core.panel.take(), isEmpty);
      // Не вийшло: наступна поява питає знову.
      library.apply(
        const PanelFailed((
          kind: PlaceKind.emoji,
          tab: PanelTab.emoji,
          set: 0,
        ), ChatRefusal.offline),
      );
      library.hold(2);
      await tester.pump(const Duration(milliseconds: 50));
      expect(core.panel.take(), <String>['emoji [2]']);
    });

    // Перелік наборів називає лише номер документа, яким набір позначено.
    testWidgets('asks about the picture of a set', (WidgetTester tester) async {
      final _Core core = await _open(tester);
      await _tap(tester, find.byTooltip(_l10n.stockOpen));
      await _tap(tester, find.byTooltip(_l10n.stockStickers));
      core.panel.take();
      Future<void> sets(int cover) => _news(
        tester,
        core,
        SetsShown(PanelTab.stickers, <StickerSet>[
          StickerSet(id: 7, title: 'Cats', count: 1, added: true, cover: cover),
        ]),
      );
      await sets(0);
      await tester.pump(const Duration(milliseconds: 50));
      expect(core.panel.take(), isEmpty);
      await sets(31);
      await tester.pump(const Duration(milliseconds: 50));
      expect(core.panel.take(), <String>['emoji [31]']);
    });

    testWidgets('asks in parts the core can take', (WidgetTester tester) async {
      final (_Core core, Library library) = made();
      for (int id = 0; id < docsMax + 1; id++) {
        library.hold(id);
      }
      await tester.pump(const Duration(milliseconds: 50));
      await tester.pump(const Duration(milliseconds: 50));
      expect(core.panel.take(), hasLength(2));
    });
  });

  for (final String locale in <String>['en', 'uk', 'ru']) {
    testWidgets('$locale: the panel fits a small window', (
      WidgetTester tester,
    ) async {
      tester.platformDispatcher.textScaleFactorTestValue = 2;
      addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
      final AppLocalizations l10n = lookupAppLocalizations(Locale(locale));
      final _Core core = await _open(
        tester,
        size: const Size(320, 240),
        locale: Locale(locale),
      );
      await tester.ensureVisible(find.byTooltip(l10n.stockOpen));
      await _tap(tester, find.byTooltip(l10n.stockOpen));
      for (final (PanelTab tab, String tip) in <(PanelTab, String)>[
        (PanelTab.stickers, l10n.stockStickers),
        (PanelTab.gifs, l10n.stockGifs),
        (PanelTab.emoji, l10n.stockEmoji),
      ]) {
        await tester.ensureVisible(find.byTooltip(tip));
        await _tap(tester, find.byTooltip(tip));
        await _news(
          tester,
          core,
          SetsShown(tab, <StickerSet>[
            StickerSet(id: 7, title: 'щ' * 60, count: 200, added: true),
          ]),
        );
      }
      await _news(
        tester,
        core,
        PanelFailed(foundIn(PanelTab.gifs), ChatRefusal.tooMany),
      );
      expect(find.byType(SearchField), findsWidgets);
      expect(tester.takeException(), isNull);
    });
  }
}

/// Клітинок у смузі: дев'ять розділів і набір.
final int _setMarks = EmojiGroup.values.length + 1;
