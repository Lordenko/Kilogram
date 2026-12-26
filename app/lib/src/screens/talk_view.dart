import 'package:material_ui/material_ui.dart';

import '../chats/chats.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/parts/icon_action.dart';
import '../design/parts/settings.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/entry_field.dart';
import '../widgets/screen_body.dart';
import 'ask_panel.dart';
import 'chat_texts.dart';
import 'folder_places.dart';
import 'folder_tags.dart';

/// «Чати й папки»: про що перепитувати й папки.
class TalkView extends StatefulWidget {
  const TalkView({required this.chats, required this.onBack, super.key});

  final Chats chats;
  final VoidCallback onBack;

  @override
  State<TalkView> createState() => _TalkViewState();
}

class _TalkViewState extends State<TalkView> {
  /// Питаємо, чи прочитати все.
  bool _reading = false;

  Chats get _chats => widget.chats;

  @override
  void dispose() {
    // Склад папки, який лишився б, відкрився б наступного разу сам.
    WidgetsBinding.instance.addPostFrameCallback((_) => _chats.closeFolder());
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: Listenable.merge(<Listenable>[_chats, _chats.acts]),
    builder: (BuildContext context, Widget? _) {
      final AppLocalizations l10n = AppLocalizations.of(context);
      final FolderBody? folder = _chats.folder;
      return ScreenBody(
        // Інша сторінка починається згори, а не там, докуди прогорнули попередню.
        key: ValueKey<int?>(folder?.id),
        children: folder == null
            ? _all(l10n)
            : <Widget>[
                FolderEditor(
                  // Інша папка — інші поля.
                  key: ValueKey<int>(folder.id),
                  chats: _chats,
                  folder: folder,
                  local: _chats.folderLocal,
                  onDone: _chats.closeFolder,
                ),
              ],
      );
    },
  );

  List<Widget> _all(AppLocalizations l10n) {
    final ChatPrefs prefs = _chats.prefs;
    final List<Folder> folders = _chats.folders.folders;
    return <Widget>[
      ScreenTitle(l10n.talkTitle),
      if (_chats.folderTrouble case final ChatRefusal trouble)
        ErrorNote(refusalText(l10n, trouble)),
      SwitchListTile(
        title: Text(l10n.talkConfirm),
        subtitle: Text(l10n.talkConfirmHint),
        value: prefs.confirm,
        onChanged: (bool on) => _chats.setPrefs(prefs.copyWith(confirm: on)),
      ),
      SwitchListTile(
        title: Text(l10n.talkForAll),
        subtitle: Text(l10n.talkForAllHint),
        value: prefs.forAll,
        onChanged: (bool on) => _chats.setPrefs(prefs.copyWith(forAll: on)),
      ),
      SwitchListTile(
        title: Text(l10n.dutyPreviews),
        subtitle: Text(l10n.dutyPreviewsHint),
        value: prefs.previews,
        onChanged: (bool on) => _chats.setPrefs(prefs.copyWith(previews: on)),
      ),
      if (_reading)
        AskPanel(
          text: l10n.actReadAllAsk,
          action: l10n.actRead,
          danger: false,
          onNo: () => setState(() => _reading = false),
          onYes: (_) {
            _chats.readAll(ChatPlace.all);
            setState(() => _reading = false);
          },
        )
      else
        SettingsRow(
          icon: AppIcon.read,
          label: l10n.actReadAll,
          onTap: () => setState(() => _reading = true),
        ),
      SwitchListTile(
        title: Text(l10n.actTags),
        subtitle: Text(
          _chats.acts.tags.allowed ? l10n.actTagsHint : l10n.actTagsPremium,
        ),
        value: _chats.acts.tags.on,
        onChanged: _chats.acts.tags.allowed
            ? (bool on) => _chats.acts.showTags(on: on)
            : null,
      ),
      SettingsSection(
        title: l10n.talkFolders,
        about: l10n.talkFoldersHint,
        children: <Widget>[
          for (final (int index, Folder folder) in folders.indexed)
            SettingsRow(
              icon: folder.id == 0
                  ? AppIcon.folderAll
                  : folderIcon(folder.emoticon),
              label: folderTitle(l10n, folder),
              value: folder.id < 0 ? l10n.talkFolderLocal : null,
              onTap: folder.id == 0 ? null : () => _chats.editFolder(folder.id),
              trailing: index == 0
                  ? null
                  // Стрілка вгору — та сама, що вниз, але перевернута.
                  : RotatedBox(
                      quarterTurns: 2,
                      child: IconAction(
                        icon: AppIcon.down,
                        tip: l10n.talkFolderUp(folderTitle(l10n, folder)),
                        onPressed: () => _raise(folders, index),
                      ),
                    ),
            ),
          SettingsRow(
            icon: AppIcon.folderAdd,
            label: l10n.talkFolderNew,
            onTap: () => _chats.editFolder(0),
          ),
          SettingsRow(
            icon: AppIcon.folderAdd,
            label: l10n.talkFolderNewLocal,
            onTap: () => _chats.editFolder(0, local: true),
          ),
        ],
      ),
      OutlinedButton(onPressed: widget.onBack, child: Text(l10n.actionBack)),
    ];
  }

