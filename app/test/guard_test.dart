import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/app.dart';
import 'package:kilogram/src/core/core_client.dart';
import 'package:kilogram/src/dev/fake_core_client.dart';
import 'package:kilogram/src/l10n/generated/app_localizations.dart';
import 'package:kilogram/src/screens/security_view.dart';
import 'package:material_ui/material_ui.dart';

import 'support.dart';

const String _password = 'correct horse battery';
const String _fresh = 'another long password';

/// Фейк, що записує команди екрана безпеки: відповіді шле тест.
class _Core extends FakeCoreClient {
  _Core() : super(first: const SessionScreen());

  final List<String> commands = <String>[];

  @override
  void showChats({
    required int first,
    required int count,
    ChatPlace place = ChatPlace.all,
  }) {}

  @override
  void changePassword({required String current, required String fresh}) =>
      commands.add('change $current > $fresh');

  @override
  void addDuress({
    required String current,
    required String fresh,
    required bool logOut,
    required bool endOthers,
  }) => commands.add('duress $logOut $endOthers $current > $fresh');

  @override
  void removeDuress({required String current}) =>
      commands.add('no duress $current');

  @override
  void createHidden({required String current, required String fresh}) =>
      commands.add('hidden $current > $fresh');

  @override
  void setEraseAfter(int times, {String current = ''}) =>
      commands.add('erase $times $current'.trim());

  @override
  void leavePassword() => commands.add('left');

  @override
  void showDevices() => commands.add('devices');

  @override
  void endDevice(int id) => commands.add('end $id');

  @override
  void endOtherDevices() => commands.add('end others');

  @override
  void confirmDevice(int id) => commands.add('confirm $id');

  @override
  void remindLater() => commands.add('later');
}

const Device _here = Device(id: 0, current: true, name: 'Kilogram', app: 'K 1');
const Device _phone = Device(
  id: 7,
  name: 'Pixel',
  app: 'Telegram 12',
  place: 'Kyiv',
  address: '192.0.2.7',
  seen: 1,
);
const Device _stranger = Device(id: 9, unconfirmed: true, name: 'Nokia');

Finder _field(int index) => find.byType(TextField).at(index);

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

/// Щойно відкритий профіль.
Future<_Core> _start(WidgetTester tester, AppLocalizations l10n) async {
  tester.platformDispatcher.localesTestValue = <Locale>[
    Locale(l10n.localeName),
  ];
  addTearDown(tester.platformDispatcher.clearLocalesTestValue);
  final _Core core = _Core();
  await tester.pumpWidget(KilogramApp(core: core));
  await tester.pump();
  await tester.pump();
  return core;
}

/// Профіль із відкритим екраном безпеки.
Future<_Core> _security(
  WidgetTester tester,
  AppLocalizations l10n, {
  bool account = false,
}) async {
  final _Core core = await _start(tester, l10n);
  if (account) {
    await _emit(tester, core, const AccountChanged('Оля'));
    await openPage(tester, l10n, l10n.securityOpen(0));
  } else {
    await _tap(tester, find.text(l10n.securityOpen(0)));
  }
  return core;
}

FilledButton _submit(WidgetTester tester, String label) =>
    tester.widget<FilledButton>(find.widgetWithText(FilledButton, label));

