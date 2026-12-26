import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/app.dart';
import 'package:kilogram/src/chats/films.dart';
import 'package:kilogram/src/content/film.dart';
import 'package:kilogram/src/content/photo.dart';
import 'package:kilogram/src/core/binding.dart';
import 'package:kilogram/src/core/core_client.dart';
import 'package:kilogram/src/core/full_screen.dart';
import 'package:kilogram/src/design/parts/app_icon.dart';
import 'package:kilogram/src/dev/fake_core_client.dart';
import 'package:kilogram/src/l10n/generated/app_localizations.dart';
import 'package:kilogram/src/screens/film_view.dart';
import 'package:kilogram/src/screens/film_window.dart';
import 'package:kilogram/src/widgets/window_layer.dart';
import 'package:material_ui/material_ui.dart';

import 'support.dart';

const int _chat = 5;
final AppLocalizations _l10n = lookupAppLocalizations(const Locale('en'));

class _Core extends FakeCoreClient {
  _Core() : super(first: const SessionScreen());

  final List<String> commands = <String>[];
  final Map<int, int> shown = <int, int>{};
  int take = 0;
  int at = 0;

  List<String> said() {
    final List<String> said = List<String>.of(commands);
    commands.clear();
    return said;
  }

  @override
  FilmTake? playFilm(
    int chat,
    int id, {
    required int from,
    required bool loud,
    required int side,
    bool tapped = false,
    VoiceSpeed speed = VoiceSpeed.usual,
    int volume = 100,
    int? instead,
  }) {
    final int place = shown.remove(instead) ?? 0;
    shown[++take] = place;
    commands.add('film $id $from ×${speed.times} $volume%');
    return (take: take, place: place);
  }

  @override
  int? pauseFilm(int take) => at;

  @override
  void stopFilm(int take) {
    commands.add('stop');
    shown.remove(take);
  }

  @override
  int? filmAt(int take) => shown.containsKey(take) ? at : null;

  @override
  void showPicture(
    int chat,
    int id, {
    required bool full,
    required int side,
    PictureNeed need = PictureNeed.seen,
  }) {
    if (full) {
      commands.add('full $id');
    }
  }

  @override
  void showChats({
    required int first,
    required int count,
    ChatPlace place = ChatPlace.all,
  }) {}

  @override
  void openChat(int chat, {int at = 0}) => commands.add('open $chat $at');

  @override
  void closeChat() {}

  @override
  void loadHistory(int chat, {required int from, required bool newer}) =>
      commands.add('history $from ${newer ? 'newer' : 'older'}');

  @override
  void readChat(int chat, int id) {}
}

Message _photo(int id, {bool spoiler = false, bool protected = false}) =>
    Message(
      id: id,
      date: 1000000,
      content: Content.photo,
      protected: protected,
      media: Media(
        width: 800,
        height: 600,
        size: 1000,
        picture: true,
        save: true,
        kind: MediaKind.picture,
        spoiler: spoiler,
      ),
    );

Message _film(int id) => Message(
  id: id,
  date: 1000000,
  content: Content.video,
  media: const Media(
    width: 640,
    height: 360,
    size: 1024,
    save: true,
    kind: MediaKind.video,
    film: FilmPreview(seconds: 65),
  ),
);

FilmShown _shown(int take) =>
    FilmShown(take, width: 640, height: 360, length: 65000, loud: true);

Future<void> _emit(WidgetTester tester, _Core core, CoreEvent event) async {
  core.emit(event);
  await tester.pump();
  await tester.pump();
}

Future<void> _tap(WidgetTester tester, Finder what) async {
  await tester.tap(what);
  await tester.pump();
  await tester.pump();
}

Future<_Core> _open(
  WidgetTester tester,
  List<Message> messages, {
  bool start = true,
  ChatKind kind = ChatKind.person,
  ChatKind other = ChatKind.person,
}) async {
  tester.view.devicePixelRatio = 1;
  tester.view.physicalSize = const Size(1000, 900);
  addTearDown(tester.view.reset);
  tester.platformDispatcher.localesTestValue = <Locale>[const Locale('en')];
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
          ChatRow(chat: _chat + 1, kind: other, title: 'Петро'),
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
        start: start,
        end: true,
        messages: messages,
      ),
    ),
  );
  core.said();
  return core;
}

/// Фото [id] на все вікно.
Finder _full(int id) => find.descendant(
  of: find.byType(WindowLayer),
  matching: find.byWidgetPredicate(
    (Widget widget) => widget is MessagePicture && widget.id == id,
  ),
);

