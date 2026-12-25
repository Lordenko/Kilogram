import 'package:material_ui/material_ui.dart';

import '../chats/chats.dart';
import '../chats/wardrobe.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/chat_back.dart';
import '../design/parts/settings.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/screen_body.dart';
import '../widgets/sheet_layer.dart' show SheetText;

/// Вибір теми й шпалер чату. Діє одразу, але показує лише те, з чим згоден сервер: вигляд чату
/// міняє звістка від ядра, а не натиск.
class OutfitPicker extends StatefulWidget {
  const OutfitPicker({required this.chat, super.key});

  final OpenChat chat;

  @override
  State<OutfitPicker> createState() => _OutfitPickerState();
}

class _OutfitPickerState extends State<OutfitPicker> {
  /// Шпалери — і співрозмовникові.
  bool _both = false;

  OpenChat get _chat => widget.chat;
  Wardrobe get _wardrobe => widget.chat.wardrobe;

  @override
  void initState() {
    super.initState();
    if (_wardrobe.outfits == null || _wardrobe.outfits!.failed) {
      WidgetsBinding.instance.addPostFrameCallback((_) => _wardrobe.ask());
    }
  }

  /// Тему має чат із людиною: вона спільна на двох.
  bool get _themed => _chat.kind == ChatKind.person;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: Listenable.merge(<Listenable>[_wardrobe, _chat]),
    builder: (BuildContext context, _) {
      final AppLocalizations l10n = AppLocalizations.of(context);
      final OutfitsChanged outfits =
          _wardrobe.outfits ?? const OutfitsChanged(loading: true);
      final DressChanged? dress = _chat.dress;
      final bool dark = Look.of(context).brightness == Brightness.dark;
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        spacing: 8,
        children: <Widget>[
          SheetText(_themed ? l10n.dressHint : l10n.dressHintOwn),
          if (outfits.loading) const LinearProgressIndicator(minHeight: 2),
          if (outfits.failed) ...<Widget>[
            ErrorNote(l10n.dressFailed),
            TextButton(onPressed: _wardrobe.ask, child: Text(l10n.dressRetry)),
          ],
          if (_themed && outfits.themes.isNotEmpty)
            SettingsSection(
              title: l10n.dressThemes,
              children: <Widget>[
                _grid(<Widget>[
                  _Swatch(
                    label: l10n.dressNoTheme,
                    selected: dress?.theme == null,
                    onTap: () => _chat.wearTheme(''),
                  ),
                  for (final ChatTheme theme in outfits.themes)
                    _Swatch(
                      label: l10n.dressTheme(theme.emoji),
                      mark: theme.emoji,
                      colors: (dark ? theme.dark : theme.light).wall.colors,
                      bubble: dark ? theme.dark : theme.light,
                      selected: dress?.theme?.emoji == theme.emoji,
                      onTap: () => _chat.wearTheme(theme.emoji),
                    ),
                ]),
              ],
            ),
          if (outfits.walls.isNotEmpty)
            SettingsSection(
              title: l10n.dressWalls,
              about: dress?.theirs ?? false ? l10n.dressTheirs : null,
              children: <Widget>[
                _grid(<Widget>[
                  _Swatch(
                    label: l10n.dressNoWall,
                    selected: dress?.wall == null,
                    onTap: () => _chat.hangWall(0, both: _both),
                  ),
                  for (final (int index, Wall wall) in outfits.walls.indexed)
                    _Swatch(
                      label: wall.photo
                          ? l10n.dressWallPhoto(index + 1)
                          : l10n.dressWall(index + 1),
                      colors: wall.colors,
                      wall: wall,
                      selected: dress?.wall?.id == wall.id,
                      onTap: () => _chat.hangWall(wall.id, both: _both),
                    ),
                ]),
                if (_themed)
                  MergeSemantics(
                    child: SettingsRow(
                      label: l10n.dressBoth,
                      onTap: () => setState(() => _both = !_both),
                      trailing: ExcludeFocus(
                        child: Switch(
                          value: _both,
                          onChanged: (bool on) => setState(() => _both = on),
                        ),
                      ),
                    ),
                  ),
                if (_themed) SheetText(l10n.dressBothHint),
              ],
            ),
        ],
      );
    },
  );

  static Widget _grid(List<Widget> children) => Padding(
    padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 4),
    child: Wrap(spacing: 8, runSpacing: 8, children: children),
  );
}

/// Зразок теми чи шпалер.
class _Swatch extends StatelessWidget {
  const _Swatch({
    required this.label,
    required this.selected,
    required this.onTap,
    this.mark = '',
    this.colors = const <int>[],
    this.bubble,
    this.wall,
  });

  static const Size _size = Size(72, 92);

  final String label;
  final bool selected;
  final VoidCallback onTap;

  /// Емодзі теми.
  final String mark;

  /// Порожньо — «без нічого» чи саме фото.
  final List<int> colors;

  /// Якого кольору бульбашки.
  final Coat? bubble;
  final Wall? wall;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    final Coat? bubble = this.bubble;
    final bool plain = colors.isEmpty && wall == null;
    return Semantics(
      button: true,
      selected: selected,
      label: label,
      excludeSemantics: true,
      child: Tooltip(
        message: label,
        excludeFromSemantics: true,
        child: Material(
          color: look.color(ColorRole.windowBgOver),
          shape: RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(10),
            side: BorderSide(
              color: look.color(selected ? ColorRole.accentBg : ColorRole.line),
              width: selected ? 3 : 1,
            ),
          ),
          clipBehavior: Clip.antiAlias,
          child: InkWell(
            onTap: onTap,
            child: SizedBox.fromSize(
              size: _size,
              child: plain
                  ? Center(
                      child: Text(
                        label,
                        textAlign: TextAlign.center,
                        style: look.text(TextRole.small, ColorRole.windowSubFg),
                      ),
                    )
                  : Stack(
                      fit: StackFit.expand,
                      children: <Widget>[
                        WallSample(colors: colors, wall: wall),
                        if (bubble != null) ..._bubbles(look, bubble),
                        if (mark.isNotEmpty)
                          Align(
                            alignment: const Alignment(0, 0.8),
                            child: Text(mark, style: look.text(TextRole.title)),
                          ),
                      ],
                    ),
            ),
          ),
        ),
      ),
    );
  }

  static List<Widget> _bubbles(Look look, Coat coat) => <Widget>[
    for (final (double top, bool out, Color color) in <(double, bool, Color)>[
      (10, false, look.color(ColorRole.bubbleBg)),
      (
        28,
        true,
        solidColor(coat.bubble.isEmpty ? coat.accent : coat.bubble.first),
      ),
    ])
      Positioned(
        top: top,
        left: out ? null : 8,
        right: out ? 8 : null,
        child: Container(
          width: _size.width / 2,
          height: 13,
          decoration: BoxDecoration(
            color: color,
            borderRadius: BorderRadius.circular(7),
          ),
        ),
      ),
  ];
}
