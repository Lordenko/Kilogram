import 'package:flutter/widgets.dart';

import '../chats/acts.dart';
import '../chats/chats.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../l10n/generated/app_localizations.dart';
import 'action.dart';

/// Місце в переліку папок: папка, «усі чати» чи архів.
class FolderScope {
  const FolderScope(
    this.chats,
    this.place, {
    required this.title,
    required this.unread,
    required this.onEdit,
  });

  final Chats chats;
  final ChatPlace place;
  final String title;
  final int unread;

  /// Відкрити налаштування папок; `null` — звідси їх не відкрити.
  final VoidCallback? onEdit;

  /// Справжня папка, а не «усі чати» й не архів.
  bool get isFolder => place.kind == ChatPlaceKind.folder;
}

/// Усе, що можна зробити з папкою, — у порядку меню.
final List<AppAction<FolderScope>> folderActs = <AppAction<FolderScope>>[
  AppAction<FolderScope>(
    'folder.readAll',
    icon: AppIcon.read,
    name: (AppLocalizations l10n, _) => l10n.actReadAll,
    when: (FolderScope of) => of.unread > 0,
    run: (FolderScope of) => of.chats.acts.open(
      ReadAllSheet(of.place, of.place == ChatPlace.all ? '' : of.title),
    ),
  ),
  AppAction<FolderScope>(
    'folder.edit',
    icon: AppIcon.folderEdit,
    name: (AppLocalizations l10n, _) => l10n.actFolderEdit,
    when: (FolderScope of) => of.isFolder && of.onEdit != null,
    run: (FolderScope of) {
      of.chats.editFolder(of.place.folder);
      of.onEdit!();
    },
  ),
  AppAction<FolderScope>(
    'folder.share',
    icon: AppIcon.link,
    name: (AppLocalizations l10n, _) => l10n.actFolderShare,
    // Про папку цього пристрою сервер не знає: ділитись нема чим.
    when: (FolderScope of) => of.isFolder && of.place.folder > 0,
    run: (FolderScope of) =>
        of.chats.acts.open(InvitesSheet(of.place.folder, of.title)),
  ),
];
