import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/core/core_client.dart';
import 'package:kilogram/src/design/generated.dart';
import 'package:kilogram/src/design/look.dart';
import 'package:kilogram/src/design/parts/app_icon.dart';
import 'package:kilogram/src/l10n/generated/app_localizations.dart';
import 'package:material_ui/material_ui.dart';

/// Застосунок довкола одного віджета: з виглядом, як у справжньому.
Widget lookApp({required Widget home, Look? look}) => MaterialApp(
  theme: Look.safe.light.theme,
  // Меню поля називає свої пункти мовою застосунку.
  locale: const Locale('en'),
  localizationsDelegates: AppLocalizations.localizationsDelegates,
  supportedLocales: AppLocalizations.supportedLocales,
  builder: (BuildContext context, Widget? child) =>
      LookScope(look: look ?? Look.safe.light, child: child!),
  home: home,
);

Finder byAppIcon(AppIcon icon) => find.byWidgetPredicate(
  (Widget widget) => widget is AppIconView && widget.icon == icon,
);

/// Відкриває головне меню й чекає, доки воно виїде.
Future<void> openMenu(WidgetTester tester, AppLocalizations l10n) async {
  await tester.tap(find.byTooltip(l10n.menuOpen));
  await tester.pump();
  await tester.pump(const Duration(milliseconds: 300));
}

/// Екран із головного меню.
Future<void> openPage(
  WidgetTester tester,
  AppLocalizations l10n,
  String page,
) async {
  await openMenu(tester, l10n);
  // У малому вікні пункт — нижче краю, доки меню не прокрутити.
  await tester.ensureVisible(find.text(page, skipOffstage: false));
  await tester.pump();
  await tester.tap(find.text(page));
  await tester.pump();
  await tester.pump();
}

/// Пише, що просили в ядра: `pinChat(11, on: true)`.
class HeardTalk extends Heard implements TalkClient {}

class HeardDuty extends Heard implements DutyClient {}

class HeardStudio extends Heard implements StudioClient {}

class HeardAct extends Heard implements ActClient {}

class HeardReach extends Heard implements ReachClient {
  /// Що ядро прочитає з набраного.
  Spot? spot;

  @override
  Spot? readSpot(String text) => spot;
}

class HeardScene extends Heard implements SceneClient {
  @override
  List<int> dressColors(List<int> colors, {Coat? paint, Wall? wall}) => colors;
}

abstract class Heard {
  final List<String> asked = <String>[];
  final List<Invocation> calls = <Invocation>[];

  /// Чи бере ядро те, що може виявитись задовгим.
  bool takes = true;

  @override
  Object? noSuchMethod(Invocation invocation) {
    calls.add(invocation);
    String name(Symbol symbol) =>
        RegExp('"(.*)"').firstMatch(symbol.toString())!.group(1)!;
    final List<String> named = <String>[
      for (final MapEntry<Symbol, Object?> one
          in invocation.namedArguments.entries)
        '${name(one.key)}: ${wordOf(one.value)}',
    ]..sort();
    final String all = <String>[
      ...invocation.positionalArguments.map(wordOf),
      ...named,
    ].join(', ');
    asked.add('${name(invocation.memberName)}($all)');
    return takes;
  }

  static String wordOf(Object? value) => switch (value) {
    ChatPlace(kind: ChatPlaceKind.folder, :final int folder) =>
      'folder $folder',
    ChatPlace(:final ChatPlaceKind kind) => kind.name,
    Enum(:final String name) => name,
    Room(:final int chat, :final int topic) =>
      topic == 0 ? 'room $chat' : 'room $chat/$topic',
    ReactionMark(:final String emoji) => emoji,
    NewPoll(
      :final String question,
      :final List<String> answers,
      :final bool publicVotes,
      :final bool multiple,
      :final int? correct,
    ) =>
      'poll "$question" ${answers.join('/')} $publicVotes $multiple $correct',
    BusinessBot(
      :final int bot,
      :final Set<BotRight> rights,
      :final BotReach reach,
      :final List<NamedChat> chosen,
      :final List<NamedChat> except,
    ) =>
      'bot $bot ${rights.map(wordOf).join('+')} new ${reach.fresh} except ${reach.except} ${chosen.map((NamedChat c) => c.chat)}/${except.map((NamedChat c) => c.chat)}',
    List<Room>() => '[${value.map(wordOf).join(', ')}]',
    Draft(:final String text, :final int topic, :final ReplySpot reply) =>
      'draft $topic $reply "$text"',
    FolderBody(
      :final int id,
      :final String title,
      :final List<FolderChat> chats,
    ) =>
      'body $id "$title" ${<String>[for (final FolderChat chat in chats) '${chat.chat}/${chat.how}'].join(' ')}',
    _ => '$value',
  };

  List<String> take() {
    final List<String> taken = <String>[...asked];
    asked.clear();
    calls.clear();
    return taken;
  }
}

/// Чи просить система обходитись без анімацій.
void moves({required bool on}) =>
    TestWidgetsFlutterBinding.ensureInitialized()
        .platformDispatcher
        .accessibilityFeaturesTestValue = FakeAccessibilityFeatures(
      disableAnimations: !on,
    );
