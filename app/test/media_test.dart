import 'dart:async';

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/app.dart';
import 'package:kilogram/src/chats/once_show.dart';
import 'package:kilogram/src/content/file.dart';
import 'package:kilogram/src/content/photo.dart';
import 'package:kilogram/src/core/core_client.dart';
import 'package:kilogram/src/dev/fake_core_client.dart';
import 'package:kilogram/src/l10n/generated/app_localizations.dart';
import 'package:kilogram/src/screens/chat_texts.dart';
import 'package:kilogram/src/screens/message_list.dart';
import 'package:kilogram/src/screens/once_view.dart';
import 'package:kilogram/src/screens/photo_view.dart';
import 'package:kilogram/src/widgets/message_field.dart';
import 'package:kilogram/src/widgets/window_layer.dart';
import 'package:material_ui/material_ui.dart';

import 'support.dart';

const int _chat = 900001;
final AppLocalizations _l10n = lookupAppLocalizations(const Locale('en'));

/// Фейк, що записує команди про файли: відповіді шле тест.
class _Core extends FakeCoreClient {
  _Core() : super(first: const SessionScreen());

  final List<String> commands = <String>[];
  final List<Mark> marks = <Mark>[];
  List<PickedLook> looks = const <PickedLook>[];
  int later = 0;

  @override
  final HeardTalk talk = HeardTalk();

  /// Чи приймає ядро підпис.
  bool takes = true;

  @override
  final HeardAct acts = HeardAct();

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
  void openChat(int chat, {int at = 0}) {}

  @override
  void closeChat() {}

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
    commands.add('text $text');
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
  void showPicture(
    int chat,
    int id, {
    required bool full,
    required int side,
    PictureNeed need = PictureNeed.seen,
  }) => commands.add(
    'show $id${full ? ' full' : ''}'
    '${need == PictureNeed.ahead ? ' ahead' : ''}',
  );

  @override
  void openOnce(int chat, int id) => commands.add('once $id');

  @override
  void closeOnce() => commands.add('close once');

  @override
  void saveFile(int chat, int id) => commands.add('save $id');

  @override
  void stopFile(int chat, int id) => commands.add('stop $id');

  @override
  void pickFiles() => commands.add('pick');

  @override
  void unpickFiles() => commands.add('unpick');

  @override
  bool sendPicked(
    int chat,
    String text, {
    ReplySpot reply = ReplySpot.none,
    List<PickedLook> looks = const <PickedLook>[],
    OnceLimit? once,
    List<Mark> marks = const <Mark>[],
    bool hd = false,
    bool quiet = false,
    int later = 0,
  }) {
    this.looks = looks;
    this.later = later;
    final List<int> photos = <int>[
      for (final PickedLook look in looks)
        if (look.photo) look.place,
    ];
    final String what = switch (photos) {
      [] => 'file',
      [0] => 'photo',
      _ => 'photos $photos',
    };
    commands.add(
      '$what $reply $text${once == null ? '' : ' once ${once.seconds}'}'
      '${hd ? ' hd' : ''}${quiet ? ' quiet' : ''}',
    );
    this.marks
      ..clear()
      ..addAll(marks);
    return takes;
  }
}

Pixels _pixels(int width, int height) =>
    Pixels(width: width, height: height, rgba: Uint8List(width * height * 4));

const Media _photoMedia = Media(
  width: 800,
  height: 600,
  size: 1000,
  picture: true,
  save: true,
);
const Media _fileMedia = Media(size: 3 * 1024 * 1024, save: true);

Message _photo(
  int id, {
  int was = 0,
  bool out = false,
  Media media = _photoMedia,
  Delivery delivery = Delivery.sent,
}) => Message(
  id: id,
  was: was,
  date: 1000000,
  out: out,
  content: Content.photo,
  text: 'caption',
  delivery: delivery,
  media: media,
);

const Message _file = Message(
  id: 7,
  date: 1000000,
  content: Content.file,
  detail: 'report.pdf',
  media: _fileMedia,
);

const Message _once = Message(
  id: 9,
  date: 1000000,
  content: Content.oneTime,
  text: 'hidden',
  once: OnceStage.fresh,
  // Такого ядро не дає, але й тоді зберегти не можна.
  media: _photoMedia,
);

Future<void> _emit(WidgetTester tester, _Core core, CoreEvent event) async {
  core.emit(event);
  await tester.pump();
  await tester.pump();
}

/// Рушій робить картинку поза підробленим часом тестів. З [until] — чекає на неї саму: скільки це
/// триває, залежить від того, чим ще зайнята машина.
Future<void> _decoded(WidgetTester tester, [Finder? until]) async {
  for (int i = 0; i < 250; i++) {
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 40)),
    );
    await tester.pump();
    await tester.pump();
    if (until == null || until.evaluate().isNotEmpty) {
      return;
    }
  }
}

