import 'package:intl/intl.dart' show DateFormat;
import 'package:material_ui/material_ui.dart';

import '../chats/people.dart';
import '../content/deeds.dart';
import '../core/core_client.dart';
import '../design/design_view.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/app_icon.dart';
import '../design/parts/avatar.dart';
import '../design/parts/badge.dart';
import '../design/parts/trust_badge.dart';
import '../l10n/generated/app_localizations.dart';
import '../motion/activity.dart';
import '../motion/pop.dart';
import 'chat_texts.dart';
import 'delivery_icon.dart';
import 'folder_tags.dart';
import 'topic_face.dart';

/// Рядок списку чатів.
class ChatRowTile extends StatefulWidget {
  const ChatRowTile({
    required this.row,
    required this.open,
    required this.focused,
    required this.onTap,
    this.onMenu,
    this.topic,
    this.name,
    this.about,
    this.typing = '',
    this.tags = const <RowTag>[],
    this.act,
    super.key,
  });

  final ChatRow row;

  /// Папки, у яких цей чат.
  final List<RowTag> tags;

  /// Рядок — тема групи, а не чат.
  final Topic? topic;

  /// Як назвати рядок, коли не чатом; `null` — назвою чату.
  final String? name;

  /// Що сказати замість останнього повідомлення; `null` — нічого свого.
  final String? about;

  /// Хто зараз набирає; порожнє — ніхто.
  final String typing;

  /// Що саме робить; `null` — нічого.
  final TypingAct? act;

  /// Цей чат відкрито.
  final bool open;

  /// На рядку стоїть клавіатура.
  final bool focused;
  final VoidCallback onTap;

  /// Відкрити меню рядка в точці екрана; `null` — меню немає.
  final ValueChanged<Offset>? onMenu;

  @override
  State<ChatRowTile> createState() => _ChatRowTileState();
}

class _ChatRowTileState extends State<ChatRowTile> {
  bool _over = false;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final ChatRow row = widget.row;
    final Topic? topic = widget.topic;
    final _Preview preview = switch (widget.about) {
      final String about => _Preview('', about, named: true),
      null when widget.typing.isNotEmpty => _Preview(
        '',
        widget.typing,
        named: true,
      ),
      null => _Preview.of(l10n, row),
    };
    final String time = row.date == 0 ? '' : _time(l10n, row.date);
    return Semantics(
      container: true,
      excludeSemantics: true,
      button: true,
      selected: widget.open,
      focused: widget.focused,
      onTap: widget.onTap,
      label: <String>[
        // Перед назвою: звичайний чат із тією самою людиною зветься так само.
        if (row.kind == ChatKind.secret) l10n.secretChat,
        widget.name ?? chatTitle(l10n, row.kind, row.title),
        if (row.more.trust != Trust.none) trustText(l10n, row.more.trust),
        if (row.unread > 0) l10n.chatUnread(row.unread),
        if (row.unread == 0 && row.marked) l10n.chatMarkedUnread,
        if (row.more.mentions > 0) l10n.chatMentions(row.more.mentions),
        if (row.more.reactions > 0) l10n.chatStirReactions(row.more.reactions),
        if (_isOnline(context)) l10n.presenceOnline,
        if (preview.isNotEmpty) preview.toString(),
        if (time.isNotEmpty) time,
        if (_hasState(row)) deliveryText(l10n, row.delivery, read: row.read),
        if (row.pinned) l10n.chatPinned,
        for (final RowTag tag in widget.tags) tag.title,
        if (row.more.muted) l10n.talkMuted,
        if (topic?.closed ?? false) l10n.talkTopicClosed,
        if (topic?.hidden ?? false) l10n.talkTopicHidden,
      ].join(', '),
      child: MouseRegion(
        cursor: SystemMouseCursors.click,
        onEnter: (_) => setState(() => _over = true),
        onExit: (_) => setState(() => _over = false),
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTap: widget.onTap,
          onSecondaryTapUp: widget.onMenu == null
              ? null
              : (TapUpDetails tap) => widget.onMenu!(tap.globalPosition),
          onLongPressStart: widget.onMenu == null
              ? null
              : (LongPressStartDetails press) =>
                    widget.onMenu!(press.globalPosition),
          child: ChatRowBack(
            tone: Tone(over: _over, active: widget.open),
            focused: widget.focused,
            child: DesignView(
              screen: DesignScreen.chatRow,
              pieces: _RowPieces(
                l10n: l10n,
                row: row,
                topic: topic,
                name: widget.name,
                tags: widget.tags,
                preview: preview,
                act: widget.typing.isEmpty ? null : widget.act,
                time: time,
                tone: Tone(over: _over, active: widget.open),
              ),
            ),
          ),
        ),
      ),
    );
  }

  /// Лише для зчитувача екрана: сама крапка стежить за людиною сама.
  bool _isOnline(BuildContext context) =>
      PeopleScope.of(context)?.isOnline(widget.row.chat) ?? false;

  /// Сьогодні — година, цього тижня — день, далі — дата.
  static String _time(AppLocalizations l10n, int date) {
    final DateTime now = DateTime.now();
    if (sameDay(date, now.millisecondsSinceEpoch ~/ 1000)) {
      return clockText(date);
    }
    final DateTime then = timeOf(date);
    final int days = daysBetween(then, now);
    return days > 0 && days < 7
        ? DateFormat.E(l10n.localeName).format(then)
        : dateText(date);
  }
}

