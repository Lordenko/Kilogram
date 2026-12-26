import 'dart:ui' as ui;

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/chats/attachment.dart';
import 'package:kilogram/src/chats/films.dart';
import 'package:kilogram/src/chats/photo_edit.dart';
import 'package:kilogram/src/chats/pictures.dart';
import 'package:kilogram/src/content/ink.dart';
import 'package:kilogram/src/core/core_client.dart';
import 'package:kilogram/src/dev/fake_core_client.dart';
import 'package:kilogram/src/l10n/generated/app_localizations.dart';
import 'package:kilogram/src/screens/attach_panel.dart';
import 'package:kilogram/src/screens/photo_editor.dart';
import 'package:kilogram/src/widgets/entry_field.dart';
import 'package:material_ui/material_ui.dart';

import 'support.dart';

final AppLocalizations _l10n = lookupAppLocalizations(const Locale('en'));

const Color _black = Color(0xff000000);

/// Ядро, яке лише записує прохання про вибране.
class _Core extends FakeCoreClient {
  _Core() : super(first: const SessionScreen());

  List<PickedLook> looks = const <PickedLook>[];

  @override
  final HeardStudio studio = HeardStudio();

  @override
  void pickFiles() {}

  @override
  void unpickFiles() {}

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
    return true;
  }
}

/// Ліва верхня чверть червона, права верхня зелена, ліва нижня синя, права нижня біла — як у
/// тестах `kg-media`.
Pixels _quarters(int width, int height) {
  final Uint8List rgba = Uint8List(width * height * 4);
  for (int y = 0; y < height; y++) {
    for (int x = 0; x < width; x++) {
      final bool left = x * 2 < width;
      final bool top = y * 2 < height;
      final int at = (y * width + x) * 4;
      rgba[at] = left == top ? 255 : 0;
      rgba[at + 1] = left ? 0 : 255;
      rgba[at + 2] = top ? 0 : 255;
      rgba[at + 3] = 255;
    }
  }
  return Pixels(width: width, height: height, rgba: rgba);
}

String _colorAt(ByteData pixels, int width, int x, int y) {
  final int at = (y * width + x) * 4;
  return switch ((
    pixels.getUint8(at) > 128,
    pixels.getUint8(at + 1) > 128,
    pixels.getUint8(at + 2) > 128,
  )) {
    (true, false, false) => 'r',
    (false, true, false) => 'g',
    (false, false, true) => 'b',
    _ => 'w',
  };
}

/// Вибрати одне фото й дочекатись його мініатюри.
Future<(_Core, Attachment)> _picked(WidgetTester tester) async {
  final _Core core = _Core();
  final Attachment attachment = Attachment(core);
  addTearDown(attachment.dispose);
  attachment
    ..pick()
    ..apply(const FilePicked(name: 'photo.jpg', size: 1000, picture: true));
  await _feed(tester, attachment, PickedPicture(_quarters(60, 40)));
  expect(attachment.isReady, isTrue);
  return (core, attachment);
}

/// Рушій робить картинку поза підробленим часом.
Future<void> _feed(
  WidgetTester tester,
  Attachment attachment,
  PickEvent event,
) async {
  attachment.apply(event);
  await _later(tester);
}

Future<void> _later(WidgetTester tester) async {
  for (int i = 0; i < 5; i++) {
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 40)),
    );
    await tester.pump();
  }
}

Future<void> _show(
  WidgetTester tester,
  _Core core,
  Attachment attachment,
) async {
  final Films films = Films(core, (_, _) {});
  addTearDown(films.dispose);
  tester.view.devicePixelRatio = 1;
  tester.view.physicalSize = const Size(1000, 700);
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    lookApp(
      home: Material(
        child: Stack(
          children: <Widget>[
            Align(
              alignment: Alignment.bottomCenter,
              child: ListenableBuilder(
                listenable: attachment,
                builder: (_, _) => attachment.file == null
                    ? const SizedBox.shrink()
                    : AttachPanel(
                        attachment: attachment,
                        file: attachment.file!,
                        kind: ChatKind.person,
                        timer: 0,
                        tooLong: false,
                        noPlace: false,
                        onChanged: () {},
                        onSend: () {},
                      ),
              ),
            ),
            Positioned.fill(
              child: PhotoEditor(attachment: attachment, films: films),
            ),
          ],
        ),
      ),
    ),
  );
}

Finder get _stage => find.byKey(const ValueKey<String>('photo-stage'));

