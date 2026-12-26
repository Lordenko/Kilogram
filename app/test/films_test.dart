import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/app.dart';
import 'package:kilogram/src/chats/films.dart';
import 'package:kilogram/src/content/film.dart';
import 'package:kilogram/src/core/core_client.dart';
import 'package:kilogram/src/dev/fake_core_client.dart';
import 'package:kilogram/src/l10n/generated/app_localizations.dart';
import 'package:kilogram/src/screens/film_view.dart';
import 'package:kilogram/src/screens/once_view.dart';
import 'package:kilogram/src/widgets/screen_body.dart';
import 'package:kilogram/src/widgets/window_layer.dart';
import 'package:material_ui/material_ui.dart';

final AppLocalizations _l10n = lookupAppLocalizations(const Locale('en'));

const int _chat = 5;

/// Міст, як його бачить Dart: три місця, номер на кожен показ. Події шле сам тест.
class _Core extends FakeCoreClient {
  _Core() : super(first: const SessionScreen());

  final List<String> commands = <String>[];

  /// Показ → його місце.
  final Map<int, int> shown = <int, int>{};

  /// Де показ зараз, мілісекунд.
  int at = 0;
  int take = 0;

  /// Скільки разів вікно сказало, що живе.
  int alive = 0;

  @override
  void filming() => alive++;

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
    final int place =
        shown.remove(instead) ??
        <int>[0, 1, 2].firstWhere(
          (int place) => !shown.containsValue(place),
          orElse: () => -1,
        );
    if (place < 0) {
      return null;
    }
    shown[++take] = place;
    commands.add(
      'film $id $from $side${loud ? ' loud' : ''}'
      '${speed == VoiceSpeed.usual ? '' : ' ×${speed.times}'}'
      '${volume == 100 ? '' : ' $volume%'}'
      '${instead == null ? '' : ' instead'}',
    );
    return (take: take, place: place);
  }

  @override
  int? pauseFilm(int take) {
    commands.add('pause');
    return at;
  }

  @override
  void stopFilm(int take) {
    commands.add('stop');
    shown.remove(take);
  }

  @override
  int? filmAt(int take) => shown.containsKey(take) ? at : null;

  @override
  void openOnce(int chat, int id) => commands.add('once $id');

  @override
  void closeOnce() => commands.add('close once');

  @override
  void playVoice(
    int chat,
    int id, {
    required int from,
    required VoiceSpeed speed,
  }) => commands.add('voice $id');

  @override
  void stopVoice() => commands.add('silence');

  @override
  void showPicture(
    int chat,
    int id, {
    required bool full,
    required int side,
    PictureNeed need = PictureNeed.seen,
  }) {}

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
  void unpickFiles() {}
}

Message _film(
  int id, {
  MediaKind kind = MediaKind.video,
  bool unseen = false,
  int size = 1024,
}) => Message(
  id: id,
  date: 1000000,
  content: switch (kind) {
    MediaKind.round => Content.videoNote,
    MediaKind.gif => Content.animation,
    _ => Content.video,
  },
  media: Media(
    width: 640,
    height: 360,
    size: size,
    save: true,
    kind: kind,
    film: FilmPreview(seconds: 65, unseen: unseen),
  ),
);

const Message _once = Message(
  id: 9,
  date: 1000000,
  content: Content.oneTime,
  once: OnceStage.fresh,
);

