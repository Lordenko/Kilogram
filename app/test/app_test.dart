import 'dart:ui' show AppExitResponse, FrameTiming;

import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/app.dart';
import 'package:kilogram/src/core/core_client.dart';
import 'package:kilogram/src/dev/fake_core_client.dart';
import 'package:kilogram/src/l10n/generated/app_localizations.dart';
import 'package:material_ui/material_ui.dart';

const SetupScreen _setup = SetupScreen(
  gibLevels: <int>[2, 4, 8, 16, 32],
  suggestedGib: 8,
  minPasswordChars: 12,
);
const String _password = 'correct horse battery';

/// Фейк, що ще й записує команди.
class _Core extends FakeCoreClient {
  _Core(CoreScreen first) : super(first: first);

  final List<String> commands = <String>[];

  @override
  void createVault({required String password, required int gib}) =>
      commands.add('create $password $gib');

  @override
  void unlock({required String password}) => commands.add('unlock $password');

  @override
  void lock() => commands.add('lock');

  @override
  void failedAttemptsShown() => commands.add('seen');

  @override
  void close() => commands.add('close');
}

Finder _field(int index) => find.byType(TextField).at(index);
Finder get _button => find.byType(FilledButton);

bool _enabled(WidgetTester tester) =>
    tester.widget<FilledButton>(_button).onPressed != null;

Future<_Core> _show(
  WidgetTester tester,
  CoreScreen first, {
  String locale = 'en',
}) async {
  tester.platformDispatcher.localesTestValue = <Locale>[Locale(locale)];
  addTearDown(tester.platformDispatcher.clearLocalesTestValue);
  final _Core core = _Core(first);
  await tester.pumpWidget(KilogramApp(core: core));
  await tester.pump();
  await tester.pump();
  return core;
}

Future<void> _emit(WidgetTester tester, _Core core, CoreEvent event) async {
  core.emit(event);
  await tester.pump();
  await tester.pump();
}

