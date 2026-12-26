import 'dart:async';
import 'dart:convert';
import 'dart:developer' as developer;
import 'dart:io';
import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' show FramePhase, FrameTiming;

import 'package:flutter/gestures.dart';
import 'package:flutter/scheduler.dart';
import 'package:kilogram/src/app.dart';
import 'package:kilogram/src/core/binding.dart';
import 'package:kilogram/src/core/core_client.dart';
import 'package:kilogram/src/dev/fake_core_client.dart';
import 'package:kilogram/src/motion/dust.dart' show BubbleSpot;
import 'package:kilogram/src/motion/lift.dart';
import 'package:kilogram/src/screens/chat_list_view.dart';
import 'package:kilogram/src/screens/message_list.dart';
import 'package:material_ui/material_ui.dart';

/// Заміри чатів (`ARCHITECTURE.md` §12.4): збирає й запускає `scripts/measure-chats.py`.
///
/// Екран — справжній, дотики — через рушій, а ядро — підставне: відповідає за сталий час, тож
/// числа — про UI. Окрема точка входу, бо в `lib/` журналу бути не може (інваріант 8). У stdout —
/// лише числа.
Future<void> main() async {
  KilogramBinding();
  final _Core core = _Core();
  final Frames frames = Frames();
  runApp(KilogramApp(core: core));
  core.emit(const AccountChanged('Я'));
  await WidgetsBinding.instance.waitUntilFirstFrameRasterized;
  // Вікно ще розкладається композитором: перші кадри після появи — не про чати.
  await _pause(2000);
  final _Hand hand = _Hand();
  final Map<int, _Place> places = <int, _Place>{};
  // Перше відкриття кожного чату й місце, на якому його лишають.
  for (int n = 0; n < _chats; n++) {
    await hand.tapRow(_first + n);
    await _pause(300);
    for (int turn = 0; turn < 6; turn++) {
      hand.wheel(-(400.0 + 37 * n));
      await _pause(60);
    }
    // Картинки приходять по одній.
    await _pause(900);
    places[_first + n] = hand.place()!;
  }
  _say(await _return(hand, places));
  _say(
    await frames.measure('перехід', () async {
      for (int turn = 0; turn < 6; turn++) {
        for (int n = 0; n < _chats; n++) {
          await hand.tapRow(_first + n);
          await _pause(250);
        }
      }
    }),
  );
  await hand.tapRow(_first);
  await _pause(600);
  _say(await frames.measure('гортання вгору', () => _scroll(hand, -_step)));
  _say(await frames.measure('гортання вниз', () => _scroll(hand, _step)));
  // Кільце «з'єднання…» малює щокадру, і в його легких кадрах губились би важкі.
  core.emit(const LinkChanged(LinkState.online));
  _say(
    await frames.measure('фокус', () async {
      for (int n = 0; n < _chats; n++) {
        await hand.tapRow(_first + n);
        await _pause(1200);
        for (int turn = 0; turn < 4; turn++) {
          await frames.only(() async {
            await hand.hold(turn);
            await _pause(500);
            await hand.leave();
            await _pause(400);
          });
        }
      }
    }),
  );
  await stdout.flush();
  exit(0);
}

/// Чати, між якими ходять, і номер першого.
const int _chats = 10;
const int _first = 101;

/// Скільки пікселів за кадр гортає колесо: 3600 за секунду.
const double _step = 60;

void _say(Map<String, Object?> line) => stdout.writeln(jsonEncode(line));

Future<void> _pause(int ms) => Future<void>.delayed(Duration(milliseconds: ms));

Future<void> _scroll(_Hand hand, double step) async {
  for (int frame = 0; frame < 480; frame++) {
    hand.wheel(step);
    SchedulerBinding.instance.scheduleFrame();
    await SchedulerBinding.instance.endOfFrame;
  }
}

/// Двічі по колу: за скільки після натиску чат видно, він на своєму місці й картинки різкі.
Future<Map<String, Object?>> _return(
  _Hand hand,
  Map<int, _Place> places,
) async {
  final List<int> shown = <int>[];
  final List<int> placed = <int>[];
  final List<int> sharp = <int>[];
  int atOnce = 0;
  int lost = 0;
  for (int turn = 0; turn < 2; turn++) {
    for (final MapEntry<int, _Place>(key: int chat, value: _Place was)
        in places.entries) {
      final Future<void> tapped = hand.tapRow(chat);
      final Stopwatch watch = Stopwatch()..start();
      int? seen;
      int? there;
      int? clear;
      int frames = 0;
      await tapped;
      while (watch.elapsedMilliseconds < 1000 && clear == null) {
        final _Place? now = hand.place(chat);
        final int ms = watch.elapsedMilliseconds;
        if (now != null) {
          frames++;
          seen ??= ms;
          if (now.isAt(was)) {
            there ??= ms;
            if (frames == 1) {
              atOnce++;
            }
            if (now.sharp >= was.sharp) {
              clear = ms;
            }
          }
        }
        SchedulerBinding.instance.scheduleFrame();
        await SchedulerBinding.instance.endOfFrame;
      }
      shown.add(seen ?? 1000);
      if (there == null) {
        lost++;
      } else {
        placed.add(there);
        sharp.add(clear ?? 1000);
      }
      await _pause(300);
    }
  }
  Object? spread(List<int> all) =>
      all.isEmpty ? null : <int>[(all..sort())[all.length ~/ 2], all.last];
  return <String, Object?>{
    'scenario': 'повернення',
    'times': shown.length,
    'atOnce': atOnce,
    'lost': lost,
    'shown': spread(shown),
    'placed': spread(placed),
    'sharp': spread(sharp),
  };
}

