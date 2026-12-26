import 'package:material_ui/material_ui.dart';

import '../chats/library.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/avatar.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/screen_body.dart';
import 'chat_texts.dart';
import 'stock_grid.dart';

/// Обличчя теми: емодзі, а без нього — коло з літерами.
AvatarFace topicFace(String title, {required int color, required int icon}) =>
    AvatarFace(letters: initials(title), colour: _colour(color), emoji: icon);

/// Кольорів у тем шість (`api/forum`): кожному — найближчий колір аватара.
int _colour(int color) => switch (color) {
  0xFB6F5F => 0,
  0xFFD67E => 1,
  0xCB86DB => 2,
  0x8EEE98 => 3,
  0xFF93B2 => 6,
  _ => 5,
};

/// Кольори, які сервер дає новій темі (`messages.createForumTopic`), RGB.
const List<int> topicColors = <int>[
  0x6FB9F0,
  0xFFD67E,
  0xCB86DB,
  0x8EEE98,
  0xFF93B2,
  0xFB6F5F,
];

/// Значок теми: колір, а замість нього — емодзі зі стандартного набору.
class TopicFace extends StatefulWidget {
  const TopicFace({
    required this.library,
    required this.color,
    required this.icon,
    required this.onColor,
    required this.onIcon,
    super.key,
  });

  final Library library;
  final int color;

  /// 0 — без емодзі.
  final int icon;

  /// `null` — кольору вже не змінити.
  final ValueChanged<int>? onColor;
  final ValueChanged<int> onIcon;

  @override
  State<TopicFace> createState() => _TopicFaceState();
}

class _TopicFaceState extends State<TopicFace> {
  static const double _most = 180;

  bool _chooses = false;

  void _choose() {
    widget.library.meetTopicIcons();
    setState(() => _chooses = true);
  }

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: 8,
      children: <Widget>[
        if (widget.onColor != null && widget.icon == 0) _colors(context, l10n),
        Wrap(
          alignment: WrapAlignment.center,
          spacing: 8,
          children: <Widget>[
            if (!_chooses)
              TextButton(onPressed: _choose, child: Text(l10n.reachTopicIcon)),
            if (widget.icon != 0)
              TextButton(
                onPressed: () => widget.onIcon(0),
                child: Text(l10n.reachTopicNoIcon),
              ),
          ],
        ),
        if (_chooses)
          ListenableBuilder(
            listenable: widget.library,
            builder: (BuildContext context, _) => _icons(l10n),
          ),
      ],
    );
  }

  Widget _colors(BuildContext context, AppLocalizations l10n) => Wrap(
    alignment: WrapAlignment.center,
    spacing: 8,
    children: <Widget>[
      for (final (int index, int color) in topicColors.indexed)
        Semantics(
          container: true,
          button: true,
          selected: color == widget.color,
          label: l10n.reachTopicColor(index + 1),
          child: InkResponse(
            radius: 18,
            onTap: () => widget.onColor!(color),
            child: Container(
              padding: const EdgeInsets.all(3),
              decoration: BoxDecoration(
                shape: BoxShape.circle,
                border: Border.all(
                  color: Look.of(context).color(
                    color == widget.color
                        ? ColorRole.focus
                        : ColorRole.windowBg,
                  ),
                  width: 2,
                ),
              ),
              child: Avatar(
                face: AvatarFace(letters: '', colour: _colour(color)),
                size: 26,
              ),
            ),
          ),
        ),
    ],
  );

  Widget _icons(AppLocalizations l10n) {
    final Library library = widget.library;
    final StickerSet? set = library.met;
    final PanelFailed? trouble =
        library.metTrouble ??
        (set == null ? null : library.failureOf(placeOfSet(set.id)));
    final List<StockDoc>? docs = set == null
        ? null
        : library.docsOf(placeOfSet(set.id));
    if (trouble != null) {
      return ErrorNote(refusalText(l10n, trouble.reason));
    }
    if (docs == null) {
      return const LinearProgressIndicator(minHeight: 2);
    }
    return ConstrainedBox(
      constraints: const BoxConstraints(maxHeight: _most),
      child: SingleChildScrollView(
        primary: false,
        child: StockGrid(
          library: library,
          docs: docs,
          chat: ChatKind.saved,
          emoji: true,
          shrinks: true,
          onTake: (StockDoc doc) {
            widget.onIcon(doc.id);
            setState(() => _chooses = false);
          },
        ),
      ),
    );
  }
}