FilmShown _shown(int take, {int length = 65000}) =>
    FilmShown(take, width: 640, height: 360, length: length, loud: true);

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
  bool calm = false,
}) async {
  tester.view.devicePixelRatio = 1;
  tester.view.physicalSize = const Size(1000, 900);
  addTearDown(tester.view.reset);
  tester.platformDispatcher.localesTestValue = <Locale>[const Locale('en')];
  addTearDown(tester.platformDispatcher.clearLocalesTestValue);
  if (calm) {
    tester.platformDispatcher.accessibilityFeaturesTestValue =
        const FakeAccessibilityFeatures(disableAnimations: true);
    addTearDown(tester.platformDispatcher.clearAccessibilityFeaturesTestValue);
  }
  final _Core core = _Core();
  await tester.pumpWidget(KilogramApp(core: core));
  await tester.pump();
  await _emit(tester, core, const AccountChanged('Я'));
  await _emit(tester, core, const LinkChanged(LinkState.online));
  await _emit(
    tester,
    core,
    const ChatsChanged(
      ChatList(
        total: 2,
        loading: false,
        rows: <ChatRow>[
          ChatRow(chat: _chat, kind: ChatKind.person, title: 'Оля'),
          ChatRow(chat: _chat + 1, kind: ChatKind.person, title: 'Петро'),
        ],
      ),
    ),
  );
  await tester.tap(find.byKey(const ValueKey<int>(_chat)));
  await tester.pump();
  await _emit(
    tester,
    core,
    const ChatChanged(
      ChatInfo(chat: _chat, kind: ChatKind.person, title: 'Оля'),
    ),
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

  group('a video', () {
    testWidgets('is watched over the whole window', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[_film(1)]);
      expect(core.said(), isEmpty);
      expect(find.text('1:05'), findsOneWidget);
      await _tap(tester, find.byType(FilmFace));
      expect(core.said(), <String>['film 1 0 1280 loud']);
      expect(find.byType(FilmStage), findsOneWidget);
      expect(find.byType(Texture), findsNothing);
      await _emit(tester, core, _shown(1));
      expect(frames, <String>['show 0']);
      expect(tester.widget<Texture>(find.byType(Texture)).textureId, 70);

      // Місце каже міст, а не годинник Dart.
      core.at = 30000;
      await tester.pump(const Duration(milliseconds: 150));
      expect(find.text('0:30 / 1:05'), findsOneWidget);

      await _tap(tester, find.byTooltip(_l10n.filmPause));
      expect(core.said(), <String>['pause']);
      // Кадр лишається.
      expect(find.byType(Texture), findsOneWidget);
      await _tap(tester, find.byTooltip(_l10n.filmPlay).last);
      expect(core.said(), <String>['film 1 30000 1280 loud instead']);
      await _emit(tester, core, _shown(2));
      // Канал той самий: показувати його вдруге нема чого.
      expect(frames, <String>['show 0']);

      await tester.tapAt(tester.getCenter(find.byType(Slider).first));
      await tester.pump();
      expect(core.said().single, startsWith('film 1 325'));

      await _tap(tester, find.byTooltip(_l10n.actionClose));
      expect(core.said(), <String>['stop']);
      expect(frames, <String>['show 0', 'hide 0']);
      expect(find.byType(Texture), findsNothing);
      expect(find.byType(FilmStage), findsNothing);
    });

    testWidgets('that plays keeps the profile open, and only while it plays', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[_film(1)]);
      Future<int> heard() async {
        core.alive = 0;
        await tester.pump(const Duration(milliseconds: 3100));
        return core.alive;
      }

      await _tap(tester, find.byType(FilmFace));
      // Кадрів ще немає.
      expect(await heard(), 0);
      await _emit(tester, core, _shown(1));
      expect(await heard(), 3);
      await _tap(tester, find.byTooltip(_l10n.filmPause));
      expect(await heard(), 0);
      await _tap(tester, find.byTooltip(_l10n.filmPlay).last);
      await _emit(tester, core, _shown(2));
      expect(await heard(), 3);
      await _emit(tester, core, const FilmOver(2));
      expect(await heard(), 0);
    });

    testWidgets('starts again where the bytes were late, and from the end', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[_film(1)]);
      await _tap(tester, find.byType(FilmFace));
      await _emit(tester, core, _shown(1));
      core.said();
      await _emit(tester, core, const FilmStalled(1, 4200));
      expect(core.said(), <String>['film 1 4200 1280 loud instead']);
      // Про старий показ слухати вже нема чого.
      await _emit(tester, core, const FilmOver(1));
      await _emit(tester, core, _shown(2));
      expect(find.byTooltip(_l10n.filmPause), findsOneWidget);
      await _emit(tester, core, const FilmOver(2));
      expect(find.text('1:05 / 1:05'), findsOneWidget);
      await _tap(tester, find.byTooltip(_l10n.filmPlay).last);
      expect(core.said(), <String>['film 1 0 1280 loud instead']);
    });

    testWidgets('does not go on when a late word comes after a pause', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[_film(1)]);
      await _tap(tester, find.byType(FilmFace));
      await _emit(tester, core, _shown(1));
      core.at = 5000;
      await _tap(tester, find.byTooltip(_l10n.filmPause));
      core.said();
      await _emit(tester, core, const FilmStalled(1, 4200));
      await _emit(tester, core, _shown(1));
      expect(core.said(), isEmpty);
      expect(find.byTooltip(_l10n.filmPause), findsNothing);
      expect(find.text('0:05 / 1:05'), findsOneWidget);
    });

    testWidgets('is asked to move only so often', (WidgetTester tester) async {
      final _Core core = await _open(tester, <Message>[_film(1)]);
      await _tap(tester, find.byType(FilmFace));
      await _emit(tester, core, _shown(1));
      core.said();
      final Films films = tester
          .widget<FilmControls>(find.byType(FilmControls))
          .films;
      final Film film = films.of(_chat, 1)!;
      // Клавішу тримають: повтор — двадцять п'ять разів на секунду.
      for (int press = 1; press <= 25; press++) {
        films.seek(film, press * 1000);
        expect(films.positionOf(film), press * 1000);
        await tester.pump(const Duration(milliseconds: 40));
      }
      await tester.pump(const Duration(milliseconds: 200));
      final List<String> said = core.said();
      expect(said.length, lessThan(9));
      expect(said.first, 'film 1 1000 1280 loud instead');
      expect(said.last, 'film 1 25000 1280 loud instead');
    });

    testWidgets('gives way to the file that took its place', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[_film(1)]);
      await _tap(tester, find.byType(FilmFace));
      await _emit(tester, core, _shown(1));
      core.said();
      await _emit(
        tester,
        core,
        MessagesChanged(_chat, <Message>[_film(1, size: 2048)]),
      );
      expect(core.said(), <String>['stop']);
      expect(find.byType(Texture), findsNothing);
    });

    testWidgets('that does not play says why and can be tried again', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[_film(1)]);
      await _tap(tester, find.byType(FilmFace));
      core.said();
      await _emit(tester, core, const FilmOver(1, PlayTrouble.noDecoder));
      expect(core.said(), <String>['stop']);
      expect(frames, isEmpty);
      // Причина видна й там, і в чаті: шар закриває його цілком.
      final Finder layer = find.byType(WindowLayer);
      final Finder why = find.descendant(
        of: layer,
        matching: find.text(_l10n.playFailedNoDecoder),
      );
      expect(why, findsOneWidget);
      await _tap(tester, find.byTooltip(_l10n.filmPlay).last);
      expect(core.said(), <String>['film 1 0 1280 loud']);
      expect(why, findsNothing);
      await _emit(tester, core, const FilmOver(2, PlayTrouble.noDecoder));
      expect(why, findsOneWidget);
      final Finder close = find.byTooltip(_l10n.actionClose);
      await _tap(tester, find.descendant(of: layer, matching: close).first);
      expect(layer, findsNothing);
      expect(find.byType(ErrorNote), findsOneWidget);
    });
  });

  group('a GIF', () {
    testWidgets('moves by itself, two at a time', (WidgetTester tester) async {
      final _Core core = await _open(tester, <Message>[
        for (int id = 1; id < 4; id++) _film(id, kind: MediaKind.gif),
      ]);
      expect(core.said(), hasLength(2));
      await _emit(tester, core, _shown(1));
      expect(find.byType(Texture), findsOneWidget);
      // Довгу повторює застосунок, коротку — сам декодер.
      await _emit(tester, core, const FilmOver(1));
      expect(core.said().single, endsWith(' 0 360 instead'));
      expect(find.byType(Texture), findsOneWidget);
      await _tap(tester, find.byKey(const ValueKey<int>(_chat + 1)));
      expect(core.said(), <String>['stop', 'stop']);
      expect(core.shown, isEmpty);
    });

    testWidgets('that cannot move is not asked for again', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[
        _film(1, kind: MediaKind.gif),
      ]);
      expect(core.said(), <String>['film 1 0 360']);
      await _emit(tester, core, const FilmOver(1, PlayTrouble.noDecoder));
      expect(core.said(), <String>['stop']);
      expect(find.byType(PlayBadge), findsOneWidget);
      // Її ніхто не вмикав, тож і пояснювати нема чого.
      expect(find.byType(ErrorNote), findsNothing);
    });

    testWidgets('is tried again when it comes back, unless it cannot play', (
      WidgetTester tester,
    ) async {
      final _Core core = _Core();
      final Films films = Films(core, (_, _) => fail('nobody asked'));
      addTearDown(films.dispose);
      final List<Message> gif = <Message>[_film(1, kind: MediaKind.gif)];
      void show(List<Message> messages) =>
          films.show(_chat, messages, scale: 1, calm: false);
      for (final (PlayTrouble trouble, int again) in <(PlayTrouble, int)>[
        (PlayTrouble.other, 1),
        (PlayTrouble.unreadable, 0),
      ]) {
        show(gif);
        core.said();
        films.apply(FilmOver(core.take, trouble));
        show(gif);
        expect(core.said(), <String>['stop']);
        show(<Message>[]);
        show(gif);
        expect(core.said(), hasLength(again));
        show(<Message>[]);
        core.said();
      }
      // Інший файл у тому самому повідомленні — нова спроба.
      films.gone(_chat, <int>[1]);
      show(gif);
      expect(core.said(), hasLength(1));
    });

    testWidgets('does not keep the profile open', (WidgetTester tester) async {
      final _Core core = await _open(tester, <Message>[
        _film(1, kind: MediaKind.gif),
      ]);
      await _emit(tester, core, _shown(1));
      expect(find.byType(Texture), findsOneWidget);
      await tester.pump(const Duration(seconds: 3));
      expect(core.alive, 0);
    });

    testWidgets('goes round over the whole window too', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[
        _film(1, kind: MediaKind.gif),
      ], calm: true);
      await _tap(tester, find.byType(FilmFace));
      await _emit(tester, core, _shown(1));
      core.said();
      await _emit(tester, core, const FilmOver(1));
      expect(core.said(), <String>['film 1 0 1280 loud instead']);
    });

    testWidgets('stands still when the person wants no motion', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[
        _film(1, kind: MediaKind.gif),
      ], calm: true);
      expect(core.said(), isEmpty);
      expect(find.byType(PlayBadge), findsOneWidget);
    });
  });

  testWidgets('a round video plays in its place and goes back to its cover', (
    WidgetTester tester,
  ) async {
    final _Core core = await _open(tester, <Message>[
      _film(1, kind: MediaKind.round, unseen: true),
    ]);
    expect(core.said(), isEmpty);
    expect(find.text('1:05 ●'), findsOneWidget);
    await _tap(tester, find.byType(RoundFace));
    expect(core.said(), <String>['film 1 0 240 loud']);
    expect(find.byType(FilmStage), findsNothing);
    await _emit(tester, core, _shown(1));
    expect(find.byType(Texture), findsOneWidget);
    core.at = 1000;
    await _tap(tester, find.byType(RoundFace));
    expect(core.said(), <String>['pause']);
    await _tap(tester, find.byType(RoundFace));
    expect(core.said(), <String>['film 1 1000 240 loud instead']);
    await _emit(tester, core, _shown(2));
    await _emit(tester, core, const FilmOver(2));
    expect(core.said(), <String>['stop']);
    expect(find.byType(Texture), findsNothing);
  });

  test('a round video falls silent out of sight', () {
    final _Core core = _Core();
    final Films films = Films(core, (_, _) {});
    addTearDown(films.dispose);
    final Message round = _film(1, kind: MediaKind.round);
    void show(List<Message> messages) =>
        films.show(_chat, messages, scale: 1, calm: true);
    films.play(_chat, 1, FilmUse.round, side: 240);
    show(<Message>[round, _film(2)]);
    expect(core.said(), <String>['film 1 0 240 loud']);
    show(<Message>[_film(2)]);
    expect(core.said(), <String>['stop']);
    expect(films.loud, isNull);
  });

  group('one-time media', () {
    Future<_Core> opened(
      WidgetTester tester,
      MediaKind kind, {
      Duration? left,
    }) async {
      final _Core core = await _open(tester, <Message>[_once]);
      await _tap(tester, find.text(_l10n.onceOpen));
      expect(core.said(), <String>['once 9']);
      await _emit(tester, core, OnceOpened(_chat, 9, kind: kind, left: left));
      return core;
    }

    testWidgets('leaves no frame of a video behind', (
      WidgetTester tester,
    ) async {
      final _Core core = await opened(tester, MediaKind.video);
      expect(core.said(), <String>['film 9 0 1280 loud']);
      await _emit(tester, core, _shown(1));
      expect(
        find.descendant(
          of: find.byType(OnceView),
          matching: find.byType(Texture),
        ),
        findsOneWidget,
      );
      expect(find.byType(Slider), findsNothing);
      // Дограло — і його немає; кадр замальовано, а не просто сховано.
      await _emit(tester, core, const FilmOver(1));
      expect(core.said(), <String>['close once', 'stop']);
      expect(frames, <String>['show 0', 'blacken 0']);
      expect(find.byType(Texture), findsNothing);
    });

    testWidgets('may be watched again while there is time', (
      WidgetTester tester,
    ) async {
      final _Core core = await opened(
        tester,
        MediaKind.round,
        left: const Duration(seconds: 20),
      );
      core.said();
      expect(find.text(_l10n.onceLeft('0:20')), findsOneWidget);
      await _emit(tester, core, _shown(1));
      await _emit(tester, core, const FilmOver(1));
      expect(core.said(), <String>['film 9 0 1280 loud instead']);
      // Час рахує міст.
      await _emit(tester, core, const OnceClosed(_chat, 9));
      expect(core.said(), <String>['stop']);
      expect(frames.last, 'blacken 0');
    });

    testWidgets('a voice message ends with its sound', (
      WidgetTester tester,
    ) async {
      final _Core core = await opened(tester, MediaKind.voice);
      expect(core.said(), <String>['voice 9']);
      await _emit(
        tester,
        core,
        const VoicePlaying(_chat, 9, 0, VoiceSpeed.usual),
      );
      // Рядок над чатами тут зайвий: спиняє його сам шар.
      expect(find.byTooltip(_l10n.voiceStop), findsNothing);
      await _emit(tester, core, const VoiceSilent(_chat, 9, 0));
      expect(core.said(), <String>['close once']);
    });

    testWidgets('that does not play closes', (WidgetTester tester) async {
      final _Core core = await opened(tester, MediaKind.video);
      core.said();
      await _emit(tester, core, const FilmOver(1, PlayTrouble.unreadable));
      expect(core.said(), <String>['stop', 'close once']);
      expect(find.byType(ErrorNote), findsOneWidget);
    });

    testWidgets('that breaks off is painted over before it goes', (
      WidgetTester tester,
    ) async {
      final Completer<void> black = Completer<void>();
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(Films.channelOf(0), (
            MethodCall call,
          ) async {
            frames.add(call.method);
            if (call.method == 'show') {
              return 70;
            }
            await black.future;
            return null;
          });
      final _Core core = await opened(tester, MediaKind.video);
      await _emit(tester, core, _shown(1));
      await _emit(tester, core, const FilmOver(1, PlayTrouble.unreadable));
      expect(frames, <String>['show', 'blacken']);
      // Доки runner не намалював чорного, `Texture` мусить лишатись у дереві.
      expect(find.byType(Texture), findsOneWidget);
      black.complete();
      await tester.pump();
      await tester.pump();
      expect(find.byType(Texture), findsNothing);
    });
  });
}
