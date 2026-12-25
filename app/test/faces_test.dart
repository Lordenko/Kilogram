import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/chats/faces.dart';
import 'package:kilogram/src/core/core_client.dart';
import 'package:kilogram/src/design/parts/avatar.dart';
import 'package:kilogram/src/design/parts/picture_painter.dart';

import 'support.dart';

class _Core implements CoreClient {
  final List<String> asked = <String>[];

  List<String> take() {
    final List<String> all = asked.toList();
    asked.clear();
    return all;
  }

  @override
  void showFace(int chat, {required int side, bool tapped = false}) =>
      asked.add('$chat $side${tapped ? ' tapped' : ''}');

  @override
  Object? noSuchMethod(Invocation invocation) => throw UnimplementedError();
}

Pixels _pixels([int side = 10]) =>
    Pixels(width: side, height: side, rgba: Uint8List(side * side * 4));

/// Картинка готова одразу: чекати в тестах нема на що.
Future<ui.Image> _decode(Pixels pixels) {
  final ui.PictureRecorder recorder = ui.PictureRecorder();
  Canvas(recorder).drawColor(const Color(0xFF00FF00), BlendMode.src);
  final ui.Picture picture = recorder.endRecording();
  final ui.Image image = picture.toImageSync(pixels.width, pixels.height);
  picture.dispose();
  return Future<ui.Image>.value(image);
}

void _nothing() {}