/// Перше видиме повідомлення, його верх і скільки на екрані різких картинок.
class _Place {
  const _Place(this.id, this.top, this.sharp);

  final int id;
  final double top;
  final int sharp;

  bool isAt(_Place other) => id == other.id && (top - other.top).abs() < 1;
}

/// Натискає й гортає через рушій: так само, як людина.
class _Hand {
  int _pointer = 100;

  static Element? _under(Element from, bool Function(Widget widget) isIt) {
    Element? found;
    void visit(Element element) {
      if (found == null) {
        if (isIt(element.widget)) {
          found = element;
        } else {
          element.visitChildren(visit);
        }
      }
    }

    from.visitChildren(visit);
    return found;
  }

  static Element get _root => WidgetsBinding.instance.rootElement!;

  static Rect _rect(Element element) {
    final RenderBox box = element.findRenderObject()! as RenderBox;
    return box.localToGlobal(Offset.zero) & box.size;
  }

  Future<void> tapRow(int chat) async {
    final Element list = _under(_root, (Widget w) => w is ChatListView)!;
    final Element row = _under(
      list,
      (Widget w) => w.key == ValueKey<int>(chat),
    )!;
    final Offset at = _rect(row).center;
    final int pointer = ++_pointer;
    for (final PointerEvent event in <PointerEvent>[
      PointerDownEvent(pointer: pointer, position: at),
      PointerUpEvent(pointer: pointer, position: at),
    ]) {
      GestureBinding.instance.handlePointerEvent(event);
    }
    SchedulerBinding.instance.scheduleFrame();
    await SchedulerBinding.instance.endOfFrame;
  }

  /// Затискає [nth] з видимих цілком повідомлень і чекає, поки воно підніметься.
  Future<void> hold(int nth) async {
    final Element list = _under(_root, (Widget w) => w is MessageList)!;
    final Rect area = _rect(list);
    final List<Rect> bubbles = <Rect>[];
    void visit(Element element) {
      if (element.widget is BubbleSpot) {
        final Rect rect = _rect(element);
        if (rect.top >= area.top && rect.bottom <= area.bottom) {
          bubbles.add(rect);
        }
      } else {
        element.visitChildren(visit);
      }
    }

    list.visitChildren(visit);
    final Offset at = bubbles[nth % bubbles.length].center;
    final int pointer = ++_pointer;
    GestureBinding.instance.handlePointerEvent(
      PointerDownEvent(
        pointer: pointer,
        position: at,
        kind: PointerDeviceKind.mouse,
      ),
    );
    await _pause(kLongPressTimeout.inMilliseconds + 50);
    GestureBinding.instance.handlePointerEvent(
      PointerUpEvent(
        pointer: pointer,
        position: at,
        kind: PointerDeviceKind.mouse,
      ),
    );
    // Інакше заміряли б спокій.
    if (_under(_root, (Widget w) => w is Lift) == null) {
      throw StateError('фокус не відкрився');
    }
  }

  /// Закриває те, що зверху: клац повз.
  Future<void> leave() async {
    final Element layer = _under(_root, (Widget w) => w is Lift)!;
    final Offset at = _rect(layer).topRight + const Offset(-3, 3);
    final int pointer = ++_pointer;
    for (final PointerEvent event in <PointerEvent>[
      PointerDownEvent(
        pointer: pointer,
        position: at,
        kind: PointerDeviceKind.mouse,
      ),
      PointerUpEvent(
        pointer: pointer,
        position: at,
        kind: PointerDeviceKind.mouse,
      ),
    ]) {
      GestureBinding.instance.handlePointerEvent(event);
    }
  }

  void wheel(double by) {
    final Element? list = _under(_root, (Widget w) => w is MessageList);
    if (list != null) {
      GestureBinding.instance.handlePointerEvent(
        PointerScrollEvent(
          kind: PointerDeviceKind.mouse,
          position: _rect(list).center,
          scrollDelta: Offset(0, by),
        ),
      );
    }
  }

