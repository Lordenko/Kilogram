import 'package:flutter/services.dart' show LogicalKeyboardKey;
import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/core/core_client.dart';
import 'package:kilogram/src/design/design.dart';
import 'package:kilogram/src/design/generated.dart';
import 'package:kilogram/src/design/look.dart';
import 'package:kilogram/src/l10n/generated/app_localizations.dart';
import 'package:kilogram/src/screens/lock_view.dart';
import 'package:material_ui/material_ui.dart';

Future<void> _show(
  WidgetTester tester, {
  UnlockFailed? failure,
  Brightness system = Brightness.light,
  bool still = false,
  LookPair? looks,
}) => tester.pumpWidget(
  MaterialApp(
    localizationsDelegates: AppLocalizations.localizationsDelegates,
    supportedLocales: AppLocalizations.supportedLocales,
    theme: (system == Brightness.dark ? Look.safe.dark : Look.safe.light).theme,
    builder: (BuildContext context, Widget? child) => MediaQuery(
      data: MediaQuery.of(context).copyWith(disableAnimations: still),
      child: child!,
    ),
    home: LockView(
      looks: looks ?? Look.safe,
      screen: const LockScreen(),
      failure: failure,
      onUnlock: (_) {},
      onStartOver: () {},
      call: CoveredCall.nothing,
      onHangUp: () {},
    ),
  ),
);

Look _look(WidgetTester tester) =>
    Look.of(tester.element(find.byType(TextField)));

/// На скільки повернуто гирю.
double _turn(WidgetTester tester) => tester
    .widget<Transform>(
      find.byWidgetPredicate(
        (Widget widget) =>
            widget is Transform && widget.alignment == Alignment.topCenter,
      ),
    )
    .transform
    .entry(1, 0);

double _contrast(Color a, Color b) {
  final double first = a.computeLuminance() + 0.05;
  final double second = b.computeLuminance() + 0.05;
  return first > second ? first / second : second / first;
}

void main() {
  testWidgets('the lock screen is standard and follows the system', (
    WidgetTester tester,
  ) async {
    for (final Brightness system in Brightness.values) {
      await _show(tester, system: system);
      await tester.pumpAndSettle();
      final Look look = Look.safe.of(system);
      expect(_look(tester), same(look));
      final BuildContext field = tester.element(find.byType(TextField));
      expect(
        Theme.of(field).scaffoldBackgroundColor,
        look.color(ColorRole.windowBg),
      );
      expect(
        tester.widget<EditableText>(find.byType(EditableText)).cursorColor,
        look.color(ColorRole.linkFg),
      );
    }
  });

  testWidgets('the lock screen wears the colours the person has put on it', (
    WidgetTester tester,
  ) async {
    final LookPair own = Look.pair(
      Design.decode(
        <int>[...standardDesign]
          ..[ColorRole.windowBg.slot] = const Color(0xFF102030).toARGB32(),
      ),
    );
    await _show(tester, looks: own);
    await tester.pumpAndSettle();
    expect(_look(tester), same(own.light));
  });

  test('texts are readable where the light behind them is the brightest', () {
    for (final Look look in <Look>[Look.safe.light, Look.safe.dark]) {
      for (final ColorRole ground in <ColorRole>[
        ColorRole.windowBg,
        ColorRole.windowBgOver,
      ]) {
        for (final (ColorRole text, double least) in <(ColorRole, double)>[
          (ColorRole.windowBoldFg, 4.5),
          (ColorRole.windowFg, 4.5),
          (ColorRole.dangerFg, 3),
          (ColorRole.linkFg, 3),
        ]) {
          expect(
            _contrast(look.color(text), look.color(ground)),
            greaterThan(least),
            reason: '${look.brightness.name} ${text.name} on ${ground.name}',
          );
        }
      }
    }
  });

  testWidgets('it is seen which button the keyboard is on', (
    WidgetTester tester,
  ) async {
    await _show(tester);
    await tester.enterText(find.byType(TextField), 'correct horse');
    await tester.pump();
    BorderSide ring() {
      final Material button = tester.widget(
        find.descendant(
          of: find.byType(FilledButton),
          matching: find.byType(Material),
        ),
      );
      return (button.shape! as OutlinedBorder).side;
    }

    expect(ring(), BorderSide.none);
    await tester.sendKeyEvent(LogicalKeyboardKey.tab);
    await tester.pumpAndSettle();
    // Просвіт між кнопкою й кільцем: порівнюємо його з тлом, а не з кнопкою.
    expect(ring().strokeInset, lessThan(0));
    expect(
      _contrast(ring().color, Look.safe.light.color(ColorRole.windowBgOver)),
      greaterThan(3),
    );
  });

  testWidgets('the weight swings after every refusal, and stops', (
    WidgetTester tester,
  ) async {
    await _show(tester);
    expect(_turn(tester), 0);
    // Чому відмовлено, з руху не видно: однаковий для всіх (інваріант 6).
    final Set<double> turns = <double>{};
    for (final UnlockFailure reason in UnlockFailure.values) {
      await _show(tester, failure: UnlockFailed(reason));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 90));
      turns.add(_turn(tester));
      await tester.pumpAndSettle();
      expect(_turn(tester), 0);
    }
    expect(turns.single, isNot(0));
  });

  // На Linux прохання системи сюди ще не доходить (`AUDIT.md` D105).
  testWidgets('nothing swings where the system asks for less motion', (
    WidgetTester tester,
  ) async {
    await _show(tester, still: true);
    await _show(
      tester,
      still: true,
      // Саме новий екземпляр: рівні між собою дають одну відмову.
      // ignore: prefer_const_constructors
      failure: UnlockFailed(UnlockFailure.wrongPassword),
    );
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 90));
    expect(_turn(tester), 0);
  });

  testWidgets('the answer of the core does not move the field', (
    WidgetTester tester,
  ) async {
    await _show(tester);
    await tester.pumpAndSettle();
    final Offset before = tester.getTopLeft(find.byType(TextField));
    await tester.enterText(find.byType(TextField), 'correct horse');
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pump();
    expect(find.byType(CircularProgressIndicator), findsOneWidget);
    expect(tester.getTopLeft(find.byType(TextField)), before);
    await _show(
      tester,
      failure: const UnlockFailed(UnlockFailure.wrongPassword),
    );
    await tester.pumpAndSettle();
    expect(tester.getTopLeft(find.byType(TextField)), before);
  });
}
