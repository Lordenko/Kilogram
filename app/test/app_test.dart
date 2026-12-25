import 'dart:typed_data';
import 'dart:ui' show AppExitResponse, FrameTiming;

import 'package:flutter/services.dart' show LogicalKeyboardKey;
import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/app.dart';
import 'package:kilogram/src/core/core_client.dart';
import 'package:kilogram/src/design/generated.dart';
import 'package:kilogram/src/dev/fake_core_client.dart';
import 'package:kilogram/src/l10n/generated/app_localizations.dart';
import 'package:kilogram/src/screens/chat_list_view.dart';
import 'package:material_ui/material_ui.dart';

import 'support.dart';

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
  void createVault({
    required String password,
    required int gib,
    required bool bind,
  }) => commands.add('create $password $gib${bind ? ' bound' : ''}');

  @override
  void freeChip(int places) => commands.add('free chip $places');

  @override
  void unlock({required String password}) => commands.add('unlock $password');

  @override
  void lock() => commands.add('lock');

  @override
  void failedAttemptsShown() => commands.add('seen');

  @override
  void close() => commands.add('close');

  // Відповіді фейк не дає: її шле тест, як ядро — після запису.
  @override
  void setLockPrefs(LockPrefs prefs) => commands.add(
    'set ${prefs.strict} ${prefs.panicErases} ${prefs.onBlur} '
    '${prefs.idleMinutes}',
  );

  @override
  void startOver() => commands.add('start over');

  @override
  void loginWithPhone(String phone) => commands.add('phone $phone');

  @override
  void loginWithQr() => commands.add('qr');

  @override
  void loginCode(String code) => commands.add('code $code');

  @override
  void loginPassword(String password) => commands.add('cloud $password');

  @override
  void loginResend() => commands.add('resend');

  @override
  void loginBack() => commands.add('back');

  @override
  void logOut() => commands.add('log out');

  // Чати перевіряє chats_test.dart: тут вони порожні.
  @override
  void showChats({
    required int first,
    required int count,
    ChatPlace place = ChatPlace.all,
  }) {}

  @override
  void userActive() => activity++;

  @override
  void windowBlurred() => blurs++;

  @override
  void windowFocused() => returns++;

  int activity = 0;
  int blurs = 0;
  int returns = 0;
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