  /// `null` — повідомлень на екрані немає. З [chat] — лише якщо вони його: номери повідомлень у
  /// кожного чату свої.
  _Place? place([int? chat]) {
    final Element? list = _under(_root, (Widget w) => w is MessageList);
    if (list == null) {
      return null;
    }
    final Rect area = _rect(list);
    int id = 0;
    double top = 0;
    int sharp = 0;
    void visit(Element element) {
      final Widget widget = element.widget;
      if (widget.key case ValueKey<int>(value: final int key)
          when key > _perChat) {
        final Rect rect = _rect(element);
        if (rect.bottom <= area.top || rect.top >= area.bottom) {
          return;
        }
        if ((id == 0 || key < id) &&
            (chat == null || key ~/ _perChat == chat)) {
          id = key;
          top = rect.top;
        }
      }
      if (widget is RawImage && widget.image?.width == _Core.width) {
        sharp++;
      }
      element.visitChildren(visit);
    }

    list.visitChildren(visit);
    return id == 0 ? null : _Place(id, top, sharp);
  }
}

/// Номери повідомлень чату — від `чат * _perChat`.
const int _perChat = 10000;

/// Ядро, яке завжди відповідає однаково швидко.
class _Core extends FakeCoreClient {
  _Core() : super(first: const SessionScreen());

  /// Сторона картинки з мосту (`kg-bridge/src/pictures.rs`, `SMALL`).
  static const int width = 960;
  static const int _height = 720;
  static const int _messages = 600;
  static const int _page = 50;
  static const Duration _history = Duration(milliseconds: 15);

  /// Фото ядро читає й розбирає по одному (`AUDIT.md` D260).
  static const Duration _picture = Duration(milliseconds: 25);

  /// Готові заздалегідь: справжні пікселі дає Rust, і часу цього потоку вони не займають.
  static final List<Uint8List> _photos = List<Uint8List>.generate(4, _paint);
  static final Uint8List _tiny = Uint8List(40 * 30 * 4)..fillRange(0, 4800, 99);

  @override
  late final DutyClient duty = _Duty(this);

  final Map<int, List<Message>> _all = <int, List<Message>>{
    for (int n = 0; n < _chats; n++) _first + n: _write(_first + n),
  };
  final List<(int, int, bool)> _queue = <(int, int, bool)>[];
  int _open = 0;

  static Uint8List _paint(int seed) {
    final Uint8List rgba = Uint8List(width * _height * 4);
    for (int i = 0; i < rgba.length; i++) {
      rgba[i] = i % 4 == 3 ? 255 : (i ~/ 97 * (seed + 3)) & 0xFF;
    }
    return rgba;
  }

  static List<Message> _write(int chat) => <Message>[
    for (int n = 1; n <= _messages; n++)
      Message(
        id: chat * _perChat + n,
        date: 1700000000 + n * 900,
        out: n % 3 == 0,
        text: n % 7 == 0
            ? ''
            : 'Повідомлення $n. ${'Ще слів. ' * (n * 13 % 40)}',
        content: n % 7 == 0 ? Content.photo : Content.text,
        reply: n % 11 == 0
            ? Reply(id: chat * _perChat + n - 1, text: 'Цитата')
            : null,
        media: n % 7 == 0
            ? Media(
                width: 1280,
                height: 960,
                size: 300000,
                picture: true,
                tiny: Pixels(width: 40, height: 30, rgba: _tiny),
                kind: MediaKind.picture,
              )
            : null,
      ),
  ];

  @override
  void userActive() {}

  @override
  void readChat(int chat, int id) {}

  @override
  void showChats({
    required int first,
    required int count,
    ChatPlace place = ChatPlace.all,
  }) => emit(
    ChatsChanged(
      ChatList(
        total: _chats,
        loading: false,
        rows: <ChatRow>[
          for (final int chat in _all.keys)
            ChatRow(
              chat: chat,
              kind: ChatKind.person,
              title: 'Чат $chat',
              text: 'Уривок',
              date: 1700000000 - chat,
            ),
        ],
      ),
    ),
  );

  void _later(Duration delay, void Function() action) =>
      unawaited(Future<void>.delayed(delay, action));

  @override
  void openChat(int chat, {int at = 0}) {
    _open = chat;
    _queue.clear();
    _later(_history, () {
      if (_open != chat) {
        return;
      }
      emit(
        ChatChanged(
          ChatInfo(
            chat: chat,
            kind: ChatKind.person,
            title: 'Чат $chat',
            canWrite: true,
            readIn: chat * _perChat + _messages,
            readOut: chat * _perChat + _messages,
          ),
        ),
      );
      final int index = at == 0 ? _messages : at % _perChat - 1;
      at == 0
          ? _tell(chat, HistoryPart.opened, index - _page, index)
          : _tell(
              chat,
              HistoryPart.opened,
              index - _page,
              index + _page,
              at: at,
            );
    });
  }

