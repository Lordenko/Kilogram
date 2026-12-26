import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../chats/library.dart';
import '../content/emoji_names.dart';
import '../content/stock_face.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/app_icon.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/row_menu.dart';

/// Клітинка панелі: натиск бере, права кнопка, довгий натиск чи клавіша меню — питає, що ще можна.
class StockCell extends StatelessWidget {
  const StockCell({
    required this.label,
    required this.onTap,
    required this.child,
    this.onPoint,
    this.onMenu,
    super.key,
  });

  /// Що тут: підказка й слова зчитувача екрана.
  final String label;

  /// `null` — узяти не можна, і чому, каже [label].
  final VoidCallback? onTap;

  /// На клітинку вказують мишею чи клавіатурою (`true`) або вже ні.
  final ValueChanged<bool>? onPoint;

  /// Меню в цій точці екрана.
  final ValueChanged<Offset>? onMenu;
  final Widget child;

  void _menuHere(BuildContext context) {
    final RenderBox box = context.findRenderObject()! as RenderBox;
    onMenu?.call(box.localToGlobal(box.size.center(Offset.zero)));
  }

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    final Widget cell = Semantics(
      button: true,
      enabled: onTap != null,
      label: label,
      excludeSemantics: true,
      onTap: onTap,
      onLongPress: onMenu == null ? null : () => _menuHere(context),
      child: Tooltip(
        message: label,
        excludeFromSemantics: true,
        waitDuration: const Duration(milliseconds: 600),
        child: InkWell(
          onTap: onTap ?? () {},
          onHover: onPoint,
          onFocusChange: onPoint,
          onSecondaryTapUp: onMenu == null
              ? null
              : (TapUpDetails tap) => onMenu!(tap.globalPosition),
          onLongPress: onMenu == null ? null : () => _menuHere(context),
          borderRadius: BorderRadius.circular(6),
          hoverColor: look.color(ColorRole.windowBgOver),
          focusColor: look.color(ColorRole.windowBgRipple),
          child: Center(
            child: Opacity(opacity: onTap == null ? 0.4 : 1, child: child),
          ),
        ),
      ),
    );
    return onMenu == null
        ? cell
        : CallbackShortcuts(
            bindings: <ShortcutActivator, VoidCallback>{
              const SingleActivator(LogicalKeyboardKey.contextMenu): () =>
                  _menuHere(context),
              const SingleActivator(LogicalKeyboardKey.f10, shift: true): () =>
                  _menuHere(context),
            },
            child: cell,
          );
  }
}

/// Звичайне емодзі в панелі.
class EmojiCell extends StatelessWidget {
  const EmojiCell(this.emoji, {required this.onTake, super.key});

  static const double side = 40;

  final String emoji;
  final ValueChanged<String> onTake;

  @override
  Widget build(BuildContext context) => StockCell(
    label: emojiName(emoji, Localizations.localeOf(context).languageCode),
    onTap: () => onTake(emoji),
    child: Text(
      emoji,
      textScaler: TextScaler.noScaling,
      style: Look.of(context).text(TextRole.title, ColorRole.composerFg),
    ),
  );
}

/// Сітка документів: у панелі й у картці набору.
class StockGrid extends StatefulWidget {
  const StockGrid({
    required this.library,
    required this.docs,
    required this.chat,
    required this.onTake,
    this.emoji = false,
    this.items,
    this.onEnd,
    this.shrinks = false,
    super.key,
  });

  final Library library;
  final List<StockDoc> docs;

  /// Куди надсилатимуть.
  final ChatKind chat;
  final ValueChanged<StockDoc> onTake;

  /// Власні емодзі, а не стікери.
  final bool emoji;

  /// Пункти меню; `null` — меню немає.
  final List<Widget> Function(StockDoc doc)? items;

  /// Догортали до кінця.
  final VoidCallback? onEnd;

  /// Сітка — частина того, що гортається й без неї.
  final bool shrinks;

  @override
  State<StockGrid> createState() => _StockGridState();
}

class _StockGridState extends State<StockGrid> {
  static const double _pad = 6;

  double get _side => widget.emoji
      ? EmojiCell.side
      : widget.docs.firstOrNull?.media.kind == MediaKind.gif
      ? 112
      : 76;

