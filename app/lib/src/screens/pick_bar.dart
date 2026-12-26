import 'package:material_ui/material_ui.dart';

import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/icon_action.dart';
import '../design/parts/menu_entry.dart';
import '../l10n/generated/app_localizations.dart';
import 'chat_slots.dart' show MessageAction;

/// На місці шапки, доки вибирають: скільки вибрано й що з цим зробити.
class PickBar extends StatelessWidget {
  const PickBar({
    required this.title,
    required this.actions,
    required this.onClose,
    super.key,
  });

  /// Скільки кнопок стоїть поруч; решта — в меню.
  static const int _beside = 4;

  /// Кнопка й проміжок під назву: менше від цього кнопки йдуть у меню.
  static const double _button = 40;
  static const double _title = 110;

  final String title;
  final List<MessageAction> actions;
  final VoidCallback onClose;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    return LayoutBuilder(
      builder: (BuildContext context, BoxConstraints box) {
        final int room = ((box.maxWidth - _title - _button) / _button).floor();
        final int most = room.clamp(0, _beside);
        // Самотня дія в меню — зайвий натиск: останнє місце її саме.
        final int beside = actions.length <= most
            ? actions.length
            : (most - 1).clamp(0, _beside);
        return Semantics(
          container: true,
          explicitChildNodes: true,
          child: Row(
            children: <Widget>[
              IconAction(
                icon: AppIcon.close,
                tip: l10n.actPickStop,
                onPressed: onClose,
              ),
              Expanded(
                child: Padding(
                  padding: const EdgeInsets.symmetric(horizontal: 8),
                  child: Semantics(
                    liveRegion: true,
                    child: Text(
                      title,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: look.text(
                        TextRole.section,
                        ColorRole.windowBoldFg,
                      ),
                    ),
                  ),
                ),
              ),
              for (final MessageAction one in actions.take(beside))
                IconAction(
                  icon: one.icon,
                  tip: one.label,
                  color: one.danger ? ColorRole.dangerFg : ColorRole.iconFg,
                  onPressed: one.run,
                ),
              if (beside < actions.length)
                MenuAnchor(
                  consumeOutsideTap: true,
                  semanticLabel: l10n.actPickMore,
                  menuChildren: <Widget>[
                    for (final MessageAction one in actions.skip(beside))
                      MenuEntry(
                        icon: one.icon,
                        label: one.label,
                        danger: one.danger,
                        onPressed: one.run,
                      ),
                  ],
                  builder: (_, MenuController menu, _) => IconAction(
                    icon: AppIcon.more,
                    tip: l10n.actPickMore,
                    onPressed: () => menu.isOpen ? menu.close() : menu.open(),
                  ),
                ),
            ],
          ),
        );
      },
    );
  }
}