void main() {
  const Size size = Size(120, 80);

  group('an edit', () {
    test('turns and mirrors what is seen, not what was taken', () {
      final PhotoEdit edit = PhotoEdit.of(size)
          .pulled((
            left: false,
            top: false,
            right: true,
            bottom: true,
          ), const Offset(-80, -40))
          .drawn(const Caption(_black, text: 'a', at: Offset(10, 20), size: 8));
      expect(edit.frame, const Rect.fromLTWH(0, 0, 40, 40));
      final PhotoEdit turned = edit.turned();
      expect(turned.size, const Size(80, 120));
      expect(turned.frame, const Rect.fromLTWH(40, 0, 40, 40));
      final Caption caption = turned.inks.single as Caption;
      expect((caption.at, caption.quarters), (const Offset(60, 10), 1));
      // Дзеркало повернутого: рамка — з другого боку, а напис читається.
      final PhotoEdit flipped = turned.flipped();
      expect((flipped.flip, flipped.quarters), (true, 3));
      expect(flipped.frame, const Rect.fromLTWH(0, 0, 40, 40));
      expect((flipped.inks.single as Caption).quarters, 3);
      // Чотири чверті й два дзеркала — те саме фото.
      PhotoEdit round = edit;
      for (int i = 0; i < 4; i++) {
        round = round.turned();
      }
      round = round.flipped().flipped();
      expect((round.flip, round.quarters), (false, 0));
      expect((round.size, round.frame), (edit.size, edit.frame));
      expect(PhotoEdit.of(size).isNone, isTrue);
      expect(edit.isNone, isFalse);
    });

    test('keeps the frame inside the photo and wide enough', () {
      const Size size = Size(2000, 1000);
      final PhotoEdit whole = PhotoEdit.of(size);
      const FrameGrip all = (
        left: false,
        top: false,
        right: false,
        bottom: false,
      );
      const FrameGrip corner = (
        left: true,
        top: true,
        right: false,
        bottom: false,
      );
      const FrameGrip low = (
        left: false,
        top: false,
        right: false,
        bottom: true,
      );
      expect(whole.pulled(all, const Offset(50, 50)).frame, whole.frame);
      expect(whole.pulled(corner, const Offset(-9, -9)).frame, whole.frame);
      final Rect small = whole.pulled(corner, const Offset(5000, 5000)).frame;
      expect(small, const Rect.fromLTRB(1968, 968, 2000, 1000));
      // Ні вужча, ніж бере сервер.
      final Rect strip = whole.pulled(low, const Offset(0, -5000)).frame;
      expect(strip.width / strip.height, lessThan(20));
      final PhotoEdit moved = PhotoEdit(size: size, frame: small);
      expect(
        moved.pulled(all, const Offset(-3000, -10)).frame,
        const Rect.fromLTWH(0, 958, 32, 32),
      );
      // Міст бере цілі пікселі.
      final Rect cut = whole.pulled(corner, const Offset(10.6, 0.4)).cut;
      expect(cut, const Rect.fromLTRB(10, 0, 2000, 1000));
    });
  });

  testWidgets('the editor turns the photo just as the bridge does', (
    WidgetTester tester,
  ) async {
    // Та сама таблиця — в `an_edited_photo_turns_the_way_it_looked`.
    const Map<(bool, int), String> expected = <(bool, int), String>{
      (false, 0): 'rgbw',
      (false, 1): 'brwg',
      (false, 2): 'wbgr',
      (false, 3): 'gwrb',
      (true, 0): 'grwb',
      (true, 1): 'wgbr',
      (true, 2): 'bwrg',
      (true, 3): 'rbgw',
    };
    await tester.runAsync(() async {
      final ui.Image image = await imageOf(_quarters(120, 80));
      for (final MapEntry<(bool, int), String> one in expected.entries) {
        final (bool flip, int quarters) = one.key;
        final Size turned = quarters.isEven ? size : size.flipped;
        final ui.PictureRecorder recorder = ui.PictureRecorder();
        paintOrigin(
          Canvas(recorder),
          image,
          PhotoEdit(
            size: turned,
            frame: Offset.zero & turned,
            flip: flip,
            quarters: quarters,
          ),
        );
        final int width = turned.width.toInt();
        final int height = turned.height.toInt();
        final ui.Image shown = await recorder.endRecording().toImage(
          width,
          height,
        );
        final ByteData pixels = (await shown.toByteData())!;
        final String corners = <(int, int)>[
          (4, 4),
          (width - 5, 4),
          (4, height - 5),
          (width - 5, height - 5),
        ].map(((int, int) p) => _colorAt(pixels, width, p.$1, p.$2)).join();
        expect(corners, one.value, reason: '${one.key}');
      }
    });
  });

  testWidgets('ink is as large as the frame and lies where it was drawn', (
    WidgetTester tester,
  ) async {
    await tester.runAsync(() async {
      expect(await inkPixels(PhotoEdit.of(size)), isNull);
      final PhotoEdit edit = PhotoEdit.of(size)
          .pulled((
            left: true,
            top: true,
            right: false,
            bottom: false,
          ), const Offset(80, 40))
          .drawn(
            const Stroke(
              Color(0xffff0000),
              width: 6,
              points: <Offset>[Offset(90, 50), Offset(110, 50)],
            ),
          );
      final Uint8List ink = (await inkPixels(edit))!;
      expect(ink.length, 40 * 40 * 4);
      List<int> at(int x, int y) =>
          ink.sublist((y * 40 + x) * 4).take(4).toList();
      expect(at(20, 10), <int>[255, 0, 0, 255]);
      expect(at(20, 30), <int>[0, 0, 0, 0]);
    });
  });

  testWidgets('a photo is cropped, written on and sent as a photo', (
    WidgetTester tester,
  ) async {
    final (_Core core, Attachment attachment) = await _picked(tester);
    await _show(tester, core, attachment);
    // Файлом: тоді пішло б фото з усім, що записала камера.
    attachment.asPhoto = false;
    await tester.pump();
    await tester.tap(find.byTooltip(_l10n.attachEdit));
    await tester.pump();
    expect(core.studio.take(), <String>['showOrigin(0)']);
    await _feed(tester, attachment, OriginShown(0, _quarters(600, 400)));

    // Нижній правий кут — на чверть до середини.
    final Rect stage = tester.getRect(_stage);
    final double scale = <double>[
      stage.width / 600,
      stage.height / 400,
    ].reduce((double a, double b) => a < b ? a : b);
    final Offset corner =
        stage.center + Offset(300 * scale, 200 * scale) - const Offset(2, 2);
    await tester.dragFrom(corner, Offset(-150 * scale, -100 * scale));
    await tester.pump();
    expect(
      find.bySemanticsLabel(_l10n.photoEditorSize(450, 300)),
      findsOneWidget,
    );

    await tester.tap(find.text(_l10n.photoText));
    await tester.pump();
    await tester.tap(find.text(_l10n.photoTextAdd));
    await tester.pump();
    await tester.enterText(find.byType(EntryField), 'Привіт');
    await tester.pump();
    await tester.tap(find.byTooltip(_l10n.photoTurn));
    await tester.pump();
    await tester.tap(find.text(_l10n.photoDone));
    // Доки правок не зроблено, надсилати не можна: пішло б фото без них.
    expect(attachment.isReady, isFalse);
    await _later(tester);
    expect(find.text(_l10n.photoDone), findsNothing);
    final Invocation asked = core.studio.calls.single;
    expect(asked.memberName, #editPicked);
    final PhotoChange change = asked.positionalArguments.last as PhotoChange;
    expect((change.flip, change.quarters), (false, 1));
    expect(change.frame, const Rect.fromLTWH(100, 0, 300, 450));
    expect(change.ink!.length, 300 * 450 * 4);
    expect(change.ink!.any((int byte) => byte != 0), isTrue);

    await _feed(tester, attachment, PickedPicture(_quarters(30, 45)));
    expect(attachment.isReady, isTrue);
    expect(attachment.files.single.preview!.width, 30);
    // Файлом правлене не піде: там було б усе, що людина прибрала.
    expect(attachment.asPhoto, isTrue);
    expect(attachment.asIs, 0);
    attachment.asPhoto = false;
    await tester.pump();
    final ChoiceChip file = tester.widget(
      find.widgetWithText(ChoiceChip, _l10n.contentFile),
    );
    expect(file.onSelected, isNull);
    attachment.send(5, '', reply: ReplySpot.none);
    expect(core.looks.single.photo, isTrue);
  });

  testWidgets('a caption can still be changed after the photo is turned', (
    WidgetTester tester,
  ) async {
    final (_Core core, Attachment attachment) = await _picked(tester);
    await _show(tester, core, attachment);
    attachment.openEditor(attachment.files.single);
    await _feed(tester, attachment, OriginShown(0, _quarters(600, 400)));
    core.studio.take();
    await tester.tap(find.text(_l10n.photoText));
    await tester.pump();
    await tester.tap(find.text(_l10n.photoTextAdd));
    await tester.pump();
    await tester.enterText(find.byType(EntryField), 'Привіт');
    for (final String way in <String>[_l10n.photoTurn, _l10n.photoFlip]) {
      await tester.tap(find.byTooltip(way));
      await tester.pump();
    }
    await tester.enterText(find.byType(EntryField), '');
    await tester.tap(find.text(_l10n.photoDone));
    await _later(tester);
    final Invocation asked = core.studio.calls.single;
    final PhotoChange change = asked.positionalArguments.last as PhotoChange;
    expect((change.flip, change.quarters, change.ink), (true, 3, null));
  });

  testWidgets('a caption nobody wrote changes nothing', (
    WidgetTester tester,
  ) async {
    final (_Core core, Attachment attachment) = await _picked(tester);
    await _show(tester, core, attachment);
    attachment.openEditor(attachment.files.single);
    await _feed(tester, attachment, OriginShown(0, _quarters(600, 400)));
    core.studio.take();
    await tester.tap(find.text(_l10n.photoText));
    await tester.pump();
    await tester.tap(find.text(_l10n.photoTextAdd));
    await tester.pump();
    await tester.tap(find.text(_l10n.photoCrop));
    await tester.pump();
    final IconButton undo = tester.widget(
      find.ancestor(
        of: find.byTooltip(_l10n.photoUndo),
        matching: find.byType(IconButton),
      ),
    );
    expect(undo.onPressed, isNull);
    await tester.tap(find.text(_l10n.photoDone));
    await _later(tester);
    expect(core.studio.calls, isEmpty);
    expect(attachment.hasEdits, isFalse);
  });

  testWidgets('a failed edit leaves the photo and says so', (
    WidgetTester tester,
  ) async {
    final (_Core core, Attachment attachment) = await _picked(tester);
    await _show(tester, core, attachment);
    attachment.openEditor(attachment.files.single);
    await _feed(tester, attachment, OriginShown(0, _quarters(600, 400)));
    await tester.tap(find.byTooltip(_l10n.photoFlip));
    await tester.pump();
    await tester.tap(find.text(_l10n.photoDone));
    await _later(tester);
    core.studio.take();
    await _feed(tester, attachment, const PickedPicture(null));
    expect(attachment.files.single.preview!.width, 60);
    expect(attachment.hasEdits, isFalse);
    expect(attachment.isReady, isTrue);
    expect(find.text(_l10n.attachEditFailed), findsOneWidget);
  });

  testWidgets('undo goes back step by step, and closing keeps nothing', (
    WidgetTester tester,
  ) async {
    final (_Core core, Attachment attachment) = await _picked(tester);
    await _show(tester, core, attachment);
    attachment.openEditor(attachment.files.single);
    await _feed(tester, attachment, OriginShown(0, _quarters(600, 400)));
    core.studio.take();
    Finder sized(int width, int height) =>
        find.bySemanticsLabel(_l10n.photoEditorSize(width, height));
    await tester.tap(find.text(_l10n.photoDraw));
    await tester.pump();
    await tester.drag(_stage, const Offset(60, 30));
    await tester.pump();
    await tester.tap(find.byTooltip(_l10n.photoTurn));
    await tester.pump();
    expect(sized(400, 600), findsOneWidget);
    // Рамку рухають і клавішами: з Shift — край, без нього — всю.
    await tester.tap(find.text(_l10n.photoCrop));
    await tester.pump();
    Focus.of(tester.element(_stage)).requestFocus();
    await tester.pump();
    await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowLeft);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
    await tester.pump();
    expect(sized(388, 600), findsOneWidget);
    for (final Finder now in <Finder>[sized(400, 600), sized(600, 400)]) {
      await tester.tap(find.byTooltip(_l10n.photoUndo));
      await tester.pump();
      expect(now, findsOneWidget);
    }
    // Лишилась лінія.
    final TextButton reset = tester.widget(
      find.widgetWithText(TextButton, _l10n.photoReset),
    );
    expect(reset.onPressed, isNotNull);
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pump();
    expect(attachment.editing, isNull);
    expect(core.studio.take(), isEmpty);
    expect(attachment.hasEdits, isFalse);
  });
}