void main() {
  late List<String> frames;

  setUp(() {
    TestWidgetsFlutterBinding.ensureInitialized();
    frames = <String>[];
    for (int place = 0; place < 3; place++) {
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(Films.channelOf(place), (
            MethodCall call,
          ) async {
            frames.add('${call.method} $place');
            return call.method == 'show' ? 70 + place : null;
          });
    }
  });

  group('photos', () {
    testWidgets('turn with the keys and the buttons, past what is hidden', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[
        _photo(1),
        _photo(2, spoiler: true),
        const Message(id: 3, date: 1000000, text: 'words'),
        _photo(4),
      ]);
      await _tap(tester, find.byType(PhotoFace).last);
      expect(_full(4), findsOneWidget);
      expect(core.said(), <String>['full 4']);
      expect(find.byTooltip(_l10n.viewerNewer), findsNothing);
      await tester.sendKeyEvent(LogicalKeyboardKey.arrowLeft);
      await tester.pump();
      expect(_full(1), findsOneWidget);
      expect(core.said(), <String>['full 1']);
      // Далі історії немає.
      expect(find.byTooltip(_l10n.viewerOlder), findsNothing);
      await _tap(tester, find.byTooltip(_l10n.viewerNewer));
      expect(_full(4), findsOneWidget);
    });

    // Стрілка, яку вимкнули б на час пошуку, віддала б фокус «Закрити».
    testWidgets('stay open when the button of the older is pressed twice', (
      WidgetTester tester,
    ) async {
      await _open(tester, <Message>[_photo(10)], start: false);
      await _tap(tester, find.byType(PhotoFace));
      Focus.of(
        tester.element(
          find.descendant(
            of: find.byTooltip(_l10n.viewerOlder),
            matching: find.byType(AppIconView),
          ),
        ),
      ).requestFocus();
      await tester.pump();
      for (int time = 0; time < 2; time++) {
        await tester.sendKeyEvent(LogicalKeyboardKey.space);
        await tester.pump();
      }
      expect(find.byType(CircularProgressIndicator), findsWidgets);
      expect(_full(10), findsOneWidget);
    });

    testWidgets('go on into the history that is not here yet', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[
        _photo(10),
      ], start: false);
      core.said();
      await _tap(tester, find.byType(PhotoFace));
      core.said();
      await _tap(tester, find.byTooltip(_l10n.viewerOlder));
      expect(_full(10), findsOneWidget);
      await _emit(
        tester,
        core,
        HistoryLoaded(
          History(
            chat: _chat,
            part: HistoryPart.older,
            start: true,
            end: true,
            messages: <Message>[_photo(8)],
          ),
        ),
      );
      expect(_full(8), findsOneWidget);
    });

    testWidgets('zoom with a double click and the keys', (
      WidgetTester tester,
    ) async {
      await _open(tester, <Message>[_photo(1)]);
      await _tap(tester, find.byType(PhotoFace));
      double scale() => tester
          .widget<InteractiveViewer>(find.byType(InteractiveViewer))
          .transformationController!
          .value
          .getMaxScaleOnAxis();
      expect(scale(), 1);
      final Offset at = tester.getCenter(find.byType(InteractiveViewer));
      await tester.tapAt(at);
      await tester.pump(const Duration(milliseconds: 80));
      await tester.tapAt(at);
      await tester.pump();
      expect(scale(), greaterThan(2));
      await tester.sendKeyEvent(LogicalKeyboardKey.digit0, character: '0');
      expect(scale(), 1);
      await tester.sendKeyEvent(LogicalKeyboardKey.equal, character: '=');
      expect(scale(), 1.5);
      await tester.sendKeyEvent(LogicalKeyboardKey.minus, character: '-');
      expect(scale(), closeTo(1, 0.001));
      // Закрите збільшеним відкривається знову цілим.
      await tester.sendKeyEvent(LogicalKeyboardKey.equal, character: '=');
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pump();
      expect(find.byType(InteractiveViewer), findsNothing);
      await _tap(tester, find.byType(PhotoFace));
      expect(scale(), 1);
      await tester.pump(const Duration(milliseconds: 400));
    });

    // Розгортання бере фото за ключем, а гортання міняє його під тим самим ключем.
    testWidgets('turn while they unfold and fold where they are', (
      WidgetTester tester,
    ) async {
      moves(on: true);
      await _open(tester, <Message>[_photo(1), _film(2), _photo(3)]);
      await _tap(tester, find.byType(PhotoFace).last);
      await tester.pump(const Duration(milliseconds: 50));
      expect(_full(3), findsOneWidget);
      await tester.sendKeyEvent(LogicalKeyboardKey.arrowLeft);
      await tester.pump(const Duration(milliseconds: 50));
      expect(find.byType(FilmStage), findsOneWidget);
      await tester.sendKeyEvent(LogicalKeyboardKey.arrowLeft);
      await tester.pump(const Duration(milliseconds: 400));
      expect(_full(1), findsOneWidget);
      await tester.sendKeyEvent(LogicalKeyboardKey.equal, character: '=');
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pump();
      expect(_full(1), findsNothing);
      await tester.pump(const Duration(milliseconds: 400));
      expect(find.byType(WindowLayer), findsNothing);
      expect(tester.takeException(), isNull);
    });

    testWidgets('are copied with the mark, unless it is forbidden', (
      WidgetTester tester,
    ) async {
      final List<int> copied = <int>[];
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        const MethodChannel(GuardedMessenger.channel),
        (MethodCall call) async {
          expect(call.method, 'copyPicture');
          copied.addAll((call.arguments as Uint8List).take(4));
          return null;
        },
      );
      final _Core core = await _open(tester, <Message>[
        _photo(1, protected: true),
        _photo(2),
      ]);
      await _tap(tester, find.byType(PhotoFace).last);
      core.emit(
        PictureArrived(
          _chat,
          2,
          Pixels(width: 2, height: 2, rgba: Uint8List(16)),
          full: true,
        ),
      );
      final Finder ready = find.byWidgetPredicate(
        (Widget widget) => widget is RawImage && widget.image?.width == 2,
      );
      for (int i = 0; i < 100 && ready.evaluate().isEmpty; i++) {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 20)),
        );
        await tester.pump();
      }
      await tester.tap(find.byTooltip(_l10n.photoCopy));
      for (int i = 0; i < 100 && copied.isEmpty; i++) {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 20)),
        );
      }
      expect(copied, <int>[0x89, 0x50, 0x4e, 0x47]);
      await _tap(tester, find.byTooltip(_l10n.viewerOlder));
      expect(_full(1), findsOneWidget);
      expect(find.byTooltip(_l10n.photoCopy), findsNothing);
    });

    testWidgets('under a spoiler are shown by a press, and opened by another', (
      WidgetTester tester,
    ) async {
      await _open(tester, <Message>[_photo(1, spoiler: true)]);
      final Finder veil = find.bySemanticsLabel(_l10n.spoilerShow);
      expect(find.byType(MessagePicture), findsNothing);
      await _tap(tester, veil);
      expect(veil, findsNothing);
      expect(find.byType(WindowLayer), findsNothing);
      await _tap(tester, find.byType(PhotoFace));
      expect(_full(1), findsOneWidget);
      // Чат закрили й відкрили знову: сховане — знову сховане.
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pump();
      await _tap(tester, find.byKey(const ValueKey<int>(_chat + 1)));
      await _tap(tester, find.byKey(const ValueKey<int>(_chat)));
      expect(veil, findsOneWidget);
    });

    testWidgets('take the whole screen, and give it back', (
      WidgetTester tester,
    ) async {
      final List<Object?> asked = <Object?>[];
      const MethodChannel channel = MethodChannel(FullScreen.channel);
      final TestDefaultBinaryMessenger messenger =
          tester.binding.defaultBinaryMessenger
            ..setMockMethodCallHandler(channel, (MethodCall call) async {
              asked.add(call.arguments);
              return null;
            });
      Future<void> heard({required bool on}) => messenger.handlePlatformMessage(
        FullScreen.channel,
        const StandardMethodCodec().encodeMethodCall(
          MethodCall('fullscreen', on),
        ),
        null,
      );
      await _open(tester, <Message>[_photo(1)]);
      await _tap(tester, find.byType(PhotoFace));
      await _tap(tester, find.byTooltip(_l10n.viewerFullScreen));
      expect(asked, <bool>[true]);
      await heard(on: true);
      await tester.pump();
      expect(find.byTooltip(_l10n.viewerFullScreenExit), findsOneWidget);
      await _tap(tester, find.byTooltip(_l10n.actionClose));
      expect(asked, <bool>[true, false]);
      await heard(on: false);
      // Розгорнуте самою людиною лишається їй.
      await _tap(tester, find.byType(PhotoFace));
      await heard(on: true);
      await _tap(tester, find.byTooltip(_l10n.actionClose));
      expect(asked, <bool>[true, false]);
      await heard(on: false);
    });
  });

  group('a video', () {
    testWidgets('goes on from its place louder, quieter and faster', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[_film(1), _film(2)]);
      await _tap(tester, find.byType(FilmFace).first);
      await _emit(tester, core, _shown(1));
      expect(core.said(), <String>['film 1 0 ×1.0 100%']);
      core.at = 7000;
      await _tap(tester, find.byTooltip(_l10n.filmSoundOff));
      expect(core.said(), <String>['film 1 7000 ×1.0 0%']);
      await _tap(tester, find.byTooltip(_l10n.filmSoundOn));
      expect(core.said(), <String>['film 1 7000 ×1.0 100%']);
      await _tap(tester, find.byTooltip(_l10n.voiceSpeedChange));
      expect(core.said(), <String>['film 1 7000 ×1.5 100%']);
      await tester.tapAt(tester.getCenter(find.byType(Slider).last));
      await tester.pump();
      expect(core.said(), <String>['film 1 7000 ×1.5 50%']);
      // Наступне грає так само.
      await _tap(tester, find.byTooltip(_l10n.viewerNewer));
      expect(core.said(), <String>['stop', 'film 2 0 ×1.5 50%']);
    });

    testWidgets('plays small over another chat and comes back', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[_film(1)]);
      await _tap(tester, find.byType(FilmFace));
      await _emit(tester, core, _shown(1));
      core.said();
      await _tap(tester, find.byTooltip(_l10n.filmShrink));
      expect(find.byType(FilmStage), findsNothing);
      final Finder small = find.descendant(
        of: find.byType(FilmWindow),
        matching: find.byType(Texture),
      );
      expect(small, findsOneWidget);
      // Його можна пересунути, але за край — ні.
      final Offset before = tester.getTopLeft(small);
      await tester.drag(small, const Offset(-100, -100));
      await tester.pump();
      expect(tester.getTopLeft(small).dx, lessThan(before.dx));
      await tester.drag(small, const Offset(5000, 5000));
      await tester.pump();
      expect(tester.getBottomRight(small), const Offset(1000, 900));

      await _tap(tester, find.byKey(const ValueKey<int>(_chat + 1)));
      expect(small, findsOneWidget);
      expect(core.said(), isNot(contains('stop')));
      core.at = 9000;
      await _tap(tester, find.byTooltip(_l10n.filmEnlarge));
      expect(small, findsNothing);
      expect(find.byType(FilmStage), findsOneWidget);
      final List<String> said = core.said();
      expect(said, contains('open $_chat 1'));
      expect(said, isNot(contains('stop')));
      expect(frames, <String>['show 0'], reason: 'the same picture goes on');
      await tester.pump(const Duration(milliseconds: 400));
    });

    testWidgets('stops with its message and with the button', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[_film(1)]);
      Future<void> shrink() async {
        await _tap(tester, find.byType(FilmFace));
        await _emit(tester, core, _shown(core.take));
        await _tap(tester, find.byTooltip(_l10n.filmShrink));
        core.said();
      }

      await shrink();
      await _tap(
        tester,
        find.descendant(
          of: find.byType(FilmWindow),
          matching: find.byTooltip(_l10n.actionClose),
        ),
      );
      expect(core.said(), <String>['stop']);
      await shrink();
      await _emit(tester, core, const MessagesGone(_chat, <int>[1]));
      expect(core.said(), contains('stop'));
      expect(find.byType(Texture), findsNothing);
    });

    testWidgets('of a secret chat does not outlive it on the screen', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[
        _film(1),
      ], kind: ChatKind.secret);
      await _tap(tester, find.byType(FilmFace));
      await _emit(tester, core, _shown(1));
      await _tap(tester, find.byTooltip(_l10n.filmShrink));
      core.said();
      await _tap(tester, find.byKey(const ValueKey<int>(_chat + 1)));
      expect(core.said(), contains('stop'));
      expect(find.byType(Texture), findsNothing);
    });

    testWidgets('of another chat goes on after a secret one is left', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[
        _film(1),
      ], other: ChatKind.secret);
      await _tap(tester, find.byType(FilmFace));
      await _emit(tester, core, _shown(1));
      await _tap(tester, find.byTooltip(_l10n.filmShrink));
      await _tap(tester, find.byKey(const ValueKey<int>(_chat + 1)));
      core.said();
      await _tap(tester, find.byTooltip(_l10n.filmEnlarge));
      expect(core.said(), isNot(contains('stop')));
      expect(find.byType(FilmStage), findsOneWidget);
      await tester.pump(const Duration(milliseconds: 400));
    });
  });
}
