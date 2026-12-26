import 'package:material_ui/material_ui.dart';

import '../chats/chats.dart';
import '../chats/hoard.dart';
import '../content/reactions.dart' show ReactionFace;
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/icon_action.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/row_list.dart';
import 'chat_row_tile.dart';
import 'chat_texts.dart';

/// «Збережене» за чатами, звідки воно, і за тегами — на місці списку чатів.
class HoardView extends StatefulWidget {
  const HoardView({
    required this.chats,
    required this.hoard,
    required this.onBack,
    super.key,
  });

  final Chats chats;
  final Hoard hoard;
  final VoidCallback onBack;

  @override
  State<HoardView> createState() => _HoardViewState();
}

class _HoardViewState extends State<HoardView> {
  static const double _tagsMost = 132;

  final GlobalKey<RowListState> _list = GlobalKey<RowListState>();

  @override
  void initState() {
    super.initState();
    // Не `autofocus`: список чатів під цим фокуса сам не віддав би.
    WidgetsBinding.instance.addPostFrameCallback(
      (_) => _list.currentState?.takeFocus(),
    );
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: widget.hoard,
    builder: (BuildContext context, _) => _view(context),
  );

  Widget _view(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    final SavedChanged saved = widget.hoard.list;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        Row(
          children: <Widget>[
            IconAction(
              icon: AppIcon.back,
              tip: l10n.actionBack,
              onPressed: widget.onBack,
            ),
            Expanded(
              child: Semantics(
                header: true,
                child: Text(
                  l10n.reachSaved,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: look.text(TextRole.section, ColorRole.windowBoldFg),
                ),
              ),
            ),
          ],
        ),
        if (saved.loading) const LinearProgressIndicator(minHeight: 2),
        if (saved.tags.isNotEmpty) _tags(l10n, look, saved),
        Expanded(
          child: saved.chats.isEmpty
              ? Center(
                  child: Text(
                    saved.loading ? l10n.chatLoading : l10n.reachSavedEmpty,
                    style: look.text(TextRole.body, ColorRole.windowSubFg),
                  ),
                )
              : _rows(l10n, look, saved.chats),
        ),
      ],
    );
  }

  /// Скільки чого під яким тегом, видно всім; шукати за ними сервер дає лише з Premium.
  Widget _tags(AppLocalizations l10n, Look look, SavedChanged saved) =>
      ConstrainedBox(
        constraints: const BoxConstraints(maxHeight: _tagsMost),
        child: SingleChildScrollView(
          primary: false,
          padding: const EdgeInsets.fromLTRB(12, 4, 12, 8),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            spacing: 6,
            children: <Widget>[
              Wrap(
                spacing: 6,
                runSpacing: 6,
                children: <Widget>[
                  for (final SavedTag tag in saved.tags)
                    _Tag(
                      tag: tag,
                      onTap: saved.premium
                          ? () => widget.chats.searchSavedTag(tag)
                          : null,
                    ),
                ],
              ),
              if (!saved.premium)
                Text(
                  l10n.reachSavedPremium,
                  style: look.text(TextRole.small, ColorRole.windowSubFg),
                ),
            ],
          ),
        ),
      );

  Widget _rows(AppLocalizations l10n, Look look, List<SavedChat> chats) {
    final double height = look.grown(context, Metric.listRowHeight);
    final OpenChat? open = widget.chats.open;
    String title(SavedChat one) => one.kind == ChatKind.saved
        ? l10n.reachSavedMine
        : chatTitle(l10n, one.kind, one.title);
    void show(int index) =>
        widget.chats.openSaved(chats[index], title: title(chats[index]));
    return RowList(
      key: _list,
      count: chats.length,
      extentOf: (_) => height,
      onOpen: show,
      build: (_, int index, bool focused) {
        final SavedChat one = chats[index];
        return ChatRowTile(
          key: ValueKey<int>(one.topic),
          row: ChatRow(
            chat: one.from,
            kind: one.kind,
            title: one.kind == ChatKind.saved ? '' : one.title,
            text: one.text,
            date: one.date,
            pinned: one.pinned,
            more: ChatRowMore(photo: one.photo),
          ),
          name: title(one),
          open: open?.kind == ChatKind.saved && open?.topic == one.topic,
          focused: focused,
          onTap: () => show(index),
        );
      },
    );
  }
}

class _Tag extends StatelessWidget {
  const _Tag({required this.tag, required this.onTap});

  final SavedTag tag;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    final TextStyle style = look.text(TextRole.body, ColorRole.windowFg);
    final String name = tag.title.isEmpty ? tag.mark.emoji : tag.title;
    return Semantics(
      container: true,
      button: onTap != null,
      label: AppLocalizations.of(context).reachSavedTag(name, tag.count),
      excludeSemantics: true,
      onTap: onTap,
      child: Material(
        color: look.color(ColorRole.windowBgOver),
        borderRadius: BorderRadius.circular(8),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          onTap: onTap,
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 5),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              spacing: 5,
              children: <Widget>[
                ReactionFace(tag.mark, style: style),
                if (tag.title.isNotEmpty) Text(tag.title, style: style),
                Text(
                  tag.count.toString(),
                  style: look.text(TextRole.body, ColorRole.windowSubFg),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}
