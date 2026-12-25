import 'package:material_ui/material_ui.dart';

import '../actions/action.dart';
import '../actions/folder_acts.dart';
import '../chats/chats.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/app_icon.dart';
import '../design/parts/menu_entry.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/drop_frame.dart';
import '../widgets/mouse_drag.dart';
import '../widgets/row_menu.dart';
import 'chat_slots.dart' show MessageAction;

/// Значок папки за емодзі, яким його називає сервер (`ui/filter_icons.cpp` Telegram Desktop).
AppIcon folderIcon(String emoticon) =>
    switch (emoticon.replaceAll('\uFE0F', '')) {
      '🐱' => AppIcon.folderCat,
      '📕' => AppIcon.folderBook,
      '💰' => AppIcon.folderMoney,
      '🎮' => AppIcon.folderGame,
      '💡' => AppIcon.folderLight,
      '👌' => AppIcon.folderLike,
      '🎵' => AppIcon.folderNote,
      '🎨' => AppIcon.folderPalette,
      '✈' => AppIcon.folderTravel,
      '⚽' => AppIcon.folderSport,
      '⭐' => AppIcon.folderFavorite,
      '🎓' => AppIcon.folderStudy,
      '🛫' => AppIcon.folderAirplane,
      '👤' => AppIcon.folderPrivate,
      '👥' => AppIcon.folderGroup,
      '💬' => AppIcon.folderAll,
      '✅' => AppIcon.folderUnread,
      '🤖' => AppIcon.folderBot,
      '👑' => AppIcon.folderCrown,
      '🌹' => AppIcon.folderFlower,
      '🏠' => AppIcon.folderHome,
      '❤' => AppIcon.folderLove,
      '🎭' => AppIcon.folderMask,
      '🍸' => AppIcon.folderParty,
      '📈' => AppIcon.folderTrade,
      '💼' => AppIcon.folderWork,
      '🔔' => AppIcon.folderUnmuted,
      '📢' => AppIcon.folderChannel,
      '📋' => AppIcon.folderSetup,
      _ => AppIcon.folderCustom,
    };

String folderTitle(AppLocalizations l10n, Folder folder) =>
    folder.id == 0 ? l10n.talkAllChats : folder.title;

/// Одне місце в переліку: папка чи архів.
typedef _Place = ({AppIcon icon, String title, int unread, ChatPlace place});

List<_Place> _placesOf(AppLocalizations l10n, Chats chats) => <_Place>[
  for (final Folder folder in chats.folders.folders)
    (
      icon: folder.id == 0 ? AppIcon.folderAll : folderIcon(folder.emoticon),
      title: folderTitle(l10n, folder),
      unread: folder.unread,
      place: folder.id == 0 ? ChatPlace.all : ChatPlace.folder(folder.id),
    ),
  if (chats.folders.archived > 0)
    (
      icon: AppIcon.archive,
      title: l10n.chatArchive,
      unread: chats.folders.archivedUnread,
      place: ChatPlace.archive,
    ),
];

/// Чи є між чим вибирати: самі «усі чати» — не перелік.
bool hasFolders(Chats chats) =>
    chats.folders.folders.any((Folder folder) => folder.id != 0) ||
    chats.folders.archived > 0;

/// Меню папок: дії — з реєстру.
class _PlaceMenu extends StatelessWidget {
  const _PlaceMenu({
    required this.chats,
    required this.menu,
    required this.onEdit,
    required this.child,
  });

  final Chats chats;
  final GlobalKey<RowMenuState> menu;
  final VoidCallback onEdit;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    return RowMenu(
      key: menu,
      label: l10n.actFolder,
      items: (Object of) {
        final _Place place = of as _Place;
        return <Widget>[
          for (final MessageAction one in bound(
            folderActs,
            l10n,
            FolderScope(
              chats,
              place.place,
              title: place.title,
              unread: place.unread,
              onEdit: onEdit,
            ),
          ))
            MenuEntry(icon: one.icon, label: one.label, onPressed: one.run),
        ];
      },
      child: child,
    );
  }
}

