import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/chats/pictures.dart';
import 'package:kilogram/src/core/core_client.dart';

const int _chat = 1;

Pixels _pixels(int side) =>
    Pixels(width: side, height: side, rgba: Uint8List(side * side * 4));

Message _photo(int id, {int was = 0, Pixels? tiny, bool picture = true}) =>
    Message(
      id: id,
      was: was,
      date: 1,
      content: Content.photo,
      media: Media(width: 10, height: 10, picture: picture, tiny: tiny),
    );

/// Декодер, на який можна дочекатись: на зайнятому ПК стала пауза буває закороткою.
class _Decoder {
  _Decoder([this._decode = imageOf]);

  final PictureDecoder _decode;
  final List<Future<void>> _going = <Future<void>>[];

  Future<ui.Image> call(Pixels pixels) {
    final Future<ui.Image> image = _decode(pixels);
    _going.add(image.then((_) {}, onError: (_) {}));
    return image;
  }

  Future<void> settle() async {
    while (_going.isNotEmpty) {
      await _going.removeLast();
    }
    // Сховок дізнається про готове наступним.
    await Future<void>.delayed(Duration.zero);
  }
}

/// Сховок, що записує прохання; декодування — справжнє.
class _Store {
  _Store({int limit = 1 << 20, PictureDecoder decode = imageOf})
    : decoder = _Decoder(decode) {
    pictures = Pictures(
      (
        int id, {
        required bool full,
        required int side,
        required PictureNeed need,
      }) {
        asked.add('$id${full ? ' full' : ''}');
        needs.add('$id ${need.name} $side');
      },
      decode: decoder.call,
      room: PictureRoom(limit: limit),
    );
    addTearDown(pictures.dispose);
  }

  final _Decoder decoder;
  late final Pictures pictures;
  final List<String> asked = <String>[];

  /// Те саме з потребою й стороною.
  final List<String> needs = <String>[];

  List<String> take() {
    final List<String> taken = asked.toList();
    asked.clear();
    return taken;
  }

  Future<ui.Image?> give(int id, {int side = 10, bool full = false}) async {
    pictures.arrived(PictureArrived(_chat, id, _pixels(side), full: full));
    await decoder.settle();
    return small(id);
  }

  ui.Image? small(int id) => pictures[(id, PictureSize.small)];
  ui.Image? full(int id) => pictures[(id, PictureSize.full)];
}

