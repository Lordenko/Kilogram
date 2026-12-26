import 'package:flutter/services.dart';

import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/chats/attachment.dart';
import 'package:kilogram/src/chats/films.dart';
import 'package:kilogram/src/core/core_client.dart';
import 'package:kilogram/src/dev/fake_core_client.dart';
import 'package:kilogram/src/l10n/generated/app_localizations.dart';
import 'package:kilogram/src/screens/attach_panel.dart';
import 'package:kilogram/src/screens/film_trimmer.dart';
import 'package:kilogram/src/screens/photo_editor.dart';
import 'package:material_ui/material_ui.dart';

import 'support.dart';

final AppLocalizations _l10n = lookupAppLocalizations(const Locale('en'));

/// Ядро, яке показує відео й записує прохання про вибране.
class _Core extends FakeCoreClient {
  _Core() : super(first: const SessionScreen());

  /// Звідки просили показ; `null` — спинили.
  final List<int?> shows = <int?>[];
  int take = 0;

  /// Де показ зараз, мілісекунд.
  int at = 0;

  @override
  final HeardStudio studio = HeardStudio();

  @override
  void pickFiles() {}

  @override
  void unpickFiles() {}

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
    expect((chat, id, loud), (pickedChat, 0, true));
    shows.add(at = from);
    return (take: ++take, place: 0);
  }

  @override
  int? pauseFilm(int take) {
    shows.add(null);
    return at;
  }

  @override
  void stopFilm(int take) => shows.add(null);

  @override
  int? filmAt(int take) => at;
}

Pixels _cover(int shade) => Pixels(
  width: 16,
  height: 9,
  rgba: Uint8List(16 * 9 * 4)..fillRange(0, 16 * 9 * 4, shade),
);

Future<void> _settle(WidgetTester tester) async {
  for (int i = 0; i < 5; i++) {
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 40)),
    );
    await tester.pump(const Duration(milliseconds: 250));
  }
}