/// Чи є що казати про доставку останнього повідомлення.
bool _hasState(ChatRow row) =>
    row.out &&
    // Набране поверх нього ще нікуди не йшло.
    row.more.draft.isEmpty &&
    row.date != 0 &&
    !row.content.isService &&
    row.kind != ChatKind.saved;

/// Тло рядка й рамка клавіатури.
class ChatRowBack extends StatelessWidget {
  const ChatRowBack({
    required this.tone,
    required this.focused,
    required this.child,
    super.key,
  });

  final Tone tone;
  final bool focused;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    final double inset = look.metric(Metric.listRowInset);
    final BorderRadius corners = BorderRadius.circular(
      look.metric(Metric.listRowRadius),
    );
    return Padding(
      padding: EdgeInsets.symmetric(horizontal: inset),
      child: DecoratedBox(
        decoration: BoxDecoration(
          color: look.color(ColorRole.listBg, tone),
          borderRadius: corners,
        ),
        child: DecoratedBox(
          position: DecorationPosition.foreground,
          decoration: BoxDecoration(
            border: focused
                ? Border.all(
                    // На відкритому рядку колір рамки збігся б із тлом.
                    color: tone.active
                        ? look.color(ColorRole.listName, tone)
                        : look.color(ColorRole.focus),
                    width: 2,
                  )
                : null,
            borderRadius: corners,
          ),
          child: PressWave(
            color: look.color(ColorRole.windowBgRipple),
            corners: corners,
            child: child,
          ),
        ),
      ),
    );
  }
}

/// Останнє повідомлення одним рядком: хто й що.
@immutable
class _Preview {
  const _Preview(
    this.who,
    this.what, {
    required this.named,
    this.draft = false,
  });

  factory _Preview.of(AppLocalizations l10n, ChatRow row) {
    if (row.more.draft case final String draft when draft.isNotEmpty) {
      return _Preview(l10n.talkDraft, draft, named: false, draft: true);
    }
    if (row.date == 0) {
      return const _Preview('', '', named: false);
    }
    final String who = row.out ? l10n.chatYou : row.author;
    final String peer = chatTitle(l10n, row.kind, row.title);
    final String what = switch (row.more.deed) {
      final Deed deed => deedText(
        l10n,
        deed,
        // Удвох автор — співрозмовник: окремо в рядку його не названо.
        who: who.isEmpty && row.kind == ChatKind.person ? peer : who,
        out: row.out,
      ),
      null => contentText(
        l10n,
        row.content,
        name: who,
        detail: row.text,
        out: row.out,
        peer: peer,
      ),
    };
    return _Preview(
      row.content.isService || row.kind == ChatKind.saved ? '' : who,
      what,
      named: row.content != Content.text,
    );
  }

  final String who;
  final String what;

  /// Не текст людини, а назва вмісту.
  final bool named;

  /// Набране й не надіслане.
  final bool draft;

  bool get isNotEmpty => what.isNotEmpty || who.isNotEmpty;

  @override
  String toString() => who.isEmpty ? what : '$who: $what';
}

class _RowPieces extends Pieces {
  const _RowPieces({
    required this.l10n,
    required this.row,
    required this.topic,
    required this.name,
    required this.tags,
    required this.preview,
    required this.act,
    required this.time,
    required this.tone,
  });

  final AppLocalizations l10n;
  final ChatRow row;
  final Topic? topic;
  final String? name;
  final List<RowTag> tags;
  final _Preview preview;
  final TypingAct? act;
  final String time;

  @override
  final Tone tone;

  @override
  AvatarFace get face => topic != null
      ? topicFace(row.title, color: topic!.color, icon: topic!.icon)
      : AvatarFace.chat(
          row.chat,
          row.kind,
          chatTitle(l10n, row.kind, row.title),
          photo: row.more.photo,
          dot: tone,
        );