void main() {
  test('asks once for what is on the screen, and only for pictures', () async {
    final _Store store = _Store();
    store.pictures.show(<Message>[
      _photo(1),
      _photo(2, picture: false),
      const Message(id: 3, date: 1, text: 'text'),
      const Message(
        id: 4,
        date: 1,
        content: Content.oneTime,
        media: Media(picture: true),
      ),
    ]);
    expect(store.take(), <String>['1']);
    store.pictures.show(<Message>[_photo(1)]);
    expect(store.take(), isEmpty, reason: 'it is on its way');
    expect(await store.give(1), isNotNull);
    store.pictures.show(<Message>[_photo(1)]);
    expect(store.take(), isEmpty, reason: 'it is here');
  });

  test('the thumbnail is there before the picture', () async {
    final _Store store = _Store();
    store.pictures.show(<Message>[_photo(1, tiny: _pixels(2))]);
    await store.decoder.settle();
    expect(store.pictures[(1, PictureSize.tiny)]?.width, 2);
    expect(store.small(1), isNull);
  });

  test('the least needed goes first, what is seen stays', () async {
    final _Store store = _Store(limit: 3 * 10 * 10 * 4);
    final List<ui.Image> images = <ui.Image>[];
    for (int id = 1; id <= 3; id++) {
      images.add((await store.give(id))!);
    }
    // Перше знову перед очима: найдавнішим стає друге.
    store.pictures.show(<Message>[_photo(1)]);
    await store.give(4);
    expect(store.small(2), isNull);
    expect(images[1].debugDisposed, isTrue);
    expect(store.small(1), isNotNull);
    expect(store.small(3), isNotNull);

    await store.give(5, side: 100);
    expect(store.small(1), isNotNull, reason: 'it is on the screen');
    expect(store.small(3), isNull);
    expect(store.small(4), isNull);
  });

  test('closed chats give their room first, unseen pictures before', () async {
    final PictureRoom room = PictureRoom(limit: 4 * 10 * 10 * 4);
    final _Decoder decoder = _Decoder();
    Pictures chat() {
      final Pictures pictures = Pictures(
        (
          int id, {
          required bool full,
          required int side,
          required PictureNeed need,
        }) {},
        decode: decoder.call,
        room: room,
      );
      addTearDown(pictures.dispose);
      return pictures;
    }

    Future<void> give(Pictures to, int id, {int side = 10}) async {
      to.arrived(PictureArrived(_chat, id, _pixels(side), full: false));
      await decoder.settle();
    }

    List<int> held(Pictures of) => <int>[
      for (int id = 1; id < 10; id++)
        if (of[(id, PictureSize.small)] != null) id,
    ];
    final Pictures first = chat()..show(<Message>[_photo(2)]);
    await give(first, 1);
    await give(first, 2);
    first.leave();
    final Pictures second = chat()..show(<Message>[_photo(3)]);
    await give(second, 3);
    await give(second, 4);
    expect(held(first), <int>[1, 2]);
    expect(held(second), <int>[3, 4]);

    // Спершу небачене: у закритому, далі у відкритому.
    await give(second, 5);
    expect(held(first), <int>[2]);
    await give(second, 6);
    expect(held(first), <int>[2]);
    expect(held(second), <int>[3, 5, 6]);
    // Не досить і цього — видиме в закритому, але не те, що перед очима.
    second.show(<Message>[_photo(3), _photo(7)]);
    await give(second, 7, side: 100);
    expect(held(first), isEmpty);
    expect(held(second), <int>[3, 7]);

    // Вернулись, і тепер закритий — той, другий.
    second.leave();
    first
      ..enter()
      ..show(<Message>[_photo(1)]);
    await give(first, 1, side: 100);
    expect(held(first), <int>[1]);
    expect(held(second), isEmpty);
  });

  test('a sent message keeps its picture under the new number', () async {
    final _Store store = _Store();
    store.pictures.show(<Message>[_photo(-1)]);
    final ui.Image? image = await store.give(-1);
    store.take();
    store.pictures
      ..rename(-1, 50)
      ..show(<Message>[_photo(50, was: -1)]);
    expect(identical(store.small(50), image), isTrue);
    expect(image!.debugDisposed, isFalse);
    expect(store.small(-1), isNull);
    expect(store.take(), isEmpty);
  });

  test('a number changed on the way does not lose the picture', () async {
    final _Store store = _Store();
    // Перше ще в дорозі від ядра, друге вже розбирає рушій, третьому ядро відмовить.
    store.pictures
      ..show(<Message>[_photo(-1), _photo(-2), _photo(-3)])
      ..arrived(PictureArrived(_chat, -2, _pixels(10), full: false))
      ..rename(-1, 51)
      ..rename(-2, 52)
      ..rename(-3, 53)
      ..arrived(PictureArrived(_chat, -1, _pixels(10), full: false));
    store.take();
    store.pictures.failed(const PictureFailed(_chat, -3, FileTrouble.gone));
    expect(store.take(), <String>['53'], reason: 'the old number is unknown');
    await store.decoder.settle();
    expect(store.small(51), isNotNull);
    expect(store.small(52), isNotNull);
    expect(store.pictures.troubleOf(53), isNull);
  });

  testWidgets('a busy core is asked again, but only for what is seen', (
    WidgetTester tester,
  ) async {
    final _Store store = _Store();
    store.pictures.show(<Message>[_photo(1), _photo(2)]);
    store.take();
    store.pictures
      ..failed(const PictureFailed(_chat, 1, FileTrouble.busy))
      ..failed(const PictureFailed(_chat, 2, FileTrouble.busy))
      ..show(<Message>[_photo(2)]);
    expect(store.pictures.troubleOf(2), isNull);
    // Гортання саме просить знову; решта чекає на паузу.
    store.take();
    store.pictures.failed(const PictureFailed(_chat, 2, FileTrouble.busy));
    expect(store.take(), isEmpty);
    await tester.pump(const Duration(seconds: 1));
    expect(store.take(), <String>['2']);
  });

  test('another failure waits for the person', () async {
    final _Store store = _Store();
    store.pictures
      ..show(<Message>[_photo(1)])
      ..failed(const PictureFailed(_chat, 1, FileTrouble.other))
      ..show(<Message>[_photo(1)]);
    expect(store.take(), <String>['1']);
    expect(store.pictures.troubleOf(1), FileTrouble.other);
    store.pictures.retry(1);
    expect(store.take(), <String>['1']);
    expect(store.pictures.troubleOf(1), isNull);
  });

  test('broken pixels are a failure, not a crash', () async {
    final _Store store = _Store(
      decode: (Pixels pixels) => Future<ui.Image>.error(StateError('')),
    );
    expect(await store.give(1), isNull);
    expect(store.pictures.troubleOf(1), FileTrouble.unreadable);
  });

  test('what is near is asked for later and more weakly', () async {
    final _Store store = _Store();
    final List<Message> near = <Message>[_photo(1), _photo(2)];
    store.pictures.show(<Message>[_photo(1)], ahead: near);
    expect(store.needs, <String>['1 seen 360', '2 ahead 360']);
    store.needs.clear();
    // Під'їхало на екран раніше, ніж прийшло.
    store.pictures.show(near);
    expect(store.needs, <String>['2 seen 360']);
    store.needs.clear();
    store.pictures.show(near.sublist(0, 1), ahead: near);
    expect(store.needs, isEmpty, reason: 'it is asked for already');
  });

  test('what did not come unseen is asked for when it is seen', () async {
    final _Store store = _Store();
    void show({required bool seen}) => store.pictures.show(
      seen ? <Message>[_photo(1)] : const <Message>[],
      ahead: <Message>[_photo(1)],
    );
    show(seen: false);
    store.pictures.failed(const PictureFailed(_chat, 1, FileTrouble.other));
    expect(store.pictures.troubleOf(1), isNull);
    store.needs.clear();
    show(seen: false);
    expect(store.needs, isEmpty, reason: 'nobody waits for it');
    show(seen: true);
    expect(store.needs, <String>['1 seen 360']);
  });

  test('nothing is asked for ahead when there is no room', () async {
    final _Store store = _Store(limit: 10);
    store.pictures.show(<Message>[_photo(1)]);
    expect(await store.give(1), isNotNull);
    store.take();
    store.pictures.show(<Message>[_photo(1)], ahead: <Message>[_photo(2)]);
    expect(store.take(), isEmpty);
  });

  test('a dense screen gets a larger picture', () async {
    final _Store store = _Store();
    store.pictures.show(<Message>[_photo(1)], scale: 1);
    await store.give(1, side: 360);
    store.needs.clear();
    store.pictures.show(<Message>[_photo(1)], scale: 1.2);
    expect(store.needs, isEmpty, reason: 'the difference is not seen');
    store.pictures.show(<Message>[_photo(1)], scale: 2);
    expect(store.needs, <String>['1 seen 720']);
    expect(store.small(1), isNotNull, reason: 'the old one stays till then');
  });

  test('a small photo is not asked for again and again', () async {
    final _Store store = _Store();
    store.pictures.show(<Message>[_photo(1)], scale: 1);
    await store.give(1, side: 100);
    store.needs.clear();
    store.pictures.show(<Message>[_photo(1)], scale: 2);
    expect(store.needs, isEmpty, reason: 'there are no more pixels in it');
  });

  test('without automatic downloads a tap brings the picture', () async {
    final _Store store = _Store();
    void show() => store.pictures.show(<Message>[_photo(1), _photo(2)]);
    void refuse(int id) =>
        store.pictures.failed(PictureFailed(_chat, id, FileTrouble.off));
    show();
    refuse(1);
    refuse(2);
    expect(store.pictures.troubleOf(1), FileTrouble.off);
    store.needs.clear();
    show();
    expect(store.needs, isEmpty);
    store.pictures.retry(1);
    expect(store.needs, <String>['1 tapped 360']);
    store.needs.clear();
    // Автозавантаження ввімкнули.
    store.pictures.loadAgain();
    show();
    expect(store.needs, <String>['2 seen 360']);
  });

  test('the full picture lives while it is looked at', () async {
    final _Store store = _Store();
    store.pictures
      ..show(<Message>[_photo(1)])
      ..open(1);
    // Натиснуте потрібне дужче: ядро забере його першим.
    expect(store.needs, <String>[
      '1 seen 360',
      '1 tapped 360',
      '1 tapped 2560',
    ]);
    await store.give(1, full: true);
    final ui.Image image = store.full(1)!;
    store.pictures.close();
    expect(store.full(1), isNull);
    expect(image.debugDisposed, isTrue);
    // Прийшла, коли вже закрили.
    await store.give(1, full: true);
    expect(store.full(1), isNull);
  });

  test(
    'nothing is left of a message that is gone or of a closed chat',
    () async {
      final List<ui.Image> made = <ui.Image>[];
      final _Decoder decoder = _Decoder((Pixels pixels) async {
        made.add(await imageOf(pixels));
        return made.last;
      });
      final Pictures pictures = Pictures(
        (
          int id, {
          required bool full,
          required int side,
          required PictureNeed need,
        }) {},
        decode: decoder.call,
        room: PictureRoom(),
      );
      for (int id = 1; id <= 3; id++) {
        pictures.arrived(PictureArrived(_chat, id, _pixels(4), full: false));
        if (id == 1) {
          await decoder.settle();
        }
      }
      pictures
        ..forget(1)
        ..forget(2);
      await decoder.settle();
      expect(pictures[(2, PictureSize.small)], isNull);
      pictures.arrived(PictureArrived(_chat, 4, _pixels(4), full: false));
      pictures.dispose();
      await decoder.settle();
      expect(made, hasLength(4));
      expect(made.every((ui.Image image) => image.debugDisposed), isTrue);
    },
  );
}