/// Місце, на яке можна покласти чат (у папку чи в архів) або іншу папку — поміняти порядок.
class _Drop extends StatelessWidget {
  const _Drop({
    required this.chats,
    required this.place,
    required this.onMenu,
    required this.child,
  });

  final Chats chats;
  final _Place place;
  final ValueChanged<Offset> onMenu;
  final Widget child;

  bool _takes(Object what) => switch (what) {
    ChatRow() => chats.canPut(what, place.place),
    ChatPlace() =>
      what != place.place && place.place.kind != ChatPlaceKind.archive,
    _ => false,
  };

  void _take(Object what) {
    switch (what) {
      case ChatRow():
        chats.put(what, place.place);
      case ChatPlace():
        chats.moveFolder(what, place.place);
    }
  }

  @override
  Widget build(BuildContext context) => DragTarget<Object>(
    onWillAcceptWithDetails: (DragTargetDetails<Object> over) =>
        _takes(over.data),
    onAcceptWithDetails: (DragTargetDetails<Object> over) => _take(over.data),
    builder: (_, List<Object?> over, _) {
      final Widget item = DropFrame(
        on: over.isNotEmpty,
        child: GestureDetector(
          excludeFromSemantics: true,
          onSecondaryTapUp: (TapUpDetails tap) => onMenu(tap.globalPosition),
          onLongPressStart: (LongPressStartDetails press) =>
              onMenu(press.globalPosition),
          child: child,
        ),
      );
      // Архів завжди останній.
      return place.place.kind == ChatPlaceKind.archive
          ? item
          : MouseDrag<ChatPlace>(
              data: place.place,
              feedback: DragPill(place.title),
              child: item,
            );
    },
  );
}

/// Стовпець папок ліворуч від списку.
class FoldersColumn extends StatefulWidget {
  const FoldersColumn({required this.chats, required this.onEdit, super.key});

  final Chats chats;
  final VoidCallback onEdit;

  @override
  State<FoldersColumn> createState() => _FoldersColumnState();
}

