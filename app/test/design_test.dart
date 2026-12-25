import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/app.dart';
import 'package:kilogram/src/core/core_client.dart';
import 'package:kilogram/src/design/design.dart';
import 'package:kilogram/src/design/design_view.dart';
import 'package:kilogram/src/design/generated.dart';
import 'package:kilogram/src/design/look.dart';
import 'package:kilogram/src/design/parts/avatar.dart';
import 'package:kilogram/src/dev/fake_core_client.dart';
import 'package:kilogram/src/l10n/generated/app_localizations.dart';
import 'package:kilogram/src/screens/main_menu.dart';
import 'package:kilogram/src/widgets/meta_text.dart';
import 'package:material_ui/material_ui.dart';

import 'support.dart';

final AppLocalizations _l10n = lookupAppLocalizations(const Locale('en'));

Future<void> _emit(
  WidgetTester tester,
  FakeCoreClient core,
  CoreEvent event,
) async {
  core.emit(event);
  await tester.pump();
  await tester.pump();
  // Тема переходить плавно.
  await tester.pump(const Duration(seconds: 1));
}

void main() {
  group('a design from the core', () {
    test('is read to the last number', () {
      expect(Design.standard.screens, hasLength(DesignScreen.values.length));
      expect(
        () => Design.decode(<int>[...standardDesign, 0]),
        throwsFormatException,
      );
      expect(
        () => Design.decode(standardDesign.sublist(0, 100)),
        throwsA(anything),
      );
    });

    testWidgets('takes no place for parts that are empty', (
      WidgetTester tester,
    ) async {
      Future<Size> size(Map<DesignNode, WidgetBuilder> parts) async {
        await tester.pumpWidget(
          lookApp(
            home: Align(
              alignment: Alignment.topLeft,
              child: DesignView(
                screen: DesignScreen.bubble,
                pieces: PartPieces(parts),
              ),
            ),
          ),
        );
        return tester.getSize(find.byType(DesignView));
      }

      Widget box(BuildContext _) => const SizedBox(width: 50, height: 20);
      expect(await size(const <DesignNode, WidgetBuilder>{}), Size.zero);
      expect(
        await size(<DesignNode, WidgetBuilder>{DesignNode.content: box}),
        const Size(50, 20),
      );
      // Проміжок — лише між тим, що видно.
      expect(
        (await size(<DesignNode, WidgetBuilder>{
          DesignNode.author: box,
          DesignNode.content: box,
        })).height,
        greaterThan(40),
      );
    });

    testWidgets('shows a button only when there is something to do', (
      WidgetTester tester,
    ) async {
      int locked = 0;
      Widget header(Map<DesignAction, PieceAction> actions) => lookApp(
        home: Material(
          child: SizedBox(
            width: 300,
            height: 54,
            child: DesignView(
              screen: DesignScreen.listHeader,
              pieces: PartPieces(
                const <DesignNode, WidgetBuilder>{},
                actions: actions,
              ),
            ),
          ),
        ),
      );
      await tester.pumpWidget(
        header(<DesignAction, PieceAction>{
          DesignAction.lock: PieceAction(
            icon: AppIcon.lock,
            tip: 'lock it',
            run: () => locked++,
          ),
        }),
      );
      await tester.tap(find.byTooltip('lock it'));
      expect(locked, 1);
      await tester.pumpWidget(header(const <DesignAction, PieceAction>{}));
      expect(byAppIcon(AppIcon.lock), findsNothing);
    });
  });

  group('the time of a message', () {
    Future<Size> lay(
      WidgetTester tester,
      String text, {
      TextDirection direction = TextDirection.ltr,
    }) async {
      await tester.pumpWidget(
        lookApp(
          home: Center(
            child: ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: 200),
              child: MetaText(
                key: const ValueKey<String>('text'),
                body: Text(
                  text,
                  textDirection: direction,
                  style: Look.safe.light.text(
                    TextRole.message,
                    ColorRole.windowFg,
                  ),
                ),
                meta: const SizedBox(width: 60, height: 13),
              ),
            ),
          ),
        ),
      );
      return tester.getSize(find.byKey(const ValueKey<String>('text')));
    }

    testWidgets('stands beside the last line when there is room', (
      WidgetTester tester,
    ) async {
      final Size short = await lay(tester, 'hi');
      expect(short.height, lessThan(26));
      expect(short.width, inInclusiveRange(70, 100));
      // Останній рядок короткий, хоч сам текст і широкий.
      final Size two = await lay(tester, '${'word ' * 8}end');
      final Size full = await lay(tester, '${'word ' * 11}end');
      expect(two.height, lessThan(52));
      expect(two.width, lessThanOrEqualTo(200));
      expect(full.height, greaterThan(two.height));
    });

    testWidgets('goes below a line that is full or runs to the left', (
      WidgetTester tester,
    ) async {
      final double line = (await lay(tester, 'hi')).height;
      expect((await lay(tester, 'W' * 13)).height, greaterThan(line));
      final Size arabic = await lay(
        tester,
        'مرحبا',
        direction: TextDirection.rtl,
      );
      expect(arabic.height, greaterThan(line));
    });
  });

  testWidgets('a heart is red, not a black sign of a text font', (
    WidgetTester tester,
  ) async {
    await tester.pumpWidget(
      lookApp(
        home: Center(
          child: RepaintBoundary(
            key: const ValueKey<String>('heart'),
            child: Text(
              '❤️',
              style: Look.safe.light.text(TextRole.title, ColorRole.windowFg),
            ),
          ),
        ),
      ),
    );
    final RenderRepaintBoundary heart = tester.renderObject(
      find.byKey(const ValueKey<String>('heart')),
    );
    final Uint8List? rgba = await tester.runAsync(() async {
      final ByteData? pixels = await (await heart.toImage()).toByteData();
      return pixels!.buffer.asUint8List();
    });
    expect(<int>[
      for (int at = 0; at < rgba!.length; at += 4)
        if (rgba[at] > 200 && rgba[at + 1] < 120 && rgba[at + 3] > 200) at,
    ], isNotEmpty);
  });

  test('letters of an avatar', () {
    expect(initials('Оля Коваль'), 'ОК');
    expect(initials('  '), '');
    expect(initials('👩‍👩‍👧 дім'), startsWith('👩‍👩‍👧'));
    expect(initials('one two three').length, 2);
  });

  group('the theme', () {
    Brightness shown(WidgetTester tester) =>
        Theme.of(tester.element(find.byType(Scaffold).first)).brightness;

    testWidgets('follows the system until chosen, and always when locked', (
      WidgetTester tester,
    ) async {
      // Вибір профілю застосунок мусить забути разом із профілем.
      ThemeMode? mode() =>
          tester.widget<MaterialApp>(find.byType(MaterialApp)).themeMode;
      final FakeCoreClient core = FakeCoreClient(first: const LockScreen());
      await tester.pumpWidget(KilogramApp(core: core));
      await tester.pump();
      expect(mode(), ThemeMode.light);
      await _emit(tester, core, const SystemThemeChanged(dark: true));
      expect(mode(), ThemeMode.dark);
      await _emit(tester, core, const SessionScreen());
      await _emit(tester, core, const ThemeChanged(ThemeChoice.light));
      expect(shown(tester), Brightness.light);
      await _emit(tester, core, const LockScreen());
      expect(mode(), ThemeMode.dark);
    });

    testWidgets('is known before the first screen of the session', (
      WidgetTester tester,
    ) async {
      // Порядок ядра: тема — раніше за екран, інакше темне вікно блимнуло б світлим.
      final FakeCoreClient core = FakeCoreClient(first: const LockScreen());
      await tester.pumpWidget(KilogramApp(core: core));
      await _emit(tester, core, const SystemThemeChanged(dark: false));
      await _emit(tester, core, const ThemeChanged(ThemeChoice.dark));
      await _emit(tester, core, const SessionScreen());
      expect(shown(tester), Brightness.dark);
    });

    testWidgets('is already dark in the first frame', (
      WidgetTester tester,
    ) async {
      // Вікно не порожнє: у ньому темне тло, і світлий кадр поверх був би спалахом.
      await tester.pumpWidget(KilogramApp(core: _DarkCore()));
      // Без жодної миті: плавний перехід показав би тут світле.
      await tester.pump();
      await tester.pump();
      expect(shown(tester), Brightness.dark);
    });

    testWidgets('is changed only by the core', (WidgetTester tester) async {
      final _Core core = _Core();
      await tester.pumpWidget(KilogramApp(core: core));
      await _emit(tester, core, const AccountChanged('Я'));
      await openPage(tester, _l10n, _l10n.lookTitle);
      // Доки ядро не сказало, що діє, вибирати нема з чого.
      await tester.tap(find.text(_l10n.lookThemeDark), warnIfMissed: false);
      expect(core.themes, isEmpty);
      await _emit(tester, core, const ThemeChanged(ThemeChoice.system));
      await tester.tap(find.text(_l10n.lookThemeDark));
      await tester.pump();
      expect(core.themes, <ThemeChoice>[ThemeChoice.dark]);
      expect(shown(tester), Brightness.light);
      await _emit(tester, core, const ThemeChanged(ThemeChoice.dark));
      expect(shown(tester), Brightness.dark);
    });
  });

  group('the main menu', () {
    Future<FakeCoreClient> open(WidgetTester tester) async {
      final FakeCoreClient core = FakeCoreClient(first: const SessionScreen());
      await tester.pumpWidget(KilogramApp(core: core));
      await _emit(tester, core, const AccountChanged('Оля Коваль'));
      await openMenu(tester, _l10n);
      expect(find.text('ОК'), findsOneWidget);
      return core;
    }

    testWidgets('closes by Esc and by a click beside it', (
      WidgetTester tester,
    ) async {
      await open(tester);
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pump();
      expect(find.byType(MainMenu), findsNothing);
      await openMenu(tester, _l10n);
      await tester.tapAt(const Offset(600, 300));
      await tester.pump();
      expect(find.byType(MainMenu), findsNothing);
    });

    testWidgets('keeps the keyboard inside and opens a page by Enter', (
      WidgetTester tester,
    ) async {
      await open(tester);
      final int rows = tester
          .widgetList(
            find.descendant(
              of: find.byType(MainMenu),
              matching: find.byType(InkWell),
            ),
          )
          .length;
      // Повне коло вертає на перший пункт.
      for (int n = 0; n < rows; n++) {
        await tester.sendKeyEvent(LogicalKeyboardKey.tab);
        await tester.pump();
      }
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await tester.pump();
      await tester.pump();
      expect(find.byType(MainMenu), findsNothing);
      expect(find.text(_l10n.accountLogOut), findsOneWidget);
    });

    testWidgets('marks where a warning waits', (WidgetTester tester) async {
      final FakeCoreClient core = FakeCoreClient(
        first: const SessionScreen(
          warnings: <SecurityWarning>{SecurityWarning.lockUnseen},
        ),
      );
      await tester.pumpWidget(KilogramApp(core: core));
      await _emit(tester, core, const AccountChanged('Я'));
      await openMenu(tester, _l10n);
      expect(find.text(_l10n.securityOpen(1)), findsOneWidget);
    });
  });
}

/// Темна система: про неї ядро каже одразу перед екраном.
class _DarkCore extends FakeCoreClient {
  _DarkCore() : super(first: const LockScreen());

  @override
  Stream<CoreEvent> get events async* {
    yield const SystemThemeChanged(dark: true);
    yield* super.events;
  }
}

class _Core extends FakeCoreClient {
  _Core() : super(first: const SessionScreen());

  final List<ThemeChoice> themes = <ThemeChoice>[];

  @override
  void setTheme(ThemeChoice theme) => themes.add(theme);
}
