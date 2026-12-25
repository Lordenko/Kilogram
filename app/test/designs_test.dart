import 'dart:ui' as ui;

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/app.dart';
import 'package:kilogram/src/core/core_client.dart';
import 'package:kilogram/src/design/design_view.dart';
import 'package:kilogram/src/design/generated.dart';
import 'package:kilogram/src/design/look.dart';
import 'package:kilogram/src/design/parts/chat_back.dart';
import 'package:kilogram/src/dev/fake_core_client.dart';
import 'package:kilogram/src/l10n/generated/app_localizations.dart';
import 'package:kilogram/src/screens/chats_view.dart';
import 'package:kilogram/src/screens/design_preview.dart';
import 'package:kilogram/src/screens/design_trial.dart';
import 'package:kilogram/src/screens/look_view.dart';
import 'package:material_ui/material_ui.dart';

import 'support.dart';

const Color _mark = Color(0xFF123456);

/// Стандартний дизайн, у якому тло світлого вікна — своє.
final List<int> _marked = <int>[...standardDesign]
  ..[ColorRole.windowBg.slot] = _mark.toARGB32();

DesignFile _own({
  String name = 'Mine',
  List<Pixels> pictures = const <Pixels>[],
}) => DesignFile(
  name: name,
  text: 'file $name',
  cells: _marked,
  pictures: pictures,
);

/// Фейк, що записує команди дизайну: відповіді шле тест.
class _Core extends FakeCoreClient {
  _Core() : super(first: const LockScreen());

  final List<String> commands = <String>[];

  @override
  void userActive() {}

  @override
  void checkDesign(String answer) => commands.add('check $answer');

  @override
  void pickDesign() => commands.add('pick');

  @override
  void tryDesign(DesignFile file) => commands.add('try ${file.text}');

  @override
  void keepDesign() => commands.add('keep');

  @override
  void dropDesign() => commands.add('back');

  @override
  void resetDesign() => commands.add('reset');

  @override
  void useContrastDesign() => commands.add('contrast');

  @override
  void setLockLook(List<int> record) {
    commands.add('lock look ${record.length}');
    super.setLockLook(record);
  }
}

Future<void> _emit(WidgetTester tester, _Core core, CoreEvent event) async {
  core.emit(event);
  await tester.pump();
  await tester.pump();
}

Future<_Core> _show(
  WidgetTester tester, {
  DesignChanged? design,
  Size size = const Size(1000, 2400),
  String locale = 'en',
}) async {
  tester.view.devicePixelRatio = 1;
  tester.view.physicalSize = size;
  addTearDown(tester.view.reset);
  tester.platformDispatcher.localesTestValue = <Locale>[Locale(locale)];
  addTearDown(tester.platformDispatcher.clearLocalesTestValue);
  final _Core core = _Core();
  await tester.pumpWidget(KilogramApp(core: core));
  if (design != null) {
    core.emit(design);
  }
  core
    ..emit(const SessionScreen())
    ..emit(const ThemeChanged(ThemeChoice.light))
    ..emit(const AccountChanged('Я'))
    ..emit(const ChatsChanged(ChatList(loading: false)));
  await tester.pump();
  await tester.pump(const Duration(seconds: 1));
  return core;
}

AppLocalizations _texts(String locale) =>
    lookupAppLocalizations(Locale(locale));
final AppLocalizations _l10n = _texts('en');

Look _lookOf(WidgetTester tester, Finder finder) =>
    Look.of(tester.element(finder));

Color _back(WidgetTester tester, Finder finder) =>
    _lookOf(tester, finder).color(ColorRole.windowBg);

final Finder _list = find.descendant(
  of: find.byType(ChatsView),
  matching: find.byType(DesignView),
  skipOffstage: false,
);

/// Що показує буфер обміну; повертає те, що туди поклали.
List<String> _clipboard(WidgetTester tester, {String? text}) {
  final List<String> copied = <String>[];
  final TestDefaultBinaryMessenger messenger =
      tester.binding.defaultBinaryMessenger;
  messenger.setMockMethodCallHandler(SystemChannels.platform, (
    MethodCall call,
  ) async {
    switch (call.method) {
      case 'Clipboard.setData':
        copied.add(
          (call.arguments as Map<Object?, Object?>)['text']! as String,
        );
      case 'Clipboard.getData':
        return text == null ? null : <String, Object?>{'text': text};
    }
    return null;
  });
  addTearDown(
    () => messenger.setMockMethodCallHandler(SystemChannels.platform, null),
  );
  return copied;
}

