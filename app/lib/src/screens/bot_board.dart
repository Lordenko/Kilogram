import 'package:material_ui/material_ui.dart';

import '../chats/chats.dart';
import '../chats/duties.dart';
import '../chats/reaching.dart';
import '../content/keys.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/parts/icon_action.dart';
import '../l10n/generated/app_localizations.dart';

/// Клавіатура бота під полем; `null` — її немає чи згорнуто.
Widget? botBoard(BuildContext context, OpenChat chat, {required double most}) {
  final Reaching reach = chat.reach;
  final BoardChanged? board = reach.board;
  // Разом із панеллю емодзі для розмови не лишилось би місця.
  if (!chat.canWrite || chat.stock || board == null || !reach.isBoardOpen) {
    return null;
  }
  return Semantics(
    container: true,
    explicitChildNodes: true,
    label: AppLocalizations.of(context).reachBoard,
    child: ConstrainedBox(
      constraints: BoxConstraints(maxHeight: most.clamp(_least, _most)),
      child: SingleChildScrollView(
        primary: false,
        padding: const EdgeInsets.fromLTRB(8, 2, 8, 8),
        child: KeyRows(
          key: ValueKey<int>(board.id),
          keys: board.keys,
          id: board.id,
          reach: reach,
          board: true,
          small: board.small,
        ),
      ),
    ),
  );
}

/// Вища клавіатура гортається; у найменшому вікні видно хоч один ряд.
const double _most = 240;
const double _least = 54;

/// Поле [field] із кнопками бота праворуч: команди й згорнути чи розгорнути клавіатуру. Дизайн їх
/// місця не задає: загубити їх разом із чужим дизайном не можна.
Widget withBotButtons(
  BuildContext context,
  OpenChat chat, {
  required bool isEmpty,
  required VoidCallback onCommands,
  required Widget field,
}) {
  final AppLocalizations l10n = AppLocalizations.of(context);
  final Reaching reach = chat.reach;
  final bool app = reach.commands?.menu == MenuKind.app;
  final List<Widget> buttons = <Widget>[
    if (isEmpty && app)
      IconAction(
        icon: AppIcon.fullscreen,
        tip: l10n.reachMenuApp,
        color: ColorRole.composerIcon,
        size: _size,
        onPressed: () => chat.openSheet(
          PressSheet(
            KeyPressed(
              chat: chat.chat,
              id: 0,
              key: 0,
              step: PressStep.later,
              later: KeyKind.app,
            ),
          ),
        ),
      ),
    if (isEmpty && reach.allCommands.isNotEmpty)
      IconAction(
        icon: AppIcon.botCommand,
        tip: l10n.reachCommands,
        color: ColorRole.composerIcon,
        size: _size,
        onPressed: onCommands,
      ),
    if (reach.canFold)
      IconAction(
        icon: reach.isBoardOpen ? AppIcon.down : AppIcon.botKeyboard,
        tip: reach.isBoardOpen ? l10n.reachBoardHide : l10n.reachBoardShow,
        color: ColorRole.composerIcon,
        size: _size,
        onPressed: reach.toggleBoard,
      ),
  ];
  return Row(
    crossAxisAlignment: CrossAxisAlignment.end,
    children: <Widget>[
      // Одне й те саме місце в дереві, навіть коли кнопок немає: інакше перша ж літера сховала б
      // «команди», поле збудувалось би наново й губило б фокус (`AUDIT.md` U221).
      Expanded(child: field),
      for (final Widget button in buttons) TextFieldTapRegion(child: button),
    ],
  );
}

const Size _size = Size(36, 46);
