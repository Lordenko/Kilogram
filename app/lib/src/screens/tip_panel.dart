import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../chats/hinting.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/avatar.dart';

/// Підказки над полем: кого згадати, який хештег, команду чи емодзі дописати. Фокус лишається в
/// полі: ходять по них стрілками, беруть клавішею Tab чи Enter.
class TipPanel extends StatefulWidget {
  const TipPanel({required this.hinting, required this.onTake, super.key});

  final Hinting hinting;
  final ValueChanged<Tip> onTake;

  @override
  State<TipPanel> createState() => _TipPanelState();
}

class _TipPanelState extends State<TipPanel> {
  static const double _row = 40;
  static const int _seen = 5;

  final ScrollController _scroll = ScrollController();

  @override
  void initState() {
    super.initState();
    widget.hinting.addListener(_follow);
  }

  @override
  void dispose() {
    widget.hinting.removeListener(_follow);
    _scroll.dispose();
    super.dispose();
  }

  double _height = _row;

  /// Вибрана мусить бути на очах.
  void _follow() => WidgetsBinding.instance.addPostFrameCallback((_) {
    final int? chosen = widget.hinting.chosen;
    if (!mounted || chosen == null || !_scroll.hasClients) {
      return;
    }
    final double top = chosen * _height;
    final double view = _scroll.position.viewportDimension;
    // Низ рядка, тоді верх: у вікні, нижчому за рядок, видно його початок.
    final double at = math.min(
      top,
      math.max(_scroll.offset, top + _height - view),
    );
    if (at != _scroll.offset) {
      _scroll.jumpTo(at);
    }
  });

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: widget.hinting,
    builder: (BuildContext context, _) {
      final List<Tip> tips = widget.hinting.tips;
      if (tips.isEmpty) {
        return const SizedBox.shrink();
      }
      final Look look = Look.of(context);
      _height = math.max(_row, MediaQuery.textScalerOf(context).scale(_row));
      // Клац по підказці — продовження набору, і фокус лишається в полі (`AUDIT.md` U222).
      return TextFieldTapRegion(
        child: Material(
          color: look.color(ColorRole.composerBg),
          child: Container(
            // Рамка теж займає місце.
            height: _height * math.min(tips.length, _seen) + 1,
            decoration: BoxDecoration(
              border: Border(
                top: BorderSide(color: look.color(ColorRole.line)),
              ),
            ),
            child: ListView.builder(
              controller: _scroll,
              primary: false,
              itemExtent: _height,
              itemCount: tips.length,
              itemBuilder: (BuildContext context, int index) => _TipRow(
                tip: tips[index],
                chosen: index == widget.hinting.chosen,
                onTap: () => widget.onTake(tips[index]),
              ),
            ),
          ),
        ),
      );
    },
  );
}

class _TipRow extends StatelessWidget {
  const _TipRow({required this.tip, required this.chosen, required this.onTap});

  final Tip tip;
  final bool chosen;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    final (Widget? face, String title, String about) = switch (tip) {
      PersonTip(:final Hint hint) => (
        Avatar(
          face: AvatarFace.chat(
            hint.chat,
            ChatKind.person,
            hint.title,
            photo: hint.photo,
          ),
          size: 28,
        ),
        hint.title,
        hint.name.isEmpty ? '' : '@${hint.name}',
      ),
      TagTip() => (null, tip.text, ''),
      CommandTip(:final BotCommand command) => (null, tip.text, command.about),
      EmojiTip(:final String emoji, :final String name) => (
        Text(emoji, style: look.text(TextRole.title)),
        name,
        '',
      ),
    };
    return Semantics(
      container: true,
      button: true,
      selected: chosen,
      // Фокус — у полі, тож про вибране каже сам рядок.
      liveRegion: chosen,
      child: InkWell(
        canRequestFocus: false,
        onTap: onTap,
        child: ColoredBox(
          color: look.color(ColorRole.windowBgOver).withAlpha(chosen ? 255 : 0),
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 14),
            child: Row(
              spacing: 10,
              children: <Widget>[
                if (face != null)
                  ExcludeSemantics(
                    child: SizedBox(width: 28, child: Center(child: face)),
                  ),
                Flexible(
                  child: Text(
                    title,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: look.text(TextRole.body, ColorRole.composerFg),
                  ),
                ),
                if (about.isNotEmpty)
                  Flexible(
                    child: Text(
                      about,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: look.text(TextRole.body, ColorRole.windowSubFg),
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