Future<void> _tap(WidgetTester tester, String text) async {
  await tester.ensureVisible(find.text(text));
  await tester.pump();
  await tester.tap(find.text(text));
  await tester.pump();
  await tester.pump();
}

/// Чим намальовано екран блокування.
Color _lockBack(WidgetTester tester) =>
    Theme.of(tester.element(find.byType(TextField))).scaffoldBackgroundColor;

void main() {
  testWidgets('the colours of the chats go to the lock screen when asked', (
    WidgetTester tester,
  ) async {
    final _Core core = await _show(
      tester,
      design: DesignChanged(DesignState.kept, _own()),
      // Попередження — нижче за край невеликого вікна: до нього прокручує сам екран.
      size: const Size(800, 600),
    );
    await openPage(tester, _l10n, _l10n.lookTitle);
    await _tap(tester, _l10n.lockLookOwn);
    // Лише після попередження: ці кольори видно без пароля.
    expect(core.commands, isEmpty);
    expect(find.text(_l10n.lockLookWarning).hitTestable(), findsOneWidget);
    await _tap(tester, _l10n.lockLookUse);
    expect(core.commands.single, startsWith('lock look '));
    expect(find.text(_l10n.lockLookWarning), findsNothing);

    // Дизайн став іншим, а екран блокування — ні: сам він не міняється.
    await _emit(
      tester,
      core,
      const DesignChanged(DesignState.kept, DesignFile.standard),
    );
    expect(find.text(_l10n.lockLookOlder), findsOneWidget);

    await _emit(tester, core, const LockScreen());
    expect(_lockBack(tester), _mark);
    await _emit(tester, core, const SystemThemeChanged(dark: true));
    await tester.pumpAndSettle();
    expect(_lockBack(tester), Look.safe.dark.color(ColorRole.windowBg));
  });

  testWidgets('the standard lock screen comes back at once', (
    WidgetTester tester,
  ) async {
    final _Core core = await _show(
      tester,
      design: DesignChanged(DesignState.kept, _own()),
    );
    core.setLockLook(core.lockColors(_marked, dark: false));
    core.commands.clear();
    await tester.pump();
    await openPage(tester, _l10n, _l10n.lookTitle);
    expect(find.text(_l10n.lockLookOlder), findsNothing);
    await _tap(tester, _l10n.lockLookStandard);
    expect(core.commands, <String>['lock look 0']);
    await _emit(tester, core, const LockScreen());
    expect(_lockBack(tester), Look.safe.light.color(ColorRole.windowBg));
  });

  testWidgets('a design on trial cannot be put on the lock screen', (
    WidgetTester tester,
  ) async {
    final _Core core = await _show(
      tester,
      design: DesignChanged(
        DesignState.trial,
        _own(),
        left: const Duration(seconds: 15),
      ),
    );
    await openPage(tester, _l10n, _l10n.lookTitle);
    await _tap(tester, _l10n.lockLookOwn);
    await _tap(tester, _l10n.lockLookStandard);
    expect(find.text(_l10n.lockLookWarning), findsNothing);
    expect(core.commands, isEmpty);
    await tester.pumpWidget(const SizedBox());
  });

  testWidgets('a design changes the chats and nothing else', (
    WidgetTester tester,
  ) async {
    await _show(tester, design: DesignChanged(DesignState.kept, _own()));
    expect(_back(tester, _list.first), _mark);
    for (final String page in <String>[_l10n.lookTitle, _l10n.accountOpen(0)]) {
      await openPage(tester, _l10n, page);
      expect(_back(tester, find.text(_l10n.actionBack)), isNot(_mark));
      await _tap(tester, _l10n.actionBack);
    }
    await openPage(tester, _l10n, _l10n.securityOpen(0));
    expect(_back(tester, find.text(_l10n.securityTitle)), isNot(_mark));
  });

  testWidgets('the next profile starts from the standard design', (
    WidgetTester tester,
  ) async {
    final _Core core = await _show(
      tester,
      design: DesignChanged(DesignState.kept, _own()),
    );
    await _emit(tester, core, const LockScreen());
    await _emit(tester, core, const SessionScreen());
    await _emit(tester, core, const AccountChanged('Я'));
    await tester.pump(const Duration(seconds: 1));
    expect(_back(tester, _list.first), isNot(_mark));
  });

  testWidgets('a trial asks over everything and waits for an answer', (
    WidgetTester tester,
  ) async {
    final _Core core = await _show(tester);
    await _emit(
      tester,
      core,
      DesignChanged(
        DesignState.trial,
        _own(),
        left: const Duration(seconds: 15),
      ),
    );
    expect(_back(tester, _list.first), _mark);
    expect(find.text(_l10n.designTrial), findsOneWidget);
    expect(find.text('0:15'), findsOneWidget);
    // Кнопки малює стандартний дизайн: у невдалому їх могло б не бути видно.
    expect(_back(tester, find.byType(DesignTrial)), isNot(_mark));
    // Випадковий Enter нічого не лишає.
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    expect(core.commands, isEmpty);
    await tester.tap(find.text(_l10n.designKeep));
    await tester.tap(find.text(_l10n.designBack));
    expect(core.commands, <String>['keep', 'back']);
    // Рішення — за ядром: доки воно мовчить, питання лишається.
    await tester.pump();
    expect(find.text(_l10n.designTrial), findsOneWidget);
    await _emit(
      tester,
      core,
      const DesignChanged(DesignState.kept, DesignFile.standard),
    );
    expect(find.text(_l10n.designTrial), findsNothing);
    expect(_back(tester, _list.first), isNot(_mark));
  });

  testWidgets('both answers to the trial are readable', (
    WidgetTester tester,
  ) async {
    await _show(
      tester,
      design: DesignChanged(
        DesignState.trial,
        _own(),
        left: const Duration(seconds: 15),
      ),
    );
    final Material bar = tester.widget(
      find
          .descendant(
            of: find.byType(DesignTrial),
            matching: find.byType(Material),
          )
          .first,
    );
    final RichText back = tester.widget(
      find.descendant(
        of: find.text(_l10n.designBack),
        matching: find.byType(RichText),
      ),
    );
    final double over = back.text.style!.color!.computeLuminance() + 0.05;
    final double under = bar.color!.computeLuminance() + 0.05;
    expect(over > under ? over / under : under / over, greaterThan(3));
  });

  testWidgets('the keys bring the standard design back in any layout', (
    WidgetTester tester,
  ) async {
    final _Core core = await _show(
      tester,
      design: DesignChanged(DesignState.kept, _own()),
    );
    Future<void> press() => tester.sendKeyEvent(
      LogicalKeyboardKey.keyD,
      physicalKey: PhysicalKeyboardKey.keyD,
    );
    await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
    await tester.sendKeyDownEvent(LogicalKeyboardKey.altLeft);
    await press();
    expect(core.commands, isEmpty);
    await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
    await press();
    expect(core.commands, <String>['reset']);
  });

  testWidgets('a design the window fell with is not drawn', (
    WidgetTester tester,
  ) async {
    final _Core core = await _show(
      tester,
      design: const DesignChanged(
        DesignState.paused,
        DesignFile(text: 'file Mine'),
      ),
    );
    expect(_back(tester, _list.first), isNot(_mark));
    await openPage(tester, _l10n, _l10n.lookTitle);
    expect(find.text(_l10n.designPaused), findsOneWidget);
    // Файла ще ніхто не розбирав: спершу перевірка й приклад.
    await _tap(tester, _l10n.designOwnUnnamed);
    expect(core.commands, <String>['check file Mine']);
    await _emit(tester, core, DesignChecked(_own()));
    expect(find.text(_l10n.designReplaceLater), findsNothing);
    await _tap(tester, _l10n.designTry);
    expect(core.commands.last, 'try file Mine');
  });

  testWidgets('a question about one design is not asked about the next', (
    WidgetTester tester,
  ) async {
    final _Core core = await _show(
      tester,
      design: DesignChanged(DesignState.kept, _own()),
    );
    await openPage(tester, _l10n, _l10n.lookTitle);
    await _tap(tester, _l10n.designStandard);
    expect(find.text(_l10n.designReplace), findsOneWidget);
    await _emit(
      tester,
      core,
      DesignChanged(DesignState.kept, _own(name: 'New')),
    );
    expect(find.text(_l10n.designReplace), findsNothing);
  });

  testWidgets('one’s own design is not erased without asking', (
    WidgetTester tester,
  ) async {
    final List<String> copied = _clipboard(tester);
    final _Core core = await _show(
      tester,
      design: DesignChanged(DesignState.kept, _own()),
    );
    await openPage(tester, _l10n, _l10n.lookTitle);
    await _tap(tester, _l10n.designStandard);
    expect(core.commands, isEmpty);
    await _tap(tester, _l10n.actionCancel);
    expect(find.text(_l10n.designReplace), findsNothing);
    await _tap(tester, _l10n.designContrast);
    await _tap(tester, _l10n.designErase);
    expect(core.commands, <String>['contrast']);
    await _tap(tester, _l10n.designCopyFile);
    expect(copied, <String>['file Mine']);

    // Вбудовані міняються без питань: їх не втратити.
    await _emit(
      tester,
      core,
      DesignChanged(
        DesignState.kept,
        DesignFile(kind: DesignKind.contrast, cells: _marked),
      ),
    );
    core.commands.clear();
    await _tap(tester, _l10n.designStandard);
    expect(core.commands, <String>['reset']);
  });

  testWidgets('a wish becomes a prompt, and an answer a preview', (
    WidgetTester tester,
  ) async {
    final List<String> copied = _clipboard(tester, text: ' {answer} ');
    final _Core core = await _show(tester);
    await openPage(tester, _l10n, _l10n.lookTitle);
    await tester.enterText(find.byType(TextField), 'warm');
    await _tap(tester, _l10n.designCopyPrompt);
    expect(copied, <String>['Prompt. warm']);

    await _tap(tester, _l10n.designPaste);
    expect(core.commands, <String>['check {answer}']);
    expect(find.byType(LinearProgressIndicator), findsOneWidget);
    await _emit(
      tester,
      core,
      const DesignChecked(
        DesignFile(
          text: 'bad',
          problems: <DesignProblem>[
            DesignProblem(
              pointer: '/tokens',
              line: 2,
              expected: 'an object',
              got: '5',
            ),
          ],
          retry: 'Fix it',
        ),
      ),
    );
    expect(find.text(_l10n.designRefused(1)), findsOneWidget);
    expect(
      find.text(_l10n.designProblem('/tokens', 'an object', '5')),
      findsOneWidget,
    );
    await _tap(tester, _l10n.designCopyProblems);
    expect(copied.last, 'Fix it');
    expect(find.byType(DesignPreview), findsNothing);

    core.commands.clear();
    await _emit(tester, core, DesignChecked(_own(name: 'New')));
    expect(find.byType(DesignPreview), findsNWidgets(2));
    // Приклад — у новому дизайні, а сам екран — ні.
    final Finder shown = find.descendant(
      of: find.byType(DesignPreview).first,
      matching: find.byType(DesignView),
    );
    expect(_back(tester, shown.first), _mark);
    expect(_back(tester, find.byType(LookView)), isNot(_mark));
    // Вигадані чати до справжнього ядра не звертаються й натиску не чують.
    expect(core.commands, isEmpty);
    await tester.tap(find.byType(DesignPreview).first, warnIfMissed: false);
    expect(tester.takeException(), isNull);
    await _tap(tester, _l10n.designTry);
    expect(core.commands, <String>['try file New']);
    // Проба — на чатах, а не на екрані, якого дизайн не міняє.
    expect(find.byType(LookView), findsNothing);
  });

  testWidgets('an answer below the edge is scrolled to, the focus stays', (
    WidgetTester tester,
  ) async {
    _clipboard(tester, text: '{answer}');
    final _Core core = await _show(tester, size: const Size(1000, 700));
    await openPage(tester, _l10n, _l10n.lookTitle);
    final Finder paste = find.widgetWithText(OutlinedButton, _l10n.designPaste);
    await tester.ensureVisible(paste);
    Focus.of(tester.element(find.text(_l10n.designPaste))).requestFocus();
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pump();
    // Друга відповідь, поки перевіряється перша, ні до чого.
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pump();
    expect(core.commands, <String>['check {answer}']);
    await _emit(tester, core, DesignChecked(_own(name: 'New')));
    await tester.pumpAndSettle();
    final Offset title = tester.getTopLeft(
      find.text(_l10n.designPreview('New')),
    );
    expect(title.dy, inInclusiveRange(0, 100));
    expect(
      Focus.of(tester.element(find.text(_l10n.designPaste))).hasFocus,
      isTrue,
    );
  });

  testWidgets('says why there is nothing to check', (
    WidgetTester tester,
  ) async {
    _clipboard(tester, text: '  ');
    final _Core core = await _show(tester);
    await openPage(tester, _l10n, _l10n.lookTitle);
    await _tap(tester, _l10n.designPaste);
    expect(find.text(_l10n.designNothingToPaste), findsOneWidget);
    await _tap(tester, _l10n.designPickFile);
    expect(core.commands, <String>['pick']);
    await _emit(tester, core, const DesignNotPicked(FileTrouble.tooLarge));
    expect(find.text(_l10n.fileFailedTooLarge), findsOneWidget);
    expect(find.byType(LinearProgressIndicator), findsNothing);
    // Файла просто не вибрали: казати нічого.
    await _tap(tester, _l10n.designPickFile);
    await _emit(tester, core, const DesignNotPicked(FileTrouble.cancelled));
    expect(find.text(_l10n.fileFailedTooLarge), findsNothing);
    // Паніка чи не дизайн: помилок немає, але відмова мусить бути.
    await _emit(tester, core, const DesignChecked(DesignFile(text: 'x')));
    expect(find.text(_l10n.designUnreadable), findsOneWidget);
  });

  testWidgets('pictures of a design come after its colours', (
    WidgetTester tester,
  ) async {
    final Pixels red = Pixels(
      width: 1,
      height: 1,
      rgba: Uint8List.fromList(<int>[255, 0, 0, 255]),
    );
    final _Core core = await _show(
      tester,
      design: DesignChanged(
        DesignState.kept,
        _own(pictures: <Pixels>[red, red]),
      ),
    );
    expect(_back(tester, _list.first), _mark);
    // Кожне декодує рушій, одне за одним: скільки це кадрів, наперед не сказати.
    Look look() => _lookOf(tester, find.byType(ChatBack).first);
    for (int turn = 0; look().picture(1) == null && turn < 100; turn++) {
      await tester.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 10)),
      );
      await tester.pump();
    }
    final ui.Image picture = look().picture(1)!;
    expect(picture.width, 1);
    expect(look().picture(2), isNull);
    await openPage(tester, _l10n, _l10n.lookTitle);
    await _emit(tester, core, DesignChecked(_own(pictures: <Pixels>[red])));
    expect(find.text(_l10n.designPictures), findsOneWidget);
    // Заступлений дизайн звільняє свої картинки після кадру, а не посеред нього.
    await _emit(
      tester,
      core,
      const DesignChanged(DesignState.kept, DesignFile.standard),
    );
    expect(tester.takeException(), isNull);
    expect(picture.debugDisposed, isTrue);
  });

  for (final String locale in <String>['uk', 'en', 'ru']) {
    testWidgets('nothing overflows in a small window ($locale)', (
      WidgetTester tester,
    ) async {
      final AppLocalizations l10n = _texts(locale);
      tester.platformDispatcher.textScaleFactorTestValue = 2;
      addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
      final _Core core = await _show(
        tester,
        design: DesignChanged(DesignState.paused, _own()),
        size: const Size(360, 480),
        locale: locale,
      );
      await openPage(tester, l10n, l10n.lookTitle);
      await _emit(tester, core, DesignChecked(_own(name: 'N' * 64)));
      await _emit(
        tester,
        core,
        DesignChanged(
          DesignState.trial,
          _own(),
          left: const Duration(seconds: 15),
        ),
      );
      expect(find.text(l10n.designTrial), findsOneWidget);
      expect(tester.takeException(), isNull);
    });
  }
}
