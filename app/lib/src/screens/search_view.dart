import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../chats/chats.dart';
import '../chats/search.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/icon_action.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/row_list.dart';
import '../widgets/row_menu.dart';
import '../widgets/screen_body.dart';
import '../widgets/whole_seen.dart';
import 'ad_view.dart';
import 'chat_row_tile.dart';
import 'chat_texts.dart';

/// Знайдене — на місці списку чатів.
class SearchView extends StatefulWidget {
  const SearchView({required this.chats, required this.rows, super.key});

  final Chats chats;

  /// Щоб поле пошуку віддавало стрілки сюди.
  final GlobalKey<RowListState> rows;

  @override
  State<SearchView> createState() => _SearchViewState();
}

class _SearchViewState extends State<SearchView> {
  /// Меню реклами: хто рекламодавець і скарга.
  final GlobalKey<RowMenuState> menu = GlobalKey<RowMenuState>();

  Chats get chats => widget.chats;
  GlobalKey<RowListState> get rows => widget.rows;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: chats.search,
    builder: (BuildContext context, Widget? _) => _view(context, chats.search),
  );

  Widget _view(BuildContext context, Search search) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        if (search.place case final SearchPlace place)
          Padding(
            padding: const EdgeInsets.only(left: 17, right: 6),
            child: Row(
              children: <Widget>[
                Expanded(
                  child: Text(
                    l10n.talkSearchIn(place.title),
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: look.text(TextRole.section, ColorRole.windowBoldFg),
                  ),
                ),
                IconAction(
                  icon: AppIcon.close,
                  tip: l10n.talkSearchEverywhere,
                  onPressed: () => search.within(null),
                ),
              ],
            ),
          ),
        _filters(l10n, look, search),
        if (search.loading) const LinearProgressIndicator(minHeight: 2),
        if (search.trouble case final ChatRefusal trouble)
          Padding(
            padding: const EdgeInsets.all(8),
            child: ErrorNote(refusalText(l10n, trouble)),
          ),
        Expanded(child: _found(context, l10n, look, search)),
      ],
    );
  }

  Widget _filters(AppLocalizations l10n, Look look, Search search) =>
      SingleChildScrollView(
        scrollDirection: Axis.horizontal,
        padding: const EdgeInsets.symmetric(horizontal: 6),
        child: Row(
          children: <Widget>[
            for (final SearchFilter filter in SearchFilter.values)
              Semantics(
                container: true,
                button: true,
                selected: filter == search.filter,
                child: InkWell(
                  onTap: () => search.pick(filter),
                  child: Padding(
                    padding: const EdgeInsets.symmetric(
                      horizontal: 10,
                      vertical: 9,
                    ),
                    child: Text(
                      _filterText(l10n, filter),
                      style: look.text(
                        TextRole.body,
                        filter == search.filter
                            ? ColorRole.linkFg
                            : ColorRole.windowSubFg,
                      ),
                    ),
                  ),
                ),
              ),
          ],
        ),
      );

  static String _filterText(AppLocalizations l10n, SearchFilter filter) =>
      switch (filter) {
        SearchFilter.all => l10n.talkFindAll,
        SearchFilter.media => l10n.talkFindMedia,
        SearchFilter.files => l10n.talkFindFiles,
        SearchFilter.links => l10n.talkFindLinks,
        SearchFilter.voice => l10n.talkFindVoice,
        SearchFilter.music => l10n.talkFindMusic,
      };

  Widget _found(
    BuildContext context,
    AppLocalizations l10n,
    Look look,
    Search search,
  ) {
    final double height = look.grown(context, Metric.listRowHeight);
    final double heading = 8 + MediaQuery.textScalerOf(context).scale(20);
    // Свої — перед чужими: чужий публічний чат може зватись так само.
    final List<FoundChat> own = <FoundChat>[
      for (final FoundChat chat in search.chats)
        if (chat.known) chat,
    ];
    final List<FoundChat> others = <FoundChat>[
      for (final FoundChat chat in search.chats)
        if (!chat.known) chat,
    ];
    final List<Object> items = <Object>[
      ...own,
      // Заплачене — між своїми й чужими, під своєю назвою (F300).
      if (search.ads.isNotEmpty) l10n.dutyAd,
      ...search.ads,
      if (others.isNotEmpty) l10n.talkFoundPublic,
      ...others,
      if (search.messages.isNotEmpty)
        l10n.talkFoundMessages(math.max(search.total, search.messages.length)),
      ...search.messages,
    ];
    if (items.isEmpty) {
      return Center(
        child: Text(
          !search.isActive
              ? l10n.talkSearchType
              : search.loading
              ? l10n.chatLoading
              : l10n.talkFoundNothing,
          style: look.text(TextRole.body, ColorRole.windowSubFg),
        ),
      );
    }
    void open(int index) => switch (items[index]) {
      final FoundChat chat => chats.openFoundChat(chat),
      final FoundMessage message => chats.openFound(message),
      final Ad ad => chats.following.openAd(ad),
      _ => null,
    };
    final Widget list = RowList(
      key: rows,
      count: items.length,
      extentOf: (int index) => items[index] is String ? heading : height,
      canOpen: (int index) => items[index] is! String,
      onOpen: open,
      onVisible: (int first, int count) {
        if (first + count >= items.length) {
          search.next();
        }
      },
      build: (_, int index, bool focused) => switch (items[index]) {
        final String title => Center(
          child: Semantics(
            header: true,
            child: Text(
              title,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: look.text(TextRole.section, ColorRole.windowSubFg),
            ),
          ),
        ),
        final FoundChat chat => ChatRowTile(
          key: ValueKey<int>(chat.chat),
          row: ChatRow(
            chat: chat.chat,
            kind: chat.kind,
            title: chat.title,
            more: ChatRowMore(trust: chat.trust, photo: chat.photo),
          ),
          about: chat.name.isEmpty ? null : '@${chat.name}',
          open: chats.open?.chat == chat.chat,
          focused: focused,
          onTap: () => open(index),
        ),
        final FoundMessage message => ChatRowTile(
          key: ValueKey<(int, int)>((message.chat, message.id)),
          row: _rowOf(l10n, message, here: search.place != null),
          open: false,
          focused: focused,
          onTap: () => open(index),
        ),
        final Ad ad => WholeSeen(
          key: ValueKey<(String, int)>(('ad', ad.ad)),
          onSeen: () => chats.following.seen(ad),
          child: ChatRowTile(
            row: ChatRow(
              chat: ad.chat,
              kind: ad.chat > 0 ? ChatKind.bot : ChatKind.channel,
              title: ad.title,
              more: ChatRowMore(trust: ad.trust),
            ),
            about: <String>[
              adLabel(l10n, ad),
              if (ad.sponsor.isNotEmpty) ad.sponsor,
            ].join(' · '),
            open: false,
            focused: focused,
            onTap: () => open(index),
            onMenu: (Offset at) => menu.currentState?.open(ad, at),
          ),
        ),
        _ => const SizedBox.shrink(),
      },
      onMenu: (int index, Offset at) =>
          menu.currentState?.open(items[index], at),
    );
    return RowMenu(
      key: menu,
      label: l10n.dutyAdMenu,
      items: (Object row) =>
          row is Ad ? adMenu(l10n, chats.following, row) : const <Widget>[],
      child: list,
    );
  }

  /// В одному чаті назва в усіх та сама: там рядок каже, хто це написав.
  static ChatRow _rowOf(
    AppLocalizations l10n,
    FoundMessage message, {
    required bool here,
  }) {
    final String who = message.out
        ? l10n.chatYou
        : message.author.isEmpty
        ? message.title
        : message.author;
    return ChatRow(
      chat: message.chat,
      kind: here ? ChatKind.person : message.kind,
      title: here ? who : message.title,
      author: here ? '' : message.author,
      out: !here && message.out,
      content: message.content,
      text: message.text,
      date: message.date,
    );
  }
}
