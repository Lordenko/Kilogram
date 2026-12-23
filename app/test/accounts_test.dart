import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/app.dart';
import 'package:kilogram/src/core/core_client.dart';
import 'package:kilogram/src/design/parts/icon_action.dart';
import 'package:kilogram/src/dev/fake_core_client.dart';
import 'package:kilogram/src/l10n/generated/app_localizations.dart';
import 'package:kilogram/src/screens/chat_view.dart';
import 'package:kilogram/src/screens/security_view.dart';
import 'package:material_ui/material_ui.dart';

import 'support.dart';

/// Фейк, що записує команди про акаунти й чати: відповіді шле тест.
class _Core extends FakeCoreClient {
  _Core() : super(first: const SessionScreen());

  final List<String> commands = <String>[];

  @override
  void showChats({
    required int first,
    required int count,
    ChatPlace place = ChatPlace.all,
  }) => commands.add('chats');

  @override
  void openChat(int chat, {int at = 0}) => commands.add('open $chat');

  @override
  void closeChat() => commands.add('close');

  @override
  void loadHistory(int chat, {required int from, required bool newer}) =>
      commands.add('history $chat');

  @override
  void readChat(int chat, int id) => commands.add('read $chat $id');

  @override
  void switchAccount(int slot) => commands.add('switch $slot');

  @override
  void addAccount() => commands.add('add');

  @override
  void accountArrived() => commands.add('arrived');

  @override
  void enterReserve({required String current}) =>
      commands.add('reserve $current');
}

const AccountRow _olia = AccountRow(slot: 1, name: 'Оля');
const AccountRow _petro = AccountRow(slot: 2, name: 'Петро', unread: 3);
const AccountsChanged _both = AccountsChanged(<AccountRow>[
  _olia,
  _petro,
], shown: 1);
const ChatRow _chat = ChatRow(chat: 5, kind: ChatKind.person, title: 'Друг');
const ChatsChanged _chats = ChatsChanged(
  ChatList(total: 1, rows: <ChatRow>[_chat]),
);

Future<void> _emit(
  WidgetTester tester,
  _Core core,
  List<CoreEvent> events,
) async {
  events.forEach(core.emit);
  await tester.pump();
  await tester.pump();
}

Future<void> _tap(WidgetTester tester, Finder what) async {
  // Поле з фокусом саме прокручує екран, а поки той їде, натискань він не бере.
  await tester.pump();
  await tester.pump(const Duration(seconds: 1));
  await tester.pump(const Duration(seconds: 1));
  await tester.ensureVisible(what);
  await tester.pump();
  await tester.tap(what);
  await tester.pump();
}

/// Профіль із двома акаунтами, на екрані — перший.
Future<_Core> _show(WidgetTester tester, AppLocalizations l10n) async {
  tester.platformDispatcher.localesTestValue = <Locale>[
    Locale(l10n.localeName),
  ];
  addTearDown(tester.platformDispatcher.clearLocalesTestValue);
  final _Core core = _Core();
  await tester.pumpWidget(KilogramApp(core: core));
  await tester.pump();
  await tester.pump();
  await _emit(tester, core, const <CoreEvent>[_both, AccountChanged('Оля')]);
  await _emit(tester, core, const <CoreEvent>[_chats]);
  return core;
}

/// Крапка на кнопці меню: в іншому акаунті є що подивитись.
bool _menuDot(WidgetTester tester, AppLocalizations l10n) => tester
    .widgetList<IconAction>(find.byType(IconAction))
    .singleWhere((IconAction action) => action.tip == l10n.menuOpen)
    .dot;

