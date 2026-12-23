import 'package:material_ui/material_ui.dart';

import '../chats/chats.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/app_icon.dart';
import '../l10n/generated/app_localizations.dart';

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

/// Стовпець папок ліворуч від списку.
class FoldersColumn extends StatelessWidget {
  const FoldersColumn({required this.chats, required this.onEdit, super.key});

  final Chats chats;
  final VoidCallback onEdit;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    return SizedBox(
      width: look.metric(Metric.windowFoldersWidth),
      child: Material(
        color: look.color(ColorRole.foldersBg),
        child: ListView(
          children: <Widget>[
            for (final _Place place in _placesOf(l10n, chats))
              _Item(
                icon: place.icon,
                title: place.title,
                unread: place.unread,
                open: chats.place == place.place,
                onTap: () => chats.show(place.place),
              ),
            _Item(
              icon: AppIcon.folderEdit,
              title: l10n.talkFoldersEdit,
              unread: 0,
              open: null,
              onTap: onEdit,
            ),
          ],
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
class FoldersStrip extends StatelessWidget {
  const FoldersStrip({required this.chats, super.key});

  final Chats chats;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    return Material(
      color: look.color(ColorRole.windowBg),
      child: SingleChildScrollView(
        scrollDirection: Axis.horizontal,
        padding: const EdgeInsets.symmetric(horizontal: 6),
        child: Row(
          children: <Widget>[
            for (final _Place place in _placesOf(l10n, chats))
              _tab(l10n, look, place),
          ],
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