  @override
  bool flag(DesignFlag flag) => switch (flag) {
    DesignFlag.isSecret => row.kind == ChatKind.secret,
    DesignFlag.isGroup => row.kind == ChatKind.group,
    DesignFlag.isChannel => row.kind == ChatKind.channel,
    DesignFlag.isBot => row.kind == ChatKind.bot,
    DesignFlag.isSaved => row.kind == ChatKind.saved,
    DesignFlag.isPinned => row.pinned,
    DesignFlag.isMuted => row.more.muted,
    DesignFlag.isOpen => tone.active,
    DesignFlag.isOut => row.out,
    DesignFlag.hasUnread => _stirs || row.unread > 0 || row.marked,
    _ => false,
  };

  /// Є на що відповісти саме людині.
  bool get _stirs => row.more.mentions > 0 || row.more.reactions > 0;

  @override
  String? text(DesignField field) => switch (field) {
    DesignField.title => name ?? chatTitle(l10n, row.kind, row.title),
    DesignField.time when time.isNotEmpty => time,
    _ => null,
  };

  @override
  Widget? part(BuildContext context, DesignNode part) {
    final Look look = Look.of(context);
    return switch (part) {
      DesignNode.secretBadge when row.kind == ChatKind.secret => AppIconView(
        AppIcon.lock,
        color: look.color(ColorRole.listSecret, tone),
        size: 16,
      ),
      DesignNode.peerBadges => badgesWithTags(
        TrustBadge.of(row.more.trust, tone: tone),
        tags,
      ),
      DesignNode.kindIcon => switch (row.kind) {
        _ when topic != null =>
          topic!.closed ? _icon(look, AppIcon.lock, ColorRole.listIcon) : null,
        ChatKind.group when row.more.forum => _icon(
          look,
          AppIcon.forum,
          ColorRole.listIcon,
        ),
        ChatKind.group => _icon(look, AppIcon.group, ColorRole.listIcon),
        ChatKind.channel => _icon(look, AppIcon.channel, ColorRole.listIcon),
        ChatKind.bot => _icon(look, AppIcon.bot, ColorRole.listIcon),
        _ => null,
      },
      DesignNode.preview => ActivityLine(
        act: act,
        color: look.color(ColorRole.listService, tone),
        child: Text.rich(
          TextSpan(
            children: <InlineSpan>[
              // Іконки для цього немає, а без слова рядок скидався б на надіслане.
              if (_hasState(row) && row.delivery == Delivery.failed)
                TextSpan(
                  text: '${l10n.messageFailed} · ',
                  style: TextStyle(
                    color: look.color(ColorRole.listDraft, tone),
                  ),
                ),
              if (preview.who.isNotEmpty)
                TextSpan(
                  text: '${preview.who}: ',
                  style: TextStyle(
                    color: look.color(
                      preview.draft
                          ? ColorRole.listDraft
                          : ColorRole.listService,
                      tone,
                    ),
                  ),
                ),
              TextSpan(
                text: preview.what,
                style: preview.named
                    ? TextStyle(color: look.color(ColorRole.listService, tone))
                    : null,
              ),
            ],
          ),
          maxLines: 1,
          overflow: TextOverflow.ellipsis,
          style: look.text(TextRole.listText, ColorRole.listText, tone),
        ),
      ),
      DesignNode.delivery when _hasState(row) => DeliveryIcon(
        delivery: row.delivery,
        read: row.read,
        tone: tone,
        inList: true,
      ),
      DesignNode.unread when _stirs || row.unread > 0 || row.marked => Row(
        mainAxisSize: MainAxisSize.min,
        spacing: 4,
        children: <Widget>[
          if (row.more.reactions > 0)
            StirBadge(icon: AppIcon.reaction, tone: tone),
          if (row.more.mentions > 0)
            StirBadge(icon: AppIcon.mention, tone: tone),
          if (row.unread > 0 || row.marked)
            CountBadge(count: row.unread, muted: row.more.muted, tone: tone),
        ],
      ),
      DesignNode.mute when row.more.muted => _icon(
        look,
        AppIcon.muted,
        ColorRole.listUnreadMutedBg,
      ),
      DesignNode.pin when row.pinned => _icon(
        look,
        AppIcon.pinned,
        ColorRole.listUnreadMutedBg,
      ),
      _ => null,
    };
  }

  Widget _icon(Look look, AppIcon icon, ColorRole color) =>
      AppIconView(icon, color: look.color(color, tone));
}
