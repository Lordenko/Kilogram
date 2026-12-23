import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/app.dart';
import 'package:kilogram/src/core/core_client.dart';
import 'package:kilogram/src/dev/fake_core_client.dart';
import 'package:kilogram/src/l10n/generated/app_localizations.dart';
import 'package:kilogram/src/l10n/generated/app_localizations_uk.dart';
import 'package:material_ui/material_ui.dart';

import 'support.dart';

/// Фейк, що записує команди про проксі й сповіщення: відповіді шле тест.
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
  void openChat(int chat, {int at = 0}) => commands.add('open $chat');

  @override
  void setProxy(String link) => commands.add('set $link');

  @override
  void useProxy({required bool on}) => commands.add('use $on');

  @override
  void forgetProxy() => commands.add('forget');

  @override
  void setNotify(NotifyMode mode) => commands.add('notify ${mode.name}');

  @override
  void showPrivacy() => commands.add('privacy');

  @override
  void setLastSeen(LastSeen seen) => commands.add('seen ${seen.name}');

  @override
  void hideRead({required bool hide}) => commands.add('hide $hide');
}

const ProxyServer _on = ProxyServer(host: 'proxy.example', port: 443, on: true);
const ProxyServer _off = ProxyServer(
  host: 'proxy.example',
  port: 443,
  on: false,
);

final AppLocalizations _l10n = AppLocalizationsUk();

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

/// Відкритий профіль, у який ще не ввійшли.
Future<_Core> _start(WidgetTester tester) async {
  tester.platformDispatcher.localesTestValue = const <Locale>[Locale('uk')];
  addTearDown(tester.platformDispatcher.clearLocalesTestValue);
  final _Core core = _Core();
  await tester.pumpWidget(KilogramApp(core: core));
  await tester.pump();
  await _emit(tester, core, const LoginPhone());
  return core;
}

