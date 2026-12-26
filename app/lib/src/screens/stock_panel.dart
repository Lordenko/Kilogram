import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../chats/chats.dart';
import '../chats/library.dart';
import '../content/emoji.dart';
import '../content/emoji_list.dart';
import '../content/emoji_names.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/app_icon.dart';
import '../design/parts/icon_action.dart';
import '../design/parts/menu_entry.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/search_field.dart';
import 'chat_texts.dart';
import 'stock_grid.dart';

/// Панель емодзі, стікерів і GIF над полем; `null` — закрита.
Widget? stockPanel(BuildContext context, OpenChat chat) {
  final Library? library = LibraryScope.of(context);
  return !chat.stock || !chat.canWrite || library == null
      ? null
      : StockPanel(
          key: const ValueKey<String>('stock'),
          chat: chat,
          library: library,
        );
}

class StockPanel extends StatefulWidget {
  const StockPanel({required this.chat, required this.library, super.key});

  final OpenChat chat;
  final Library library;

  @override
  State<StockPanel> createState() => _StockPanelState();
}

/// Що показано на сторінці емодзі, крім наборів: останні (`null`) чи розділ звичайних.
typedef _Part = EmojiGroup?;

class _StockPanelState extends State<StockPanel> {
  static const Map<EmojiGroup, String> _marks = <EmojiGroup, String>{
    EmojiGroup.smileys: '😀',
    EmojiGroup.people: '👋',
    EmojiGroup.nature: '🐻',
    EmojiGroup.food: '🍔',
    EmojiGroup.travel: '🚗',
    EmojiGroup.activity: '⚽',
    EmojiGroup.objects: '💡',
    EmojiGroup.symbols: '❤️',
    EmojiGroup.flags: '🏁',
  };

  final TextEditingController _query = TextEditingController();
  final FocusNode _searchFocus = FocusNode();

  /// Розділ звичайних емодзі; діє, доки не вибрано набору.
  _Part _part;

  /// Набір серед знайдених.
  int? _found;

  Library get _library => widget.library;
  OpenChat get _chat => widget.chat;

  /// Секретний чат шле лише слова (AUDIT.md D241).
  bool get _isSecret => _chat.kind == ChatKind.secret;

  PanelTab get _tab => _library.tab ?? PanelTab.emoji;

  @override
  void initState() {
    super.initState();
    _library
      ..open(_isSecret ? PanelTab.emoji : _library.lastTab)
      ..addListener(_rebuild);
    _part = _library.used.isEmpty ? EmojiGroup.smileys : null;
  }

  @override
  void dispose() {
    final Library library = _library..removeListener(_rebuild);
    // Після кадру: інші віджети слухають ті самі відео, а дерево саме розбирають.
    scheduleMicrotask(library.close);
    _query.dispose();
    _searchFocus.dispose();
    super.dispose();
  }

  void _rebuild() => setState(() {});

  void _show(PanelTab tab) {
    _query.clear();
    _found = null;
    _library.open(tab);
  }

  void _search() {
    _found = null;
    _library.search(_query.text);
  }

  void _takeEmoji(String emoji) {
    _library.use(TextGlyph(emoji));
    _chat.onEmoji?.call(emoji, 0);
  }

  void _takeCustom(StockDoc doc) {
    _library.use(CustomGlyph(doc.id));
    // Картинка стоїть на місці звичайного: його побачить той, у кого власних немає.
    _chat.onEmoji?.call(doc.emoji.isEmpty ? '⭐' : doc.emoji, doc.id);
  }

  void _post(StockDoc doc) => _chat.onPost?.call(doc.id);

