import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/app.dart';
import 'package:kilogram/src/chats/albums.dart';
import 'package:kilogram/src/chats/recorder.dart';
import 'package:kilogram/src/chats/stickers.dart';
import 'package:kilogram/src/chats/voices.dart';
import 'package:kilogram/src/content/photo.dart';
import 'package:kilogram/src/content/sticker.dart';
import 'package:kilogram/src/content/voice.dart';
import 'package:kilogram/src/core/core_client.dart';
import 'package:kilogram/src/design/parts/settings.dart';
import 'package:kilogram/src/dev/fake_core_client.dart';
import 'package:kilogram/src/l10n/generated/app_localizations.dart';
import 'package:kilogram/src/screens/chat_texts.dart';
import 'package:kilogram/src/screens/message_bubble.dart';
import 'package:kilogram/src/screens/message_list.dart';
import 'package:kilogram/src/screens/music_bar.dart';
import 'package:kilogram/src/screens/quote_bar.dart';
import 'package:kilogram/src/screens/record_panel.dart';
import 'package:kilogram/src/screens/round_lens.dart';
import 'package:kilogram/src/screens/storage_view.dart';
import 'package:kilogram/src/widgets/message_field.dart';
import 'package:kilogram/src/widgets/screen_body.dart';
import 'package:material_ui/material_ui.dart';

import 'support.dart';

final AppLocalizations _l10n = lookupAppLocalizations(const Locale('en'));

const int _chat = 5;

/// Ядро, яке лише записує прохання; події шле сам тест.
class _Core extends FakeCoreClient {
  _Core() : super(first: const SessionScreen());

  final List<String> commands = <String>[];

  @override
  final HeardTalk talk = HeardTalk();
  @override
  final HeardDuty duty = HeardDuty();
  @override
  final HeardStudio studio = HeardStudio();

  /// Скільки стікерів рухаються разом, як у мості.
  int places = 8;
  final List<int> _taken = <int>[];

  List<String> take() {
    final List<String> taken = List<String>.of(commands);
    commands.clear();
    return taken;
  }

  @override
  void filming() => commands.add('filming');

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

  @override
  void showPicture(
    int chat,
    int id, {
    required bool full,
    required int side,
    PictureNeed need = PictureNeed.seen,
  }) => commands.add('picture $id');

  @override
  void setCache(CacheLimit limit) => commands.add('limit ${limit.name}');

  @override
  void setAutoload({required bool on}) => commands.add('autoload $on');

  @override
  void clearCache([CacheKind? kind]) =>
      commands.add('clear${kind == null ? '' : ' ${kind.name}'}');

  @override
  void askCache() => commands.add('cache');

  @override
  int? playSticker(
    int chat,
    int id, {
    required bool clip,
    required int side,
    bool tapped = false,
  }) {
    if (_taken.length == places) {
      return null;
    }
    commands.add(
      '${clip ? 'clip' : 'sticker'} $id $side${tapped ? ' tapped' : ''}',
    );
    _taken.add(id);
    return _taken.length - 1;
  }

  @override
  void stopSticker(int chat, int id, {required bool keep}) {
    commands.add('still $id${keep ? ' kept' : ''}');
    _taken.remove(id);
  }

  @override
  void playVoice(
    int chat,
    int id, {
    required int from,
    required VoiceSpeed speed,
  }) => commands.add('play $id $from ${speed.name}');

  @override
  void stopVoice() => commands.add('silence');

  @override
  void recordVoice() => commands.add('record');

  @override
  void sendVoice(
    int chat, {
    ReplySpot reply = ReplySpot.none,
    bool once = false,
  }) => commands.add('voice $reply${once ? ' once' : ''}');

  @override
  void dropVoice() => commands.add('drop');
}

Message _voice(int id, {bool unheard = false}) => Message(
  id: id,
  date: 1000000,
  content: Content.voice,
  media: Media(
    save: true,
    kind: MediaKind.voice,
    voice: Voice(seconds: 12, wave: const <int>[0, 31, 5], unheard: unheard),
  ),
);

Message _song(int id, String title) => Message(
  id: id,
  date: 1000000,
  content: Content.audio,
  detail: title,
  media: const Media(
    size: 5 << 20,
    save: true,
    kind: MediaKind.music,
    song: 200,
  ),
);

Message _sticker(int id, {MediaKind kind = MediaKind.vector}) => Message(
  id: id,
  date: 1000000,
  content: Content.sticker,
  detail: '🐸',
  media: Media(width: 512, height: 256, kind: kind),
);