void main() {
  for (final String locale in <String>['en', 'uk', 'ru']) {
    final AppLocalizations l10n = lookupAppLocalizations(Locale(locale));

    group(locale, () {
      testWidgets('setup creates a vault', (WidgetTester tester) async {
        final _Core core = await _show(tester, _setup, locale: locale);
        expect(find.text(l10n.setupTitle), findsOneWidget);
        expect(find.text(l10n.passwordMinChars(12)), findsOneWidget);
        expect(_enabled(tester), isFalse);

        // Одинадцять символів — замало, хоч повтор і збігається.
        await tester.enterText(_field(0), 'a' * 11);
        await tester.enterText(_field(1), 'a' * 11);
        await tester.pump();
        expect(_enabled(tester), isFalse);

        await tester.enterText(_field(0), _password);
        await tester.enterText(_field(1), '${_password}x');
        await tester.pump();
        expect(find.text(l10n.passwordMismatch), findsOneWidget);
        expect(_enabled(tester), isFalse);

        await tester.enterText(_field(1), _password);
        await tester.pump();
        expect(find.text(l10n.passwordMismatch), findsNothing);
        await tester.ensureVisible(find.text(l10n.vaultSizeGib(16)));
        await tester.tap(find.text(l10n.vaultSizeGib(16)));
        await tester.pump();
        await tester.ensureVisible(_button);
        await tester.tap(_button);
        await tester.pump();
        expect(core.commands, <String>['create $_password 16']);

        await _emit(tester, core, const SetupProgress(0.25));
        expect(find.textContaining('25'), findsOneWidget);
        expect(find.byType(TextField), findsNothing);

        await _emit(tester, core, const SessionScreen());
        expect(find.text(l10n.sessionEmpty), findsOneWidget);
      });

      for (final (SetupFailure reason, String text) in <(SetupFailure, String)>[
        (SetupFailure.passwordTooShort, l10n.setupPasswordTooShort),
        (SetupFailure.passwordTooLong, l10n.setupPasswordTooLong),
        (SetupFailure.passwordForbidden, l10n.setupPasswordForbidden),
        (SetupFailure.noSpace, l10n.vaultNoSpace),
        (SetupFailure.other, l10n.setupFailed),
      ]) {
        testWidgets('setup failure ${reason.name}', (
          WidgetTester tester,
        ) async {
          final _Core core = await _show(tester, _setup, locale: locale);
          await tester.enterText(_field(0), _password);
          await tester.enterText(_field(1), _password);
          await tester.pump();
          await tester.ensureVisible(_button);
          await tester.tap(_button);
          await tester.pump();
          await _emit(tester, core, SetupFailed(reason));
          expect(find.text(text), findsOneWidget);
          // Поля знову тут і порожні.
          expect(find.byType(TextField), findsNWidgets(2));
          expect(find.text(_password), findsNothing);
          expect(_enabled(tester), isFalse);
        });
      }

      for (final (UnlockFailure reason, String? text)
          in <(UnlockFailure, String?)>[
            (UnlockFailure.wrongPassword, l10n.lockWrongPassword),
            (UnlockFailure.tooEarly, null),
            (UnlockFailure.damaged, l10n.lockDamaged),
            (UnlockFailure.newer, l10n.lockNewer),
            (UnlockFailure.other, l10n.lockFailed),
          ]) {
        testWidgets('unlock failure ${reason.name}', (
          WidgetTester tester,
        ) async {
          final _Core core = await _show(
            tester,
            const LockScreen(),
            locale: locale,
          );
          expect(find.text(l10n.lockTitle), findsOneWidget);
          await tester.enterText(_field(0), _password);
          await tester.testTextInput.receiveAction(TextInputAction.done);
          await tester.pump();
          expect(core.commands, <String>['unlock $_password']);
          expect(find.byType(LinearProgressIndicator), findsOneWidget);
          expect(_enabled(tester), isFalse);

          await _emit(tester, core, UnlockFailed(reason));
          if (text != null) {
            expect(find.text(text), findsOneWidget);
          }
          expect(find.byType(LinearProgressIndicator), findsNothing);
          expect(find.text(_password), findsNothing);
          // Можна одразу вводити знову.
          await tester.enterText(_field(0), 'another');
          await tester.pump();
          expect(_enabled(tester), isTrue);
        });
      }

      testWidgets('the wait counts down', (WidgetTester tester) async {
        final _Core core = await _show(
          tester,
          const LockScreen(),
          locale: locale,
        );
        await tester.enterText(_field(0), _password);
        await tester.testTextInput.receiveAction(TextInputAction.done);
        await tester.pump();
        await _emit(
          tester,
          core,
          const UnlockFailed(
            UnlockFailure.wrongPassword,
            wait: Duration(minutes: 5),
          ),
        );
        expect(find.text(l10n.lockWait('5:00')), findsOneWidget);
        await tester.enterText(_field(0), _password);
        await tester.testTextInput.receiveAction(TextInputAction.done);
        await tester.pump();
        expect(_enabled(tester), isFalse);
        expect(core.commands, hasLength(1));
      });

      testWidgets('session shows failed attempts and locks', (
        WidgetTester tester,
      ) async {
        final _Core core = await _show(
          tester,
          const SessionScreen(failedAttempts: 3),
          locale: locale,
        );
        expect(find.text(l10n.sessionFailedAttempts(3)), findsOneWidget);
        await tester.tap(find.text(l10n.sessionLock));
        expect(core.commands, <String>['lock']);

        await _emit(tester, core, const LockScreen());
        expect(find.text(l10n.lockTitle), findsOneWidget);
        await _emit(tester, core, const SessionScreen());
        expect(find.text(l10n.sessionFailedAttempts(0)), findsNothing);
      });

      // Переповнення рядка чи стовпчика валить віджет-тест само.
      testWidgets('nothing overflows in a small window', (
        WidgetTester tester,
      ) async {
        tester.view.devicePixelRatio = 1;
        tester.view.physicalSize = const Size(320, 240);
        tester.platformDispatcher.textScaleFactorTestValue = 2;
        addTearDown(tester.view.reset);
        addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);

        final _Core core = await _show(tester, _setup, locale: locale);
        await tester.enterText(_field(0), _password);
        await tester.enterText(_field(1), 'b' * 30);
        await tester.pump();
        await _emit(
          tester,
          core,
          const SetupFailed(SetupFailure.passwordForbidden),
        );
        await _emit(tester, core, const LockScreen(wait: Duration(hours: 1)));
        await _emit(tester, core, const UnlockFailed(UnlockFailure.newer));
        await _emit(tester, core, const SessionScreen(failedAttempts: 1234567));
        await _emit(
          tester,
          core,
          const SetupScreen(
            gibLevels: <int>[],
            suggestedGib: null,
            minPasswordChars: 12,
          ),
        );
        expect(find.text(l10n.vaultNoSpace), findsOneWidget);
      });
    });
  }

  testWidgets('the wait ends by itself', (WidgetTester tester) async {
    // Відлік іде за справжнім годинником, а не за тестовим.
    await _show(tester, const LockScreen(wait: Duration(milliseconds: 200)));
    await tester.enterText(_field(0), _password);
    await tester.pump();
    final AppLocalizations l10n = lookupAppLocalizations(const Locale('en'));
    expect(find.text(l10n.lockWait('0:01')), findsOneWidget);
    expect(_enabled(tester), isFalse);
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 300)),
    );
    await tester.pump(const Duration(seconds: 1));
    expect(find.text(l10n.lockWait('0:01')), findsNothing);
    expect(_enabled(tester), isTrue);
  });

  testWidgets('an unknown language falls back to English', (
    WidgetTester tester,
  ) async {
    await _show(tester, const LockScreen(), locale: 'ja');
    expect(
      find.text(lookupAppLocalizations(const Locale('en')).lockTitle),
      findsOneWidget,
    );
  });

  testWidgets('nothing is shown before the core speaks and after it is gone', (
    WidgetTester tester,
  ) async {
    final FakeCoreClient core = FakeCoreClient(first: const SessionScreen());
    await tester.pumpWidget(KilogramApp(core: core));
    expect(find.byType(Text), findsNothing);
    await tester.pump();
    await tester.pump();
    expect(find.byType(Text), findsWidgets);
    core.close();
    await tester.pump();
    await tester.pump();
    expect(find.byType(Text), findsNothing);
  });

  testWidgets('failed attempts count as seen only once the frame is drawn', (
    WidgetTester tester,
  ) async {
    void drawn(int frame) =>
        tester.binding.platformDispatcher.onReportTimings?.call(<FrameTiming>[
          FrameTiming(
            vsyncStart: 0,
            buildStart: 0,
            buildFinish: 0,
            rasterStart: 0,
            rasterFinish: 0,
            rasterFinishWallTime: 0,
            frameNumber: frame,
          ),
        ]);
    final _Core core = await _show(
      tester,
      const SessionScreen(failedAttempts: 2),
    );
    final int frame = tester.binding.platformDispatcher.frameData.frameNumber;
    expect(core.commands, isEmpty);
    drawn(frame - 1);
    expect(core.commands, isEmpty, reason: 'an earlier, still empty frame');
    drawn(frame);
    drawn(frame + 1);
    expect(core.commands, <String>['seen']);
  });

  testWidgets('closing the window tells the core', (WidgetTester tester) async {
    final _Core core = await _show(tester, const SessionScreen());
    expect(await tester.binding.handleRequestAppExit(), AppExitResponse.exit);
    expect(core.commands, <String>['close']);
  });

  testWidgets('a new lock screen starts with an empty field', (
    WidgetTester tester,
  ) async {
    final _Core core = await _show(tester, const LockScreen());
    await tester.enterText(_field(0), _password);
    // Не const: ядро прислало інший екран, а не той самий.
    // ignore: prefer_const_constructors
    await _emit(tester, core, LockScreen());
    expect(find.text(_password), findsNothing);
    expect(_enabled(tester), isFalse);
  });
}