  List<Widget> _items(StockDoc doc) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final bool gif = doc.media.kind == MediaKind.gif;
    return <Widget>[
      if (_library.maySend(doc, _chat.kind))
        MenuEntry(
          icon: AppIcon.silent,
          label: l10n.composerQuiet,
          onPressed: () => _chat.onPost?.call(doc.id, quiet: true),
        ),
      MenuEntry(
        icon: doc.kept ? AppIcon.remove : AppIcon.saved,
        label: switch ((gif, doc.kept)) {
          (true, true) => l10n.stockGifForget,
          (true, false) => l10n.stockGifKeep,
          (false, true) => l10n.stockUnfave,
          (false, false) => l10n.stockFave,
        },
        onPressed: () => _library.keep(doc, on: !doc.kept),
      ),
    ];
  }

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final double height = (MediaQuery.sizeOf(context).height / 2 - 80)
        .clamp(180, 340)
        .toDouble();
    return Semantics(
      container: true,
      explicitChildNodes: true,
      label: l10n.stockPanel,
      // Поле лишається в роботі: емодзі ставлять на місце курсора, і фокус іде далі.
      child: TextFieldTapRegion(
        child: FocusTraversalGroup(
          child: SizedBox(
            height: height,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              spacing: 4,
              children: <Widget>[
                _top(l10n),
                ?_strip(l10n),
                Expanded(child: _content(l10n)),
              ],
            ),
          ),
        ),
      ),
    );
  }

  Widget _top(AppLocalizations l10n) => Row(
    spacing: 4,
    children: <Widget>[
      if (!_isSecret)
        for (final (PanelTab tab, AppIcon icon, String tip)
            in <(PanelTab, AppIcon, String)>[
              (PanelTab.emoji, AppIcon.emoji, l10n.stockEmoji),
              (PanelTab.stickers, AppIcon.stickers, l10n.stockStickers),
              (PanelTab.gifs, AppIcon.gif, l10n.stockGifs),
            ])
          Semantics(
            selected: tab == _tab,
            child: IconAction(
              icon: icon,
              tip: tip,
              color: tab == _tab ? ColorRole.composerSend : ColorRole.iconFg,
              onPressed: () => _show(tab),
            ),
          ),
      Expanded(
        child: SearchField(
          controller: _query,
          focusNode: _searchFocus,
          onChanged: _search,
          onSubmitted: _search,
          onDown: _searchFocus.nextFocus,
          onClose: () {
            _query.clear();
            _search();
          },
          closes: _query.text.isNotEmpty,
        ),
      ),
      IconAction(
        icon: AppIcon.close,
        tip: l10n.stockClose,
        onPressed: _chat.toggleStock,
      ),
    ],
  );

  /// Смуга розділів і наборів; `null` — вибирати нема з чого.
  Widget? _strip(AppLocalizations l10n) {
    final PanelPlace? place = _library.placeOf(_tab);
    final bool searches = _library.query.isNotEmpty;
    void set(StickerSet set) {
      if (searches) {
        setState(() => _found = set.id);
        _library.showSet(set.id);
      } else {
        _library.choose(_tab, placeOfSet(set.id));
      }
    }

    final List<StickerSet> sets =
        (searches ? _library.foundSets(_tab) : _library.setsOf(_tab)) ??
        const <StickerSet>[];
    final List<Widget> marks = <Widget>[
      if (searches && sets.isNotEmpty)
        _mark(
          label: l10n.stockFound,
          on: _found == null,
          onTap: () => setState(() => _found = null),
          child: const AppIconView(AppIcon.search, size: 20),
        ),
      if (!searches && _tab == PanelTab.emoji) ...<Widget>[
        if (_library.used.isNotEmpty)
          _mark(
            label: l10n.stockRecent,
            on: place == null && _part == null,
            onTap: () => _pick(null),
            child: const AppIconView(AppIcon.schedule, size: 20),
          ),
        for (final EmojiGroup group in EmojiGroup.values)
          _mark(
            label: _groupName(l10n, group),
            on: place == null && _part == group,
            onTap: () => _pick(group),
            child: Text(
              _marks[group]!,
              textScaler: TextScaler.noScaling,
              style: Look.of(context)
                  .text(TextRole.section, ColorRole.composerFg),
            ),
          ),
      ],
      if (!searches && _tab == PanelTab.stickers)
        for (final (PanelPlace own, AppIcon icon, String label)
            in <(PanelPlace, AppIcon, String)>[
              (recentStickers, AppIcon.schedule, l10n.stockRecent),
              (favedStickers, AppIcon.saved, l10n.stockFaved),
            ])
          _mark(
            label: label,
            on: (place ?? recentStickers) == own,
            onTap: () => _library.choose(_tab, own),
            child: AppIconView(icon, size: 20),
          ),
      if (!_isSecret)
        for (final StickerSet one in sets)
          _mark(
            key: ValueKey<int>(one.id),
            label: one.title,
            on: searches ? _found == one.id : place == placeOfSet(one.id),
            onTap: () => set(one),
            child: SetMark(library: _library, set: one),
          ),
    ];
    return marks.isEmpty
        ? null
        : SizedBox(
            height: 36,
            child: ListView.builder(
              scrollDirection: Axis.horizontal,
              itemCount: marks.length,
              itemBuilder: (_, int index) => marks[index],
            ),
          );
  }

  void _pick(_Part part) {
    setState(() => _part = part);
    _library.leaveSet(PanelTab.emoji);
  }

  Widget _mark({
    required String label,
    required bool on,
    required VoidCallback onTap,
    required Widget child,
    Key? key,
  }) => SizedBox(
    key: key,
    width: 40,
    child: Semantics(
      selected: on,
      child: Material(
        color: Look.of(context)
            .color(on ? ColorRole.windowBgRipple : ColorRole.composerBg),
        borderRadius: BorderRadius.circular(6),
        child: StockCell(label: label, onTap: onTap, child: child),
      ),
    ),
  );

  Widget _content(AppLocalizations l10n) {
    if (_library.query.isNotEmpty) {
      final int? set = _found;
      return set == null
          ? _results(l10n)
          : _setView(l10n, _library.setOf(set), placeOfSet(set));
    }
    final PanelPlace? place = _library.placeOf(_tab);
    if (place != null && place.kind == PlaceKind.set) {
      return _setView(l10n, _library.setOf(place.set), place);
    }
    return switch (_tab) {
      PanelTab.emoji => _emoji(switch (_part) {
        null => _library.used,
        final EmojiGroup group => emojiIn(group).map(TextGlyph.new).toList(),
      }),
      PanelTab.stickers => _docs(l10n, place ?? recentStickers),
      PanelTab.gifs => _docs(l10n, savedGifs),
    };
  }

  /// Набір: назва й «додати» чи «прибрати» над стікерами.
  Widget _setView(AppLocalizations l10n, StickerSet? set, PanelPlace place) =>
      Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: <Widget>[
          if (set != null) SetHead(library: _library, set: set),
          Expanded(child: _docs(l10n, place)),
        ],
      );

  /// Знайдене: звичайні емодзі — тут-таки, решту шукає сервер.
  Widget _results(AppLocalizations l10n) {
    if (_tab != PanelTab.emoji) {
      return _docs(l10n, foundIn(_tab));
    }
    final List<String> plain = findEmoji(
      _library.query,
      Localizations.localeOf(context).languageCode,
    );
    final List<StockDoc> own = _isSecret
        ? const <StockDoc>[]
        : _library.docsOf(foundIn(PanelTab.emoji)) ?? const <StockDoc>[];
    if (plain.isEmpty && own.isEmpty) {
      return _isSecret
          ? _note(l10n.stockNothing)
          : _docs(l10n, foundIn(PanelTab.emoji));
    }
    return _emoji(<Glyph>[
      ...plain.map(TextGlyph.new),
      for (final StockDoc doc in own) CustomGlyph(doc.id),
    ]);
  }

  Widget _emoji(List<Glyph> glyphs) => GridView.builder(
    padding: const EdgeInsets.symmetric(horizontal: 4),
    gridDelegate: const SliverGridDelegateWithMaxCrossAxisExtent(
      maxCrossAxisExtent: EmojiCell.side,
      mainAxisExtent: EmojiCell.side,
    ),
    itemCount: glyphs.length,
    itemBuilder: (BuildContext context, int index) => switch (glyphs[index]) {
      TextGlyph(:final String text) => EmojiCell(text, onTake: _takeEmoji),
      CustomGlyph(:final int id) => _custom(id),
    },
  );

  Widget _custom(int id) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final StockDoc? doc = _library[id];
    final bool may =
        doc != null && !_isSecret && _library.maySend(doc, _chat.kind);
    return StockCell(
      key: ValueKey<int>(id),
      label: <String>[
        doc?.emoji ?? l10n.chatLoading,
        if (doc != null && !may) l10n.stockPremium,
      ].join(' · '),
      onTap: !may
          ? null
          : () => _library.waits(id) ? _library.load(id) : _takeCustom(doc),
      onPoint: (bool on) => _library.point(id, on: on),
      child: EmojiFace(
        id,
        text: '',
        style: Look.of(context).text(TextRole.title, ColorRole.composerFg),
        side: EmojiCell.side - 8,
      ),
    );
  }

  Widget _docs(AppLocalizations l10n, PanelPlace place) {
    final List<StockDoc>? docs = _library.docsOf(place);
    final PanelFailed? failed = _library.failureOf(place);
    if (docs == null || docs.isEmpty) {
      return failed != null
          ? _retry(l10n, place, failed)
          : docs == null || !_library.isWhole(place)
          ? Center(
              child: CircularProgressIndicator(
                semanticsLabel: l10n.chatLoading,
              ),
            )
          : _note(switch (place.kind) {
              PlaceKind.found => l10n.stockNothing,
              PlaceKind.faved => l10n.stockNoFaved,
              PlaceKind.gifs => l10n.stockNoGifs,
              _ => l10n.stockEmpty,
            });
    }
    final bool emoji = _tab == PanelTab.emoji;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        Expanded(
          child: StockGrid(
            // Інший набір — інша сітка, і починається вона згори.
            key: ValueKey<PanelPlace>(place),
            library: _library,
            docs: docs,
            chat: _chat.kind,
            emoji: emoji,
            onTake: emoji ? _takeCustom : _post,
            items: emoji ? null : _items,
            onEnd: place.kind == PlaceKind.found ? _library.more : null,
          ),
        ),
        if (failed != null) _retry(l10n, place, failed),
      ],
    );
  }

  Widget _note(String text) => Center(
    child: Text(
      text,
      textAlign: TextAlign.center,
      style: Look.of(context).text(TextRole.body, ColorRole.windowSubFg),
    ),
  );

  Widget _retry(AppLocalizations l10n, PanelPlace place, PanelFailed failed) =>
      StockFailure(failed: failed, onAgain: () => _library.again(place));

  static String _groupName(AppLocalizations l10n, EmojiGroup group) =>
      switch (group) {
        EmojiGroup.smileys => l10n.emojiSmileys,
        EmojiGroup.people => l10n.emojiPeople,
        EmojiGroup.nature => l10n.emojiNature,
        EmojiGroup.food => l10n.emojiFood,
        EmojiGroup.travel => l10n.emojiTravel,
        EmojiGroup.activity => l10n.emojiActivity,
        EmojiGroup.objects => l10n.emojiObjects,
        EmojiGroup.symbols => l10n.emojiSymbols,
        EmojiGroup.flags => l10n.emojiFlags,
      };
}