  final GlobalKey<RowMenuState> _menu = GlobalKey<RowMenuState>();

  Library get _library => widget.library;

  /// Чого ще немає, те спершу забрати: автозавантаження вимкнено (F450).
  void _take(StockDoc doc) =>
      _library.waits(doc.id) ? _library.load(doc.id) : widget.onTake(doc);

  String _label(AppLocalizations l10n, StockDoc doc) => <String>[
    if (doc.emoji.isNotEmpty) doc.emoji,
    if (doc.media.kind == MediaKind.gif)
      l10n.contentAnimation
    else if (!widget.emoji)
      l10n.contentSticker,
    if (!_library.maySend(doc, widget.chat)) l10n.stockPremium,
    if (_library.waits(doc.id)) l10n.stockLoad,
  ].join(' · ');

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final List<StockDoc> docs = widget.docs;
    final double side = _side;
    final Widget grid = NotificationListener<ScrollEndNotification>(
      onNotification: (ScrollEndNotification end) {
        if (end.metrics.extentAfter < 2 * side) {
          widget.onEnd?.call();
        }
        return false;
      },
      child: GridView.builder(
        shrinkWrap: widget.shrinks,
        physics: widget.shrinks ? const NeverScrollableScrollPhysics() : null,
        padding: const EdgeInsets.symmetric(horizontal: 4),
        gridDelegate: SliverGridDelegateWithMaxCrossAxisExtent(
          maxCrossAxisExtent: side,
          mainAxisExtent: side,
        ),
        itemCount: docs.length,
        itemBuilder: (BuildContext context, int index) {
          final StockDoc doc = docs[index];
          return StockCell(
            key: ValueKey<int>(doc.id),
            label: _label(l10n, doc),
            onTap: _library.maySend(doc, widget.chat) ? () => _take(doc) : null,
            onPoint: (bool on) => _library.point(doc.id, on: on),
            onMenu: widget.items == null
                ? null
                : (Offset at) => _menu.currentState?.open(doc, at),
            child: StockFace(library: _library, doc: doc, side: side - _pad),
          );
        },
      ),
    );
    return switch (widget.items) {
      null => grid,
      final List<Widget> Function(StockDoc doc) items => RowMenu(
        key: _menu,
        label: l10n.stockActions,
        items: (Object row) => items(row as StockDoc),
        child: grid,
      ),
    };
  }
}

/// Позначка набору: його документ чи перша літера назви. Перелік називає лише номер документа, тож
/// про незнайомий питає сама позначка.
class SetMark extends StatefulWidget {
  const SetMark({required this.library, required this.set, super.key});

  static const double side = 28;

  final Library library;
  final StickerSet set;

  @override
  State<SetMark> createState() => _SetMarkState();
}

class _SetMarkState extends State<SetMark> {
  /// 0 — позначки ще ніхто не назвав.
  int get _cover => widget.set.cover;

  @override
  void initState() {
    super.initState();
    _hold(_cover);
  }

  @override
  void didUpdateWidget(SetMark old) {
    super.didUpdateWidget(old);
    if (old.set.cover != _cover) {
      _hold(_cover);
      _release(old.set.cover);
    }
  }

  @override
  void dispose() {
    _release(_cover);
    super.dispose();
  }

  void _hold(int id) {
    if (id != 0) {
      widget.library.hold(id);
    }
  }

  void _release(int id) {
    if (id != 0) {
      widget.library.release(id);
    }
  }

  @override
  Widget build(BuildContext context) {
    final StickerSet set = widget.set;
    final StockDoc? cover = widget.library[_cover];
    final Look look = Look.of(context);
    if (cover != null) {
      return StockFace(library: widget.library, doc: cover, side: SetMark.side);
    }
    return SizedBox.square(
      dimension: SetMark.side,
      child: Center(
        child: set.title.isEmpty
            ? AppIconView(
                AppIcon.stickers,
                size: 20,
                color: look.color(ColorRole.composerIcon),
              )
            : Text(
                set.title.characters.first.toUpperCase(),
                style: look.text(TextRole.body, ColorRole.composerIcon),
              ),
      ),
    );
  }
}
