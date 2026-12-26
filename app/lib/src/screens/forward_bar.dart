import 'package:material_ui/material_ui.dart';

import '../chats/forwarding.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/parts/icon_action.dart';
import '../design/parts/menu_entry.dart';
import '../l10n/generated/app_localizations.dart';
import '../motion/motion.dart';
import 'pinned_strip.dart' show excerptOf;
import 'quote_bar.dart';

/// Над полем: що пересилають і що з нього прибрати (F48).
class ForwardBar extends StatelessWidget {
  const ForwardBar({
    required this.what,
    required this.look,
    required this.onLook,
    required this.onClose,
    this.title,
    super.key,
  });

  final Forwarding what;
  final ForwardLook look;
  final ValueChanged<ForwardLook> onLook;
  final VoidCallback onClose;

  /// Що сказати, доки пересилають як є; `null` — від кого.
  final String? title;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    return Row(
      children: <Widget>[
        Expanded(
          child: QuoteBar(
            icon: AppIcon.composerForward,
            title: switch (look) {
              ForwardLook.whole => title ?? l10n.talkForwardFrom(what.author),
              ForwardLook.noAuthor => l10n.talkForwardBare,
              ForwardLook.noCaption => l10n.talkForwardNoCaption,
            },
            text: what.messages.length == 1
                ? excerptOf(l10n, what.message)
                : l10n.talkFoundMessages(what.messages.length),
            onClose: onClose,
          ),
        ),
        _menu(context, l10n),
      ],
    );
  }

  Widget _menu(BuildContext context, AppLocalizations l10n) {
    final bool captioned = what.messages.any(
      (Message one) => one.content != Content.text && one.text.isNotEmpty,
    );
    return MenuAnchor(
      animated: Motion.of(context).chat,
      consumeOutsideTap: true,
      semanticLabel: l10n.talkForwardLook,
      menuChildren: <Widget>[
        for (final (ForwardLook value, String label) in <(ForwardLook, String)>[
          (ForwardLook.whole, l10n.talkForwardShow),
          (ForwardLook.noAuthor, l10n.talkForwardHide),
          if (captioned) (ForwardLook.noCaption, l10n.talkForwardHideCaption),
        ])
          Semantics(
            selected: value == look,
            child: MenuEntry(
              // Порожнє місце тримає підписи в один стовпчик.
              icon: value == look ? AppIcon.save : null,
              label: label,
              onPressed: () => onLook(value),
            ),
          ),
      ],
      builder: (_, MenuController menu, _) => IconAction(
        icon: AppIcon.more,
        tip: l10n.talkForwardLook,
        onPressed: () => menu.isOpen ? menu.close() : menu.open(),
      ),
    );
  }
}
