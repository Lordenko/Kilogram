import 'package:material_ui/material_ui.dart';

import '../chats/chats.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/badge.dart';
import '../design/parts/icon_action.dart';
import '../design/parts/menu_entry.dart';
import '../l10n/generated/app_localizations.dart';

/// Над кнопкою «донизу»: перейти до згадки чи реакції, якої людина ще не бачила (F346).
class UnseenButtons extends StatelessWidget {
  const UnseenButtons({required this.chat, super.key});

  /// Кнопка «донизу» з полем під нею.
  static const double _overEnd = 66;

  final OpenChat chat;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final ChatMore? more = chat.info?.more;
    final int reactions = more?.reactions ?? 0;
    final int mentions = more?.mentions ?? 0;
    return Positioned(
      right: 12,
      bottom: _overEnd,
      child: Column(
        spacing: 12,
        children: <Widget>[
          if (reactions > 0)
            _Unseen(
              icon: AppIcon.reaction,
              tip: l10n.actToReaction(reactions),
              count: reactions,
              onPressed: () => chat.seek(SeekTo.reaction),
              onAll: () => chat.seek(SeekTo.reactionsSeen),
            ),
          if (mentions > 0)
            _Unseen(
              icon: AppIcon.mention,
              tip: l10n.actToMention(mentions),
              count: mentions,
              onPressed: () => chat.seek(SeekTo.mention),
              onAll: () => chat.seek(SeekTo.mentionsSeen),
            ),
        ],
      ),
    );
  }
}

class _Unseen extends StatefulWidget {
  const _Unseen({
    required this.icon,
    required this.tip,
    required this.count,
    required this.onPressed,
    required this.onAll,
  });

  static const double _size = 42;

  final AppIcon icon;
  final String tip;
  final int count;
  final VoidCallback onPressed;

  /// Усі прочитано.
  final VoidCallback onAll;

  @override
  State<_Unseen> createState() => _UnseenState();
}

class _UnseenState extends State<_Unseen> {
  final MenuController _menu = MenuController();

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    return MenuAnchor(
      controller: _menu,
      consumeOutsideTap: true,
      menuChildren: <Widget>[
        MenuEntry(
          icon: AppIcon.read,
          label: AppLocalizations.of(context).actAllSeen,
          onPressed: widget.onAll,
        ),
      ],
      child: GestureDetector(
        excludeFromSemantics: true,
        onSecondaryTap: _menu.open,
        onLongPress: _menu.open,
        child: Stack(
          clipBehavior: Clip.none,
          alignment: Alignment.topCenter,
          children: <Widget>[
            DecoratedBox(
              decoration: BoxDecoration(
                color: look.color(ColorRole.toEndBg),
                shape: BoxShape.circle,
                boxShadow: <BoxShadow>[
                  BoxShadow(
                    color: look.color(ColorRole.shadow),
                    offset: const Offset(0, 1),
                    blurRadius: 2,
                  ),
                ],
              ),
              child: IconAction(
                icon: widget.icon,
                tip: widget.tip,
                color: ColorRole.toEndFg,
                size: const Size.square(_Unseen._size),
                onPressed: widget.onPressed,
              ),
            ),
            Positioned(
              top: -CountBadge.height / 2,
              // Число — у підписі кнопки.
              child: ExcludeSemantics(child: CountBadge(count: widget.count)),
            ),
          ],
        ),
      ),
    );
  }
}