void main() {
  testWidgets('a notification opens its chat over any screen', (
    WidgetTester tester,
  ) async {
    final _Core core = await _start(tester);
    await _emit(tester, core, const AccountChanged('Оля'));
    await _emit(
      tester,
      core,
      const ChatsChanged(
        ChatList(
          total: 1,
          rows: <ChatRow>[
            ChatRow(chat: 5, kind: ChatKind.person, title: 'Тарас'),
          ],
        ),
      ),
    );
    await _emit(tester, core, const NotifyChanged(NotifyMode.plain));
    await openPage(tester, _l10n, _l10n.securityTitle);
    expect(find.text(_l10n.notifyTitle), findsOneWidget);
    await _emit(tester, core, const NoteOpened(5));
    expect(find.text(_l10n.notifyTitle), findsNothing);
    expect(core.commands, <String>['open 5']);
    // Рядка про нього у вікні списку може й не бути.
    await _emit(tester, core, const NoteOpened(-7));
    expect(core.commands, <String>['open 5', 'open -7']);
  });

  testWidgets('a proxy is set before the login', (WidgetTester tester) async {
    final _Core core = await _start(tester);
    await _tap(tester, find.text(_l10n.proxyTitle));
    expect(find.byType(SwitchListTile), findsNothing);
    final FilledButton connect = tester.widget(
      find.widgetWithText(FilledButton, _l10n.proxyConnect),
    );
    expect(connect.onPressed, isNull);

    await tester.enterText(find.byType(TextField), ' example.org ');
    await tester.pump();
    await _tap(tester, find.text(_l10n.proxyConnect));
    expect(core.commands, <String>['set example.org']);
    await _emit(
      tester,
      core,
      const ProxyChanged(null, failure: ProxyFailure.link),
    );
    // Набране лишається: виправити його легше, ніж набрати знову.
    expect(find.text(_l10n.proxyBadLink), findsOneWidget);
    expect(find.text(' example.org '), findsOneWidget);

    const String link = 'tg://proxy?server=proxy.example&port=443&secret=00';
    await tester.enterText(find.byType(TextField), link);
    await tester.pump();
    await _tap(tester, find.text(_l10n.proxyConnect));
    expect(find.text(_l10n.proxyBadLink), findsNothing);
    await _emit(tester, core, const ProxyChanged(_on));
    expect(core.commands.last, 'set $link');
    expect(find.text(link), findsNothing);
    expect(find.text('proxy.example, порт 443'), findsOneWidget);
    expect(find.text(_l10n.proxyConnecting), findsOneWidget);
    await _emit(tester, core, const LinkChanged(LinkState.online));
    expect(find.text(_l10n.proxyOnline), findsOneWidget);
  });

  testWidgets('a saved proxy is switched only by the core', (
    WidgetTester tester,
  ) async {
    final _Core core = await _start(tester);
    await _emit(tester, core, const ProxyChanged(_on));
    await _tap(tester, find.text(_l10n.proxyTitle));
    await _tap(tester, find.byType(SwitchListTile));
    expect(core.commands, <String>['use false']);
    SwitchListTile shown() => tester.widget(find.byType(SwitchListTile));
    // Ядро ще не відповіло: показуємо те, що діє, і нового не беремо.
    expect(shown().value, isTrue);
    expect(shown().onChanged, isNull);
    await _emit(tester, core, const ProxyChanged(_off));
    expect(shown().value, isFalse);
    expect(find.text(_l10n.proxyOff), findsOneWidget);

    await _tap(tester, find.text(_l10n.proxyForget));
    await _emit(tester, core, const ProxyChanged(null));
    expect(core.commands.last, 'forget');
    expect(find.byType(SwitchListTile), findsNothing);
    await _tap(tester, find.text(_l10n.actionBack));
    expect(find.text(_l10n.loginTitle), findsOneWidget);
  });

  testWidgets('names in notifications need a second consent', (
    WidgetTester tester,
  ) async {
    final _Core core = await _start(tester);
    await _tap(tester, find.text(_l10n.securityOpen(0)));
    await _tap(tester, find.text(_l10n.notifyTitle));
    NotifyMode? chosen() => tester
        .widget<RadioGroup<NotifyMode>>(find.byType(RadioGroup<NotifyMode>))
        .groupValue;
    // Доки ядро не сказало, що діє, міняти нічого не дає.
    await _tap(tester, find.text(_l10n.notifyOff));
    expect(core.commands, isEmpty);
    await _emit(tester, core, const NotifyChanged(NotifyMode.plain));
    expect(chosen(), NotifyMode.plain);

    await _tap(tester, find.text(_l10n.notifyNames));
    expect(core.commands, isEmpty);
    expect(find.text(_l10n.notifyNamesConfirm), findsOneWidget);
    await _tap(tester, find.text(_l10n.actionCancel));
    expect(chosen(), NotifyMode.plain);
    await _tap(tester, find.text(_l10n.notifyNames));
    await _tap(tester, find.text(_l10n.panicErasesEnable));
    expect(core.commands, <String>['notify names']);
    // Не записалось — показуємо те, що діє.
    await _emit(tester, core, const NotifyChanged(NotifyMode.plain));
    expect(chosen(), NotifyMode.plain);

    await _tap(tester, find.text(_l10n.notifyOff));
    await _emit(tester, core, const NotifyChanged(NotifyMode.off));
    expect(core.commands.last, 'notify off');
    expect(chosen(), NotifyMode.off);
  });

  testWidgets('privacy shows only what the server said', (
    WidgetTester tester,
  ) async {
    final _Core core = await _start(tester);
    // Без акаунта питати нема про кого.
    await _tap(tester, find.text(_l10n.securityOpen(0)));
    expect(find.text(_l10n.privacyTitle), findsNothing);
    await _tap(tester, find.text(_l10n.actionBack));
    await _emit(tester, core, const AccountChanged('Оля'));
    await openPage(tester, _l10n, _l10n.securityTitle);
    await _tap(tester, find.text(_l10n.privacyTitle));
    expect(core.commands, <String>['privacy']);
    expect(find.byType(RadioGroup<LastSeen>), findsNothing);

    LastSeen? chosen() => tester
        .widget<RadioGroup<LastSeen>>(find.byType(RadioGroup<LastSeen>))
        .groupValue;
    bool canHide() =>
        tester
            .widget<SwitchListTile>(
              find.widgetWithText(SwitchListTile, _l10n.privacyHideRead),
            )
            .onChanged !=
        null;
    await _emit(
      tester,
      core,
      const PrivacyChanged(AccountPrivacy(lastSeen: LastSeen.everybody)),
    );
    // Бачать усі: ховати час прочитання нема від кого.
    expect(canHide(), isFalse);
    expect(find.text(_l10n.privacyExceptions), findsNothing);

    await _tap(tester, find.text(_l10n.privacyNobody));
    expect(core.commands.last, 'seen nobody');
    // Поки сервер не відповів, діє старе, а нового прохання не взяти.
    expect(chosen(), LastSeen.everybody);
    await _tap(tester, find.text(_l10n.privacyContacts));
    expect(core.commands.last, 'seen nobody');
    await _emit(
      tester,
      core,
      const PrivacyChanged(
        AccountPrivacy(lastSeen: LastSeen.everybody, hasExceptions: true),
        failure: PrivacyFailure.tooMany,
      ),
    );
    expect(chosen(), LastSeen.everybody);
    expect(find.text(_l10n.privacyTooMany), findsOneWidget);
    expect(find.text(_l10n.privacyExceptions), findsOneWidget);
    expect(canHide(), isTrue);
    await _tap(tester, find.text(_l10n.privacyHideRead));
    expect(core.commands.last, 'hide true');
    expect(find.text(_l10n.privacyTooMany), findsNothing);
  });
}