class _FoldersColumnState extends State<FoldersColumn> {
  final GlobalKey<RowMenuState> _menu = GlobalKey<RowMenuState>();

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    final Chats chats = widget.chats;
    return SizedBox(
      width: look.metric(Metric.windowFoldersWidth),
      child: Material(
        color: look.color(ColorRole.foldersBg),
        child: _PlaceMenu(
          chats: chats,
          menu: _menu,
          onEdit: widget.onEdit,
          child: ListView(
            children: <Widget>[
              for (final _Place place in _placesOf(l10n, chats))
                _Drop(
                  chats: chats,
                  place: place,
                  onMenu: (Offset at) => _menu.currentState?.open(place, at),
                  child: _Item(
                    icon: place.icon,
                    title: place.title,
                    unread: place.unread,
                    open: chats.place == place.place,
                    onTap: () => chats.show(place.place),
                  ),
                ),
              _Item(
                icon: AppIcon.folderEdit,
                title: l10n.talkFoldersEdit,
                unread: 0,
                open: null,
                onTap: widget.onEdit,
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _Item extends StatefulWidget {
  const _Item({
    required this.icon,
    required this.title,
    required this.unread,
    required this.open,
    required this.onTap,
  });

  final AppIcon icon;
  final String title;
  final int unread;

  /// `null` — це не місце, а дія.
  final bool? open;
  final VoidCallback onTap;

  @override
  State<_Item> createState() => _ItemState();
}

class _ItemState extends State<_Item> {
  bool _over = false;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    final Tone tone = Tone(over: _over, active: widget.open ?? false);
    return Semantics(
      container: true,
      button: true,
      selected: widget.open,
      label: <String>[
        widget.title,
        if (widget.unread > 0) l10n.talkFolderUnread(widget.unread),
      ].join(', '),
      excludeSemantics: true,
      onTap: widget.onTap,
      child: Material(
        color: look.color(ColorRole.foldersBg, tone),
        child: InkWell(
          onTap: widget.onTap,
          onHover: (bool over) => setState(() => _over = over),
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 4, vertical: 10),
            child: Column(
              spacing: 4,
              children: <Widget>[
                Stack(
                  clipBehavior: Clip.none,
                  children: <Widget>[
                    AppIconView(
                      widget.icon,
                      color: look.color(ColorRole.foldersIcon, tone),
                    ),
                    if (widget.unread > 0)
                      Positioned(
                        left: 16,
                        top: -6,
                        child: _Badge(count: widget.unread),
                      ),
                  ],
                ),
                Text(
                  widget.title,
                  maxLines: 2,
                  textAlign: TextAlign.center,
                  overflow: TextOverflow.ellipsis,
                  style: look.text(TextRole.folder, ColorRole.foldersFg, tone),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class _Badge extends StatelessWidget {
  const _Badge({required this.count});

  static const double _height = 17;

  final int count;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    return Container(
      height: _height,
      constraints: const BoxConstraints(minWidth: _height),
      padding: const EdgeInsets.symmetric(horizontal: 4),
      decoration: BoxDecoration(
        color: look.color(ColorRole.foldersBadgeBg),
        borderRadius: BorderRadius.circular(_height / 2),
      ),
      child: Center(
        widthFactor: 1,
        child: Text(
          count > 999 ? '999+' : '$count',
          textScaler: TextScaler.noScaling,
          style: look.text(TextRole.badge, ColorRole.foldersBadgeFg),
        ),
      ),
    );
  }
}

/// Ті самі папки одним рядком: у вузькому вікні стовпцеві немає місця.
class FoldersStrip extends StatefulWidget {
  const FoldersStrip({required this.chats, required this.onEdit, super.key});

  final Chats chats;
  final VoidCallback onEdit;

  @override
  State<FoldersStrip> createState() => _FoldersStripState();
}

class _FoldersStripState extends State<FoldersStrip> {
  final GlobalKey<RowMenuState> _menu = GlobalKey<RowMenuState>();

  Chats get chats => widget.chats;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    return Material(
      color: look.color(ColorRole.windowBg),
      child: _PlaceMenu(
        chats: chats,
        menu: _menu,
        onEdit: widget.onEdit,
        child: SingleChildScrollView(
          scrollDirection: Axis.horizontal,
          padding: const EdgeInsets.symmetric(horizontal: 6),
          child: Row(
            children: <Widget>[
              for (final _Place place in _placesOf(l10n, chats))
                _Drop(
                  chats: chats,
                  place: place,
                  onMenu: (Offset at) => _menu.currentState?.open(place, at),
                  child: _tab(l10n, look, place),
                ),
            ],
          ),
        ),
      ),
    );
  }

  Widget _tab(AppLocalizations l10n, Look look, _Place place) {
    final bool open = chats.place == place.place;
    return Semantics(
      container: true,
      button: true,
      selected: open,
      label: <String>[
        place.title,
        if (place.unread > 0) l10n.talkFolderUnread(place.unread),
      ].join(', '),
      excludeSemantics: true,
      onTap: () => chats.show(place.place),
      child: InkWell(
        onTap: () => chats.show(place.place),
        child: Container(
          constraints: const BoxConstraints(minHeight: 36),
          padding: const EdgeInsets.symmetric(horizontal: 10),
          decoration: BoxDecoration(
            border: Border(
              bottom: BorderSide(
                color: look.color(
                  open ? ColorRole.accentBg : ColorRole.windowBg,
                ),
                width: 2,
              ),
            ),
          ),
          child: Row(
            spacing: 6,
            children: <Widget>[
              Text(
                place.title,
                maxLines: 1,
                style: look.text(
                  TextRole.body,
                  open ? ColorRole.linkFg : ColorRole.windowSubFg,
                ),
              ),
              if (place.unread > 0) _Badge(count: place.unread),
            ],
          ),
        ),
      ),
    );
  }
}
