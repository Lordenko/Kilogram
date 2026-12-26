import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../chats/chats.dart';
import '../chats/search.dart';
import '../content/reactions.dart' show ReactionFace;
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/app_icon.dart';
import '../design/parts/avatar.dart';
import '../design/parts/icon_action.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/date_picker.dart';
import '../widgets/entry_field.dart';
import '../widgets/row_list.dart';
import '../widgets/row_menu.dart';
import '../widgets/screen_body.dart';
import '../widgets/whole_seen.dart';
import 'ad_view.dart';
import 'chat_row_tile.dart';
import 'chat_texts.dart';
import 'peer_picker.dart' show PeerRow;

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

  /// Ім'я того, чиї повідомлення шукають.
  final TextEditingController _who = TextEditingController();

  /// Відкрито календар.
  bool _dates = false;

  @override
  void dispose() {
    _who.dispose();
    super.dispose();
  }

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
                    l10n.talkSearchIn(chatTitle(l10n, place.kind, place.title)),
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
        if (search.isTag)
          _row(<Widget>[
            _choice(
              look,
              l10n.reachFindMine,
              on: !search.public,
              onTap: () => search.showPublic(on: false),
            ),
            _choice(
              look,
              l10n.reachFindPublic,
              on: search.public,
              onTap: () => search.showPublic(on: true),
            ),
          ]),
        // Серед чужих дописів сервер ні за видом, ні за людиною не шукає.
        if (!(search.isTag && search.public)) _filters(l10n, look, search),
        if (search.place case final SearchPlace place)
          _bounds(l10n, look, search, place),
        if (_dates)
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 12),
            child: DatePicker(
              action: l10n.talkSearch,
              onDate: (int day) {
                setState(() => _dates = false);
                search.onDay(day);
              },
            ),
          ),
        if (search.people case final List<Hint> people)
          _people(l10n, search, people),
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
      _row(<Widget>[
        for (final SearchFilter filter in SearchFilter.values)
          _choice(
            look,
            _filterText(l10n, filter),
            on: filter == search.filter,
            onTap: () => search.pick(filter),
          ),
      ]);

  static Widget _row(List<Widget> children) => SingleChildScrollView(
    scrollDirection: Axis.horizontal,
    padding: const EdgeInsets.symmetric(horizontal: 6),
    child: Row(children: children),
  );

  static Widget _choice(
    Look look,
    String text, {
    required bool on,
    required VoidCallback onTap,
  }) => Semantics(
    container: true,
    button: true,
    selected: on,
    child: InkWell(
      onTap: onTap,
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 9),
        child: Text(
          text,
          style: look.text(
            TextRole.body,
            on ? ColorRole.linkFg : ColorRole.windowSubFg,
          ),
        ),
      ),
    ),
  );

  /// Чиї, якого дня й з яким тегом: натиск на вибране прибирає його.
  Widget _bounds(
    AppLocalizations l10n,
    Look look,
    Search search,
    SearchPlace place,
  ) => _row(<Widget>[
    // Удвох і в каналі автора й так видно; учасників дає лише група.
    if (search.from case final Hint from)
      _bound(
        l10n,
        look,
        l10n.reachFindFromWho(from.title),
        onDrop: () => search.choose(null),
      )
    else if (place.kind == ChatKind.group)
      _choice(
        look,
        l10n.reachFindFrom,
        on: search.people != null,
        onTap: () {
          _who.clear();
          setState(() => _dates = false);
          search.lookFor(search.people == null ? '' : null);
        },
      ),
    if (search.day != 0)
      _bound(
        l10n,
        look,
        l10n.reachFindDayOn(dateText(search.day)),
        onDrop: () => search.onDay(0),
      )
    else
      _choice(
        look,
        l10n.reachFindDay,
        on: _dates,
        onTap: () {
          search.lookFor(null);
          setState(() => _dates = !_dates);
        },
      ),
    if (search.tag case final SavedTag tag)
      _bound(
        l10n,
        look,
        tag.title.isEmpty ? l10n.reachSavedTags : tag.title,
        face: ReactionFace(
          tag.mark,
          style: look.text(TextRole.body, ColorRole.linkFg),
        ),
        onDrop: () => search.withTag(null),
      ),
  ]);

  static Widget _bound(
    AppLocalizations l10n,
    Look look,
    String text, {
    required VoidCallback onDrop,
    Widget? face,
  }) => Semantics(
    container: true,
    button: true,
    label: l10n.reachFindDrop(text),
    excludeSemantics: true,
    onTap: onDrop,
    child: InkWell(
      onTap: onDrop,
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 9),
        child: Row(
          spacing: 6,
          children: <Widget>[
            ?face,
            Text(text, style: look.text(TextRole.body, ColorRole.linkFg)),
            AppIconView(
              AppIcon.close,
              size: 14,
              color: look.color(ColorRole.linkFg),
            ),
          ],
        ),
      ),
    ),
  );

  /// Чиї повідомлення шукати: учасники групи.
  Widget _people(AppLocalizations l10n, Search search, List<Hint> people) =>
      Padding(
        padding: const EdgeInsets.fromLTRB(10, 4, 10, 6),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          spacing: 4,
          children: <Widget>[
            EntryField(
              controller: _who,
              label: l10n.reachPeerFind,
              onChanged: () => search.lookFor(_who.text.trim()),
              onSubmitted: () {
                if (people.isNotEmpty) {
                  search.choose(people.first);
                }
              },
            ),
            if (people.isEmpty)
              Text(
                l10n.reachFindNoOne,
                textAlign: TextAlign.center,
                style: Look.of(context)
                    .text(TextRole.small, ColorRole.windowSubFg),
              ),
            for (final Hint one in people.take(_peopleSeen))
              SizedBox(
                height: math.max(
                  44,
                  MediaQuery.textScalerOf(context).scale(44),
                ),
                child: PeerRow(
                  face: AvatarFace.chat(
                    one.chat,
                    ChatKind.person,
                    one.title,
                    photo: one.photo,
                  ),
                  title: one.title,
                  name: one.name,
                  onTap: () => search.choose(one),
                ),
              ),
          ],
        ),
      );

  static const int _peopleSeen = 5;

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
