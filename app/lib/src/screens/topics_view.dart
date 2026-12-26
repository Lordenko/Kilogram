import 'package:material_ui/material_ui.dart';

import '../chats/chats.dart';
import '../chats/topics.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/icon_action.dart';
import '../design/parts/menu_entry.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/row_list.dart';
import '../widgets/row_menu.dart';
import '../widgets/screen_body.dart';
import 'ask_panel.dart';
import 'chat_row_tile.dart';
import 'chat_texts.dart';
import 'name_panel.dart';
import 'topic_face.dart';

/// Теми групи — на місці списку чатів.
class TopicsView extends StatefulWidget {
  const TopicsView({
    required this.chats,
    required this.topics,
    required this.onBack,
    super.key,
  });

  final Chats chats;
  final Topics topics;
  final VoidCallback onBack;

  @override
  State<TopicsView> createState() => _TopicsViewState();
}

class _TopicsViewState extends State<TopicsView> {
  final GlobalKey<RowMenuState> _menu = GlobalKey<RowMenuState>();
  final GlobalKey<RowListState> _list = GlobalKey<RowListState>();

  /// Тема, якій дають назву; без самої теми — нова.
  ({Topic? topic, String title})? _naming;

  /// Назва не влізла.
  bool _tooLong = false;
  Topic? _deleting;

  Topics get _topics => widget.topics;

  @override
  void initState() {
    super.initState();
    _topics.addListener(_onTopics);
    // Не `autofocus`: список чатів під темами фокуса сам не віддав би.
    WidgetsBinding.instance.addPostFrameCallback(
      (_) => _list.currentState?.takeFocus(),
    );
  }

  @override
  void dispose() {
    _topics.removeListener(_onTopics);
    super.dispose();
  }

  /// Назву, якої сервер не взяв, вертаємо в поле.
  void _onTopics() {
    if (_topics.unnamed case final ({Topic? topic, String title}) named
        when _naming == null) {
      setState(() => _naming = named);
    }
  }

  void _name(Topic? topic) => setState(() {
    _naming = (topic: topic, title: topic?.title ?? '');
    _color = topic?.color ?? topicColors.first;
    _icon = topic?.icon ?? 0;
    _tooLong = false;
    _deleting = null;
  });

  /// Значок теми, якій дають назву.
  int _color = 0;
  int _icon = 0;

  void _named(String title) {
    final Topic? topic = _naming?.topic;
    final bool taken = topic == null
        ? _topics.create(title, color: _color, icon: _icon)
        : _topics.rename(topic, title, icon: _icon);
    setState(() {
      _tooLong = !taken;
      if (taken) {
        _naming = null;
      }
    });
  }

