import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../chats/chats.dart';
import '../chats/search.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/avatar.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/entry_field.dart';
import '../widgets/sheet_layer.dart';
import 'chat_texts.dart';

/// Вибраний чат чи людина.
typedef PickedPeer = ({int chat, String title});

/// Вибрати людину чи чат: спершу — зі свого списку, а з набраним — серед знайдених.
class PeerPicker extends StatefulWidget {
  const PeerPicker({
    required this.chats,
    required this.kinds,
    required this.onPick,
    this.head = const <PickedPeer>[],
    super.key,
  });

  final Chats chats;

  /// Кого показувати.
  final Set<ChatKind> kinds;
  final ValueChanged<PickedPeer> onPick;

  /// Рядки перед рештою, доки не шукають.
  final List<PickedPeer> head;

  @override
  State<PeerPicker> createState() => _PeerPickerState();
}

class _PeerPickerState extends State<PeerPicker> {
  static const double _row = 48;
  static const int _seen = 6;

  final TextEditingController _query = TextEditingController();
  late final Search _search = widget.chats.startSeeking();

  @override
  void initState() {
    super.initState();
    _search.addListener(_rebuild);
  }

  @override
  void dispose() {
    _search.removeListener(_rebuild);
    widget.chats.stopSeeking();
    _query.dispose();
    super.dispose();
  }

  void _rebuild() => setState(() {});

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final double height = math.max(
      _row,
      MediaQuery.textScalerOf(context).scale(_row),
    );
    final bool seeks = _search.isActive;
    final Set<int> met = <int>{};
    final List<({AvatarFace face, PickedPeer peer, String name})> rows = seeks
        ? <({AvatarFace face, PickedPeer peer, String name})>[
            for (final FoundChat one in _search.chats)
              if (widget.kinds.contains(one.kind) && met.add(one.chat))
                (
                  face: AvatarFace.chat(
                    one.chat,
                    one.kind,
                    one.title,
                    photo: one.photo,
                  ),
                  peer: (
                    chat: one.chat,
                    title: chatTitle(l10n, one.kind, one.title),
                  ),
                  name: one.name,
                ),
          ]
        : <({AvatarFace face, PickedPeer peer, String name})>[
            for (final PickedPeer one in widget.head)
              (face: const AvatarFace.saved(), peer: one, name: ''),
            for (final ChatRow one in widget.chats.list.rows)
              if (widget.kinds.contains(one.kind) && met.add(one.chat))
                (
                  face: AvatarFace.chat(
                    one.chat,
                    one.kind,
                    one.title,
                    photo: one.more.photo,
                  ),
                  peer: (
                    chat: one.chat,
                    title: chatTitle(l10n, one.kind, one.title),
                  ),
                  name: '',
                ),
          ];
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: 8,
      children: <Widget>[
        EntryField(
          controller: _query,
          label: l10n.reachPeerFind,
          onChanged: () => _search.type(_query.text),
          onSubmitted: () {
            if (seeks && rows.length == 1) {
              widget.onPick(rows.single.peer);
            }
          },
        ),
        if (_search.loading) const LinearProgressIndicator(minHeight: 2),
        if (rows.isEmpty && !_search.loading)
          SheetText(l10n.talkFoundNothing, quiet: true),
        if (rows.isNotEmpty)
          SizedBox(
            height: height * math.min(rows.length, _seen),
            child: ListView.builder(
              primary: false,
              itemExtent: height,
              itemCount: rows.length,
              itemBuilder: (BuildContext context, int index) {
                final ({AvatarFace face, PickedPeer peer, String name}) row =
                    rows[index];
                return PeerRow(
                  key: ValueKey<int>(row.peer.chat),
                  face: row.face,
                  title: row.peer.title,
                  name: row.name,
                  onTap: () => widget.onPick(row.peer),
                );
              },
            ),
          ),
      ],
    );
  }
}

/// Людина чи чат рядком: обличчя, назва, @ім'я.
class PeerRow extends StatelessWidget {
  const PeerRow({
    required this.face,
    required this.title,
    required this.onTap,
    this.name = '',
    super.key,
  });

  final AvatarFace face;
  final String title;

  /// Без знаку; порожнє — немає.
  final String name;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    final String called = '@$name';
    return Semantics(
      container: true,
      button: true,
      child: InkWell(
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 6),
          child: Row(
            spacing: 12,
            children: <Widget>[
              ExcludeSemantics(child: Avatar(face: face, size: 36)),
              Flexible(
                child: Text(
                  title,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: look.text(TextRole.body, ColorRole.windowFg),
                ),
              ),
              if (name.isNotEmpty)
                Flexible(
                  child: Text(
                    called,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: look.text(TextRole.body, ColorRole.windowSubFg),
                  ),
                ),
            ],
          ),
        ),
      ),
    );
  }
}
