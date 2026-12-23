import 'package:flutter_test/flutter_test.dart';
import 'package:kilogram/src/design/generated.dart';
import 'package:kilogram/src/design/look.dart';
import 'package:kilogram/src/design/parts/app_icon.dart';
import 'package:kilogram/src/l10n/generated/app_localizations.dart';
import 'package:material_ui/material_ui.dart';

/// Застосунок довкола одного віджета: з виглядом, як у справжньому.
Widget lookApp({required Widget home, Look? look}) => MaterialApp(
  theme: Look.safe.light.theme,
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