/// Вибране відео на 12 секунд, і редактор його вже показує.
Future<(_Core, Attachment, Films)> _opened(WidgetTester tester) async {
  tester.view.devicePixelRatio = 1;
  tester.view.physicalSize = const Size(1000, 700);
  addTearDown(tester.view.reset);
  final _Core core = _Core();
  final Attachment attachment = Attachment(core);
  final Films films = Films(core, (_, _) {});
  addTearDown(attachment.dispose);
  addTearDown(films.dispose);
  tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
    Films.channelOf(0),
    (MethodCall call) async => call.method == 'show' ? 1 : null,
  );
  attachment
    ..pick()
    ..apply(
      const FilePicked(name: 'v.mp4', size: 9000, picture: true, length: 12),
    )
    ..apply(PickedPicture(_cover(10)));
  await _settle(tester);
  await tester.pumpWidget(
    lookApp(
      home: Material(
        child: Stack(
          children: <Widget>[
            Align(
              alignment: Alignment.bottomCenter,
              child: ListenableBuilder(
                listenable: attachment,
                builder: (_, _) => AttachPanel(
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
  await _open(tester, core, films);
  return (core, attachment, films);
}

Future<void> _open(WidgetTester tester, _Core core, Films films) async {
  await tester.tap(find.byTooltip(_l10n.attachTrim));
  await tester.pump();
  films.apply(
    FilmShown(core.take, width: 16, height: 9, length: 12000, loud: true),
  );
  await tester.pump();
}

/// Посунути повзунок від однієї частки довжини до іншої.
Future<void> _pull(WidgetTester tester, double from, double to) async {
  final Rect slider = tester.getRect(find.byType(RangeSlider));
  // Доріжка коротша за повзунок на радіус його тіні з обох боків.
  const double edge = 24;
  Offset at(double part) => Offset(
    slider.left + edge + (slider.width - 2 * edge) * part,
    slider.center.dy,
  );
  final TestGesture finger = await tester.startGesture(at(from));
  await tester.pump(const Duration(milliseconds: 50));
  for (int step = 1; step <= 4; step++) {
    await finger.moveTo(Offset.lerp(at(from), at(to), step / 4)!);
    await tester.pump(const Duration(milliseconds: 50));
  }
  await finger.up();
  await tester.pump(const Duration(milliseconds: 250));
}

/// Останнє прохання обрізати: від і до; `null` — до самого кінця.
(int, int?) _asked(_Core core) {
  final Map<Symbol, Object?> last = core.studio.calls.last.namedArguments;
  return (last[#from]! as int, last[#to] as int?);
}

void main() {
  testWidgets('what is cut off is chosen by hand and settled by the core', (
    WidgetTester tester,
  ) async {
    final (_Core core, Attachment attachment, _) = await _opened(tester);
    expect(find.byType(FilmTrimmer), findsOneWidget);
    expect(core.shows, <int?>[0]);
    expect(find.text(_l10n.trimLeft('0:00.0', '0:12.0')), findsOneWidget);

    // Кінець: доки тягнуть, показ іде слідом, а просимо лише те, де відпустили.
    await _pull(tester, 1, 0.5);
    expect(core.studio.calls, hasLength(1));
    final int to = _asked(core).$2!;
    expect(_asked(core).$1, 0);
    expect(to, closeTo(6000, 200));
    expect(attachment.isReady, isFalse, reason: 'the old cover is a cut frame');
    // Видно, чим воно тепер скінчиться.
    expect(core.shows.last, closeTo(4000, 200));

    // Поки ядро ріже, людина посунула ще двічі: піде лише останнє.
    await _pull(tester, 0, 0.1);
    await _pull(tester, 0, 0.25);
    expect(core.studio.calls, hasLength(1));
    attachment.trimmed(
      PickedTrimmed(0, (from: 0, to: to, size: 4000, whole: false)),
    );
    expect(attachment.isReady, isFalse);
    attachment.apply(PickedPicture(_cover(20)));
    await _settle(tester);
    expect(core.studio.calls, hasLength(2));
    expect(_asked(core).$1, closeTo(3000, 200));
    // Кінець, про який ядро тоді ще не відповіло, не загубився.
    expect(_asked(core).$2, to);
    // Початок стає на опорний кадр, і людина бачить, на який.
    attachment
      ..trimmed(
        const PickedTrimmed(0, (
          from: 2000,
          to: 6000,
          size: 3000,
          whole: false,
        )),
      )
      ..apply(PickedPicture(_cover(30)));
    await _settle(tester);
    expect(find.text(_l10n.trimLeft('0:02.0', '0:06.0')), findsOneWidget);
    expect((attachment.isReady, attachment.size), (true, 3000));

    await tester.tap(find.text(_l10n.photoDone));
    await tester.pump();
    expect(find.byType(FilmTrimmer), findsNothing);
    expect(core.shows.last, isNull, reason: 'the film is over');
    expect(core.studio.calls, hasLength(2));
    // Файлом воно пішло б цілим.
    expect(attachment.hasEdits && attachment.asPhoto, isTrue);
    final Finder file = find.widgetWithText(ChoiceChip, _l10n.contentFile);
    expect(tester.widget<ChoiceChip>(file).onSelected, isNull);
    expect(find.textContaining('0:04'), findsOneWidget);
  });

  testWidgets('a video stops where it ends and starts where it begins', (
    WidgetTester tester,
  ) async {
    final (_Core core, Attachment attachment, _) = await _opened(tester);
    await _pull(tester, 1, 0.5);
    attachment
      ..trimmed(
        const PickedTrimmed(0, (from: 0, to: 6000, size: 3000, whole: false)),
      )
      ..apply(PickedPicture(_cover(20)));
    await _settle(tester);
    // Просили показ із кінця, і він почався.
    final Films films = tester
        .widget<FilmTrimmer>(find.byType(FilmTrimmer))
        .films;
    films.apply(
      FilmShown(core.take, width: 16, height: 9, length: 12000, loud: true),
    );
    core.at = 5500;
    await tester.pump(const Duration(milliseconds: 100));
    expect(core.shows.last, isNotNull);
    core.at = 6010;
    await tester.pump(const Duration(milliseconds: 100));
    expect(core.shows.last, isNull);
    await tester.tap(find.byTooltip(_l10n.filmPlay));
    await tester.pump(const Duration(milliseconds: 250));
    expect(core.shows.last, 0);
    // Межа — там, де відео зараз.
    films.apply(
      FilmShown(core.take, width: 16, height: 9, length: 12000, loud: true),
    );
    core.at = 1500;
    await tester.pump(const Duration(milliseconds: 100));
    await tester.tap(find.text(_l10n.trimFromHere));
    await tester.pump();
    expect(_asked(core), (1500, 6000));
  });

  testWidgets('an end nobody touched stays the end', (
    WidgetTester tester,
  ) async {
    final (_Core core, Attachment attachment, Films films) = await _opened(
      tester,
    );
    await tester.tap(find.byTooltip(_l10n.actionCancel));
    await tester.pump();
    // Показ іще не сказав, скільки воно триває насправді, а відомо лише «12 секунд».
    await tester.tap(find.byTooltip(_l10n.attachTrim));
    await tester.pump();
    await _pull(tester, 0, 0.5);
    expect(_asked(core).$2, isNull);
    attachment
      ..trimmed(
        const PickedTrimmed(0, (
          from: 5000,
          to: 12400,
          size: 3000,
          whole: false,
        )),
      )
      ..apply(PickedPicture(_cover(20)));
    await _settle(tester);
    films.apply(
      FilmShown(core.take, width: 16, height: 9, length: 12421, loud: true),
    );
    await tester.pump();
    await _pull(tester, 5000 / 12421, 0.1);
    expect(_asked(core).$2, isNull);
    // А посунутий — той, де відпустили, хоч би потім рухали початок.
    attachment
      ..trimmed(
        const PickedTrimmed(0, (
          from: 1000,
          to: 12400,
          size: 8000,
          whole: false,
        )),
      )
      ..apply(PickedPicture(_cover(30)));
    await _settle(tester);
    await _pull(tester, 1, 0.5);
    final int to = _asked(core).$2!;
    expect(to, closeTo(6200, 200));
    attachment
      ..trimmed(
        PickedTrimmed(0, (from: 1000, to: to, size: 4000, whole: false)),
      )
      ..apply(PickedPicture(_cover(40)));
    await _settle(tester);
    await _pull(tester, 1000 / 12421, 0.25);
    expect(_asked(core).$2, to);
  });

  testWidgets('cancel brings back what was before and says what failed', (
    WidgetTester tester,
  ) async {
    final (_Core core, Attachment attachment, Films films) = await _opened(
      tester,
    );
    await _pull(tester, 0, 0.5);
    attachment.trimmed(const PickedTrimmed(0, null));
    await tester.pump();
    expect(find.text(_l10n.attachTrimFailed), findsWidgets);
    expect((attachment.isReady, attachment.hasEdits), (true, false));
    // Нічого не змінилось — нічого й вертати.
    await tester.tap(find.byTooltip(_l10n.actionCancel));
    await tester.pump();
    expect(core.studio.calls, hasLength(1));

    await _open(tester, core, films);
    await _pull(tester, 0, 0.5);
    attachment
      ..trimmed(
        const PickedTrimmed(0, (
          from: 5000,
          to: 12000,
          size: 3000,
          whole: false,
        )),
      )
      ..apply(PickedPicture(_cover(20)));
    await _settle(tester);
    await tester.tap(find.byTooltip(_l10n.actionCancel));
    await tester.pump();
    expect(_asked(core), (0, null));
    attachment
      ..trimmed(
        const PickedTrimmed(0, (from: 0, to: 12000, size: 8900, whole: true)),
      )
      ..apply(PickedPicture(_cover(10)));
    await _settle(tester);
    expect((attachment.isReady, attachment.hasEdits), (true, false));
  });
}