void main() {
  for (final String locale in <String>['en', 'uk', 'ru']) {
    final AppLocalizations l10n = lookupAppLocalizations(Locale(locale));

    group(locale, () {
      testWidgets('the password changes only with the current one', (
        WidgetTester tester,
      ) async {
        final _Core core = await _security(tester, l10n);
        await _tap(tester, find.text(l10n.changePasswordTitle));
        final Finder button = find.widgetWithText(
          FilledButton,
          l10n.changePasswordTitle,
        );
        await tester.enterText(_field(1), _fresh);
        await tester.enterText(_field(2), _fresh);
        await tester.pump();
        expect(_submit(tester, l10n.changePasswordTitle).onPressed, isNull);
        await tester.enterText(_field(0), 'wrong');
        await tester.pump();
        await _tap(tester, button);
        expect(core.commands, <String>['change wrong > $_fresh']);
        // Паролі не лишаються в полях, а вийти, не дочекавшись відповіді, не можна.
        for (int field = 0; field < 3; field++) {
          expect(
            tester.widget<TextField>(_field(field)).controller!.text,
            isEmpty,
          );
        }
        expect(
          tester.widget<OutlinedButton>(find.byType(OutlinedButton)).onPressed,
          isNull,
        );

        await _emit(
          tester,
          core,
          const GuardRefused(GuardFailure.wrongPassword),
        );
        expect(find.text(l10n.guardFailedPassword), findsOneWidget);
        await _emit(
          tester,
          core,
          const GuardRefused(
            GuardFailure.tooEarly,
            wait: Duration(seconds: 30),
          ),
        );
        expect(find.text(l10n.lockWait('0:30')), findsOneWidget);

        await _emit(
          tester,
          core,
          const GuardSucceeded(GuardDeed.passwordChanged, oldLeft: true),
        );
        expect(find.text(l10n.changePasswordDone), findsOneWidget);
        expect(find.text(l10n.guardOldLeft), findsOneWidget);
        // Процес тут один, а насправді ядро вже замінило б його.
        expect(core.commands.last, 'left');
        await _tap(tester, find.text(l10n.actionBack));
        // Наступний екран чужої відповіді не показує.
        await _tap(tester, find.text(l10n.hiddenTitle));
        expect(find.text(l10n.changePasswordDone), findsNothing);
      });

      testWidgets(
        'duress passwords are added one by one and removed together',
        (WidgetTester tester) async {
          final _Core core = await _security(tester, l10n);
          await _tap(tester, find.text(l10n.duressTitle));
          expect(find.text(l10n.duressReserveFirst), findsOneWidget);
          expect(find.text(l10n.duressSamePassword), findsOneWidget);
          await _tap(tester, find.text(l10n.duressLogOut));
          await tester.enterText(_field(0), _password);
          await tester.enterText(_field(1), _fresh);
          await tester.enterText(_field(2), _fresh);
          await tester.pump();
          await _tap(tester, find.widgetWithText(FilledButton, l10n.duressAdd));
          expect(core.commands, <String>[
            'duress true false $_password > $_fresh',
          ]);
          // Відмова виборів не скидає.
          await _emit(
            tester,
            core,
            const GuardRefused(GuardFailure.wrongPassword),
          );
          expect(
            tester
                .widgetList<SwitchListTile>(find.byType(SwitchListTile))
                .map((SwitchListTile tile) => tile.value),
            <bool>[true, false],
          );
          await _emit(
            tester,
            core,
            const GuardSucceeded(GuardDeed.duressAdded),
          );
          expect(find.text(l10n.duressAdded), findsOneWidget);
          await _tap(tester, find.text(l10n.actionBack));

          core.commands.clear();
          await _tap(tester, find.text(l10n.duressTitle));
          await _tap(tester, find.text(l10n.duressRemove));
          await tester.enterText(_field(0), _password);
          await tester.pump();
          await _tap(tester, find.text(l10n.duressRemoveSubmit));
          expect(core.commands, <String>['no duress $_password']);
          await _emit(
            tester,
            core,
            const GuardRefused(GuardFailure.unavailable),
          );
          expect(find.text(l10n.guardFailedUnavailable), findsOneWidget);
        },
      );

      testWidgets('a hidden profile is created and never mentioned again', (
        WidgetTester tester,
      ) async {
        final _Core core = await _security(tester, l10n);
        final Iterable<String?> before = _texts(tester);
        await _tap(tester, find.text(l10n.hiddenTitle));
        expect(find.text(l10n.hiddenReplaces), findsOneWidget);
        await tester.enterText(_field(0), _password);
        await tester.enterText(_field(1), _fresh);
        await tester.enterText(_field(2), _fresh);
        await tester.pump();
        await _tap(
          tester,
          find.widgetWithText(FilledButton, l10n.hiddenCreate),
        );
        expect(core.commands, <String>['hidden $_password > $_fresh']);
        await _emit(
          tester,
          core,
          const GuardSucceeded(GuardDeed.hiddenCreated),
        );
        expect(find.text(l10n.hiddenCreated), findsOneWidget);
        await _tap(tester, find.text(l10n.actionBack));
        expect(_texts(tester), before);
      });

      testWidgets('erasing after failures asks twice', (
        WidgetTester tester,
      ) async {
        final _Core core = await _security(tester, l10n);
        final Finder ten = find.widgetWithText(ChoiceChip, '10');
        await _tap(tester, ten);
        expect(core.commands, isEmpty);
        expect(find.text(l10n.eraseAfterConfirm(10)), findsNothing);
        await _emit(tester, core, const EraseAfterChanged(0));
        await _tap(tester, ten);
        expect(core.commands, isEmpty);
        expect(find.text(l10n.eraseAfterConfirm(10)), findsOneWidget);
        await _tap(tester, find.text(l10n.panicErasesEnable));
        expect(core.commands, <String>['erase 10']);
        await _emit(tester, core, const EraseAfterChanged(10));
        expect(tester.widget<ChoiceChip>(ten).selected, isTrue);
        // Посилити можна одразу, а послабити — лише з паролем (AUDIT.md S165).
        await _tap(tester, find.widgetWithText(ChoiceChip, '5'));
        await _tap(tester, find.text(l10n.panicErasesEnable));
        expect(core.commands.last, 'erase 5');
        await _emit(tester, core, const EraseAfterChanged(5));
        for (final int times in <int>[20, 0]) {
          core.commands.clear();
          await _tap(tester, find.text(l10n.eraseAfterTimes(times)));
          expect(core.commands, isEmpty);
          expect(find.text(l10n.eraseAfterWeakerIntro(times)), findsOneWidget);
          await tester.enterText(_field(0), _password);
          await tester.pump();
          await _tap(
            tester,
            find.widgetWithText(FilledButton, l10n.eraseAfterWeaker),
          );
          expect(core.commands, <String>['erase $times $_password']);
          await _emit(
            tester,
            core,
            const GuardSucceeded(GuardDeed.limitChanged),
          );
          expect(find.text(l10n.eraseAfterWeakerDone), findsOneWidget);
          await _tap(tester, find.text(l10n.actionBack));
        }
      });

      testWidgets('a fresh window starts from the answer', (
        WidgetTester tester,
      ) async {
        _Core core = await _start(tester, l10n);
        await _emit(
          tester,
          core,
          const GuardSucceeded(GuardDeed.passwordChanged),
        );
        expect(find.text(l10n.changePasswordDone), findsOneWidget);
        await _tap(tester, find.text(l10n.actionBack));
        expect(find.text(l10n.changePasswordDone), findsNothing);
        await _tap(tester, find.text(l10n.actionBack));
        // Відповідь уже прочитано: наступна новина екрана безпеки не відкриває його знову.
        await _emit(tester, core, const EraseAfterChanged(5));
        expect(find.byType(SecurityView), findsNothing);

        await tester.pumpWidget(const SizedBox());
        core = await _start(tester, l10n);
        await _emit(tester, core, const GuardRefused(GuardFailure.closed));
        expect(find.byType(SecurityView), findsOneWidget);
        await _tap(tester, find.text(l10n.actionBack));

        // Далі — вхід у резервний акаунт, а не екран безпеки.
        await _emit(tester, core, const GuardSucceeded(GuardDeed.reserveReady));
        expect(find.byType(SecurityView), findsNothing);
      });

      testWidgets('the core hears that a typed password was left', (
        WidgetTester tester,
      ) async {
        final _Core core = await _security(tester, l10n);
        await _tap(tester, find.text(l10n.changePasswordTitle));
        await _tap(tester, find.text(l10n.actionBack));
        expect(core.commands, isEmpty);
        await _tap(tester, find.text(l10n.changePasswordTitle));
        await tester.enterText(_field(2), _fresh);
        await tester.enterText(_field(2), '');
        await tester.pump();
        await _tap(tester, find.text(l10n.actionBack));
        expect(core.commands, <String>['left']);
      });

      testWidgets('sessions are listed and ended', (WidgetTester tester) async {
        final _Core core = await _security(tester, l10n, account: true);
        await _tap(tester, find.text(l10n.devicesTitle));
        expect(core.commands, <String>['devices']);
        await _emit(
          tester,
          core,
          const DevicesChanged(<Device>[_here, _phone]),
        );
        expect(find.text(l10n.deviceCurrent), findsOneWidget);
        expect(find.text('Kyiv, 192.0.2.7'), findsOneWidget);
        await _tap(tester, find.text(l10n.deviceEnd));
        expect(find.text(l10n.deviceEndConfirm('Pixel')), findsOneWidget);
        await _tap(tester, find.widgetWithText(FilledButton, l10n.deviceEnd));
        expect(core.commands.last, 'end 7');
        await _emit(tester, core, const DevicesRefused(DeviceFailure.tooFresh));
        expect(find.text(l10n.deviceFailedTooFresh), findsOneWidget);
        await _tap(tester, find.text(l10n.deviceEndOthers));
        await _tap(
          tester,
          find.widgetWithText(FilledButton, l10n.deviceEndOthers),
        );
        expect(core.commands.last, 'end others');
        await _emit(tester, core, const DevicesChanged(<Device>[_here]));
        expect(find.text(l10n.deviceEndOthers), findsNothing);
      });

      testWidgets('a new login and a missing cloud password are told at once', (
        WidgetTester tester,
      ) async {
        final _Core core = await _security(tester, l10n, account: true);
        await _tap(tester, find.text(l10n.actionBack));
        await _emit(
          tester,
          core,
          const DevicesChanged(<Device>[_here, _stranger]),
        );
        expect(find.text(l10n.deviceNewLogin('Nokia')), findsOneWidget);
        await _tap(tester, find.text(l10n.deviceNotMe));
        expect(core.commands.last, 'end 9');
        await _emit(tester, core, const DevicesChanged(<Device>[_here]));
        expect(find.text(l10n.deviceNewLogin('Nokia')), findsNothing);

        await _emit(
          tester,
          core,
          const TwoFactorChanged(missing: true, remind: true),
        );
        // Текст не торкається краю панелі.
        expect(tester.getTopLeft(find.text(l10n.twoFactorMissing)).dx, 12);
        await _tap(tester, find.byTooltip(l10n.twoFactorLater));
        expect(core.commands.last, 'later');
        await _emit(
          tester,
          core,
          const TwoFactorChanged(missing: true, remind: false),
        );
        expect(find.text(l10n.twoFactorMissing), findsNothing);
        // На екрані безпеки про це видно й далі.
        await openPage(tester, l10n, l10n.securityOpen(0));
        expect(find.text(l10n.twoFactorMissing), findsOneWidget);
      });
    });
  }
}

/// Усі тексти на екрані.
List<String?> _texts(WidgetTester tester) => tester
    .widgetList<Text>(find.byType(Text))
    .map((Text text) => text.data)
    .toList();
