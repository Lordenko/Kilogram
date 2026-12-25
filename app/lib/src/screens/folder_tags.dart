import 'package:material_ui/material_ui.dart';

import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/app_icon.dart';

/// Тег папки в рядку чату (F338): назва й номер кольору.
typedef RowTag = ({String title, int color});

/// Кольори тегів — ті самі сім, що в аватарів: іншої родини з семи різних у дизайні немає.
ColorRole tagColor(int color) =>
    ColorRole.values[ColorRole.avatar1.index + color.clamp(0, tagColors - 1)];

/// Значки біля назви чату, а за ними — теги; `null` — немає ні тих, ні тих.
Widget? badgesWithTags(Widget? badges, List<RowTag> tags) => tags.isEmpty
    ? badges
    : Row(
        mainAxisSize: MainAxisSize.min,
        spacing: 4,
        children: <Widget>[
          ?badges,
          // Більше витіснило б саму назву.
          for (final RowTag tag in tags.take(_shown)) TagPill(tag),
        ],
      );

const int _shown = 2;

class TagPill extends StatelessWidget {
  const TagPill(this.tag, {super.key});

  static const double _height = 15;
  static const double _width = 56;

  final RowTag tag;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    return Container(
      height: _height,
      constraints: const BoxConstraints(maxWidth: _width),
      padding: const EdgeInsets.symmetric(horizontal: 5),
      decoration: BoxDecoration(
        color: look.color(tagColor(tag.color)),
        borderRadius: BorderRadius.circular(_height / 2),
      ),
      child: Center(
        widthFactor: 1,
        child: Text(
          tag.title,
          maxLines: 1,
          overflow: TextOverflow.ellipsis,
          textScaler: TextScaler.noScaling,
          style: look.text(TextRole.badge, ColorRole.avatarFg),
        ),
      ),
    );
  }
}

/// Кружок вибору кольору тегу; `null` — без кольору.
class TagChoice extends StatelessWidget {
  const TagChoice({
    required this.color,
    required this.selected,
    required this.label,
    required this.onTap,
    super.key,
  });

  static const double _size = 36;

  final int? color;
  final bool selected;
  final String label;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    return Tooltip(
      message: label,
      excludeFromSemantics: true,
      child: Semantics(
        button: true,
        selected: selected,
        label: label,
        child: Material(
          color: look.color(
            color == null ? ColorRole.windowBg : tagColor(color!),
          ),
          shape: CircleBorder(
            side: BorderSide(
              color: look.color(selected ? ColorRole.linkFg : ColorRole.line),
              width: selected ? 3 : 1,
            ),
          ),
          clipBehavior: Clip.antiAlias,
          child: InkWell(
            onTap: onTap,
            child: SizedBox.square(
              dimension: _size,
              child: color == null
                  ? Center(
                      child: AppIconView(
                        AppIcon.close,
                        color: look.color(ColorRole.iconFg),
                      ),
                    )
                  : null,
            ),
          ),
        ),
      ),
    );
  }
}