void main() {
  for (final String locale in <String>['en', 'uk', 'ru']) {
    final AppLocalizations l10n = lookupAppLocalizations(Locale(locale));

    group(locale, () {
      testWidgets('another account replaces everything on the screen', (
        WidgetTester tester,
      ) async {
        final _Core core = await _show(tester, l10n);
        expect(find.text('Друг'), findsOneWidget);
        await openPage(tester, l10n, l10n.accountOpen(3));
        core.commands.clear();
        await _tap(tester, find.text('Петро'));
        expect(core.commands, <String>['close', 'switch 2']);
        // Доки ядро не відповіло, чати ще старого акаунта.
        await _emit(tester, core, const <CoreEvent>[
          AccountChanged('Оля'),
          _chats,
        ]);
        expect(find.text('Друг'), findsNothing);
        expect(core.commands, hasLength(2));
        await _emit(tester, core, const <CoreEvent>[
          AccountSwitched(),
          AccountsChanged(<AccountRow>[_olia, _petro], shown: 2),
          AccountChanged('Петро'),
        ]);
        await tester.pump();
        // Про чати — лише після відповіді: раніше ядро їх не слухає.
        expect(core.commands.sublist(2), <String>['arrived', 'chats']);
        expect(find.text('Друг'), findsNothing);
        expect(_menuDot(tester, l10n), isFalse);
        await _emit(tester, core, const <CoreEvent>[_chats]);
        expect(find.text('Друг'), findsOneWidget);
      });

      testWidgets('an account lost behind the back gets nothing of the old', (
        WidgetTester tester,
      ) async {
        final _Core core = await _show(tester, l10n);
        await _tap(tester, find.text('Друг'));
        expect(find.byType(ChatView), findsOneWidget);
        await _emit(tester, core, const <CoreEvent>[
          HistoryLoaded(
            History(
              chat: 5,
              part: HistoryPart.opened,
              end: true,
              messages: <Message>[Message(id: 9, date: 1, text: 'привіт')],
            ),
          ),
        ]);
        core.commands.clear();
        await _emit(tester, core, const <CoreEvent>[
          AccountSwitched(),
          AccountsChanged(<AccountRow>[_petro], shown: 2),
          AccountChanged('Петро'),
          AccountNotice(AccountTrouble.lost, name: 'Оля'),
        ]);
        await tester.pump();
        expect(find.byType(ChatView), findsNothing);
        // Прочитане наостанок — ще до відповіді, тож новому акаунту воно не дістанеться.
        final int arrived = core.commands.indexOf('arrived');
        expect(arrived, isNot(-1));
        expect(
          core.commands.skip(arrived + 1).where((String c) => c != 'chats'),
          isEmpty,
        );
        expect(find.text(l10n.accountLost('Оля')), findsOneWidget);
        await _tap(tester, find.byTooltip(l10n.actionClose));
        expect(find.text(l10n.accountLost('Оля')), findsNothing);
      });

      testWidgets('a login can be left for an account that is there', (
        WidgetTester tester,
      ) async {
        final _Core core = await _show(tester, l10n);
        await openPage(tester, l10n, l10n.accountOpen(3));
        await _tap(tester, find.text(l10n.accountAdd));
        expect(core.commands.last, 'add');
        await _emit(tester, core, const <CoreEvent>[
          AccountSwitched(),
          AccountsChanged(
            <AccountRow>[_olia, _petro],
            shown: 3,
            entering: Entering.own,
          ),
          LoginPhone(),
        ]);
        expect(find.text(l10n.accountAdd), findsNothing);
        expect(find.text(l10n.accountNewSession), findsOneWidget);
        await _tap(tester, find.text('Оля'));
        expect(core.commands.last, 'switch 1');
        await _emit(tester, core, const <CoreEvent>[
          AccountSwitched(),
          _both,
          AccountChanged('Оля'),
          AccountNotice(AccountTrouble.same),
        ]);
        await tester.pump();
        expect(find.text(l10n.accountSame), findsOneWidget);
        expect(_menuDot(tester, l10n), isTrue);
      });

      testWidgets('a full profile says why nothing more can be added', (
        WidgetTester tester,
      ) async {
        final _Core core = await _show(tester, l10n);
        await _emit(tester, core, const <CoreEvent>[
          AccountsChanged(
            <AccountRow>[
              _olia,
              _petro,
              AccountRow(slot: 3, name: 'Ірина', unread: 2, alert: true),
            ],
            shown: 1,
            full: true,
          ),
        ]);
        expect(_menuDot(tester, l10n), isTrue);
        await openPage(tester, l10n, l10n.accountOpen(5));
        expect(find.text(l10n.accountFull), findsOneWidget);
        expect(find.text(l10n.accountAlert), findsOneWidget);
        expect(
          find.bySemanticsLabel(RegExp(RegExp.escape(l10n.accountUnread(2)))),
          findsOneWidget,
        );
        core.commands.clear();
        await _tap(tester, find.text(l10n.accountAdd));
        expect(core.commands, isEmpty);
      });

      testWidgets('accounts fit a small window', (WidgetTester tester) async {
        tester.view.devicePixelRatio = 1;
        tester.view.physicalSize = const Size(320, 240);
        tester.platformDispatcher.textScaleFactorTestValue = 2;
        addTearDown(tester.view.reset);
        addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
        final _Core core = await _show(tester, l10n);
        final String long = 'щ' * 60;
        final List<AccountRow> rows = <AccountRow>[
          for (int slot = 1; slot <= 7; slot++)
            AccountRow(slot: slot, name: long, unread: 12345, alert: true),
        ];
        await _emit(tester, core, <CoreEvent>[
          AccountsChanged(rows, shown: 1, full: true),
          AccountNotice(AccountTrouble.lost, name: long),
        ]);
        await openPage(tester, l10n, l10n.accountOpen(12345 * 6));
        expect(find.text(l10n.accountFull), findsOneWidget);
        await _emit(tester, core, <CoreEvent>[
          const AccountSwitched(),
          AccountsChanged(rows, shown: 8, entering: Entering.reserve),
          const LoginPhone(),
        ]);
        expect(find.text(l10n.reserveEnter), findsOneWidget);
      });

      testWidgets('a fresh window knows which account is entered', (
        WidgetTester tester,
      ) async {
        tester.platformDispatcher.localesTestValue = <Locale>[
          Locale(l10n.localeName),
        ];
        addTearDown(tester.platformDispatcher.clearLocalesTestValue);
        final _Core core = _Core();
        await tester.pumpWidget(KilogramApp(core: core));
        // Усе це приходить разом, до першого кадру з екраном.
        const <CoreEvent>[
          SessionScreen(),
          GuardSucceeded(GuardDeed.reserveReady),
          AccountsChanged(
            <AccountRow>[_olia],
            shown: 3,
            entering: Entering.reserve,
          ),
          LoginPhone(),
        ].forEach(core.emit);
        await tester.pump();
        await tester.pump();
        expect(find.text(l10n.reserveEnter), findsOneWidget);
        // Увійшли — просити ввійти більше нема чого, і на екрані безпеки теж.
        await _emit(tester, core, const <CoreEvent>[
          AccountsChanged(<AccountRow>[
            _olia,
            AccountRow(slot: 3, name: 'Запасна'),
          ], shown: 3),
          AccountChanged('Запасна'),
          ReserveChanged('Запасна'),
          _chats,
        ]);
        await openPage(tester, l10n, l10n.securityOpen(0));
        expect(find.text(l10n.reserveEnter), findsNothing);
        expect(find.text(l10n.changePasswordTitle), findsOneWidget);
      });

      testWidgets('the reserve account is entered from the security screen', (
        WidgetTester tester,
      ) async {
        final _Core core = await _show(tester, l10n);
        await openPage(tester, l10n, l10n.securityOpen(0));
        await _tap(tester, find.text(l10n.reserveTitle));
        await tester.enterText(find.byType(TextField), 'correct horse');
        await tester.pump();
        await _tap(tester, find.text(l10n.reserveSubmit));
        expect(core.commands.last, 'reserve correct horse');
        await _emit(tester, core, const <CoreEvent>[
          GuardSucceeded(GuardDeed.reserveReady),
          AccountSwitched(),
          AccountsChanged(
            <AccountRow>[_olia, _petro],
            shown: 3,
            entering: Entering.reserve,
          ),
          LoginPhone(),
        ]);
        // Вхід іде під екраном безпеки, тож той зачиняється сам.
        expect(find.byType(SecurityView), findsNothing);
        expect(find.text(l10n.reserveEnter), findsOneWidget);
        expect(find.text(l10n.loginByQr), findsOneWidget);
        await _emit(tester, core, const <CoreEvent>[
          AccountsChanged(<AccountRow>[
            _olia,
            _petro,
            AccountRow(slot: 3, name: 'Запасна'),
          ], shown: 3),
          AccountChanged('Запасна'),
          ReserveChanged('Запасна'),
        ]);
        await openPage(tester, l10n, l10n.securityOpen(0));
        await _tap(tester, find.text(l10n.reserveTitle));
        expect(find.text(l10n.reserveIs('Запасна')), findsOneWidget);
        expect(find.byType(TextField), findsNothing);
      });
    });
  }
}