  List<Widget> _items(Object of) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Topic topic = of as Topic;
    final bool manages = _topics.list.canManage;
    MenuEntry entry(
      AppIcon icon,
      String label,
      VoidCallback run, {
      bool danger = false,
    }) => MenuEntry(icon: icon, label: label, onPressed: run, danger: danger);
    return <Widget>[
      if (manages)
        entry(
          topic.pinned ? AppIcon.unpin : AppIcon.pin,
          topic.pinned ? l10n.talkUnpin : l10n.talkPin,
          () => _topics.pin(topic, on: !topic.pinned),
        ),
      if (_topics.neighbour(topic, -1) case final Topic other)
        entry(AppIcon.pin, l10n.reachTopicUp, () => _topics.swap(topic, other)),
      if (_topics.neighbour(topic, 1) case final Topic other)
        entry(
          AppIcon.down,
          l10n.reachTopicDown,
          () => _topics.swap(topic, other),
        ),
      if (topic.canEdit) ...<Widget>[
        entry(AppIcon.edit, l10n.talkTopicRename, () => _name(topic)),
        entry(
          topic.closed ? AppIcon.unlock : AppIcon.lock,
          topic.closed ? l10n.talkTopicReopen : l10n.talkTopicClose,
          () => _topics.close(topic, on: !topic.closed),
        ),
      ],
      // Сховати можна лише «General», а видалити — будь-яку, крім неї.
      if (manages && topic.topic == 1)
        entry(
          AppIcon.archive,
          topic.hidden ? l10n.talkTopicShow : l10n.talkTopicHide,
          () => _topics.hide(topic, on: !topic.hidden),
        ),
      if (manages && topic.topic != 1)
        entry(
          AppIcon.delete,
          l10n.talkTopicDelete,
          () => setState(() {
            _deleting = topic;
            _naming = null;
          }),
          danger: true,
        ),
    ];
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: _topics,
    builder: (BuildContext context, Widget? _) => _view(context),
  );

  Widget _view(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    final TopicsChanged list = _topics.list;
    final double height = look.grown(context, Metric.listRowHeight);
    final OpenChat? open = widget.chats.open;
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
                  _topics.group.title,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: look.text(TextRole.section, ColorRole.windowBoldFg),
                ),
              ),
            ),
            if (list.canCreate)
              IconAction(
                icon: AppIcon.topics,
                tip: l10n.talkTopicCreate,
                onPressed: () => _name(null),
              ),
          ],
        ),
        if (_topics.isLoading) const LinearProgressIndicator(minHeight: 2),
        if (_topics.trouble case final ChatRefusal trouble)
          Row(
            children: <Widget>[
              Expanded(child: ErrorNote(refusalText(l10n, trouble))),
              IconAction(
                icon: AppIcon.close,
                tip: l10n.actionClose,
                onPressed: _topics.forgetTrouble,
              ),
            ],
          ),
        if (_naming case (:final Topic? topic, :final String title))
          Padding(
            padding: const EdgeInsets.all(8),
            child: NamePanel(
              key: ValueKey<int>(topic?.topic ?? 0),
              // Значок «General» у всіх той самий.
              under: topic?.topic == 1
                  ? null
                  : TopicFace(
                      library: widget.chats.library,
                      color: _color,
                      icon: _icon,
                      // Колір сервер бере лише від нової.
                      onColor: topic == null
                          ? (int color) => setState(() => _color = color)
                          : null,
                      onIcon: (int icon) => setState(() => _icon = icon),
                    ),
              label: l10n.talkTopicName,
              action: topic == null ? l10n.talkTopicCreate : l10n.composerSave,
              text: title,
              tooLong: _tooLong,
              onDone: _named,
              onCancel: () {
                setState(() => _naming = null);
                _topics.forgetTrouble();
              },
            ),
          ),
        if (_deleting case final Topic topic)
          Padding(
            padding: const EdgeInsets.all(8),
            child: AskPanel(
              key: ValueKey<int>(topic.topic),
              text: l10n.talkTopicDeleteAsk(
                topicTitle(l10n, topic.topic, topic.title),
              ),
              action: l10n.talkTopicDelete,
              onNo: () => setState(() => _deleting = null),
              onYes: (_) {
                setState(() => _deleting = null);
                _topics.delete(topic);
              },
            ),
          ),
        Expanded(
          child: Stack(
            children: <Widget>[
              if (list.total == 0)
                Center(
                  child: Text(
                    _topics.isLoading ? l10n.chatLoading : l10n.talkNoTopics,
                    style: look.text(TextRole.body, ColorRole.windowSubFg),
                  ),
                ),
              _rows(l10n, height, open),
            ],
          ),
        ),
      ],
    );
  }

  /// Є й тоді, коли тем немає: доки не спитати, ядро рядків не дасть.
  Widget _rows(AppLocalizations l10n, double height, OpenChat? open) => RowMenu(
    key: _menu,
    label: l10n.talkTopicActions,
    items: _items,
    child: RowList(
      key: _list,
      count: _topics.list.total,
      extentOf: (_) => height,
      onVisible: _topics.showRows,
      onOpen: (int index) {
        if (_topics[index] case final TopicRow row) {
          widget.chats.openTopic(row);
        }
      },
      onMenu: (int index, Offset at) {
        if (_topics[index] case final TopicRow row) {
          _menu.currentState?.open(row.info, at);
        }
      },
      build: (_, int index, bool focused) => switch (_topics[index]) {
        null => ChatRowBack(
          tone: const Tone(),
          focused: focused,
          child: const SizedBox.expand(),
        ),
        final TopicRow row => ChatRowTile(
          key: ValueKey<int>(row.info.topic),
          row: _rowOf(l10n, row),
          topic: row.info,
          open: open?.chat == _topics.chat && open?.topic == row.info.topic,
          focused: focused,
          onTap: () => widget.chats.openTopic(row),
          onMenu: (Offset at) => _menu.currentState?.open(row.info, at),
        ),
      },
    ),
  );

  /// Тема рядком списку чатів: розкладку рядка тримає дизайн, і вона одна.
  ChatRow _rowOf(AppLocalizations l10n, TopicRow row) => ChatRow(
    chat: _topics.chat,
    kind: ChatKind.group,
    title: topicTitle(l10n, row.info.topic, row.info.title),
    author: row.author,
    out: row.out,
    read: row.read,
    delivery: row.delivery,
    content: row.content,
    text: row.text,
    date: row.date,
    unread: row.unread,
    pinned: row.info.pinned,
    more: ChatRowMore(
      muted: row.info.muted,
      draft: row.draft,
      mentions: row.mentions,
      reactions: row.reactions,
      deed: row.deed,
    ),
  );
}