  void _raise(List<Folder> folders, int index) {
    final List<int> ids = <int>[for (final Folder folder in folders) folder.id];
    final int moved = ids.removeAt(index);
    _chats.orderFolders(ids..insert(index - 1, moved));
  }
}

/// Одна папка: назва, кого вона бере й названі прямо чати.
class FolderEditor extends StatefulWidget {
  const FolderEditor({
    required this.chats,
    required this.folder,
    required this.local,
    required this.onDone,
    super.key,
  });

  final Chats chats;
  final FolderBody folder;

  /// Лише на цьому пристрої.
  final bool local;
  final VoidCallback onDone;

  @override
  State<FolderEditor> createState() => _FolderEditorState();
}

class _FolderEditorState extends State<FolderEditor> {
  late final TextEditingController _title = TextEditingController(
    text: widget.folder.title,
  );
  late FolderRules _rules = widget.folder.rules;
  late List<FolderChat> _named = widget.folder.chats;
  bool _tooLong = false;
  bool _deleting = false;

  FolderBody get _folder => widget.folder;

  @override
  void dispose() {
    _title.dispose();
    super.dispose();
  }

  /// Порожньої папки сервер не бере: у ній має бути хоч щось.
  bool get _isFull =>
      _rules.contacts ||
      _rules.strangers ||
      _rules.groups ||
      _rules.channels ||
      _rules.bots ||
      _named.any((FolderChat chat) => chat.how >= 0);