void main() {
  late _Core core;
  late Faces faces;
  setUp(() {
    core = _Core();
    faces = Faces(core, decode: _decode, limit: 1000);
  });

  test('each photo is asked for once', () async {
    final Face face = faces.want(1, 7, scale: 1);
    faces.want(1, 7, scale: 1);
    expect(core.take(), <String>['1 56']);
    faces.apply(FaceArrived(1, 7, _pixels()));
    await pumpEventQueue();
    expect(face.of(7), isNotNull);
    expect(face.of(8), isNull, reason: 'it is another photo');
    faces.want(1, 7, scale: 2);
    expect(core.take(), isEmpty);
    // Фото змінили: старого вже не видно, нове просимо раз.
    faces.want(1, 8, scale: 2);
    expect(core.take(), <String>['1 112']);
    // Про того, кого вже забули, відповідь нікому не потрібна.
    faces.apply(FaceArrived(5, 7, _pixels()));
    faces.dispose();
  });

  test('a photo changed on the way is asked for again', () async {
    faces.want(1, 7, scale: 1);
    faces.want(1, 8, scale: 1);
    expect(core.take(), <String>['1 56']);
    faces.apply(FaceArrived(1, 7, _pixels()));
    expect(core.take(), <String>['1 56']);
    // Сховище каже про інше, ніж рядок списку: без кінця не перепитуємо.
    faces.apply(FaceArrived(1, 7, _pixels()));
    await pumpEventQueue();
    expect(core.take(), isEmpty);
    faces.dispose();
  });

  test('messages shown before the photo changed follow it', () async {
    final Face face = faces.want(1, 7, scale: 1, old: true);
    faces.apply(FaceArrived(1, 7, _pixels()));
    // Поки декодується, вдруге не просимо.
    faces.want(1, 7, scale: 1, old: true);
    await pumpEventQueue();
    faces.want(1, 8, scale: 1);
    expect(face.of(7), isNotNull, reason: 'the new one is on its way');
    expect(face.of(8), isNull);
    faces.apply(FaceArrived(1, 8, _pixels(12)));
    await pumpEventQueue();
    expect(core.take(), <String>['1 56', '1 56']);
    faces.want(1, 7, scale: 1, old: true);
    expect(core.take(), isEmpty);
    expect(face.of(7)!.width, 12);
    // Попереднє повернули: про це каже рядок списку, а не старе повідомлення.
    faces.want(1, 7, scale: 1);
    expect(core.take(), <String>['1 56']);
    faces.apply(FaceArrived(1, 7, _pixels()));
    await pumpEventQueue();
    expect(face.of(7)!.width, 10);
    // Знайомство почалось зі старого повідомлення: нинішнє знає ядро.
    final Face other = faces.want(2, 7, scale: 1, old: true);
    faces.apply(FaceArrived(2, 9, _pixels()));
    await pumpEventQueue();
    expect(other.of(7), isNotNull);
    expect(other.of(9), isNotNull);
    faces.want(2, 7, scale: 1, old: true);
    expect(core.take(), <String>['2 56']);
    faces.dispose();
  });

  test('what failed waits for its reason to go', () async {
    final Face seen = faces.want(1, 7, scale: 1)..addListener(_nothing);
    faces.want(2, 7, scale: 1);
    core.take();
    for (final int chat in <int>[1, 2]) {
      faces.apply(FaceFailed(chat, FileTrouble.off));
    }
    faces.want(1, 7, scale: 1);
    expect(core.take(), isEmpty);
    // Увімкнули автозавантаження: просимо лише видиме.
    faces.loadAgain();
    expect(core.take(), <String>['1 56']);
    faces.apply(const FaceFailed(1, FileTrouble.gone));
    faces.want(1, 7, scale: 1);
    expect(core.take(), isEmpty);
    // Людина прийшла саме до нього.
    faces.want(1, 7, scale: 1, tapped: true);
    expect(core.take(), <String>['1 56 tapped']);
    // Натиск був про це фото, а не про наступне.
    faces.apply(const FaceFailed(1, FileTrouble.other));
    faces.want(1, 8, scale: 1);
    expect(core.take(), <String>['1 56']);
    faces.apply(const FaceFailed(1, FileTrouble.off));
    faces.want(1, 7, scale: 1, tapped: true);
    expect(core.take(), <String>['1 56 tapped']);
    faces.apply(const FaceFailed(1, FileTrouble.other));
    faces.want(1, 7, scale: 1);
    expect(core.take(), <String>['1 56 tapped']);
    seen.removeListener(_nothing);
    faces.dispose();
  });

  testWidgets('a busy core is asked again a little later', (
    WidgetTester tester,
  ) async {
    final Face seen = faces.want(1, 7, scale: 1)..addListener(_nothing);
    faces.want(2, 7, scale: 1);
    core.take();
    for (final int chat in <int>[1, 2]) {
      faces.apply(FaceFailed(chat, FileTrouble.busy));
    }
    expect(core.take(), isEmpty);
    await tester.pump(const Duration(seconds: 1));
    expect(core.take(), <String>['1 56']);
    seen.removeListener(_nothing);
    faces.dispose();
  });

  test('the ones out of sight are forgotten first', () async {
    // Кожне — 400 байтів, межа — 1000.
    final Face seen = faces.want(1, 7, scale: 1)..addListener(_nothing);
    for (int chat = 1; chat <= 4; chat++) {
      faces.want(chat, 7, scale: 1);
      faces.apply(FaceArrived(chat, 7, _pixels()));
      await pumpEventQueue();
    }
    core.take();
    expect(seen.of(7), isNotNull);
    expect(faces.want(4, 7, scale: 1).of(7), isNotNull);
    expect(core.take(), isEmpty);
    faces.want(2, 7, scale: 1);
    expect(core.take(), <String>['2 56']);
    seen.removeListener(_nothing);
    faces.dispose();
  });

  testWidgets('an avatar shows letters until its photo is here', (
    WidgetTester tester,
  ) async {
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    Future<void> show(int photo, {bool scoped = true}) {
      final Widget avatar = Avatar(
        face: AvatarFace.chat(1, ChatKind.person, 'Олена К', photo: photo),
        size: 40,
      );
      return tester.pumpWidget(
        lookApp(
          home: Center(
            child: scoped ? FaceScope(faces: faces, child: avatar) : avatar,
          ),
        ),
      );
    }

    final Finder photo = find.byWidgetPredicate(
      (Widget widget) =>
          widget is CustomPaint && widget.painter is PicturePainter,
    );
    await show(0);
    expect(find.text('ОК'), findsOneWidget);
    expect(core.take(), isEmpty, reason: 'there is no photo');
    await show(7);
    expect(core.take(), <String>['1 56']);
    expect(find.text('ОК'), findsOneWidget);
    faces.apply(FaceArrived(1, 7, _pixels()));
    await tester.pump();
    await tester.pump();
    expect(photo, findsOneWidget);
    expect(find.text('ОК'), findsNothing);
    expect(tester.getSize(photo), const Size.square(40));
    // Фото прибрали.
    await show(0);
    expect(photo, findsNothing);
    expect(find.text('ОК'), findsOneWidget);
    // Поза чатами (зразок дизайну) фото взяти ніде.
    await show(7, scoped: false);
    expect(find.text('ОК'), findsOneWidget);
    await tester.pumpWidget(const SizedBox());
    faces.dispose();
  });
}
