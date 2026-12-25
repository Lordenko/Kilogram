import 'package:material_ui/material_ui.dart';

import '../chats/people.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/app_icon.dart';
import '../design/parts/avatar.dart';
import '../l10n/generated/app_localizations.dart';
import '../motion/motion.dart';
import '../widgets/layer_focus.dart';
import 'chats_view.dart' show linkText;

/// Пункт головного меню.
typedef MainMenuEntry = ({
  AppIcon icon,
  String label,

  /// Там є що подивитись.
  bool dot,
  VoidCallback run,
});

/// Головне меню: виїжджає зліва поверх чатів, закривають Esc, вибір і клац поруч.
class MainMenu extends StatefulWidget {
  const MainMenu({
    required this.account,
    required this.people,
    required this.link,
    required this.entries,
    required this.onClose,
    super.key,
  });

  final String account;

  /// Знає, яке в нас фото.
  final People people;
  final LinkState link;
  final List<MainMenuEntry> entries;
  final VoidCallback onClose;

  @override
  State<MainMenu> createState() => _MainMenuState();
}

class _MainMenuState extends State<MainMenu>
    with SingleTickerProviderStateMixin {
  static const double _width = 274;

  final FocusNode _first = FocusNode();
  late final AnimationController _slide = AnimationController(
    vsync: this,
    duration: const Duration(milliseconds: 200),
  );

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (Motion.of(context).chat) {
      _slide.forward();
    } else {
      _slide.value = 1;
    }
  }

  @override
  void dispose() {
    _first.dispose();
    _slide.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    final Animation<double> slide = CurvedAnimation(
      parent: _slide,
      curve: Curves.easeOut,
    );
    return LayerFocus(
      label: l10n.menuOpen,
      first: _first,
      onClose: widget.onClose,
      child: Stack(
        children: <Widget>[
          Positioned.fill(
            child: GestureDetector(
              behavior: HitTestBehavior.opaque,
              excludeFromSemantics: true,
              onTap: widget.onClose,
              child: FadeTransition(
                opacity: slide,
                child: ColoredBox(color: look.color(ColorRole.layerBg)),
              ),
            ),
          ),
          Positioned(
            left: 0,
            top: 0,
            bottom: 0,
            width: _width,
            child: SlideTransition(
              position: slide.drive(
                Tween<Offset>(begin: const Offset(-1, 0), end: Offset.zero),
              ),
              child: Material(
                color: look.color(ColorRole.windowBg),
                child: ListView(
                  children: <Widget>[
                    _cover(l10n, look),
                    Divider(color: look.color(ColorRole.line)),
                    const SizedBox(height: 6),
                    for (final (int index, MainMenuEntry entry)
                        in widget.entries.indexed)
                      _Row(
                        entry: entry,
                        focusNode: index == 0 ? _first : null,
                        onTap: () {
                          widget.onClose();
                          entry.run();
                        },
                      ),
                  ],
                ),
              ),
            ),
          ),
        ],
      ),
    );
  }

  AvatarFace get _face => switch (widget.people.me) {
    final MeKnown me => AvatarFace.chat(
      me.chat,
      ChatKind.person,
      widget.account,
      photo: me.photo,
    ),
    null => AvatarFace(letters: initials(widget.account), colour: 5),
  };

  Widget _cover(AppLocalizations l10n, Look look) => Padding(
    padding: const EdgeInsets.fromLTRB(24, 20, 16, 14),
    child: Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: <Widget>[
        ExcludeSemantics(
          child: ListenableBuilder(
            listenable: widget.people,
            builder: (_, _) => Avatar(face: _face, size: 48),
          ),
        ),
        const SizedBox(height: 14),
        Text(
          widget.account,
          maxLines: 1,
          overflow: TextOverflow.ellipsis,
          style: look.text(TextRole.section, ColorRole.windowBoldFg),
        ),
        const SizedBox(height: 2),
        Text(
          linkText(l10n, widget.link),
          style: look.text(TextRole.body, ColorRole.windowSubFg),
        ),
      ],
    ),
  );
}

class _Row extends StatelessWidget {
  const _Row({
    required this.entry,
    required this.focusNode,
    required this.onTap,
  });

  final MainMenuEntry entry;
  final FocusNode? focusNode;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    return Semantics(
      button: true,
      child: InkWell(
        focusNode: focusNode,
        onTap: onTap,
        child: ConstrainedBox(
          constraints: BoxConstraints(
            minHeight: look.metric(Metric.settingsRowHeight),
          ),
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 24, vertical: 4),
            child: Row(
              children: <Widget>[
                SizedBox(
                  width: 24,
                  child: Center(
                    child: AppIconView(
                      entry.icon,
                      color: look.color(ColorRole.iconFg),
                    ),
                  ),
                ),
                const SizedBox(width: 20),
                Expanded(
                  child: Text(
                    entry.label,
                    style: look.text(TextRole.section, ColorRole.windowBoldFg),
                  ),
                ),
                if (entry.dot)
                  SizedBox.square(
                    dimension: 8,
                    child: DecoratedBox(
                      decoration: BoxDecoration(
                        color: look.color(ColorRole.dangerFg),
                        shape: BoxShape.circle,
                      ),
                    ),
                  ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}