Message _part(
  int id, {
  int album = 1,
  String text = '',
  bool picture = true,
  Delivery delivery = Delivery.sent,
  MessageMore more = const MessageMore(),
}) => Message(
  id: id,
  date: 1000000,
  content: picture ? Content.photo : Content.file,
  detail: picture ? '' : 'part $id',
  text: text,
  album: album,
  delivery: delivery,
  more: more,
  media: Media(
    width: 800,
    height: 600,
    size: 1024,
    picture: picture,
    save: true,
    kind: picture ? MediaKind.picture : MediaKind.file,
  ),
);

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
  ChatKind kind = ChatKind.person,
  bool calm = false,
}) async {
  tester.view.devicePixelRatio = 1;
  tester.view.physicalSize = const Size(1000, 900);
  addTearDown(tester.view.reset);
  tester.platformDispatcher.localesTestValue = <Locale>[const Locale('en')];
  addTearDown(tester.platformDispatcher.clearLocalesTestValue);
  if (calm) {
    moves(on: false);
  }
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

final Finder _field = find.descendant(
  of: find.byType(MessageField),
  matching: find.byType(TextField),
);

Finder _at(int id) => find.descendant(
  of: find.byType(MessageList),
  matching: find.byKey(ValueKey<int>(id)),
);

void main() {
  setUp(
    () => TestWidgetsFlutterBinding.ensureInitialized()
        .handleAppLifecycleStateChanged(AppLifecycleState.resumed),
  );

  group('music', () {
    const List<Song> queue = <Song>[
      (id: 7, seconds: 200, title: 'Band — One'),
      (id: 8, seconds: 100, title: 'Band — Two'),
      (id: 9, seconds: 0, title: ''),
    ];
    final Finder bar = find.byType(MusicBar);
    Finder inBar(Finder what) => find.descendant(of: bar, matching: what);

    Future<_Core> plays(WidgetTester tester) async {
      final _Core core = await _open(tester, <Message>[
        _song(7, 'Band — One'),
        _song(8, 'Band — Two'),
      ]);
      expect(find.byTooltip(_l10n.musicClose), findsNothing);
      await _tap(
        tester,
        find.descendant(of: _at(7), matching: find.byTooltip(_l10n.musicPlay)),
      );
      expect(core.studio.take(), <String>['playSong($_chat, 7, from: 0)']);
      return core;
    }

    Future<void> tells(
      WidgetTester tester,
      _Core core,
      int id,
      SongStage stage, {
      int at = 0,
      PlayTrouble? trouble,
    }) => _emit(
      tester,
      core,
      StudioChanged(
        MusicChanged(
          SongNow(chat: _chat, id: id, stage: stage, at: at, trouble: trouble),
        ),
      ),
    );

    testWidgets('plays in a queue and is steered from every screen', (
      WidgetTester tester,
    ) async {
      final _Core core = await plays(tester);
      await tells(tester, core, 7, SongStage.loading);
      await _emit(
        tester,
        core,
        const StudioChanged(SongsChanged(_chat, queue)),
      );
      await tells(tester, core, 7, SongStage.playing, at: 61000);
      expect(inBar(find.text('Band — One')), findsOneWidget);
      expect(find.text('1:01 / 3:20'), findsWidgets);
      // Про присутність людини музика не каже: профіль замкнеться й під неї.
      core.take();
      await tester.pump(const Duration(seconds: 3));
      expect(core.take(), isNot(contains('filming')));

      // Без чату на екрані — так само.
      await _tap(tester, find.byKey(const ValueKey<int>(_chat + 1)));
      await _tap(tester, inBar(find.byTooltip(_l10n.musicNext)));
      await _tap(tester, inBar(find.byTooltip(_l10n.musicPrevious)));
      await _tap(tester, inBar(find.byTooltip(_l10n.musicPause)));
      expect(core.studio.take(), <String>[
        'nextSong()',
        'previousSong()',
        'pauseMusic()',
      ]);
      await tells(tester, core, 7, SongStage.paused, at: 65000);
      await _tap(tester, inBar(find.byTooltip(_l10n.musicPlay)));
      expect(core.studio.take(), <String>['resumeMusic()']);

      // Черга: натиснуте грає, а безіменне все одно має назву.
      expect(find.text('Band — Two'), findsNothing);
      await _tap(tester, inBar(find.byTooltip(_l10n.musicQueueShow)));
      expect(inBar(find.text(_l10n.contentAudio)), findsOneWidget);
      await _tap(tester, inBar(find.text('Band — Two')));
      expect(core.studio.take(), <String>['playSong($_chat, 8, from: 0)']);

      await _tap(tester, inBar(find.byTooltip(_l10n.musicClose)));
      expect(core.studio.take(), <String>['closeMusic()']);
      expect(inBar(find.byType(Text)), findsNothing);
    });

    testWidgets('is moved by its slider and says why it does not play', (
      WidgetTester tester,
    ) async {
      final _Core core = await plays(tester);
      await _emit(
        tester,
        core,
        const StudioChanged(SongsChanged(_chat, queue)),
      );
      await tells(tester, core, 7, SongStage.paused);
      await _tap(tester, inBar(find.byType(Slider)));
      expect(core.studio.take().single, 'seekMusic(100000)');
      await tells(tester, core, 7, SongStage.paused, trouble: PlayTrouble.gone);
      expect(inBar(find.text(_l10n.fileFailedGone)), findsOneWidget);
      expect(inBar(find.byType(Slider)), findsNothing);
      // Остання: далі нема куди. Тривалості її не знають, тож і мотати теж.
      await tells(tester, core, 9, SongStage.paused);
      expect(
        tester
            .widget<IconButton>(
              find.ancestor(
                of: inBar(find.byTooltip(_l10n.musicNext)),
                matching: find.byType(IconButton),
              ),
            )
            .onPressed,
        isNull,
      );
      expect(tester.widget<Slider>(inBar(find.byType(Slider))).onChanged, null);
    });

    testWidgets('goes with its message', (WidgetTester tester) async {
      final _Core core = await plays(tester);
      await _emit(
        tester,
        core,
        const StudioChanged(SongsChanged(_chat, queue)),
      );
      await tells(tester, core, 7, SongStage.playing);
      await _emit(tester, core, const MessagesGone(_chat, <int>[8]));
      expect(core.studio.take(), isEmpty);
      await _tap(tester, inBar(find.byTooltip(_l10n.musicQueueShow)));
      expect(inBar(find.text('Band — Two')), findsNothing);
      await _emit(tester, core, const MessagesGone(_chat, <int>[7]));
      expect(core.studio.take(), <String>['closeMusic()']);
      expect(inBar(find.byType(Text)), findsNothing);
    });

    /// Назва пісні з секретного чату на екрані не лишається, коли чат закрито.
    testWidgets('of a secret chat ends with it', (WidgetTester tester) async {
      final _Core core = await _open(tester, <Message>[
        _song(7, 'Band — One'),
      ], kind: ChatKind.secret);
      await tells(tester, core, 7, SongStage.playing);
      core.studio.take();
      await _tap(tester, find.byKey(const ValueKey<int>(_chat + 1)));
      expect(core.studio.take(), <String>['closeMusic()']);
      expect(inBar(find.byType(Text)), findsNothing);
    });
  });

  group('albums', () {
    List<Message> of(List<int> albums) => <Message>[
      for (final (int id, int album) in albums.indexed)
        Message(id: id + 1, date: 1, album: album),
    ];

    test('are of one author', () {
      const List<Message> messages = <Message>[
        Message(id: 1, date: 1, album: 7, authorId: 1),
        Message(id: 2, date: 1, album: 7, authorId: 2),
        Message(id: 3, date: 1, album: 7, authorId: 2),
        Message(id: 4, date: 1, album: 7, authorId: 2, out: true),
      ];
      expect((albumStart(messages, 2), albumEnd(messages, 2)), (1, 3));
      expect((albumStart(messages, 0), albumEnd(messages, 0)), (0, 1));
      expect((albumStart(messages, 3), albumEnd(messages, 3)), (3, 4));
    });

    test('are neighbours with the same number', () {
      final List<Message> messages = of(<int>[0, 7, 7, 7, 8, 0, 0]);
      expect(
        <(int, int)>[
          for (int i = 0; i < messages.length; i++)
            (albumStart(messages, i), albumEnd(messages, i)),
        ],
        <(int, int)>[(0, 1), (1, 4), (1, 4), (1, 4), (4, 5), (5, 6), (6, 7)],
      );
    });

    test('lay their pictures out in even rows', () {
      expect(albumRows(<double>[1]), <int>[1]);
      expect(albumRows(<double>[1, 1]), <int>[2]);
      expect(albumRows(<double>[4 / 3, 4 / 3, 4 / 3]), <int>[1, 2]);
      expect(albumRows(List<double>.filled(4, 4 / 3)), <int>[2, 2]);
      expect(albumRows(List<double>.filled(5, 4 / 3)), <int>[1, 2, 2]);
      for (int count = 1; count <= 10; count++) {
        for (final double ratio in <double>[0.5, 1, 2.5]) {
          final List<int> rows = albumRows(List<double>.filled(count, ratio));
          expect(rows.fold(0, (int sum, int row) => sum + row), count);
          expect(rows.every((int row) => row >= 1 && row <= 4), isTrue);
        }
      }
    });

    testWidgets('are one bubble with one caption', (WidgetTester tester) async {
      final _Core core = await _open(tester, <Message>[
        _part(1, text: 'look'),
        _part(2),
        _part(3, delivery: Delivery.failed),
        _part(4, album: 0, text: 'alone'),
      ]);
      expect(find.byType(PhotoFace), findsNWidgets(4));
      expect(_at(1), findsOneWidget);
      expect(_at(2), findsNothing);
      expect(
        find.descendant(of: _at(1), matching: find.byType(PhotoFace)),
        findsNWidgets(3),
      );
      expect(find.textContaining('look'), findsOneWidget);
      // Картинки просимо для всіх, а не лише для першого.
      expect(
        core.take(),
        unorderedEquals(<String>[
          for (int id = 1; id <= 4; id++) 'picture $id',
        ]),
      );
      await _emit(tester, core, const MessagesGone(_chat, <int>[1]));
      expect(_at(2), findsOneWidget);
      expect(
        find.descendant(of: _at(2), matching: find.byType(PhotoFace)),
        findsNWidgets(2),
      );
    });

    testWidgets('open the menu of the one that was pressed', (
      WidgetTester tester,
    ) async {
      await _open(tester, <Message>[
        for (int id = 1; id <= 3; id++)
          Message(
            id: id,
            date: 1000000,
            content: Content.file,
            detail: 'part $id',
            album: 1,
            media: const Media(size: 1, save: true),
          ),
      ]);
      await tester.tapAt(
        tester.getCenter(find.text('part 2')),
        buttons: kSecondaryMouseButton,
      );
      await tester.pump();
      await tester.pump();
      expect(find.byType(MenuItemButton), findsWidgets);
      await _tap(
        tester,
        find.widgetWithText(MenuItemButton, _l10n.messageReply),
      );
      // Відповідь — саме на той файл, на якому натиснули.
      expect(
        tester.widget<QuoteBar>(find.byType(QuoteBar)).text,
        contains('part 2'),
      );
    });

    testWidgets('keep the marks of every caption', (WidgetTester tester) async {
      final SemanticsHandle semantics = tester.ensureSemantics();
      final _Core core = await _open(tester, <Message>[
        _part(
          1,
          text: 'who did it',
          more: const MessageMore(marks: <Mark>[Mark(MarkKind.spoiler, 0, 3)]),
        ),
        _part(2),
        _part(
          3,
          text: 'at home',
          more: const MessageMore(
            marks: <Mark>[
              Mark(MarkKind.bold, 0, 2),
              Mark(MarkKind.mention, 3, 4),
            ],
          ),
        ),
      ]);
      // Сховане зчитувач екрана не вимовляє, і в альбомі теж.
      final String said = tester
          .getSemantics(
            find.descendant(of: _at(1), matching: find.byType(MessageBubble)),
          )
          .label;
      expect(said, contains('▒▒▒ did it\nat home'));
      expect(said, isNot(contains('who')));
      semantics.dispose();
      // Мітка — друга у своєму повідомленні, хоч у спільному підписі вона третя.
      await tester.tapOnText(find.textRange.ofSubstring('home'));
      expect(core.duty.asked, <String>['openLink($_chat, 3, 1, sure: false)']);
    });

    testWidgets('have one row of reactions', (WidgetTester tester) async {
      const Reaction heart = Reaction(ReactionMark.emoji('❤'), count: 2);
      final _Core core = await _open(tester, <Message>[
        _part(1, picture: false),
        _part(
          2,
          picture: false,
          more: const MessageMore(reactions: <Reaction>[heart]),
        ),
      ]);
      await _tap(tester, find.text('❤'));
      expect(core.duty.asked, <String>['setReaction($_chat, 2, ❤, on: true)']);
      core.duty.asked.clear();
      // Нова стає на перше з них, хоч меню відкрили на другому.
      await tester.tapAt(
        tester.getCenter(find.text('part 2')),
        buttons: kSecondaryMouseButton,
      );
      await tester.pump();
      await tester.pump();
      await _tap(tester, find.widgetWithText(MenuItemButton, _l10n.dutyReact));
      expect(core.duty.asked, <String>['askReactions($_chat, 1)']);
    });

    testWidgets('are not parted by a sponsored post', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[
        _part(1, album: 0, picture: false),
        for (int id = 2; id <= 4; id++) _part(id, picture: false),
        _part(5, album: 0, picture: false),
      ], kind: ChatKind.channel);
      Ad ad(int number) => Ad(ad: number, title: 'ad $number', text: 'x');
      await _emit(
        tester,
        core,
        DutyChanged(
          AdsChanged(
            chat: _chat,
            place: AdPlace.post,
            between: 2,
            ads: <Ad>[ad(1), ad(2)],
          ),
        ),
      );
      // За дві від кінця — середина альбому, тож місце над ним, а не ближче.
      double top(Finder what) => tester.getTopLeft(what).dy;
      expect(top(find.text('ad 2')), greaterThan(top(find.text('part 1'))));
      expect(top(find.text('ad 2')), lessThan(top(find.text('part 2'))));
      expect(top(find.text('ad 1')), greaterThan(top(find.text('part 5'))));
    });
  });

  group('a voice message', () {
    test('is played, moved and stopped where it was', () async {
      final _Core core = _Core();
      final List<PlayTrouble> told = <PlayTrouble>[];
      final VoiceShow voices = VoiceShow(
        core,
        (int chat, PlayTrouble trouble) => told.add(trouble),
      );
      voices.toggle(_chat, 1);
      expect(core.take(), <String>['play 1 0 usual']);
      expect(voices.isWaiting(_chat, 1), isTrue);
      voices.apply(const VoicePlaying(_chat, 1, 0, VoiceSpeed.usual));
      expect(voices.isWaiting(_chat, 1), isFalse);

      voices.seek(_chat, 1, 5000);
      expect(core.take(), <String>['play 1 5000 usual']);
      // Мовчання попереднього разу спинити нове не мусить.
      voices.apply(const VoiceSilent(_chat, 1, 700));
      expect(voices.isOn(_chat, 1), isTrue);
      voices.apply(const VoicePlaying(_chat, 1, 5000, VoiceSpeed.usual));
      voices.apply(const VoiceSilent(_chat, 1, 6000));
      expect(voices.isOn(_chat, 1), isFalse);
      expect(voices.positionOf(_chat, 1), 6000);

      voices.toggle(_chat, 1);
      expect(core.take(), <String>['play 1 6000 usual']);
      voices.apply(const VoicePlaying(_chat, 1, 6000, VoiceSpeed.usual));
      // Дограло до кінця: наступного разу — спочатку.
      voices.apply(const VoiceSilent(_chat, 1, 0));
      expect(voices.positionOf(_chat, 1), 0);

      voices.toggle(_chat, 1);
      voices.apply(const VoiceSilent(_chat, 1, 0, PlayTrouble.noDevice));
      expect(voices.isOn(_chat, 1), isFalse);
      expect(told, <PlayTrouble>[PlayTrouble.noDevice]);
      voices.dispose();
    });

    testWidgets('that sounds keeps the profile open', (
      WidgetTester tester,
    ) async {
      final _Core core = _Core();
      final VoiceShow voices = VoiceShow(core, (_, _) {})..toggle(_chat, 1);
      const Duration time = Duration(milliseconds: 2100);
      await tester.pump(time);
      expect(core.take(), <String>['play 1 0 usual']);
      voices.apply(const VoicePlaying(_chat, 1, 0, VoiceSpeed.usual));
      await tester.pump(time);
      expect(core.take(), <String>['filming', 'filming']);
      voices.apply(const VoiceSilent(_chat, 1, 0));
      await tester.pump(time);
      expect(core.take(), isEmpty);
      voices
        ..toggle(_chat, 1)
        ..apply(const VoicePlaying(_chat, 1, 0, VoiceSpeed.usual))
        ..dispose();
      core.take();
      await tester.pump(time);
      expect(core.take(), isEmpty);
    });

    test('plays faster, and an answer about the old speed is late', () {
      final _Core core = _Core();
      final VoiceShow voices = VoiceShow(core, (_, _) {})
        ..nextSpeed()
        ..toggle(_chat, 1);
      expect(core.take(), <String>['play 1 0 fast']);
      voices.nextSpeed();
      expect(core.take(), <String>['play 1 0 twice']);
      voices.apply(const VoicePlaying(_chat, 1, 0, VoiceSpeed.fast));
      expect(voices.isWaiting(_chat, 1), isTrue);
      voices.apply(const VoiceSilent(_chat, 1, 0));
      expect(voices.isWaiting(_chat, 1), isTrue);
      voices.apply(const VoicePlaying(_chat, 1, 0, VoiceSpeed.twice));
      expect(voices.isWaiting(_chat, 1), isFalse);
      voices.nextSpeed();
      expect(voices.speed, VoiceSpeed.usual);
      voices.dispose();
      expect(core.take().last, 'silence');
    });

    test('never plays while the screen says it does not', () {
      final _Core core = _Core();
      final VoiceShow voices = VoiceShow(core, (_, _) {})
        ..toggle(_chat, 1)
        ..seek(_chat, 1, 3000);
      // Перше прохання встигло заграти, поки летіло друге: чат, номер і швидкість — ті самі.
      voices
        ..apply(const VoicePlaying(_chat, 1, 0, VoiceSpeed.usual))
        ..apply(const VoiceSilent(_chat, 1, 100));
      expect(voices.isWaiting(_chat, 1), isTrue);
      voices.apply(const VoicePlaying(_chat, 1, 3000, VoiceSpeed.usual));
      expect(voices.isWaiting(_chat, 1), isFalse);
      core.take();
      // За самим кінцем слухати нічого: ядро каже це без «заграло», і кнопка не чекає вічно.
      voices.seek(_chat, 1, 12000);
      voices
        ..apply(const VoiceSilent(_chat, 1, 3100))
        ..apply(const VoiceSilent(_chat, 1, 0));
      expect(voices.isOn(_chat, 1), isFalse);
      expect(voices.positionOf(_chat, 1), 0);
      voices.dispose();
      expect(core.take(), <String>['play 1 12000 usual']);
    });

    test('goes on when the sent one gets its number', () {
      final _Core core = _Core();
      final VoiceShow voices = VoiceShow(core, (_, _) {})
        ..seek(_chat, -2, 900)
        ..toggle(_chat, -1)
        ..rename(_chat, -1, 100)
        ..rename(_chat, -2, 101);
      expect(voices.isWaiting(_chat, 100), isTrue);
      expect(voices.positionOf(_chat, 101), 900);
      // Ядро й далі називає його по-старому.
      voices.apply(const VoicePlaying(_chat, -1, 0, VoiceSpeed.usual));
      expect(voices.isWaiting(_chat, 100), isFalse);
      voices.apply(const VoiceSilent(_chat, -1, 700));
      expect(voices.isOn(_chat, 100), isFalse);
      expect(voices.positionOf(_chat, 100), 700);
      voices.dispose();
    });

    testWidgets('is played by its button and is stopped outside its chat', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[
        _voice(1, unheard: true),
      ]);
      expect(core.take(), isEmpty);
      expect(find.byType(VoiceRow), findsOneWidget);
      await _tap(tester, find.byTooltip(_l10n.voicePlay));
      expect(core.take(), <String>['play 1 0 usual']);
      await _emit(
        tester,
        core,
        const VoicePlaying(_chat, 1, 0, VoiceSpeed.usual),
      );
      final Rect wave = tester.getRect(find.byType(VoiceWave));
      await tester.tapAt(wave.center);
      await tester.pump();
      expect(core.take(), <String>['play 1 6000 usual']);
      await _emit(
        tester,
        core,
        const VoicePlaying(_chat, 1, 6000, VoiceSpeed.usual),
      );
      expect(find.byTooltip(_l10n.voiceStop), findsNothing);
      await _tap(tester, find.byKey(const ValueKey<int>(_chat + 1)));
      expect(core.take(), isEmpty);
      // Чату вже не видно, тож де спинити, каже рядок над ним.
      expect(find.text('${_l10n.contentVoice} · Оля'), findsOneWidget);
      await _tap(tester, find.byTooltip(_l10n.voiceStop));
      expect(core.take(), <String>['silence']);
      expect(find.byTooltip(_l10n.voiceStop), findsNothing);
      // Звістка вже закритого чату в новому не з'являється.
      await _emit(
        tester,
        core,
        const VoiceSilent(_chat, 1, 6000, PlayTrouble.noDevice),
      );
      expect(find.byType(ErrorNote), findsNothing);
    });

    testWidgets('that does not play says why', (WidgetTester tester) async {
      final _Core core = await _open(tester, <Message>[_voice(1)]);
      for (final PlayTrouble trouble in PlayTrouble.values) {
        await _tap(tester, find.byTooltip(_l10n.voicePlay));
        await _emit(tester, core, VoiceSilent(_chat, 1, 0, trouble));
        expect(find.byType(ErrorNote), findsOneWidget, reason: trouble.name);
        await _tap(tester, find.byTooltip(_l10n.actionClose));
        expect(find.byType(ErrorNote), findsNothing);
      }
    });
  });

  group('recording', () {
    test('never keeps the microphone behind the screen', () {
      final _Core core = _Core();
      int turns = 0;
      Recorder recorder() =>
          Recorder(core, (PlayTrouble _) {}, onTurn: () => turns++);
      final Recorder first = recorder()
        ..start()
        ..start();
      expect(core.take(), <String>['record']);
      expect((first.isOpen, first.canSend), (true, false));
      // Звістка про запис, якого вже немає, нового не закриває.
      first.apply(const RecordChanged(on: false));
      expect(first.isOpen, isTrue);
      first.apply(
        const RecordChanged(on: true, listening: true, at: 100, level: 3),
      );
      expect((first.stage, first.at), (RecordStage.listening, 100));
      expect(first.levels, <int>[3]);
      expect(turns, 1);
      first.dispose();
      expect(core.take(), <String>['drop']);

      final Recorder second = recorder()..start();
      second.apply(const RecordChanged(on: true, listening: true));
      second.send(_chat, reply: const ReplySpot(9));
      expect(core.take(), <String>['record', 'voice 9']);
      // Нічого не пишемо, а мікрофон слухає: спинити, хоч чий би це був запис.
      final Recorder idle = recorder()
        ..apply(const RecordChanged(on: false))
        ..apply(const RecordChanged(on: true, listening: true));
      expect(core.take(), <String>['drop']);
      expect(idle.isOpen, isFalse);
      idle.dispose();
      expect(core.take(), isEmpty);
      // Надіслане — рішення людини: ні запізніла гучність, ні закритий чат його не скасують.
      second.apply(const RecordChanged(on: true, listening: true));
      expect(second.stage, RecordStage.sending);
      second.dispose();
      expect(core.take(), isEmpty);
    });

    testWidgets('silences what plays, and sends or forgets', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[_voice(1)]);
      await _tap(tester, find.byTooltip(_l10n.voicePlay));
      core.take();
      await _tap(tester, find.byTooltip(_l10n.recordVoiceTip));
      expect(core.take(), <String>['silence', 'record']);
      expect(find.byType(RecordPanel), findsOneWidget);
      // Кнопки — біля краю, хай який короткий час перед ними.
      expect(
        tester.getRect(find.byTooltip(_l10n.recordSend)).right,
        closeTo(tester.getRect(find.byType(RecordPanel)).right, 1),
      );
      await _emit(
        tester,
        core,
        const RecordChanged(on: true, listening: true, at: 3000, level: 9),
      );
      expect(find.text(_l10n.recordOn('0:03')), findsOneWidget);
      // Мікрофон висмикнули: записане є, і про це сказано.
      await _emit(tester, core, const RecordChanged(on: true, at: 4000));
      expect(find.text(_l10n.recordStopped('0:04')), findsOneWidget);
      await _tap(tester, find.byTooltip(_l10n.recordSend));
      expect(core.take(), <String>['voice 0']);
      await _emit(tester, core, const RecordChanged(on: false));
      expect(find.byType(RecordPanel), findsNothing);

      await _tap(tester, find.byTooltip(_l10n.recordVoiceTip));
      await _tap(tester, find.byTooltip(_l10n.recordDrop));
      expect(core.take(), <String>['record', 'drop']);
      expect(find.byType(RecordPanel), findsNothing);

      await _tap(tester, find.byTooltip(_l10n.recordVoiceTip));
      await _emit(
        tester,
        core,
        const RecordChanged(on: false, trouble: PlayTrouble.noDevice),
      );
      expect(find.byType(RecordPanel), findsNothing);
      expect(find.text(_l10n.playFailedNoDevice), findsOneWidget);
    });

    testWidgets('films a round and shows the camera only while it films', (
      WidgetTester tester,
    ) async {
      const MethodChannel lens = MethodChannel('kilogram/round');
      final List<String> asked = <String>[];
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(lens, (
        MethodCall call,
      ) async {
        asked.add(call.method);
        return call.method == 'show' ? 7 : null;
      });
      final Finder camera = find.byType(Texture);
      final _Core core = await _open(tester, <Message>[_voice(1)]);
      const CoreEvent ready = StudioChanged(LensReady(640, 480));
      const RecordChanged goes = RecordChanged(
        on: true,
        listening: true,
        at: 3000,
      );
      // Кадри, про які ніхто не просив, — ні для кого.
      await _emit(tester, core, ready);
      expect(asked, isEmpty);

      await tester.tap(
        find.byTooltip(_l10n.recordVoiceTip),
        buttons: kSecondaryMouseButton,
      );
      await tester.pump();
      await tester.pump(const Duration(seconds: 1));
      await _tap(
        tester,
        find.widgetWithText(MenuItemButton, _l10n.recordRound),
      );
      expect(core.studio.asked, <String>['recordRound()']);
      expect(core.take(), isEmpty);
      expect(camera, findsNothing);
      await _emit(tester, core, ready);
      await _emit(tester, core, goes);
      expect(tester.widget<Texture>(camera).textureId, 7);
      // І в низькому вікні видно весь круг, а не його половину над полем.
      tester.view.physicalSize = const Size(900, 480);
      await tester.pump();
      final Rect circle = tester.getRect(find.byType(RoundLens));
      final Rect talk = tester.getRect(find.byType(MessageList));
      expect(talk.expandToInclude(circle), talk);
      expect(circle.shortestSide, greaterThan(200));
      tester.view.physicalSize = const Size(1000, 900);
      await tester.pump();
      expect(find.text(_l10n.recordOn('0:03 / 1:00')), findsOneWidget);
      // Хвилина минула чи камеру висмикнули: кадру вже немає, а зняте є.
      await _emit(tester, core, const RecordChanged(on: true, at: 60000));
      expect(camera, findsNothing);
      expect(asked, <String>['show', 'hide']);
      expect(find.text(_l10n.recordRoundStopped('1:00')), findsOneWidget);
      await _emit(tester, core, ready);
      expect(asked, <String>['show', 'hide']);
      await _tap(tester, find.byTooltip(_l10n.recordRoundSend));
      expect(core.take(), <String>['voice 0']);
      expect(find.text(_l10n.recordRoundSending), findsOneWidget);
      await _emit(tester, core, const RecordChanged(on: false));

      // Кнопка пам'ятає, що писали востаннє; закритий чат камеру вимикає.
      await _tap(tester, find.byTooltip(_l10n.recordRoundTip));
      await _emit(tester, core, ready);
      await _emit(tester, core, goes);
      expect(camera, findsOneWidget);
      await tester.pumpWidget(const SizedBox());
      expect(asked, <String>['show', 'hide', 'show', 'hide']);
      expect(core.take(), contains('drop'));
    });

    testWidgets('says that there is no camera', (WidgetTester tester) async {
      final _Core core = await _open(tester, <Message>[_voice(1)]);
      await _emit(
        tester,
        core,
        const RecordChanged(on: false, trouble: PlayTrouble.noCamera),
      );
      expect(find.text(_l10n.playFailedNoCamera), findsOneWidget);
    });

    testWidgets('can be heard only once, if the person says so', (
      WidgetTester tester,
    ) async {
      final Finder chip = find.widgetWithText(RawChip, _l10n.attachOneTime);
      final _Core core = await _open(tester, <Message>[_voice(1)]);
      Future<void> record() async {
        await _tap(tester, find.byTooltip(_l10n.recordVoiceTip));
        await _emit(
          tester,
          core,
          const RecordChanged(on: true, listening: true, at: 900),
        );
        core.take();
      }

      await record();
      expect(find.text(_l10n.attachOneTimeNote), findsNothing);
      await _tap(tester, chip);
      expect(find.text(_l10n.attachOneTimeNote), findsOneWidget);
      await _tap(tester, find.byTooltip(_l10n.recordSend));
      expect(core.take(), <String>['voice 0 once']);
      await _emit(tester, core, const RecordChanged(on: false));
      // Наступне — знову звичайне.
      await record();
      expect(tester.widget<RawChip>(chip).selected, isFalse);
      await _tap(tester, find.byTooltip(_l10n.recordSend));
      expect(core.take(), <String>['voice 0']);
    });

    testWidgets('is sent by Enter while nothing is typed', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[_voice(1)]);
      await _tap(tester, find.byTooltip(_l10n.recordVoiceTip));
      core.take();
      // Мікрофона ще немає, і надсилати нічого.
      await tester.testTextInput.receiveAction(TextInputAction.send);
      expect(core.take(), isEmpty);
      await _emit(
        tester,
        core,
        const RecordChanged(on: true, listening: true, at: 900),
      );
      await tester.testTextInput.receiveAction(TextInputAction.send);
      expect(core.take(), <String>['voice 0']);
    });

    // Перед мікрофоном стоїть кнопка емодзі: їй фокус вимкненої кнопки й дістався б.
    testWidgets('started from the keyboard is sent from it too', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[_voice(1)]);
      await tester.sendKeyEvent(LogicalKeyboardKey.tab);
      await tester.sendKeyEvent(LogicalKeyboardKey.tab);
      await tester.pump();
      expect(
        tester
            .widget<EditableText>(find.byType(EditableText).last)
            .focusNode
            .hasFocus,
        isFalse,
      );
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await _emit(
        tester,
        core,
        const RecordChanged(on: true, listening: true, at: 900),
      );
      await tester.pump();
      core.take();
      await tester.testTextInput.receiveAction(TextInputAction.send);
      expect(core.take(), <String>['voice 0']);
    });

    testWidgets('is not sent by an Enter meant for something else', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[
        _voice(1),
        const Message(
          id: 2,
          date: 1000000,
          text: 'old',
          out: true,
          canEdit: true,
        ),
      ]);
      Future<void> enter() async {
        await tester.testTextInput.receiveAction(TextInputAction.send);
        await tester.pump(const Duration(seconds: 1));
      }

      await _tap(tester, find.byTooltip(_l10n.recordVoiceTip));
      await _emit(
        tester,
        core,
        const RecordChanged(on: true, listening: true, at: 900),
      );
      core.take();
      // Старе повідомлення стерли, а не замінили: зберігати нічого, і надсилати теж.
      await tester.tapAt(
        tester.getCenter(find.text('old')),
        buttons: kSecondaryMouseButton,
      );
      await tester.pump();
      await tester.pump();
      await _tap(
        tester,
        find.widgetWithText(MenuItemButton, _l10n.messageEdit),
      );
      await tester.enterText(_field, '');
      await tester.pump();
      await enter();
      expect(core.take(), isEmpty);
      await _tap(tester, find.byTooltip(_l10n.actionClose));
      // Надіслали текст, і другий Enter — теж про нього.
      await tester.enterText(_field, 'text');
      await tester.pump();
      await enter();
      await enter();
      expect(core.take(), isEmpty);
      expect(find.byType(RecordPanel), findsOneWidget);
      await _tap(tester, find.byTooltip(_l10n.recordSend));
      expect(core.take(), <String>['voice 0']);
    });

    testWidgets('waits for a second consent when sending does', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[_voice(1)]);
      await _emit(
        tester,
        core,
        const TalkChanged(ChatPrefsChanged(ChatPrefs(confirm: true))),
      );
      await _tap(tester, find.byTooltip(_l10n.recordVoiceTip));
      const RecordChanged heard = RecordChanged(on: true, listening: true);
      await _emit(tester, core, heard);
      core.take();
      await tester.testTextInput.receiveAction(TextInputAction.send);
      await tester.pump();
      expect(find.text(_l10n.talkSendAsk('Оля')), findsOneWidget);
      expect(core.take(), isEmpty);
      await _tap(tester, find.text(_l10n.actionCancel));
      expect(find.text(_l10n.talkSendAsk('Оля')), findsNothing);
      expect(find.byType(RecordPanel), findsOneWidget);
      await _tap(tester, find.byTooltip(_l10n.recordSend));
      expect(core.take(), isEmpty);
      await _tap(tester, find.widgetWithText(FilledButton, _l10n.composerSend));
      expect(core.take(), <String>['voice 0']);
    });

    testWidgets('takes the reply of a draft and leaves its words', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[_voice(1)]);
      // Того, на що відповідає чернетка, у вікні немає.
      await _emit(
        tester,
        core,
        const TalkChanged(
          DraftChanged(Draft(chat: _chat, reply: ReplySpot(77), text: 'later')),
        ),
      );
      await tester.enterText(_field, '');
      await tester.pump();
      await _tap(tester, find.byTooltip(_l10n.recordVoiceTip));
      await tester.enterText(_field, 'later');
      await _emit(tester, core, const RecordChanged(on: true, listening: true));
      core.take();
      await _tap(tester, find.byTooltip(_l10n.recordSend));
      expect(core.take(), <String>['voice 77']);
      expect(find.byType(QuoteBar), findsNothing);
      await tester.pump(const Duration(seconds: 1));
      expect(core.talk.asked.last, 'saveDraft(draft 0 0 "later")');
      expect(find.text('later'), findsOneWidget);
    });

    testWidgets('never starts by the second click on send', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[_voice(1)]);
      await tester.enterText(_field, 'text');
      await tester.pump();
      core.take();
      final Offset button = tester.getCenter(
        find.byTooltip(_l10n.composerSend),
      );
      await tester.tapAt(button);
      await tester.pump(const Duration(milliseconds: 100));
      await tester.tapAt(button);
      await tester.pump(const Duration(milliseconds: 100));
      expect(core.take(), isEmpty);
      await tester.pump(const Duration(milliseconds: 500));
      await tester.tapAt(button);
      await tester.pump();
      expect(core.take(), <String>['record']);
    });

    testWidgets('is seen and stopped from every screen', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[_voice(1)]);
      await _tap(tester, find.byTooltip(_l10n.voicePlay));
      await _tap(tester, find.byTooltip(_l10n.recordVoiceTip));
      await _emit(
        tester,
        core,
        const RecordChanged(on: true, listening: true, at: 3000),
      );
      expect(find.byType(RecordPanel), findsOneWidget);
      core.take();
      await openPage(tester, _l10n, _l10n.storageTitle);
      expect(find.byType(StorageView), findsOneWidget);
      expect(find.text(_l10n.recordOn('0:03')), findsOneWidget);
      await _tap(tester, find.byTooltip(_l10n.recordDrop));
      expect(core.take(), contains('drop'));
      expect(find.byType(RecordPanel), findsNothing);
    });

    testWidgets('works in a secret chat too', (WidgetTester tester) async {
      final _Core core = await _open(
        tester,
        <Message>[],
        kind: ChatKind.secret,
      );
      await _tap(tester, find.byTooltip(_l10n.recordVoiceTip));
      expect(core.take(), contains('record'));
    });

    testWidgets('stops with the chat', (WidgetTester tester) async {
      final _Core core = await _open(tester, <Message>[_voice(1)]);
      await _tap(tester, find.byTooltip(_l10n.recordVoiceTip));
      core.take();
      await _tap(tester, find.byKey(const ValueKey<int>(_chat + 1)));
      expect(core.take(), <String>['drop']);
    });
  });

  group('a sticker', () {
    setUp(() => moves(on: true));

    late List<String> frames;

    setUp(() {
      frames = <String>[];
      for (int place = 0; place < 8; place++) {
        TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
            .setMockMethodCallHandler(Stickers.channelOf(place), (
              MethodCall call,
            ) async {
              frames.add('${call.method} $place');
              return call.method == 'show' ? 40 + place : null;
            });
      }
    });

    testWidgets('moves without a bubble, drawn by the bridge', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[_sticker(1)]);
      // Рухомому нерухомої картинки не просимо.
      expect(core.take(), <String>['sticker 1 224']);
      expect(find.text('🐸'), findsOneWidget);
      final Size size = tester.getSize(find.byType(StickerFace));
      expect(size, const Size(224, 112));
      await _emit(
        tester,
        core,
        const StickerMoving(_chat, 1, width: 224, height: 112),
      );
      expect(frames, <String>['show 0']);
      expect(tester.widget<Texture>(find.byType(Texture)).textureId, 40);
      expect(tester.getSize(find.byType(StickerFace)), size);
      expect(find.text('🐸'), findsNothing);

      await _tap(tester, find.byKey(const ValueKey<int>(_chat + 1)));
      expect(core.take(), <String>['still 1']);
      expect(frames, <String>['show 0', 'hide 0']);
      expect(find.byType(Texture), findsNothing);
    });

    testWidgets('stands still where there is no place or no wish to move', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[
        _sticker(1),
        _sticker(2, kind: MediaKind.sticker),
      ], calm: true);
      expect(core.take(), unorderedEquals(<String>['picture 1', 'picture 2']));
    });

    testWidgets('that needs FFmpeg says so once', (WidgetTester tester) async {
      final _Core core = await _open(tester, <Message>[
        _sticker(1, kind: MediaKind.clip),
      ]);
      expect(core.take(), <String>['clip 1 224']);
      await _emit(
        tester,
        core,
        const StickerStill(_chat, 1, PlayTrouble.noDecoder),
      );
      expect(find.text(_l10n.playFailedNoDecoder), findsOneWidget);
      expect(find.text('🐸'), findsOneWidget);
      await _emit(
        tester,
        core,
        MessagesChanged(_chat, <Message>[_sticker(1, kind: MediaKind.clip)]),
      );
      await tester.pump();
      expect(core.take(), isEmpty);
    });

    testWidgets('that cannot move gets its still picture at once', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[_sticker(1)]);
      core.take();
      await _emit(
        tester,
        core,
        const StickerStill(_chat, 1, PlayTrouble.unreadable),
      );
      expect(core.take(), <String>['picture 1']);
    });

    testWidgets('waits for a tap, or for the switch, when nothing loads', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[_sticker(1)]);
      core.take();
      Future<void> refuse() async {
        await _emit(
          tester,
          core,
          const StickerStill(_chat, 1, PlayTrouble.off),
        );
        await _emit(
          tester,
          core,
          const PictureFailed(_chat, 1, FileTrouble.off),
        );
        core.take();
      }

      await refuse();
      expect(find.bySemanticsLabel(_l10n.stickerLoad), findsOneWidget);
      await _tap(tester, find.byType(StickerFace));
      // Нерухомої не просимо: рухома вже їде.
      expect(core.take(), <String>['sticker 1 224 tapped']);
      expect(find.bySemanticsLabel(_l10n.stickerLoad), findsNothing);

      await refuse();
      await _emit(tester, core, const AutoloadChanged(on: false));
      expect(core.take(), isEmpty);
      await _emit(tester, core, const AutoloadChanged(on: true));
      expect(core.take(), <String>['sticker 1 224 tapped']);
    });

    test('tries again when it comes back, unless that is hopeless', () {
      final _Core core = _Core();
      final Stickers stickers = Stickers(core, _chat);
      void show(List<Message> messages) =>
          stickers.show(messages, scale: 1, calm: false);
      for (final (PlayTrouble why, bool again) in <(PlayTrouble, bool)>[
        (PlayTrouble.other, true),
        (PlayTrouble.unreadable, false),
      ]) {
        show(<Message>[_sticker(1)]);
        expect(core.take(), <String>['sticker 1 224']);
        core.stopSticker(_chat, 1, keep: false);
        stickers.still(StickerStill(_chat, 1, why));
        core.take();
        // Поки він на екрані — ні: мережа, якої немає, крутила б це без кінця.
        show(<Message>[_sticker(1)]);
        expect(core.take(), isEmpty);
        show(<Message>[]);
        show(<Message>[_sticker(1)]);
        expect(core.take(), again ? <String>['sticker 1 224'] : isEmpty);
        show(<Message>[]);
        core.take();
      }
      stickers.dispose();
    });

    testWidgets('stands still in a window nobody sees', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[_sticker(1)]);
      core.take();
      for (final AppLifecycleState state in <AppLifecycleState>[
        AppLifecycleState.inactive,
        AppLifecycleState.hidden,
      ]) {
        tester.binding.handleAppLifecycleStateChanged(state);
      }
      expect(core.take(), <String>['still 1 kept']);
      for (final AppLifecycleState state in <AppLifecycleState>[
        AppLifecycleState.inactive,
        AppLifecycleState.resumed,
      ]) {
        tester.binding.handleAppLifecycleStateChanged(state);
      }
      await tester.pump();
      expect(core.take(), <String>['sticker 1 224']);
    });

    // Від секретного чату в пам'яті не лишається нічого (`AUDIT.md` S261).
    for (final (ChatKind kind, String stopped) in <(ChatKind, String)>[
      (ChatKind.person, 'still 1 kept'),
      (ChatKind.secret, 'still 1'),
    ]) {
      testWidgets('is kept unpacked: ${kind.name}', (
        WidgetTester tester,
      ) async {
        final _Core core = await _open(tester, <Message>[
          _sticker(1),
        ], kind: kind);
        await _emit(
          tester,
          core,
          ChatChanged(ChatInfo(chat: _chat, kind: kind, title: 'Оля')),
        );
        core.take();
        tester.binding
          ..handleAppLifecycleStateChanged(AppLifecycleState.inactive)
          ..handleAppLifecycleStateChanged(AppLifecycleState.hidden);
        expect(core.take(), <String>[stopped]);
        tester.binding
          ..handleAppLifecycleStateChanged(AppLifecycleState.inactive)
          ..handleAppLifecycleStateChanged(AppLifecycleState.resumed);
        await tester.pump();
      });
    }

    test('gives its place up before another takes it', () {
      final _Core core = _Core()..places = 1;
      final Stickers stickers = Stickers(core, _chat)
        ..show(<Message>[_sticker(1), _sticker(2)], scale: 1, calm: false);
      expect(core.take(), <String>['sticker 1 224']);
      expect((stickers.moves(1), stickers.moves(2)), (true, false));
      stickers.show(<Message>[_sticker(2)], scale: 4, calm: false);
      // Більшого за межу мосту не просимо.
      expect(core.take(), <String>['still 1', 'sticker 2 512']);
      stickers.dispose();
      expect(core.take(), <String>['still 2']);
    });
  });

  group('downloaded files', () {
    testWidgets('are measured, limited and cleared', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[]);
      core.take();
      await openPage(tester, _l10n, _l10n.storageTitle);
      expect(core.take(), <String>['cache']);
      // Поки ядро мовчить, міняти нічого.
      await _tap(tester, find.text(_l10n.storageClear));
      expect(core.take(), isEmpty);
      await _emit(
        tester,
        core,
        const CacheChanged(
          used: <CacheKind, int>{CacheKind.photos: 2048, CacheKind.faces: 1024},
          limit: CacheLimit.gib1,
        ),
      );
      expect(find.text('2 KB'), findsOneWidget);
      expect(find.text('1 KB'), findsOneWidget);
      expect(find.text('3 KB'), findsOneWidget, reason: 'all together');
      // Чого немає, того й не чистити.
      await _tap(tester, find.text(_l10n.storageFilms));
      expect(core.take(), isEmpty);
      await _tap(tester, find.text(_l10n.storageFaces));
      expect(core.take(), <String>['clear faces']);
      await _emit(
        tester,
        core,
        const CacheChanged(
          used: <CacheKind, int>{CacheKind.photos: 2048},
          limit: CacheLimit.gib1,
        ),
      );
      expect(find.text(_l10n.storageFull), findsNothing);
      await _tap(tester, find.text(_l10n.storageLimitWhole));
      expect(core.take(), <String>['limit whole']);
      await _emit(
        tester,
        core,
        const CacheChanged(
          used: <CacheKind, int>{CacheKind.photos: 2048},
          limit: CacheLimit.whole,
          isFull: true,
        ),
      );
      expect(find.text(_l10n.storageFull), findsOneWidget);
      await _tap(tester, find.text(_l10n.storageClear));
      expect(core.take(), <String>['clear']);
      await _emit(
        tester,
        core,
        const CacheChanged(used: <CacheKind, int>{}, limit: CacheLimit.whole),
      );
      await _tap(tester, find.text(_l10n.storageClear));
      expect(core.take(), isEmpty);
    });

    testWidgets('come by themselves until that is switched off', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[]);
      await openPage(tester, _l10n, _l10n.storageTitle);
      core.take();
      SwitchListTile row() => tester.widget(find.byType(SwitchListTile));
      // Ядро ще не сказало.
      expect(row().onChanged, isNull);
      await _emit(tester, core, const AutoloadChanged(on: true));
      expect(row().value, isTrue);
      await _tap(tester, find.byType(SwitchListTile));
      expect(core.take(), <String>['autoload false']);
      expect(row().onChanged, isNull, reason: 'it is being written');
      await _emit(tester, core, const AutoloadChanged(on: false));
      expect(row().value, isFalse);
      expect(row().onChanged, isNotNull);
    });

    testWidgets('come by the kind of the chat and by size', (
      WidgetTester tester,
    ) async {
      final _Core core = await _open(tester, <Message>[]);
      await openPage(tester, _l10n, _l10n.storageTitle);
      await _emit(tester, core, const AutoloadChanged(on: true));
      core
        ..emit(
          const StudioChanged(
            LoadsChanged(LoadRules(channels: LoadLimit.nothing)),
          ),
        )
        ..take();
      await tester.pump();
      Finder choice(LoadLimit limit) => find.widgetWithText(
        SettingsRow,
        limit == LoadLimit.any
            ? _l10n.storageLoadsAny
            : _l10n.storageLoadsUpTo(sizeText(_l10n, limit.bytes)),
      );
      expect(find.text(_l10n.storageLoadsNothing), findsOneWidget);
      expect(choice(LoadLimit.mib5), findsNothing);
      await _tap(tester, find.text(_l10n.storageLoadsGroups));
      await tester.ensureVisible(choice(LoadLimit.mib5));
      await _tap(tester, choice(LoadLimit.mib5));
      expect(core.studio.calls.single.memberName, #setLoads);
      final LoadRules asked =
          core.studio.calls.single.positionalArguments.single as LoadRules;
      // Чужих правил вибір не чіпає.
      expect(LoadPlace.values.map(asked.of), <LoadLimit>[
        LoadLimit.any,
        LoadLimit.mib5,
        LoadLimit.nothing,
      ]);
      SettingsRow row(Finder of) => tester.widget(of.last);
      expect(
        row(choice(LoadLimit.mib1)).onTap,
        isNull,
        reason: 'it is being written',
      );
      await _emit(tester, core, StudioChanged(LoadsChanged(asked)));
      expect(row(choice(LoadLimit.mib1)).onTap, isNotNull);
      // Загальний вимикач сильніший: вибирати тоді нема чого.
      await _emit(tester, core, const AutoloadChanged(on: false));
      expect(find.text(_l10n.storageLoadsGroups), findsNothing);
    });
  });
}