/// Не прийшло: чому, і спитати знову.
class StockFailure extends StatelessWidget {
  const StockFailure({required this.failed, required this.onAgain, super.key});

  final PanelFailed failed;
  final VoidCallback onAgain;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    return Center(
      child: Wrap(
        alignment: WrapAlignment.center,
        crossAxisAlignment: WrapCrossAlignment.center,
        spacing: 8,
        children: <Widget>[
          Text(
            refusalText(l10n, failed.reason),
            textAlign: TextAlign.center,
            style: Look.of(context).text(TextRole.body, ColorRole.dangerFg),
          ),
          TextButton(onPressed: onAgain, child: Text(l10n.stockRetry)),
        ],
      ),
    );
  }
}

/// Назва набору, скільки в ньому, і «додати» чи «прибрати».
class SetHead extends StatelessWidget {
  const SetHead({required this.library, required this.set, super.key});

  final Library library;
  final StickerSet set;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 8),
      child: Row(
        spacing: 8,
        children: <Widget>[
          Expanded(
            child: Text(
              set.title,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: look.text(TextRole.body, ColorRole.windowBoldFg),
            ),
          ),
          Text(
            set.count.toString(),
            style: look.text(TextRole.small, ColorRole.windowSubFg),
          ),
          TextButton(
            onPressed: () => library.keepSet(set, on: !set.added),
            child: Text(set.added ? l10n.stockSetRemove : l10n.stockSetAdd),
          ),
        ],
      ),
    );
  }
}