Future<_Core> _open(
  WidgetTester tester,
  List<Message> messages, {
  ChatKind kind = ChatKind.person,
  Size size = const Size(1000, 700),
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
        total: 2,
        loading: false,
        rows: <ChatRow>[
          ChatRow(chat: _chat, kind: kind, title: 'Оля'),
          const ChatRow(chat: _chat + 1, kind: ChatKind.person, title: 'Петро'),
        ],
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

Finder _at(int id) => find.descendant(
  of: find.byType(MessageList),
  matching: find.byKey(ValueKey<int>(id)),
);

Finder _in(int id, Finder what) => find.descendant(of: _at(id), matching: what);

/// Картинки завширшки [width] пікселів.
Finder _image(int width, {Finder? inside}) {
  final Finder images = find.byWidgetPredicate(
    (Widget widget) => widget is RawImage && widget.image?.width == width,
  );
  return inside == null
      ? images
      : find.descendant(of: inside, matching: images);
}

Finder get _layer => find.byType(WindowLayer);

String _fieldText(WidgetTester tester) =>
    tester.widget<TextField>(_field).controller!.text;

Future<void> _type(WidgetTester tester, String text) async {
  await tester.enterText(_field, text);
  await tester.pump();
}

/// Enter у полі, як його веде рушій: дією методу вводу.
Future<void> _enter(WidgetTester tester) async {
  await tester.testTextInput.receiveAction(TextInputAction.send);
  await tester.pump();
  await tester.pump();
}

Future<List<String>> _menu(WidgetTester tester, int id) async {
  await tester.tapAt(
    tester.getRect(_at(id)).topLeft + const Offset(4, 4),
    buttons: kSecondaryMouseButton,
  );
  await tester.pump();
  await tester.pump();
  return <String>[
    for (final MenuItemButton item in tester.widgetList<MenuItemButton>(
      find.byType(MenuItemButton),
    ))
      (item.child! as Text).data!,
  ];
}

Future<void> _tap(WidgetTester tester, Finder what) async {
  await tester.tap(what);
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

  group('a photo in the chat', () {
    test('takes a place by its words, within limits', () {
      ({double width, double ratio}) place(int width, int height) =>
          photoPlace(Media(width: width, height: height));
      expect(place(0, 0), (width: 360.0, ratio: 4 / 3));
      expect(place(4000, 3000), (width: 360.0, ratio: 4 / 3));
      expect(place(3000, 4000).width, 270);
      expect(place(200, 100), (width: 200.0, ratio: 2.0));
      expect(place(1, 1), (width: 120.0, ratio: 1.0));
      expect(place(100000, 1), (width: 360.0, ratio: 2.5));
      expect(place(1, 100000), (width: 180.0, ratio: 0.5));
    });

    testWidgets('never changes its size', (WidgetTester tester) async {
      final _Core core = await _open(tester, <Message>[
        _photo(
          1,
          media: Media(
            width: 800,
            height: 600,
            picture: true,
            tiny: _pixels(4, 3),
          ),
        ),
        const Message(id: 2, date: 1000000, text: 'after'),
      ]);
      expect(core.take(), <String>['show 1']);
      final Rect box = tester.getRect(find.byType(PhotoBox));
      final double after = tester.getTopLeft(_at(2)).dy;
      void same(String when) {
        expect(tester.getRect(find.byType(PhotoBox)), box, reason: when);
        expect(tester.getTopLeft(_at(2)).dy, after, reason: when);
      }

      await _decoded(tester, _image(4));
      expect(_image(4), findsOneWidget);
      same('the thumbnail');
      // Картинка не така, як казав відправник.
      await _emit(
        tester,
        core,
        PictureArrived(_chat, 1, _pixels(50, 200), full: false),
      );
      await _decoded(tester, _image(50));
      expect(_image(50), findsOneWidget);
      expect(_image(4), findsNothing);
      same('the picture');
      expect(find.text('caption'), findsOneWidget);
    });

    testWidgets('is asked for when it is seen or soon will be', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[
        for (int id = 1; id <= 30; id++) _photo(id),
      ]);
      final List<String> asked = core.take();
      expect(asked, contains('show 30'));
      bool isAhead(String command) => command.endsWith(' ahead');
      final int seen = asked.indexWhere(isAhead);
      expect(seen, inInclusiveRange(1, 4), reason: 'what is seen goes first');
      expect(asked.sublist(seen), everyElement(endsWith(' ahead')));
      // Два екрани, а не весь чат.
      expect(asked.length, lessThan(15));
      expect(asked, isNot(contains(startsWith('show 1 '))));
    });

    testWidgets('that failed is loaded again by a tap', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[_photo(1)]);
      core.take();
      final Rect box = tester.getRect(find.byType(PhotoBox));
      await _emit(
        tester,
        core,
        const PictureFailed(_chat, 1, FileTrouble.other),
      );
      expect(find.text(_l10n.photoRetry), findsOneWidget);
      expect(tester.getRect(find.byType(PhotoBox)), box);
      await _tap(tester, find.byType(PhotoBox));
      expect(core.take(), <String>['show 1']);
      expect(find.text(_l10n.photoRetry), findsNothing);
      expect(_layer, findsNothing);
    });

    testWidgets('that waits for a tap is not a failure', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[_photo(1)]);
      core.take();
      await _emit(tester, core, const PictureFailed(_chat, 1, FileTrouble.off));
      expect(find.text(_l10n.photoRetry), findsNothing);
      expect(find.text(_l10n.photoLoad), findsOneWidget);
      await _tap(tester, find.byType(PhotoBox));
      expect(core.take(), <String>['show 1']);
      expect(find.text(_l10n.photoLoad), findsNothing);
    });

    testWidgets('of your own fills the bubble in a group too', (
      WidgetTester tester,
    ) async {
      Message photo(int id, String author, {int was = 0}) => Message(
        id: id,
        was: was,
        date: 1000000,
        out: true,
        author: author,
        content: Content.photo,
        media: _photoMedia,
      );
      final _Core core = await _open(tester, <Message>[photo(-1, '')]);
      await _emit(
        tester,
        core,
        const ChatChanged(
          ChatInfo(
            chat: _chat,
            kind: ChatKind.group,
            title: 'Група',
            canWrite: true,
          ),
        ),
      );
      final double queued = tester.getSize(_at(-1)).height;
      // Прийняте повідомлення ядро вже підписує іменем: у бульбашці його немає, то й місця не треба.
      await _emit(
        tester,
        core,
        MessagesChanged(_chat, <Message>[photo(40, 'Я', was: -1)]),
      );
      expect(tester.getSize(_at(40)).height, lessThanOrEqualTo(queued));
    });

    testWidgets('that is sent does not blink', (WidgetTester tester) async {
      final _Core core = await _open(tester, <Message>[
        _photo(-1, out: true, delivery: Delivery.pending),
      ]);
      await _emit(
        tester,
        core,
        PictureArrived(_chat, -1, _pixels(20, 15), full: false),
      );
      await _decoded(tester, _image(20));
      await _emit(
        tester,
        core,
        const FileMoving(_chat, -1, done: 512, total: 1024),
      );
      expect(
        tester
            .widget<CircularProgressIndicator>(
              _in(-1, find.byType(CircularProgressIndicator)),
            )
            .value,
        0.5,
      );
      core
        ..take()
        ..emit(
          MessagesChanged(_chat, <Message>[_photo(40, was: -1, out: true)]),
        );
      await tester.idle();
      // Перший же кадр із новим номером — уже з картинкою.
      await tester.pump();
      expect(_image(20, inside: _at(40)), findsOneWidget);
      expect(_in(40, find.byType(CircularProgressIndicator)), findsNothing);
      expect(core.take(), isEmpty);
    });
  });

  group('a file', () {
    testWidgets('has a name, a size and a button to save it', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[
        _file,
        const Message(
          id: 8,
          date: 1000000,
          content: Content.photo,
          media: Media(size: 500),
        ),
      ]);
      expect(find.text('report.pdf'), findsOneWidget);
      expect(find.text('3 MB'), findsOneWidget);
      // Фото, яке не картинка, — теж файл, а захищений чат зберігати не дає.
      expect(_in(8, find.byType(FileRow)), findsOneWidget);
      expect(_in(8, find.byTooltip(_l10n.fileSave)), findsNothing);
      expect(await _menu(tester, 8), isNot(contains(_l10n.fileSave)));
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pump();
      core.take();

      final double height = tester.getSize(_at(7)).height;
      await _tap(tester, find.byTooltip(_l10n.fileSave));
      expect(core.take(), <String>['save 7']);
      await _emit(
        tester,
        core,
        const FileMoving(_chat, 7, done: 1024 * 1024, total: 3 * 1024 * 1024),
      );
      expect(find.text(_l10n.fileProgress('1 MB', '3 MB')), findsOneWidget);
      expect(tester.getSize(_at(7)).height, height);
      expect(await _menu(tester, 7), contains(_l10n.fileStop));
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pump();
      await _tap(tester, find.byTooltip(_l10n.fileStop));
      expect(core.take(), <String>['stop 7']);

      // Скасоване самою людиною — мовчки.
      await _emit(
        tester,
        core,
        const FileMoved(_chat, 7, FileTrouble.cancelled),
      );
      expect(find.byType(FileNotice), findsNothing);
      expect(find.byTooltip(_l10n.fileSave), findsOneWidget);
      await _emit(tester, core, const FileMoved(_chat, 7));
      expect(find.text(_l10n.fileSaved), findsOneWidget);
      await tester.pump(const Duration(seconds: 4));
      expect(find.text(_l10n.fileSaved), findsNothing);
    });

    testWidgets('says why it was not saved', (WidgetTester tester) async {
      final _Core core = await _open(tester, <Message>[_file]);
      final Set<String> texts = <String>{};
      for (final FileTrouble trouble in FileTrouble.values.skip(1)) {
        await _emit(tester, core, FileMoved(_chat, 7, trouble));
        final String text = troubleText(_l10n, trouble);
        expect(find.text(text), findsOneWidget);
        texts.add(text);
      }
      expect(texts, hasLength(FileTrouble.values.length - 1));
      await _tap(tester, find.byTooltip(_l10n.actionClose));
      expect(find.byType(FileNotice), findsNothing);
    });

    test('sizes are readable', () {
      String size(int bytes) => sizeText(_l10n, bytes);
      expect(size(0), '0 B');
      expect(size(1023), '1,023 B');
      expect(size(1024), '1 KB');
      expect(size(1024 * 1024 - 1), '1 MB');
      expect(size(3565158), '3.4 MB');
      expect(size(5 * 1024 * 1024 * 1024), '5 GB');
      expect(
        sizeText(lookupAppLocalizations(const Locale('uk')), 3565158),
        '3,4 МБ',
      );
    });
  });

  testWidgets('a screen reader gets the buttons of media too', (
    WidgetTester tester,
  ) async {
    final SemanticsHandle handle = tester.ensureSemantics();
    final _Core core = await _open(tester, <Message>[_photo(1), _file, _once]);
    expect(find.bySemanticsLabel(_l10n.photoOpen), findsOneWidget);
    expect(find.bySemanticsLabel(_l10n.onceOpen), findsOneWidget);
    expect(
      find.bySemanticsLabel(RegExp(r'File: report\.pdf, 3 MB, ')),
      findsOneWidget,
    );
    await _emit(tester, core, const FileMoving(_chat, 7, done: 0, total: 1024));
    expect(
      find.bySemanticsLabel(
        RegExp(RegExp.escape(_l10n.fileSaving('0 B of 1 KB'))),
      ),
      findsOneWidget,
    );
    expect(find.bySemanticsLabel(RegExp('hidden')), findsNothing);
    handle.dispose();
  });

  group('the photo over the window', () {
    Future<_Core> view(WidgetTester tester) async {
      final _Core core = await _open(tester, <Message>[_photo(1)]);
      await _emit(
        tester,
        core,
        PictureArrived(_chat, 1, _pixels(20, 15), full: false),
      );
      await _decoded(tester, _image(20));
      core.take();
      await _tap(tester, find.byType(PhotoBox));
      expect(core.take(), <String>['show 1 full']);
      return core;
    }

    testWidgets('shows the small one until the full one comes', (
      WidgetTester tester,
    ) async {
      final _Core core = await view(tester);
      expect(tester.getSize(_layer), const Size(1000, 700));
      final Finder inside = find.byType(PhotoView);
      expect(_image(20, inside: inside), findsOneWidget);
      expect(find.byType(CircularProgressIndicator), findsOneWidget);
      await _emit(
        tester,
        core,
        PictureArrived(_chat, 1, _pixels(80, 60), full: true),
      );
      await _decoded(tester, _image(80, inside: inside));
      expect(_image(80, inside: inside), findsOneWidget);
      expect(find.byType(CircularProgressIndicator), findsNothing);
      await _tap(
        tester,
        find.descendant(of: inside, matching: find.byTooltip(_l10n.fileSave)),
      );
      expect(core.take(), <String>['save 1']);
      await _emit(tester, core, const FileMoved(_chat, 1, FileTrouble.noSpace));
      expect(
        find.descendant(
          of: inside,
          matching: find.text(_l10n.fileFailedNoSpace),
        ),
        findsOneWidget,
      );
      expect(_layer, findsOneWidget);
    });

    testWidgets('closes by Esc, by the button and with its message', (
      WidgetTester tester,
    ) async {
      final _Core core = await view(tester);
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pump();
      await tester.pump();
      expect(_layer, findsNothing);
      // Писати можна одразу далі.
      expect(tester.testTextInput.isVisible, isTrue);
      expect(tester.testTextInput.hasAnyClients, isTrue);

      Future<void> again() async {
        await _tap(tester, find.byType(PhotoBox));
        expect(_layer, findsOneWidget);
      }

      await again();
      await _tap(
        tester,
        find.descendant(
          of: _layer,
          matching: find.byTooltip(_l10n.actionClose),
        ),
      );
      expect(_layer, findsNothing);
      await again();
      await _emit(
        tester,
        core,
        const PictureFailed(_chat, 1, FileTrouble.gone),
      );
      expect(_layer, findsNothing);
      expect(find.text(_l10n.fileFailedGone), findsOneWidget);
      await _emit(
        tester,
        core,
        PictureArrived(_chat, 1, _pixels(20, 15), full: false),
      );
      await _decoded(tester, _image(20));
      await again();
      await _emit(tester, core, const MessagesGone(_chat, <int>[1]));
      expect(_layer, findsNothing);
    });

    testWidgets('keeps the keyboard inside', (WidgetTester tester) async {
      await view(tester);
      for (int n = 0; n < 6; n++) {
        await tester.sendKeyEvent(LogicalKeyboardKey.tab);
        await tester.pump();
        expect(
          find.ancestor(
            of: find.byWidget(primaryFocus!.context!.widget),
            matching: _layer,
          ),
          findsWidgets,
        );
      }
    });

    testWidgets('gives the keyboard back to the message it came from', (
      WidgetTester tester,
    ) async {
      await _open(tester, <Message>[_photo(1), _file]);
      await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.tab);
      await tester.sendKeyEvent(LogicalKeyboardKey.tab);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.arrowUp);
      await tester.pump();
      for (int n = 0; n < 2; n++) {
        // Вдруге — без жодної клавіші між: фокус досі на тому самому фото.
        await tester.sendKeyEvent(LogicalKeyboardKey.enter);
        await tester.pump();
        await tester.pump();
        await tester.sendKeyEvent(LogicalKeyboardKey.enter);
        await tester.pump();
        await tester.pump();
        expect(_layer, findsOneWidget, reason: '$n');
        await tester.sendKeyEvent(LogicalKeyboardKey.escape);
        await tester.pump();
        await tester.pump();
        expect(_layer, findsNothing);
      }
    });

    testWidgets('offers another try when the full one failed', (
      WidgetTester tester,
    ) async {
      final _Core core = await view(tester);
      await _emit(
        tester,
        core,
        const PictureFailed(_chat, 1, FileTrouble.other),
      );
      await _tap(tester, find.widgetWithText(FilledButton, _l10n.photoRetry));
      expect(core.take(), <String>['show 1 full']);
    });
  });

  group('a one-time photo', () {
    final List<String> frames = <String>[];
    Object? answer = 5;

    setUp(() {
      frames.clear();
      answer = 5;
      TestWidgetsFlutterBinding.ensureInitialized().defaultBinaryMessenger
          .setMockMethodCallHandler(OnceShow.channel, (MethodCall call) async {
            frames.add(call.method);
            if (call.method != 'show') {
              return null;
            }
            return answer ?? (throw PlatformException(code: 'once'));
          });
    });

    Future<_Core> waiting(WidgetTester tester) async {
      final _Core core = await _open(tester, <Message>[_once]);
      expect(find.textContaining('hidden'), findsNothing);
      expect(find.text(_l10n.contentOneTime), findsOneWidget);
      expect(find.byType(PhotoBox), findsNothing);
      expect(core.take(), isEmpty);
      await _tap(tester, find.text(_l10n.onceOpen));
      expect(core.take(), <String>['once 9']);
      expect(find.byType(CircularProgressIndicator), findsOneWidget);
      return core;
    }

    // AUDIT.md U28: відкрите й те, чого не показуємо, — різне, а про своє видно, коли відкрили.
    testWidgets('tells whether it was opened', (WidgetTester tester) async {
      final SemanticsHandle handle = tester.ensureSemantics();
      final int sent =
          DateTime(2026, 12, 23, 3, 7).millisecondsSinceEpoch ~/ 1000;
      const int day = 86400;
      Message once(
        int id,
        OnceStage stage, {
        String detail = '',
        Delivery delivery = Delivery.sent,
      }) => Message(
        id: id,
        date: sent,
        out: stage == OnceStage.waiting || stage == OnceStage.seen,
        content: Content.oneTime,
        detail: detail,
        once: stage,
        delivery: delivery,
      );
      final Map<Message, String?> all = <Message, String?>{
        once(1, OnceStage.viewed): 'You already opened it',
        once(2, OnceStage.foreign): "Kilogram can't open it yet",
        once(3, OnceStage.waiting): 'Not opened yet',
        once(4, OnceStage.seen): 'Opened',
        once(5, OnceStage.seen, detail: '${sent + 120}'): 'Opened: 03:09',
        once(6, OnceStage.seen, detail: '${sent + day}'):
            'Opened: 24/12/2026 03:07',
        // Ще летить: відкривати нема чого.
        once(-1, OnceStage.waiting, delivery: Delivery.pending): null,
      };
      await _open(tester, all.keys.toList());
      expect(find.text(_l10n.contentOneTime), findsNWidgets(all.length));
      expect(find.text(_l10n.onceOpen), findsNothing);
      for (final String text in all.values.nonNulls) {
        expect(find.text(text), findsOneWidget);
        expect(
          find.bySemanticsLabel(RegExp('One-time media, $text, 03:07')),
          findsOneWidget,
        );
      }
      handle.dispose();
    });

    const OnceOpened opened = OnceOpened(
      _chat,
      9,
      width: 400,
      height: 300,
      left: Duration(seconds: 10),
    );

    Future<_Core> shown(WidgetTester tester) async {
      final _Core core = await waiting(tester);
      await _emit(tester, core, opened);
      expect(frames, <String>['show']);
      expect(tester.widget<Texture>(find.byType(Texture)).textureId, 5);
      expect(find.text(_l10n.onceLeft('0:10')), findsOneWidget);
      return core;
    }

    final Map<String, Future<void> Function(WidgetTester, _Core)> ways =
        <String, Future<void> Function(WidgetTester, _Core)>{
          'a tap': (WidgetTester tester, _) =>
              tester.tapAt(const Offset(500, 350)),
          'Esc': (WidgetTester tester, _) =>
              tester.sendKeyEvent(LogicalKeyboardKey.escape),
          'the button': (WidgetTester tester, _) =>
              tester.tap(find.byTooltip(_l10n.actionClose)),
          'a window without focus': (WidgetTester tester, _) async =>
              _state(tester, AppLifecycleState.inactive),
          'its message gone': (WidgetTester tester, _Core core) =>
              _emit(tester, core, const MessagesGone(_chat, <int>[9])),
          'the screen gone': (WidgetTester tester, _Core core) =>
              _emit(tester, core, const LockScreen()),
          'logging out': (WidgetTester tester, _Core core) =>
              _emit(tester, core, const LoginPhone()),
        };
    for (final MapEntry<String, Future<void> Function(WidgetTester, _Core)> way
        in ways.entries) {
      testWidgets('is closed by ${way.key}', (WidgetTester tester) async {
        final _Core core = await shown(tester);
        await way.value(tester, core);
        await tester.pump();
        await tester.pump();
        expect(core.take().where((String c) => c != 'unpick'), <String>[
          'close once',
        ]);
        expect(frames, <String>['show', 'hide']);
        expect(find.byType(Texture), findsNothing);
        expect(_layer, findsNothing);
      });

      testWidgets('is not even awaited after ${way.key}', (
        WidgetTester tester,
      ) async {
        final _Core core = await waiting(tester);
        await way.value(tester, core);
        await tester.pump();
        await tester.pump();
        expect(core.take(), <String>['close once']);
        expect(_layer, findsNothing);
        // Прийшло, коли його вже ніхто не чекає.
        await _emit(tester, core, opened);
        expect(find.byType(Texture), findsNothing);
        expect(frames, isEmpty);
      });
    }

    testWidgets('closed before it came stays closed', (
      WidgetTester tester,
    ) async {
      final _Core core = await waiting(tester);
      core.take();
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      // Саме це й зупиняє завантаження: без нього фото згоріло б непобаченим.
      expect(core.take(), <String>['close once']);
      await _emit(tester, core, opened);
      await _emit(tester, core, const OnceClosed(_chat, 9));
      expect(core.take(), isEmpty);
      expect(_layer, findsNothing);
      expect(find.byType(FileNotice), findsNothing);
    });

    testWidgets('closes by itself, and its time is only shown', (
      WidgetTester tester,
    ) async {
      final _Core core = await shown(tester);
      await tester.pump(const Duration(minutes: 1));
      expect(find.byType(Texture), findsOneWidget);
      await _emit(tester, core, const OnceClosed(_chat, 9));
      expect(find.byType(Texture), findsNothing);
      expect(core.take(), isEmpty);
      expect(frames, <String>['show', 'hide']);
      expect(find.byType(FileNotice), findsNothing);
    });

    testWidgets('stays in one point until the runner has painted it over', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[_once]);
      final Completer<Object?> painted = Completer<Object?>();
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        OnceShow.channel,
        (MethodCall call) =>
            call.method == 'show' ? Future<Object?>.value(5) : painted.future,
      );
      await _tap(tester, find.text(_l10n.onceOpen));
      await _emit(tester, core, opened);
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pump();
      await tester.pump();
      expect(_layer, findsNothing);
      expect(tester.getSize(find.byType(Texture)), const Size(1, 1));
      painted.complete();
      await tester.pump();
      await tester.pump();
      expect(find.byType(Texture), findsNothing);
    });

    testWidgets('that did not come is explained', (WidgetTester tester) async {
      final _Core core = await waiting(tester);
      await _emit(tester, core, const OnceClosed(_chat, 9, FileTrouble.gone));
      expect(_layer, findsNothing);
      expect(find.text(_l10n.fileFailedGone), findsOneWidget);
      await _tap(tester, find.text(_l10n.onceOpen));
      await _emit(
        tester,
        core,
        const OnceClosed(_chat, 9, FileTrouble.unreadable),
      );
      expect(find.text(_l10n.fileFailedUnreadable), findsOneWidget);
    });

    testWidgets('is closed when there is nothing to draw it with', (
      WidgetTester tester,
    ) async {
      final _Core core = await waiting(tester);
      answer = null;
      await _emit(tester, core, opened);
      expect(core.take(), <String>['close once']);
      expect(_layer, findsNothing);
      expect(find.text(_l10n.fileFailedOther), findsOneWidget);
    });

    testWidgets('cannot be saved, copied or sent on', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[_once]);
      expect(await _menu(tester, 9), <String>[
        _l10n.onceOpen,
        _l10n.messageReply,
        _l10n.actSelect,
        _l10n.dutyReact,
        _l10n.dutyFacts,
      ]);
      await _tap(tester, find.widgetWithText(MenuItemButton, _l10n.onceOpen));
      expect(core.take(), <String>['once 9']);
      await _emit(tester, core, opened);
      expect(
        tester
            .widgetList<IconButton>(
              find.descendant(
                of: find.byType(OnceView),
                matching: find.byType(IconButton),
              ),
            )
            .map((IconButton button) => button.tooltip),
        <String>[_l10n.actionClose],
      );
    });
  });

  group('a file to send', () {
    Finder chip(String label) => find.widgetWithText(RawChip, label);

    Future<_Core> picked(
      WidgetTester tester, {
      bool picture = true,
      ChatKind kind = ChatKind.person,
    }) async {
      final _Core core = await _open(tester, <Message>[_photo(1)], kind: kind);
      core.take();
      await _tap(tester, find.byTooltip(_l10n.attachPick));
      expect(core.take(), <String>['pick']);
      await _emit(
        tester,
        core,
        FilePicked(name: 'cat.jpg', size: 2048, picture: picture),
      );
      expect(find.text('cat.jpg'), findsOneWidget);
      return core;
    }

    Future<void> preview(WidgetTester tester, _Core core) async {
      await _emit(tester, core, PickedPicture(_pixels(30, 20)));
      await _decoded(tester, _image(30));
      expect(_image(30), findsOneWidget);
    }

    testWidgets('a photo is sent as a photo once it is seen', (
      WidgetTester tester,
    ) async {
      final _Core core = await picked(tester);
      // Поки невідомо, чи це фото, файлом воно не йде: у ньому можуть бути координати.
      await _type(tester, 'look');
      await _enter(tester);
      expect(core.take(), isEmpty);
      expect(chip(_l10n.contentPhoto), findsNothing);
      await preview(tester, core);
      await _enter(tester);
      expect(core.take(), <String>['photo 0 look']);
      // Другий Enter того самого не надсилає.
      await _enter(tester);
      expect(core.take(), isEmpty);
      await _emit(
        tester,
        core,
        const FileMoving(_chat, 0, done: 512, total: 2048),
      );
      expect(find.text(_l10n.fileProgress('512 B', '2 KB')), findsOneWidget);
      expect(_fieldText(tester), 'look');
      await _emit(tester, core, const FileMoved(_chat, 0));
      expect(find.text('cat.jpg'), findsNothing);
      expect(_fieldText(tester), '');
    });

    testWidgets('a video is sent as a video, a file or one-time', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[_photo(1)]);
      for (final (String? choice, String sent) in <(String?, String)>[
        (null, 'photo 0 '),
        (_l10n.contentFile, 'file 0 '),
        (_l10n.attachOneTime, 'photo 0  once 0'),
      ]) {
        await _tap(tester, find.byTooltip(_l10n.attachPick));
        await _emit(
          tester,
          core,
          const FilePicked(
            name: 'trip.mp4',
            size: 2048,
            picture: true,
            length: 65,
          ),
        );
        await preview(tester, core);
        core.take();
        expect(find.text('1:05 · 2 KB'), findsOneWidget);
        expect(chip(_l10n.contentVideo), findsOneWidget);
        expect(chip(_l10n.contentPhoto), findsNothing);
        // Що файл несе місце зйомки, сказано, лише коли піде саме він.
        expect(find.text(_l10n.attachPhotoAsFileNote), findsNothing);
        if (choice != null) {
          await _tap(tester, chip(choice));
        }
        expect(
          find.text(_l10n.attachPhotoAsFileNote),
          choice == _l10n.contentFile ? findsOneWidget : findsNothing,
        );
        await _enter(tester);
        expect(core.take(), <String>[sent]);
        await _emit(tester, core, const FileMoved(_chat, 0));
      }
    });

    testWidgets('a caption waits until the video is ready', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[_photo(1)]);
      FilePicked film({int length = 0, bool raw = false}) => FilePicked(
        name: 'trip.mp4',
        size: 2048,
        picture: !raw,
        length: length,
        raw: raw,
      );
      for (final bool raw in <bool>[false, true]) {
        await _tap(tester, find.byTooltip(_l10n.attachPick));
        await _emit(tester, core, film());
        expect(find.text('trip.mp4'), findsOneWidget);
        await _type(tester, 'look');
        core.take();
        await _enter(tester);
        expect(core.take(), isEmpty);
        await _emit(tester, core, film(length: raw ? 0 : 65, raw: raw));
        expect(find.text('trip.mp4'), findsOneWidget);
        if (!raw) {
          await _enter(tester);
          expect(core.take(), isEmpty);
          await preview(tester, core);
        }
        expect(
          find.text(_l10n.attachPhotoAsFileNote),
          raw ? findsOneWidget : findsNothing,
        );
        await _enter(tester);
        expect(core.take(), <String>[raw ? 'file 0 look' : 'photo 0 look']);
        await _emit(tester, core, const FileMoved(_chat, 0));
      }
    });

    testWidgets('photos and videos together are called both', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[_photo(1)]);
      await _tap(tester, find.byTooltip(_l10n.attachPick));
      for (int place = 0; place < 2; place++) {
        await _emit(
          tester,
          core,
          FilePicked(
            name: '$place',
            size: 1024,
            picture: true,
            length: place * 7,
            place: place,
            count: 2,
          ),
        );
      }
      await _emit(tester, core, PickedPicture(_pixels(30, 20)));
      await _emit(tester, core, PickedPicture(_pixels(31, 20), place: 1));
      await _decoded(tester, _image(31));
      expect(chip(_l10n.attachPhotosAndVideos), findsOneWidget);
      core.take();
      await _enter(tester);
      expect(core.take(), <String>['photos [0, 1] 0 ']);
    });

    testWidgets('a photo can go as a file or be one-time', (
      WidgetTester tester,
    ) async {
      final _Core core = await picked(tester);
      await preview(tester, core);
      expect(find.text(_l10n.attachOneTimeNote), findsNothing);
      await _tap(tester, chip(_l10n.attachOneTime));
      expect(find.text(_l10n.attachOneTimeNote), findsOneWidget);
      await _tap(tester, chip(_l10n.contentFile));
      expect(chip(_l10n.attachOneTime), findsNothing);
      expect(find.text(_l10n.attachOneTimeNote), findsNothing);
      expect(find.text(_l10n.attachPhotoAsFileNote), findsOneWidget);
      await _enter(tester);
      expect(core.take(), <String>['file 0 ']);
      await _emit(tester, core, const FileMoved(_chat, 0));

      await _tap(tester, find.byTooltip(_l10n.attachPick));
      await _emit(
        tester,
        core,
        const FilePicked(name: 'cat.jpg', size: 2048, picture: true),
      );
      await preview(tester, core);
      core.take();
      await _tap(tester, chip(_l10n.attachOneTime));
      await _tap(tester, find.byTooltip(_l10n.composerSend));
      expect(core.take(), <String>['photo 0  once 0']);
    });

    testWidgets('nothing is one-time in a secret chat', (
      WidgetTester tester,
    ) async {
      final _Core core = await picked(tester, kind: ChatKind.secret);
      await preview(tester, core);
      expect(chip(_l10n.contentPhoto), findsOneWidget);
      expect(chip(_l10n.attachOneTime), findsNothing);
      expect(find.text(_l10n.attachShortTimerNote), findsNothing);
      Future<void> timer(int seconds) => _emit(
        tester,
        core,
        ChatChanged(
          ChatInfo(
            chat: _chat,
            kind: ChatKind.secret,
            title: 'Оля',
            secret: SecretInfo(stage: SecretStage.open, timer: seconds),
          ),
        ),
      );
      // Що фото піде файлом, видно до надсилання; файлові про це казати нема чого.
      await timer(60);
      expect(find.text(_l10n.attachShortTimerNote), findsOneWidget);
      await _tap(tester, chip(_l10n.contentFile));
      expect(find.text(_l10n.attachShortTimerNote), findsNothing);
      await _tap(tester, chip(_l10n.contentPhoto));
      await timer(3600);
      expect(find.text(_l10n.attachShortTimerNote), findsNothing);
      await _enter(tester);
      expect(core.take(), <String>['photo 0 ']);
    });

    testWidgets('what leaves a secret chat is not stopped but removed', (
      WidgetTester tester,
    ) async {
      Message own(Delivery delivery) => Message(
        id: 7,
        date: 1000000,
        out: true,
        content: Content.file,
        detail: 'report.pdf',
        delivery: delivery,
        media: _fileMedia,
      );
      final _Core core = await _open(tester, <Message>[
        own(Delivery.pending),
      ], kind: ChatKind.secret);
      await _emit(
        tester,
        core,
        const FileMoving(_chat, 7, done: 1024 * 1024, total: 3 * 1024 * 1024),
      );
      final Finder progress = find.text(_l10n.fileProgress('1 MB', '3 MB'));
      expect(progress, findsOneWidget);
      expect(find.byTooltip(_l10n.fileStop), findsNothing);
      expect(await _menu(tester, 7), isNot(contains(_l10n.fileStop)));
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pump();
      // Номер той самий, а поступ після доставки не лишається.
      await _emit(
        tester,
        core,
        MessagesChanged(_chat, <Message>[own(Delivery.sent)]),
      );
      expect(progress, findsNothing);
      expect(find.byTooltip(_l10n.fileSave), findsOneWidget);
    });

    testWidgets('how long a one-time photo is shown is chosen', (
      WidgetTester tester,
    ) async {
      final _Core core = await picked(tester);
      await preview(tester, core);
      final String ten = _l10n.durationSeconds(10);
      expect(chip(ten), findsNothing);
      await _tap(tester, chip(_l10n.attachOneTime));
      expect(
        tester.widget<RawChip>(chip(_l10n.attachOnceView)).selected,
        isTrue,
      );
      await _tap(tester, chip(ten));
      expect(tester.widget<RawChip>(chip(ten)).selected, isTrue);
      await _enter(tester);
      expect(core.take(), <String>['photo 0  once 10']);
    });

    Future<_Core> several(WidgetTester tester) async {
      final _Core core = await _open(tester, <Message>[_photo(1)]);
      core.take();
      await _tap(tester, find.byTooltip(_l10n.attachPick));
      expect(core.take(), <String>['pick']);
      for (int place = 0; place < 3; place++) {
        await _emit(
          tester,
          core,
          FilePicked(
            name: 'file $place',
            size: 1024,
            picture: place != 1,
            place: place,
            count: 3,
          ),
        );
      }
      return core;
    }

    testWidgets('several go together, photos as photos', (
      WidgetTester tester,
    ) async {
      final _Core core = await several(tester);
      expect(find.text(_l10n.attachCount(3)), findsOneWidget);
      await _emit(tester, core, PickedPicture(_pixels(30, 20)));
      await _decoded(tester, _image(30));
      // Друге фото ще не перевірено.
      await _enter(tester);
      expect(core.take(), isEmpty);
      await _emit(tester, core, PickedPicture(_pixels(31, 20), place: 2));
      await _decoded(tester, _image(31));
      expect(find.text('3 KB'), findsOneWidget);
      expect(find.text(_l10n.attachAsIsNote(1)), findsNothing);
      // Одноразовим буває лише одне фото.
      expect(chip(_l10n.attachOneTime), findsNothing);
      await _type(tester, 'look');
      await _enter(tester);
      expect(core.take(), <String>['photos [0, 2] 0 look']);
      await _emit(tester, core, const FileMoved(_chat, 0));
      expect(find.text(_l10n.attachCount(3)), findsNothing);
    });

    testWidgets('each of several has its own caption and look', (
      WidgetTester tester,
    ) async {
      final _Core core = await several(tester);
      await _emit(tester, core, PickedPicture(_pixels(30, 20)));
      await _emit(tester, core, PickedPicture(_pixels(31, 20), place: 2));
      await _decoded(tester, _image(31));
      expect(find.text(_l10n.attachCaptionHint), findsOneWidget);
      Finder tile(int number) => find.bySemanticsLabel(
        '${_l10n.attachCaptionOf(number)}, file ${number - 1}',
      );
      Finder caption(int number) => find.byWidgetPredicate(
        (Widget widget) =>
            widget is MessageField &&
            widget.label == _l10n.attachCaptionOf(number),
      );
      await _tap(tester, tile(3));
      await tester.enterText(
        find.descendant(of: caption(3), matching: find.byType(EditableText)),
        'third',
      );
      await tester.pump();
      await _tap(tester, chip(_l10n.attachSpoilerOf(3)));
      // Файла, який піде файлом, під спойлер не сховаєш.
      await _tap(tester, tile(2));
      expect(chip(_l10n.attachSpoilerOf(2)), findsNothing);
      expect(caption(3), findsNothing);
      await _tap(tester, tile(2));
      await _tap(tester, chip(_l10n.attachHd));
      await _type(tester, 'all');
      await _enter(tester);
      expect(core.take(), <String>['photos [0, 2] 0 all hd']);
      expect(
        <(String, bool)>[
          for (final PickedLook look in core.looks) (look.text, look.spoiler),
        ],
        <(String, bool)>[('', false), ('', false), ('third', true)],
      );
    });

    testWidgets('takes the place of a sent one, looking as it was asked to', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, const <Message>[
        Message(
          id: 1,
          date: 1000000,
          out: true,
          canEdit: true,
          content: Content.photo,
          text: 'caption',
          media: _photoMedia,
        ),
      ]);
      core.take();
      await _menu(tester, 1);
      await _tap(
        tester,
        find.widgetWithText(MenuItemButton, _l10n.actReplaceFile),
      );
      expect(core.take(), contains('pick'));
      await _emit(
        tester,
        core,
        const FilePicked(name: 'cat.jpg', size: 2048, picture: true),
      );
      await preview(tester, core);
      await _tap(tester, chip(_l10n.attachSpoiler));
      await _tap(tester, chip(_l10n.attachHd));
      await _enter(tester);
      final Invocation asked = core.acts.calls.lastWhere(
        (Invocation call) => call.memberName == #replaceFile,
      );
      expect(asked.positionalArguments, <Object>[_chat, 1, 'caption']);
      expect(asked.namedArguments[#hd], isTrue);
      final PickedLook look = asked.namedArguments[#look]! as PickedLook;
      expect((look.place, look.photo, look.spoiler), (0, true, true));
    });

    testWidgets('a text with no file left to caption is not sent', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[_photo(1)]);
      Finder tile(int number) => find.bySemanticsLabel(
        '${_l10n.attachCaptionOf(number)}, file ${number - 1}',
      );
      await _tap(tester, find.byTooltip(_l10n.attachPick));
      for (int place = 0; place < 2; place++) {
        await _emit(
          tester,
          core,
          FilePicked(name: 'file $place', size: 1, place: place, count: 2),
        );
      }
      core.take();
      await _type(tester, 'all');
      for (int number = 1; number <= 2; number++) {
        expect(find.text(_l10n.attachCaptionNoPlace), findsNothing);
        await _tap(tester, tile(number));
        await tester.enterText(
          find.descendant(
            of: find.byWidgetPredicate(
              (Widget widget) =>
                  widget is MessageField &&
                  widget.label == _l10n.attachCaptionOf(number),
            ),
            matching: find.byType(EditableText),
          ),
          'own $number',
        );
        await tester.pump();
      }
      expect(find.text(_l10n.attachCaptionNoPlace), findsOneWidget);
      await _enter(tester);
      expect(core.take(), isEmpty);
      // Набране й вибране лишились: досить прибрати зайве.
      await _tap(tester, tile(2));
      await _type(tester, '');
      expect(find.text(_l10n.attachCaptionNoPlace), findsNothing);
      await _enter(tester);
      expect(core.take(), <String>['file 0 ']);
    });

    testWidgets('several can all go as files', (WidgetTester tester) async {
      final _Core core = await several(tester);
      await _emit(tester, core, PickedPicture(_pixels(30, 20)));
      await _emit(tester, core, const PickedPicture(null, place: 2));
      await _decoded(tester, _image(30));
      // «Фото», а одне з них — лише файлом, тобто з місцем зйомки: про це сказано.
      expect(find.text(_l10n.attachAsIsNote(1)), findsOneWidget);
      await _tap(tester, chip(_l10n.contentFile));
      expect(find.text(_l10n.attachAsIsNote(2)), findsOneWidget);
      await _enter(tester);
      expect(core.take(), <String>['file 0 ']);
    });

    testWidgets('a picture we cannot read is told to go as it is', (
      WidgetTester tester,
    ) async {
      for (final (String name, bool raw, bool warned) in <(String, bool, bool)>[
        ('IMG_1.HEIC', false, true),
        ('clip.mp4', false, true),
        ('notes.txt', false, false),
        // Назва мовчить, а ядро впізнало відео.
        ('VID_1.insv', true, true),
      ]) {
        final _Core core = await _open(tester, <Message>[_photo(1)]);
        await _tap(tester, find.byTooltip(_l10n.attachPick));
        await _emit(tester, core, FilePicked(name: name, size: 1024, raw: raw));
        expect(
          find.text(_l10n.attachPhotoAsFileNote),
          warned ? findsOneWidget : findsNothing,
          reason: name,
        );
        await tester.pumpWidget(const SizedBox());
      }
    });

    testWidgets('one that came out of turn is not taken', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[_photo(1)]);
      await _tap(tester, find.byTooltip(_l10n.attachPick));
      core.take();
      await _emit(
        tester,
        core,
        const FilePicked(name: 'b', size: 1, place: 1, count: 2),
      );
      expect(core.take(), <String>['unpick']);
      expect(find.text(_l10n.attachCount(2)), findsNothing);
    });

    testWidgets('a caption keeps its look, and a one-time one is no draft', (
      WidgetTester tester,
    ) async {
      final _Core core = await picked(tester);
      Future<List<String>> drafts() async {
        await tester.pump(const Duration(milliseconds: 800));
        return core.talk.take();
      }

      await preview(tester, core);
      core.talk.take();
      // Підпис одноразовим можуть зробити й потім: чернеткою він не стає зовсім (AUDIT.md S124).
      await _type(tester, 'secret');
      expect(await drafts(), isEmpty);
      // Набране ще до вибору вже могло нею стати, і вона зникає.
      await _emit(
        tester,
        core,
        const TalkChanged(DraftChanged(Draft(chat: _chat, text: 'early'))),
      );
      expect(_fieldText(tester), 'secret');
      await _tap(tester, chip(_l10n.attachOneTime));
      expect(await drafts(), <String>['saveDraft(draft 0 0 "")']);
      await _type(tester, 'secret too');
      expect(await drafts(), isEmpty);

      tester.widget<TextField>(_field).controller!.selection =
          const TextSelection(baseOffset: 0, extentOffset: 6);
      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.keyB);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      await tester.pump();
      core.take();
      await _tap(tester, find.byTooltip(_l10n.composerSend));
      expect(core.take(), <String>['photo 0 secret too once 0']);
      expect(
        core.marks.map((Mark mark) => (mark.kind, mark.start, mark.len)),
        <(MarkKind, int, int)>[(MarkKind.bold, 0, 6)],
      );
      // Не пішло: підпис лишається в полі, але чернеткою стане, лише коли його змінять.
      await _emit(tester, core, const FileMoved(_chat, 0, FileTrouble.gone));
      expect(_fieldText(tester), 'secret too');
      expect(await drafts(), isEmpty);
      await _type(tester, 'not secret');
      expect(await drafts(), <String>['saveDraft(draft 0 0 "not secret")']);
    });

    testWidgets('one-time is only for a person', (WidgetTester tester) async {
      // У секретному чаті одноразове — це таймер самого чату (secret_chats_test.dart).
      for (final ChatKind kind in ChatKind.values.where(
        (ChatKind kind) => kind != ChatKind.secret,
      )) {
        final _Core core = await picked(tester, kind: kind);
        await preview(tester, core);
        expect(chip(_l10n.contentPhoto), findsOneWidget);
        expect(
          chip(_l10n.attachOneTime),
          kind == ChatKind.person ? findsOneWidget : findsNothing,
          reason: kind.name,
        );
        await tester.pumpWidget(const SizedBox());
      }
    });

    testWidgets('what only looks like a photo goes as a file', (
      WidgetTester tester,
    ) async {
      final _Core core = await picked(tester);
      await _emit(tester, core, const PickedPicture(null));
      await _decoded(tester, find.text(_l10n.attachPhotoAsFileNote));
      expect(chip(_l10n.contentPhoto), findsNothing);
      expect(find.text(_l10n.attachPhotoAsFileNote), findsOneWidget);
      await _enter(tester);
      expect(core.take(), <String>['file 0 ']);
    });

    testWidgets('a caption too long is not sent and not cut', (
      WidgetTester tester,
    ) async {
      final _Core core = await picked(tester, picture: false);
      final String text = 'a' * (captionMax + 1);
      await _type(tester, text);
      expect(find.text(_l10n.attachCaptionTooLong(captionMax)), findsOneWidget);
      await _enter(tester);
      expect(core.take(), isEmpty);
      expect(_fieldText(tester), text);
      await _type(tester, 'a' * captionMax);
      await _enter(tester);
      expect(core.take(), hasLength(1));
    });

    testWidgets('a refusal keeps what was typed', (WidgetTester tester) async {
      final _Core core = await picked(tester, picture: false);
      await _type(tester, 'words');
      core.takes = false;
      await _enter(tester);
      expect(find.text(_l10n.chatFailedTooLong), findsOneWidget);
      expect(find.text('cat.jpg'), findsOneWidget);
      expect(_fieldText(tester), 'words');

      core.takes = true;
      await _enter(tester);
      await _emit(tester, core, const FileMoved(_chat, 0, FileTrouble.noSpace));
      expect(find.text(_l10n.fileFailedNoSpace), findsOneWidget);
      expect(_fieldText(tester), 'words');
      // Файла ядро вже не тримає: його вибирають знову.
      expect(find.text('cat.jpg'), findsNothing);
      core.take();
      await _enter(tester);
      expect(core.take(), <String>['text words']);
    });

    testWidgets('what is typed while it goes stays', (
      WidgetTester tester,
    ) async {
      final _Core core = await picked(tester, picture: false);
      await _type(tester, 'one');
      await _enter(tester);
      await _type(tester, 'two');
      await _emit(tester, core, const FileMoved(_chat, 0));
      expect(_fieldText(tester), 'two');
    });

    testWidgets('can be put back, and the core hears about it', (
      WidgetTester tester,
    ) async {
      final _Core core = await picked(tester, picture: false);
      await _type(tester, 'words');
      await _tap(tester, find.byTooltip(_l10n.attachRemove));
      expect(core.take(), <String>['unpick']);
      expect(find.text('cat.jpg'), findsNothing);
      expect(_fieldText(tester), 'words');
      // Скасоване надсилання — мовчки.
      await _emit(
        tester,
        core,
        const FileMoved(_chat, 0, FileTrouble.cancelled),
      );
      expect(find.byType(FileNotice), findsNothing);
      expect(_fieldText(tester), 'words');
    });

    testWidgets('not chosen: silent when cancelled, explained otherwise', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[_photo(1)]);
      for (final FileTrouble trouble in <FileTrouble>[
        FileTrouble.cancelled,
        FileTrouble.noDialog,
      ]) {
        await _tap(tester, find.byTooltip(_l10n.attachPick));
        await _emit(tester, core, FileNotPicked(trouble));
        expect(
          find.byType(FileNotice),
          trouble == FileTrouble.cancelled ? findsNothing : findsOneWidget,
        );
      }
      expect(core.take(), containsAllInOrder(<String>['pick', 'pick']));
    });

    testWidgets('never follows the person into another chat', (
      WidgetTester tester,
    ) async {
      final _Core core = await picked(tester, picture: false);
      await _tap(tester, find.byKey(const ValueKey<int>(_chat + 1)));
      expect(core.take(), <String>['unpick']);
      expect(find.text('cat.jpg'), findsNothing);
      // Діалог із попереднього чату закрили вже тут.
      await _emit(tester, core, const FilePicked(name: 'cat.jpg', size: 1));
      expect(core.take(), <String>['unpick']);
      expect(find.text('cat.jpg'), findsNothing);
    });

    testWidgets('an accepted one is not dropped with its chat', (
      WidgetTester tester,
    ) async {
      final _Core core = await picked(tester, picture: false);
      await _enter(tester);
      core.take();
      await _tap(tester, find.byKey(const ValueKey<int>(_chat + 1)));
      expect(core.take(), isEmpty);
    });

    testWidgets('waits while a message is being edited', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[
        const Message(
          id: 1,
          date: 1000000,
          out: true,
          text: 'old',
          canEdit: true,
        ),
      ]);
      await _tap(tester, find.byTooltip(_l10n.attachPick));
      await _emit(tester, core, const FilePicked(name: 'a.zip', size: 1));
      await _type(tester, 'caption');
      await _menu(tester, 1);
      await _tap(
        tester,
        find.widgetWithText(MenuItemButton, _l10n.messageEdit),
      );
      expect(find.text('a.zip'), findsNothing);
      core.take();
      await _enter(tester);
      expect(core.take(), <String>['edit 1 old']);
      expect(find.text('a.zip'), findsOneWidget);
      expect(_fieldText(tester), 'caption');
    });
  });

  for (final String locale in <String>['en', 'uk', 'ru']) {
    testWidgets('$locale: media fits a small window', (
      WidgetTester tester,
    ) async {
      tester.platformDispatcher.textScaleFactorTestValue = 2;
      addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
      final AppLocalizations l10n = lookupAppLocalizations(Locale(locale));
      final _Core core = await _open(
        tester,
        <Message>[
          Message(
            id: 7,
            date: 1000000,
            content: Content.file,
            detail: 'щ' * 90,
            media: _fileMedia,
          ),
          _once,
          _photo(1),
        ],
        size: const Size(320, 240),
        locale: Locale(locale),
      );
      await _emit(
        tester,
        core,
        const PictureFailed(_chat, 1, FileTrouble.other),
      );
      await _emit(
        tester,
        core,
        const FileMoving(_chat, 7, done: 1, total: 1 << 40),
      );
      await _emit(
        tester,
        core,
        const FileMoved(_chat, 1, FileTrouble.noDialog),
      );
      // Низ прокручується: про невдачу сказано вище, ніж саме поле.
      await tester.ensureVisible(find.byTooltip(l10n.attachPick));
      await _tap(tester, find.byTooltip(l10n.attachPick));
      await _emit(
        tester,
        core,
        FilePicked(name: 'щ' * 90, size: 1 << 40, picture: true),
      );
      await _emit(tester, core, PickedPicture(_pixels(30, 20)));
      await _decoded(tester, find.text(l10n.attachOneTime));
      await _type(tester, 'щ' * (captionMax + 1));
      expect(find.text(l10n.attachOneTime), findsOneWidget);
    });
  }

  // Увесь шлях справжніми відповідями фейкового ядра, а не тесту.
  testWidgets('the fake core shows, saves and sends', (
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
      for (int n = 0; n < 15; n++) {
        await tester.pump(const Duration(milliseconds: 25));
      }
      await _decoded(tester);
    }

    await tester.pumpWidget(KilogramApp(core: core));
    core.emit(const AccountChanged('Я'));
    await settle();
    await tester.tap(find.text(_l10n.chatSaved));
    await settle();
    await tester.tap(find.byTooltip(_l10n.attachPick));
    await settle();
    expect(_image(640), findsOneWidget);
    await _type(tester, 'hello');
    await _enter(tester);
    await settle();
    await settle();
    expect(find.byType(PhotoBox), findsOneWidget);
    expect(_image(640, inside: find.byType(PhotoBox)), findsOneWidget);
    expect(find.text('hello'), findsOneWidget);
    await tester.pumpWidget(const SizedBox());
    await tester.pump(const Duration(seconds: 1));
  });
}