  void _save() {
    final String title = _title.text.trim();
    if (title.isEmpty || !_isFull) {
      return;
    }
    if (title.runes.length > folderTitleMax) {
      setState(() => _tooLong = true);
      return;
    }
    final bool taken = widget.chats.saveFolder(
      FolderBody(
        id: _folder.id,
        title: title,
        emoticon: _folder.emoticon,
        rules: _rules,
        shared: _folder.shared,
        chats: _named,
      ),
      local: widget.local,
    );
    if (taken) {
      widget.onDone();
    } else {
      setState(() => _tooLong = true);
    }
  }

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: screenGap,
      children: <Widget>[
        ScreenTitle(_folder.id == 0 ? l10n.talkFolderNew : l10n.talkFolderEdit),
        if (widget.local)
          Text(l10n.talkFolderLocalHint, textAlign: TextAlign.center),
        EntryField(
          controller: _title,
          label: l10n.talkFolderName,
          onChanged: () => setState(() => _tooLong = false),
          onSubmitted: _save,
        ),
        if (_tooLong)
          ErrorNote(l10n.talkNameTooLong)
        else if (widget.chats.folderTrouble case final ChatRefusal trouble)
          ErrorNote(refusalText(l10n, trouble)),
        // Склад спільної папки міняє лише її господар.
        if (_folder.shared)
          Text(l10n.talkFolderShared, textAlign: TextAlign.center)
        else ...<Widget>[
          SettingsSection(title: l10n.talkFolderTakes, children: _takes(l10n)),
          SettingsSection(title: l10n.talkFolderSkips, children: _skips(l10n)),
          SettingsSection(
            title: l10n.talkFolderChats,
            about: l10n.talkFolderChatsHint,
            children: <Widget>[
              for (final FolderChat chat in _named)
                SettingsRow(
                  label: chat.title.isEmpty ? l10n.chatDeleted : chat.title,
                  value: chat.how < 0 ? l10n.talkFolderExcluded : null,
                  onTap: null,
                  trailing: IconAction(
                    icon: AppIcon.close,
                    tip: l10n.talkFolderForget(chat.title),
                    onPressed: () => setState(
                      () => _named = <FolderChat>[
                        for (final FolderChat other in _named)
                          if (other.chat != chat.chat) other,
                      ],
                    ),
                  ),
                ),
            ],
          ),
        ],
        if (_folder.id > 0 && widget.chats.acts.tags.allowed)
          SettingsSection(
            title: l10n.actTagColor,
            children: <Widget>[_colors(l10n)],
          ),
        if (_deleting)
          AskPanel(
            text: l10n.talkFolderDeleteAsk,
            action: l10n.talkFolderDelete,
            onNo: () => setState(() => _deleting = false),
            onYes: (_) {
              widget.chats.deleteFolder(_folder.id);
              widget.onDone();
            },
          )
        else ...<Widget>[
          FilledButton(
            onPressed: _title.text.trim().isEmpty || !_isFull ? null : _save,
            child: Text(l10n.composerSave),
          ),
          if (_folder.id != 0)
            OutlinedButton(
              onPressed: () => setState(() => _deleting = true),
              child: Text(l10n.talkFolderDelete),
            ),
          OutlinedButton(
            onPressed: widget.onDone,
            child: Text(l10n.actionCancel),
          ),
        ],
      ],
    );
  }

  /// Колір тегу міняється одразу: разом із рештою папки сервер його не бере.
  Widget _colors(AppLocalizations l10n) {
    final int? now = widget.chats.acts.colorOf(_folder.id);
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 16),
      child: Wrap(
        spacing: 8,
        runSpacing: 8,
        children: <Widget>[
          for (final int? color in <int?>[
            null,
            for (int i = 0; i < tagColors; i++) i,
          ])
            TagChoice(
              color: color,
              selected: now == color,
              label: color == null
                  ? l10n.actTagNone
                  : l10n.actTagNumber(color + 1),
              onTap: () => widget.chats.acts.colorTag(_folder.id, color),
            ),
        ],
      ),
    );
  }

  Widget _rule(String label, bool value, FolderRules Function(bool on) next) =>
      CheckboxListTile(
        title: Text(label),
        value: value,
        controlAffinity: ListTileControlAffinity.leading,
        onChanged: (bool? on) => setState(() => _rules = next(on!)),
      );

  List<Widget> _takes(AppLocalizations l10n) => <Widget>[
    _rule(
      l10n.talkRuleContacts,
      _rules.contacts,
      (bool on) => _rules.copyWith(contacts: on),
    ),
    _rule(
      l10n.talkRuleStrangers,
      _rules.strangers,
      (bool on) => _rules.copyWith(strangers: on),
    ),
    _rule(
      l10n.talkRuleGroups,
      _rules.groups,
      (bool on) => _rules.copyWith(groups: on),
    ),
    _rule(
      l10n.talkRuleChannels,
      _rules.channels,
      (bool on) => _rules.copyWith(channels: on),
    ),
    _rule(
      l10n.talkRuleBots,
      _rules.bots,
      (bool on) => _rules.copyWith(bots: on),
    ),
  ];

  List<Widget> _skips(AppLocalizations l10n) => <Widget>[
    _rule(
      l10n.talkRuleMuted,
      _rules.noMuted,
      (bool on) => _rules.copyWith(noMuted: on),
    ),
    _rule(
      l10n.talkRuleRead,
      _rules.noRead,
      (bool on) => _rules.copyWith(noRead: on),
    ),
    _rule(
      l10n.talkRuleArchived,
      _rules.noArchived,
      (bool on) => _rules.copyWith(noArchived: on),
    ),
  ];
}
