import 'package:material_ui/material_ui.dart';

import '../design/generated.dart';
import '../design/parts/menu_entry.dart';
import '../l10n/generated/app_localizations.dart';

/// Як іще надіслати: права кнопка чи довгий натиск на «надіслати». Клавіатура має те саме в меню
/// чату.
class SendMenu extends StatefulWidget {
  const SendMenu({
    required this.onQuiet,
    required this.onDelay,
    required this.child,
    super.key,
  });

  /// Без звуку в тих, хто одержить; `null` — зараз не можна.
  final VoidCallback? onQuiet;

  /// Відкласти; `null` — зараз не можна.
  final VoidCallback? onDelay;
  final Widget child;

  @override
  State<SendMenu> createState() => _SendMenuState();
}

class _SendMenuState extends State<SendMenu> {
  final MenuController _menu = MenuController();

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final List<Widget> items = <Widget>[
      if (widget.onQuiet case final VoidCallback quiet)
        MenuEntry(
          icon: AppIcon.silent,
          label: l10n.composerQuiet,
          onPressed: quiet,
        ),
      if (widget.onDelay case final VoidCallback delay)
        MenuEntry(
          icon: AppIcon.schedule,
          label: l10n.dutyDelay,
          onPressed: delay,
        ),
    ];
    final VoidCallback? open = items.isEmpty ? null : _menu.open;
    return MenuAnchor(
      controller: _menu,
      consumeOutsideTap: true,
      semanticLabel: l10n.composerSend,
      menuChildren: items,
      child: GestureDetector(
        excludeFromSemantics: true,
        onSecondaryTap: open,
        onLongPress: open,
        child: widget.child,
      ),
    );
  }
}