Future<void> _tap(WidgetTester tester, Finder what) async {
  await tester.ensureVisible(what);
  await tester.pump();
  await tester.tap(what);
  await tester.pump();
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

        // Одинадцять символів — замало, хоч повтор і збігається. Поки повтору немає, це ще не
        // помилка, а недописане.
        final Finder tooShort = find.text(l10n.passwordTooFewChars(12));
        await tester.enterText(_field(0), 'a' * 11);
        await tester.pump();
        expect(tooShort, findsNothing);
        await tester.enterText(_field(1), 'a' * 11);
        await tester.pump();
        expect(tooShort, findsOneWidget);
        expect(_enabled(tester), isFalse);

        await tester.enterText(_field(0), _password);
        await tester.enterText(_field(1), '${_password}x');
        await tester.pump();
        expect(find.text(l10n.passwordMismatch), findsOneWidget);
        expect(tooShort, findsNothing);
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
        expect(find.text(l10n.sessionLock), findsOneWidget);
      });

      testWidgets('a vault is bound to the chip unless the owner says no', (
        WidgetTester tester,
      ) async {
        final _Core core = await _show(tester, _setup, locale: locale);
        expect(find.text(l10n.setupChipNone), findsOneWidget);
        // Новий екран: чип ще мовчить, і без його відповіді створювати нічого.
        await _emit(
          tester,
          core,
          const SetupScreen(
            gibLevels: <int>[2],
            suggestedGib: 2,
            minPasswordChars: 12,
          ),
        );
        expect(find.text(l10n.setupChipLooking), findsOneWidget);
        await tester.enterText(_field(0), _password);
        await tester.enterText(_field(1), _password);
        await tester.pump();
        expect(_enabled(tester), isFalse);
        await _emit(tester, core, const ChipChanged(minPasswordChars: 8));
        // Набране до відповіді лишилось, а коротший пароль тепер теж годиться.
        expect(_enabled(tester), isTrue);
        expect(find.text(l10n.passwordMinChars(8)), findsOneWidget);
        expect(find.text(l10n.setupChipPrice), findsOneWidget);
        await tester.enterText(_field(0), 'a' * 8);
        await tester.enterText(_field(1), 'a' * 8);
        await tester.pump();
        expect(_enabled(tester), isTrue);
        await _tap(tester, find.byType(SwitchListTile));
        expect(_enabled(tester), isFalse);
        expect(find.text(l10n.passwordTooFewChars(12)), findsOneWidget);
        expect(find.text(l10n.setupChipPrice), findsNothing);
        expect(find.text(l10n.setupChipOff), findsOneWidget);
        await _tap(tester, find.byType(SwitchListTile));
        await _tap(tester, _button);
        expect(core.commands, <String>['create ${'a' * 8} 2 bound']);
      });

      testWidgets(
        'keys of other vaults leave the chip after a second consent',
        (WidgetTester tester) async {
          final _Core core = await _show(tester, _setup, locale: locale);
          Future<void> fill() async {
            await tester.enterText(_field(0), _password);
            await tester.enterText(_field(1), _password);
            await tester.pump();
            await _tap(tester, _button);
          }

          // Місце зайняли не ми: звільняти нічого.
          await _emit(tester, core, const ChipChanged(minPasswordChars: 8));
          await fill();
          await _emit(tester, core, const SetupFailed(SetupFailure.chipFull));
          expect(find.text(l10n.setupChipFull), findsOneWidget);
          expect(find.text(l10n.setupChipFree), findsNothing);
          await _emit(
            tester,
            core,
            const ChipChanged(minPasswordChars: 8, places: 2),
          );
          core.commands.clear();
          await _tap(tester, find.text(l10n.setupChipFree));
          expect(find.text(l10n.setupChipFreeConfirm(2)), findsOneWidget);
          await _tap(tester, find.text(l10n.actionCancel));
          expect(find.text(l10n.setupChipFreeConfirm(2)), findsNothing);
          await _tap(tester, find.text(l10n.setupChipFree));
          expect(core.commands, isEmpty);
          await _tap(tester, find.text(l10n.setupChipFree));
          expect(core.commands, <String>['free chip 2']);
          // Чип не віддав: сказати й дати спробувати ще.
          await _emit(
            tester,
            core,
            const ChipChanged(minPasswordChars: 8, places: 1),
          );
          expect(find.text(l10n.setupChipFreeFailed), findsOneWidget);
          await _tap(tester, find.text(l10n.setupChipFree));
          await _tap(tester, find.text(l10n.setupChipFree));
          await _emit(tester, core, const ChipChanged(minPasswordChars: 8));
          expect(find.text(l10n.setupChipFull), findsNothing);
          expect(find.text(l10n.setupChipFree), findsNothing);
          core.commands.clear();
          await fill();
          expect(core.commands, <String>['create $_password 8 bound']);
        },
      );

      testWidgets('a key gone from the chip lets the owner start over', (
        WidgetTester tester,
      ) async {
        final _Core core = await _show(
          tester,
          const LockScreen(),
          locale: locale,
        );
        await _emit(tester, core, const UnlockFailed(UnlockFailure.chip));
        // Чип лише мовчить: стирати нема чого.
        expect(find.text(l10n.lockStartOver), findsNothing);
        await _emit(tester, core, const UnlockFailed(UnlockFailure.chipGone));
        await _tap(tester, find.text(l10n.lockStartOver));
        expect(find.text(l10n.lockStartOverChip), findsOneWidget);
        expect(core.commands, isEmpty);
        await _tap(tester, find.text(l10n.lockStartOver));
        expect(core.commands, <String>['start over']);
      });

      for (final (SetupFailure reason, String text) in <(SetupFailure, String)>[
        (SetupFailure.passwordTooShort, l10n.setupPasswordTooShort),
        (SetupFailure.passwordTooLong, l10n.setupPasswordTooLong),
        (SetupFailure.passwordForbidden, l10n.setupPasswordForbidden),
        (SetupFailure.noSpace, l10n.vaultNoSpace),
        (SetupFailure.chip, l10n.setupChipFailed),
        (SetupFailure.chipFull, l10n.setupChipFull),
        (SetupFailure.other, l10n.setupFailed),
      ]) {
        testWidgets('setup failure ${reason.name}', (
          WidgetTester tester,
        ) async {
          // Половина екрана ноутбука: уся форма сюди не вміщується.
          tester.view.physicalSize = const Size(920, 500);
          tester.view.devicePixelRatio = 1;
          addTearDown(tester.view.reset);
          final _Core core = await _show(tester, _setup, locale: locale);
          await _emit(tester, core, const ChipChanged(minPasswordChars: 8));
          await tester.enterText(_field(0), _password);
          await tester.enterText(_field(1), _password);
          await tester.pump();
          await tester.ensureVisible(_button);
          await tester.pump();
          await tester.tap(_button);
          await tester.pump();
          await _emit(tester, core, const SetupProgress(0.5));
          // Поки сховище створюється, прокрутка повертається нагору.
          await tester.pump(const Duration(seconds: 1));
          await _emit(tester, core, SetupFailed(reason));
          // Видно одразу, без прокручування: форма починається згори.
          expect(find.text(text).hitTestable(), findsOneWidget);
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
            (UnlockFailure.chip, l10n.lockChip),
            (UnlockFailure.chipGone, l10n.lockChipGone),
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
          expect(find.byType(CircularProgressIndicator), findsOneWidget);
          expect(_enabled(tester), isFalse);

          await _emit(tester, core, UnlockFailed(reason));
          if (text != null) {
            expect(find.text(text), findsOneWidget);
          }
          expect(find.byType(CircularProgressIndicator), findsNothing);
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

      testWidgets('security settings follow the core', (
        WidgetTester tester,
      ) async {
        final _Core core = await _show(
          tester,
          const SessionScreen(),
          locale: locale,
        );
        bool selected(int minutes) => tester
            .widget<ChoiceChip>(
              find.widgetWithText(ChoiceChip, l10n.lockIdleMinutes(minutes)),
            )
            .selected;
        bool on(String title) => tester
            .widget<SwitchListTile>(find.widgetWithText(SwitchListTile, title))
            .value;

        await _tap(tester, find.text(l10n.securityOpen(0)));
        expect(find.text(l10n.securityTitle), findsOneWidget);
        expect(selected(5), isTrue);

        expect(find.text(l10n.lockIdleHint), findsOneWidget);
        await _tap(tester, find.text(l10n.lockIdleMinutes(15)));
        expect(core.commands, <String>['set false false false 15']);
        expect(selected(5), isTrue, reason: 'nothing is saved yet');
        // Друга зміна до відповіді стерла б першу.
        await _tap(tester, find.text(l10n.lockStrict));
        expect(core.commands, hasLength(1));

        await _emit(
          tester,
          core,
          const LockPrefsChanged(LockPrefs(idleMinutes: 15)),
        );
        expect(selected(15), isTrue);
        core.commands.clear();
        await _tap(tester, find.text(l10n.lockStrict));
        expect(core.commands, <String>['set true false false 15']);

        // Ядро не змогло записати: діє старе, і видно старе.
        await _emit(
          tester,
          core,
          const LockPrefsChanged(LockPrefs(idleMinutes: 15)),
        );
        expect(on(l10n.lockStrict), isFalse);

        await _tap(tester, find.text(l10n.actionBack));
        expect(find.text(l10n.sessionLock), findsOneWidget);
      });

      testWidgets('erasing on panic needs a second consent', (
        WidgetTester tester,
      ) async {
        final _Core core = await _show(
          tester,
          const SessionScreen(),
          locale: locale,
        );
        await _tap(tester, find.text(l10n.securityOpen(0)));
        await _tap(tester, find.text(l10n.panicErases));
        expect(core.commands, isEmpty);
        await _tap(tester, find.text(l10n.actionCancel));
        expect(find.text(l10n.panicErasesConfirm), findsNothing);
        expect(core.commands, isEmpty);

        await _tap(tester, find.text(l10n.panicErases));
        await _tap(tester, find.text(l10n.panicErasesEnable));
        expect(core.commands, <String>['set false true false 5']);
        await _emit(
          tester,
          core,
          const LockPrefsChanged(LockPrefs(panicErases: true)),
        );
        // Вимкнути можна одразу.
        await _tap(tester, find.text(l10n.panicErases));
        expect(core.commands.last, 'set false false false 5');
      });

      testWidgets('each weak spot has its own warning', (
        WidgetTester tester,
      ) async {
        final _Core core = await _show(
          tester,
          const SessionScreen(eraseAfterLost: true),
          locale: locale,
        );
        await _tap(tester, find.text(l10n.securityOpen(1)));
        expect(byAppIcon(AppIcon.report), findsOneWidget);
        await _emit(
          tester,
          core,
          WarningsChanged(SecurityWarning.values.toSet()),
        );
        final Set<String> texts = <String>{
          l10n.warningWeakerMemory,
          l10n.warningSharedParent,
          l10n.warningWeakerSandbox,
          l10n.warningLockUnseen,
          l10n.warningSleepUnheld,
          l10n.warningKeepsOld,
          l10n.warningSecretsLost,
          l10n.warningEraseAfterLost,
        };
        for (final String text in texts) {
          expect(find.text(text), findsOneWidget);
        }
        // Тести — теж збірка розробника: про файли й чип — одним рядком (AUDIT.md D180).
        expect(find.text(l10n.warningReplaceable), findsNothing);
        expect(find.text(l10n.warningSoftErase), findsNothing);
        expect(find.text(l10n.securityDevBuild), findsOneWidget);
        expect(texts, hasLength(SecurityWarning.values.length - 1));
        // Справжня каже все.
        final Set<SecurityWarning> all = SecurityWarning.values.toSet();
        expect(SecurityWarning.shown(all, isDevBuild: false), all);
      });

      testWidgets('login by phone, code and cloud password', (
        WidgetTester tester,
      ) async {
        final _Core core = await _show(
          tester,
          const SessionScreen(),
          locale: locale,
        );
        await _emit(tester, core, const LoginPhone());
        // Умови Telegram API: на вступі сказано, що застосунок неофіційний.
        expect(find.text(l10n.loginIntro), findsOneWidget);
        expect(_enabled(tester), isFalse);
        await tester.enterText(_field(0), '+380 00');
        await tester.pump();
        expect(core.activity, greaterThan(0));
        await _tap(tester, _button);
        expect(core.commands, <String>['phone +380 00']);
        expect(_enabled(tester), isFalse, reason: 'no answer yet');

        await _emit(tester, core, const LoginPhone());
        await _emit(
          tester,
          core,
          const LoginRefused(LoginFailure.tooMany, wait: Duration(hours: 2)),
        );
        expect(find.text(l10n.lockWait('2:00:00')), findsOneWidget);
        expect(_enabled(tester), isFalse);
        core.commands.clear();

        await _emit(
          tester,
          core,
          const LoginCode(via: CodeVia.app, resendAfter: Duration(minutes: 1)),
        );
        expect(find.text(l10n.loginCodeApp), findsOneWidget);
        expect(find.text('+380 00'), findsNothing);
        await _tap(tester, find.text(l10n.loginResendIn('1:00')));
        expect(core.commands, isEmpty);
        await tester.enterText(_field(0), '12345');
        await tester.testTextInput.receiveAction(TextInputAction.done);
        await tester.pump();
        expect(core.commands, <String>['code 12345']);
        await _emit(tester, core, const LoginRefused(LoginFailure.code));
        expect(find.text(l10n.loginFailedCode), findsOneWidget);
        expect(find.text('12345'), findsNothing);

        await _emit(tester, core, const LoginCode(via: CodeVia.sms));
        expect(find.text(l10n.loginCodeSms), findsOneWidget);
        expect(find.text(l10n.loginResend), findsNothing);

        await _emit(tester, core, const LoginPassword(hint: 'кіт'));
        expect(find.text(l10n.loginPasswordHint('кіт')), findsOneWidget);
        expect(tester.widget<TextField>(_field(0)).obscureText, isTrue);
        await tester.enterText(_field(0), _password);
        await tester.pump();
        core.commands.clear();
        await _tap(tester, _button);
        expect(core.commands, <String>['cloud $_password']);
        expect(find.text(_password), findsNothing);
        // Поки сервер думає, можна передумати.
        await _tap(tester, find.text(l10n.actionBack));
        expect(core.commands.last, 'back');

        await _emit(tester, core, const AccountChanged('Оля'));
        await _emit(tester, core, const LinkChanged(LinkState.online));
        // Головний екран — чати; акаунт — у меню.
        expect(find.byType(ChatListView), findsOneWidget);
        await openMenu(tester, l10n);
        expect(find.text(l10n.linkOnline), findsOneWidget);
        expect(find.text('Оля'), findsOneWidget);
        await _tap(tester, find.text(l10n.accountOpen(0)));
        expect(find.text(l10n.menuOpen), findsNothing);
        expect(find.text('Оля'), findsOneWidget);
        await _tap(tester, find.text(l10n.actionBack));
        expect(find.byType(ChatListView), findsOneWidget);
      });

      testWidgets('login by a QR code', (WidgetTester tester) async {
        final _Core core = await _show(
          tester,
          const SessionScreen(),
          locale: locale,
        );
        await _emit(tester, core, const LoginPhone());
        await _tap(tester, find.text(l10n.loginByQr));
        expect(core.commands, <String>['qr']);
        await _emit(
          tester,
          core,
          LoginQr(side: 21, modules: Uint8List(56)..[0] = 0xFF),
        );
        expect(find.bySemanticsLabel(l10n.loginQrLabel), findsOneWidget);
        await _tap(tester, find.text(l10n.actionBack));
        expect(core.commands.last, 'back');
      });

      testWidgets('logging out needs a second consent', (
        WidgetTester tester,
      ) async {
        final _Core core = await _show(
          tester,
          const SessionScreen(),
          locale: locale,
        );
        await _emit(tester, core, const AccountChanged('Оля'));
        await openPage(tester, l10n, l10n.accountOpen(0));
        await _tap(tester, find.text(l10n.accountLogOut));
        expect(core.commands, isEmpty);
        await _tap(tester, find.text(l10n.accountLogOut));
        expect(core.commands, <String>['log out']);
        await _emit(tester, core, const LoginRefused(LoginFailure.offline));
        expect(find.text(l10n.loginFailedOffline), findsOneWidget);
        expect(find.text('Оля'), findsOneWidget);
        await _emit(tester, core, const LoginPhone());
        expect(find.text('Оля'), findsNothing);
      });

      testWidgets('lock, security and failed attempts stay within reach', (
        WidgetTester tester,
      ) async {
        final _Core core = await _show(
          tester,
          const SessionScreen(failedAttempts: 3),
          locale: locale,
        );
        await _emit(tester, core, const AccountChanged('Оля'));
        expect(find.text(l10n.sessionFailedAttempts(3)), findsOneWidget);
        await _tap(tester, find.byTooltip(l10n.actionClose));
        expect(find.text(l10n.sessionFailedAttempts(3)), findsNothing);
        await openPage(tester, l10n, l10n.securityOpen(0));
        expect(find.text(l10n.securityTitle), findsOneWidget);
        // Примітка про метод вводу — для кожного, а не попередження.
        expect(find.text(l10n.securityInputMethod), findsOneWidget);
        expect(byAppIcon(AppIcon.report), findsNothing);
        await _tap(tester, find.text(l10n.actionBack));
        await _tap(tester, find.byTooltip(l10n.sessionLock));
        expect(core.commands, <String>['lock']);
      });

      testWidgets('each code and each login failure has its own text', (
        WidgetTester tester,
      ) async {
        final _Core core = await _show(
          tester,
          const SessionScreen(),
          locale: locale,
        );
        final List<String> where = <String>[
          l10n.loginCodeApp,
          l10n.loginCodeSms,
          l10n.loginCodeCall,
          l10n.loginCodeMissedCall(5, 'x'),
          l10n.loginCodeEmail('x'),
          l10n.loginCodeFragment,
          l10n.loginCodeWords,
        ];
        expect(where.toSet(), hasLength(CodeVia.values.length));
        for (final CodeVia via in CodeVia.values) {
          await _emit(tester, core, LoginCode(via: via, digits: 5, hint: 'x'));
          expect(find.text(where[via.index]), findsOneWidget);
        }
        final List<String> why = <String>[
          l10n.loginFailedPhone,
          l10n.loginFailedBanned,
          l10n.loginFailedCode,
          l10n.loginFailedCodeExpired,
          l10n.loginFailedPassword,
          l10n.loginFailedTooMany,
          l10n.loginFailedNoAccount,
          l10n.loginFailedOfficialOnly,
          l10n.loginFailedOffline,
          l10n.loginFailedSignedOut,
          l10n.loginFailedNoApiId,
          l10n.loginFailedOther,
        ];
        expect(why.toSet(), hasLength(LoginFailure.values.length));
        for (final LoginFailure reason in LoginFailure.values) {
          await _emit(tester, core, LoginRefused(reason));
          expect(find.text(why[reason.index]), findsOneWidget);
        }
      });

      testWidgets('only a dead vault can be thrown away, after a consent', (
        WidgetTester tester,
      ) async {
        final _Core core = await _show(
          tester,
          const LockScreen(notErased: true),
          locale: locale,
        );
        expect(find.text(l10n.lockNotErased), findsOneWidget);
        expect(find.text(l10n.lockStartOver), findsNothing);
        await _emit(tester, core, const LockScreen(dead: true));
        expect(find.text(l10n.lockNotErased), findsNothing);
        await _tap(tester, find.text(l10n.lockStartOver));
        expect(core.commands, isEmpty);
        expect(find.text(l10n.lockStartOverConfirm), findsOneWidget);
        await _tap(tester, find.text(l10n.lockStartOver));
        expect(core.commands, <String>['start over']);
        await _emit(
          tester,
          core,
          const SetupScreen(
            gibLevels: <int>[2],
            suggestedGib: 2,
            minPasswordChars: 12,
            headerLeft: true,
          ),
        );
        expect(find.text(l10n.setupHeaderLeft), findsOneWidget);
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
        await _emit(
          tester,
          core,
          const ChipChanged(minPasswordChars: 8, places: 3),
        );
        await _emit(tester, core, const SetupFailed(SetupFailure.chipFull));
        await _tap(tester, find.text(l10n.setupChipFree));
        expect(find.text(l10n.setupChipFreeConfirm(3)), findsOneWidget);
        await _emit(tester, core, const LockScreen(wait: Duration(hours: 1)));
        await _emit(tester, core, const UnlockFailed(UnlockFailure.chipGone));
        await _emit(tester, core, const UnlockFailed(UnlockFailure.newer));
        await _emit(tester, core, const LockScreen(dead: true));
        await _tap(tester, find.text(l10n.lockStartOver));
        await _emit(
          tester,
          core,
          SessionScreen(
            failedAttempts: 1234567,
            eraseAfterLost: true,
            warnings: SecurityWarning.values.toSet(),
          ),
        );
        for (final CoreEvent event in <CoreEvent>[
          const LoginPhone(),
          const LoginRefused(LoginFailure.officialOnly),
          LoginQr(side: 57, modules: Uint8List(407)),
          LoginCode(
            via: CodeVia.words,
            resendAfter: const Duration(hours: 9),
            hint: 'щ' * 60,
          ),
          LoginPassword(hint: 'щ' * 60),
          AccountChanged('щ' * 60),
        ]) {
          await _emit(tester, core, event);
        }
        await openPage(tester, l10n, l10n.accountOpen(0));
        await _tap(tester, find.text(l10n.accountLogOut));
        final int warnings =
            SecurityWarning.shown(SecurityWarning.values.toSet()).length + 1;
        await tester.ensureVisible(find.text(l10n.securityOpen(warnings)));
        await _tap(tester, find.text(l10n.securityOpen(warnings)));
        await _tap(tester, find.text(l10n.panicErases));
        expect(find.text(l10n.panicErasesConfirm), findsOneWidget);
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

  testWidgets('leaving the window is told once', (WidgetTester tester) async {
    void state(AppLifecycleState state) =>
        tester.binding.handleAppLifecycleStateChanged(state);
    Future<void> settle() => tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 550)),
    );
    addTearDown(() => state(AppLifecycleState.resumed));

    // Нове вікно: композитор дає фокус, на мить забирає й дає знову.
    state(AppLifecycleState.resumed);
    final _Core core = await _show(tester, const SessionScreen());
    state(AppLifecycleState.inactive);
    await settle();
    state(AppLifecycleState.hidden);
    state(AppLifecycleState.inactive);
    expect(core.blurs, 0);

    state(AppLifecycleState.resumed);
    await settle();
    state(AppLifecycleState.inactive);
    state(AppLifecycleState.hidden);
    expect(core.blurs, 1);
    // Далі втрата — будь-яка, навіть миттєва.
    state(AppLifecycleState.inactive);
    state(AppLifecycleState.resumed);
    state(AppLifecycleState.inactive);
    expect(core.blurs, 2);
  });

  // Після системного діалогу файлів ядро чекає на це п'ять секунд, а далі блокує.
  testWidgets('coming back to the window is told once', (
    WidgetTester tester,
  ) async {
    void state(AppLifecycleState state) =>
        tester.binding.handleAppLifecycleStateChanged(state);
    addTearDown(() => state(AppLifecycleState.resumed));
    state(AppLifecycleState.resumed);
    final _Core core = await _show(tester, const SessionScreen());
    expect(core.returns, 0);
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 550)),
    );
    state(AppLifecycleState.inactive);
    state(AppLifecycleState.hidden);
    expect((core.blurs, core.returns), (1, 0));
    state(AppLifecycleState.inactive);
    expect(core.returns, 0, reason: 'still somewhere else');
    state(AppLifecycleState.resumed);
    expect((core.blurs, core.returns), (1, 1));

    await _emit(tester, core, const LockScreen());
    state(AppLifecycleState.inactive);
    state(AppLifecycleState.resumed);
    expect(core.returns, 1, reason: 'nothing is open');
  });

  testWidgets('a session that never gets focus counts as left', (
    WidgetTester tester,
  ) async {
    void state(AppLifecycleState state) =>
        tester.binding.handleAppLifecycleStateChanged(state);
    addTearDown(() => state(AppLifecycleState.resumed));
    state(AppLifecycleState.inactive);
    final _Core core = await _show(tester, const LockScreen());
    await tester.pump(const Duration(seconds: 6));
    expect(core.blurs, 0, reason: 'nothing is open');
    await _emit(tester, core, const SessionScreen());
    await tester.pump(const Duration(seconds: 4));
    expect(core.blurs, 0);
    await tester.pump(const Duration(seconds: 1));
    expect(core.blurs, 1);

    state(AppLifecycleState.resumed);
    // Не const: ядро прислало інший екран, а не той самий.
    // ignore: prefer_const_constructors
    await _emit(tester, core, SessionScreen());
    await tester.pump(const Duration(seconds: 6));
    expect(core.blurs, 1, reason: 'the window is focused');
  });

  testWidgets('a window that starts focused can lose focus too', (
    WidgetTester tester,
  ) async {
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
    final _Core core = await _show(tester, const SessionScreen());
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 550)),
    );
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
    addTearDown(
      () => tester.binding.handleAppLifecycleStateChanged(
        AppLifecycleState.resumed,
      ),
    );
    expect(core.blurs, 1);
  });

  testWidgets('the core hears about actions, but not about a stuck key', (
    WidgetTester tester,
  ) async {
    final _Core core = await _show(tester, const SessionScreen());
    Future<void> second() => tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 1050)),
    );
    expect(core.activity, 0);
    await simulateKeyDownEvent(LogicalKeyboardKey.keyA);
    expect(core.activity, 1);
    await second();
    await simulateKeyRepeatEvent(LogicalKeyboardKey.keyA);
    expect(core.activity, 1, reason: 'something lies on the key');
    await simulateKeyUpEvent(LogicalKeyboardKey.keyA);
    await tester.tapAt(const Offset(5, 5));
    expect(core.activity, 2, reason: 'at most once a second');
    await second();
    await tester.tapAt(const Offset(5, 5));
    expect(core.activity, 3);

    await _emit(tester, core, const LockScreen());
    await second();
    await tester.tapAt(const Offset(5, 5));
    expect(core.activity, 3, reason: 'nothing is open');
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