  @override
  void closeChat() => _open = 0;

  @override
  void loadHistory(int chat, {required int from, required bool newer}) =>
      _later(_history, () {
        if (_open == chat) {
          final int index = from % _perChat - 1;
          newer
              ? _tell(chat, HistoryPart.newer, index + 1, index + 1 + _page)
              : _tell(chat, HistoryPart.older, index - _page, index);
        }
      });

  void _tell(int chat, HistoryPart part, int from, int to, {int at = 0}) {
    final int first = math.max(0, from);
    final int last = math.min(_messages, to);
    emit(
      HistoryLoaded(
        History(
          chat: chat,
          part: part,
          start: first == 0,
          end: last == _messages,
          at: at,
          messages: _all[chat]!.sublist(first, last),
        ),
      ),
    );
  }

  @override
  void showPicture(
    int chat,
    int id, {
    required bool full,
    required int side,
    PictureNeed need = PictureNeed.seen,
  }) {
    _queue.add((chat, id, full));
    if (_queue.length == 1) {
      _later(_picture, _serve);
    }
  }

  void _serve() {
    if (_queue.isEmpty) {
      return;
    }
    final (int chat, int id, bool full) = _queue.removeAt(0);
    emit(
      PictureArrived(
        chat,
        id,
        Pixels(
          width: width,
          height: _height,
          rgba: _photos[id % _photos.length],
        ),
        full: full,
      ),
    );
    if (_queue.isNotEmpty) {
      _later(_picture, _serve);
    }
  }
}

/// З усього потрібні лише реакції.
class _Duty implements DutyClient {
  _Duty(this._core);

  final _Core _core;

  @override
  void askReactions(int chat, int id) => _core._later(
    _Core._history,
    () => _core.emit(
      DutyChanged(
        ReactionChoice(
          chat: chat,
          id: id,
          limit: 1,
          marks: const <ReactionMark>[
            ReactionMark.emoji('👍'),
            ReactionMark.emoji('❤'),
            ReactionMark.emoji('🔥'),
            ReactionMark.emoji('🎉'),
            ReactionMark.emoji('😁'),
            ReactionMark.emoji('🤔'),
            ReactionMark.emoji('😢'),
          ],
        ),
      ),
    ),
  );

  @override
  dynamic noSuchMethod(Invocation invocation) => null;
}

/// Час кадрів. `addTimingsCallback`, а не журнал подій: той на довгому сценарії губить більшість
/// кадрів (`AUDIT.md` U10).
class Frames {
  Frames() {
    SchedulerBinding.instance.addTimingsCallback(_timings.addAll);
  }

  static const double _budget = 1000 / 60;
  final List<FrameTiming> _timings = <FrameTiming>[];
  final List<(int, int)> _spans = <(int, int)>[];

  /// Рахує лише кадри [part], коли в сценарії є й інше.
  Future<void> only(Future<void> Function() part) async {
    final int from = developer.Timeline.now;
    await part();
    _spans.add((from, developer.Timeline.now));
  }

  /// Виконує [action] й рахує його кадри, а якщо він сам назвав, котрі, — лише їх.
  Future<Map<String, Object?>> measure(
    String name,
    Future<void> Function() action,
  ) async {
    await _pause(500);
    _timings.clear();
    _spans.clear();
    final int from = developer.Timeline.now;
    await action();
    if (_spans.isEmpty) {
      _spans.add((from, developer.Timeline.now));
    }
    // Рушій віддає заміри пачками, із запізненням.
    await _pause(400);
    final List<FrameTiming> frames = _timings.where((FrameTiming frame) {
      final int start = frame.timestampInMicroseconds(FramePhase.buildStart);
      return _spans.any(((int, int) one) => start >= one.$1 && start < one.$2);
    }).toList();
    List<double> sorted(Duration Function(FrameTiming frame) of) => <double>[
      for (final FrameTiming frame in frames) of(frame).inMicroseconds / 1000,
    ]..sort();
    final List<double> both = sorted(
      (FrameTiming f) => f.buildDuration + f.rasterDuration,
    );
    return <String, Object?>{
      'scenario': name,
      'frames': frames.length,
      'build': _spread(sorted((FrameTiming f) => f.buildDuration)),
      'raster': _spread(sorted((FrameTiming f) => f.rasterDuration)),
      'both': _spread(both),
      'late': both.where((double ms) => ms > _budget).length,
    };
  }

  /// p50, p90, p99 і найгірший.
  static List<double> _spread(List<double> sorted) => <double>[
    if (sorted.isNotEmpty) ...<double>[
      for (final double share in const <double>[0.5, 0.9, 0.99])
        sorted[(sorted.length * share).floor()],
      sorted.last,
    ],
  ];
}
