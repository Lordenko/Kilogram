import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../chats/acts.dart';
import '../chats/chats.dart';
import '../content/reactions.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/avatar.dart';
import '../design/parts/icon_action.dart';
import '../design/parts/settings.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/entry_field.dart';
import '../widgets/screen_body.dart';
import '../widgets/sheet_layer.dart';
import 'ask_panel.dart';
import 'chat_texts.dart';

const int _hour = 60 * 60;
const int _day = 24 * _hour;

/// На скільки вимикають звук.
const List<int> muteTimes = <int>[_hour, 8 * _hour, _day, 7 * _day, 30 * _day];

/// Строки автовидалення: сервер бере лише цілі дні, не довше за рік.
const List<int> livesTimes = <int>[
  _day,
  2 * _day,
  3 * _day,
  7 * _day,
  14 * _day,
  31 * _day,
  92 * _day,
  183 * _day,
  365 * _day,
];

/// Питання й відповіді дій над чатами: звук, стирання, строк, дата, хто прочитав, скарга, папки.
class ActSheets extends StatelessWidget {
  const ActSheets({required this.chats, super.key});

  final Chats chats;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: chats.acts,
    builder: (BuildContext context, Widget? _) => switch (chats.acts.sheet) {
      null => const SizedBox.shrink(),
      // Інше питання — інший і стан.
      final ActSheet sheet => KeyedSubtree(
        key: ObjectKey(sheet),
        child: _sheet(AppLocalizations.of(context), sheet),
      ),
    },
  );

  Widget _sheet(AppLocalizations l10n, ActSheet sheet) {
    final Acts acts = chats.acts;
    final (String title, List<Widget> children) = switch (sheet) {
      MuteSheet(chats: final List<ChatTarget> targets) => (
        l10n.actMute,
        <Widget>[
          for (final int time in muteTimes)
            SettingsRow(
              label: timerText(l10n, time),
              onTap: () => chats.mute(targets, until: _now() + time),
            ),
          SettingsRow(
            icon: AppIcon.mute,
            label: l10n.actMuteForever,
            onTap: () => chats.mute(targets, until: muteForever),
          ),
        ],
      ),
      EraseSheet() => (eraseTitle(l10n, sheet), <Widget>[_erase(l10n, sheet)]),
      ReadAllSheet(:final ChatPlace place, :final String title) => (
        l10n.actReadAll,
        <Widget>[
          AskPanel(
            text: title.isEmpty
                ? l10n.actReadAllAsk
                : l10n.actReadFolderAsk(title),
            action: l10n.actRead,
            danger: false,
            onNo: acts.close,
            onYes: (_) {
              chats.readAll(place);
              acts.close();
            },
          ),
        ],
      ),
      LivesSheet(:final ChatTarget chat) => (
        l10n.actLives,
        <Widget>[
          SheetText(l10n.actLivesHint, quiet: true),
          for (final int time in <int>[0, ...livesTimes])
            SettingsRow(
              label: time == 0 ? l10n.actLivesOff : timerText(l10n, time),
              selected: chat.lives == time,
              onTap: () => acts.setLives(chat, time),
            ),
        ],
      ),
      DateSheet(:final Room room) => (
        l10n.actGoToDate,
        <Widget>[_DatePicker(onDate: (int date) => acts.seekDate(room, date))],
      ),
      WhoSheet() => (l10n.actWho, _who(l10n, acts.who)),
      ReportSheet() => (
        acts.report?.title.isNotEmpty ?? false
            ? acts.report!.title
            : l10n.actReport,
        <Widget>[_Report(acts: acts, key: ObjectKey(acts.report))],
      ),
      InvitesSheet(:final int folder, :final String title) => (
        l10n.actInvites(title),
        <Widget>[_Invites(acts: acts, folder: folder)],
      ),
      InvitedSheet(:final InvitedFound invited) => (
        l10n.actInvited,
        <Widget>[_Invited(acts: acts, invited: invited)],
      ),
    };
    return SheetLayer(title: title, onClose: acts.close, children: children);
  }

  static int _now() => DateTime.now().millisecondsSinceEpoch ~/ 1000;

  Widget _erase(AppLocalizations l10n, EraseSheet sheet) {
    final ChatTarget? only = sheet.chats.length == 1 ? sheet.chats.first : null;
    final String name = only == null
        ? ''
        : chatTitle(l10n, only.kind, only.title);
    return AskPanel(
      text: eraseText(l10n, sheet),
      action: _leaves(sheet) ? l10n.talkLeave : eraseTitle(l10n, sheet),
      check: !sheet.canBoth
          ? null
          : only == null
          ? l10n.actForThemToo
          : l10n.actForToo(name),
      onNo: chats.acts.close,
      onYes: (bool both) {
        chats
          ..run(sheet.when(both: both && sheet.canBoth), sheet.chats)
          ..acts.close();
      },
    );
  }

  List<Widget> _who(AppLocalizations l10n, WhoChanged? who) {
    if (who == null || who.loading && who.all.isEmpty) {
      return <Widget>[SheetText(l10n.chatLoading, quiet: true)];
    }
    return <Widget>[
      if (!who.known) SheetText(l10n.actWhoUnknown, quiet: true),
      if (who.known && who.all.isEmpty)
        SheetText(l10n.actWhoNobody, quiet: true),
      for (final Someone one in who.all) _Person(one),
    ];
  }
}

/// Чи це вихід, а не видалення: чат лишається в решти.
bool _leaves(EraseSheet sheet) =>
    sheet.act != RowAct.clear &&
    sheet.act != RowAct.destroy &&
    sheet.chats.length == 1 &&
    (sheet.chats.first.acts.leave ||
        sheet.chats.first.kind == ChatKind.channel);

/// Назва дії, яка стирає.
String eraseTitle(AppLocalizations l10n, EraseSheet sheet) {
  final ChatTarget? only = sheet.chats.length == 1 ? sheet.chats.first : null;
  final bool channel = only?.kind == ChatKind.channel;
  return switch (sheet.act) {
    RowAct.clear => l10n.actClear,
    RowAct.destroy => channel ? l10n.actDestroyChannel : l10n.actDestroyGroup,
    _ when _leaves(sheet) =>
      channel ? l10n.talkLeaveChannel : l10n.talkLeaveGroup,
    _ => l10n.actDelete,
  };
}

/// Що саме зникне й чи можна це повернути.
String eraseText(AppLocalizations l10n, EraseSheet sheet) {
  final int count = sheet.chats.length;
  if (count != 1) {
    return sheet.act == RowAct.clear
        ? l10n.actClearManyAsk(count)
        : l10n.actDeleteChatsAsk(count);
  }
  final ChatTarget only = sheet.chats.first;
  final String name = chatTitle(l10n, only.kind, only.title);
  return switch (sheet.act) {
    RowAct.clear => l10n.actClearAsk(name),
    RowAct.destroy => l10n.actDestroyAsk(name),
    _ when _leaves(sheet) => l10n.talkLeaveAsk(name),
    _ => l10n.actDeleteAsk(name),
  };
}

class _Person extends StatelessWidget {
  const _Person(this.one);

  final Someone one;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    final String name = one.name.isEmpty ? l10n.chatSomeone : one.name;
    return MergeSemantics(
      child: Row(
        spacing: 12,
        children: <Widget>[
          ExcludeSemantics(
            child: Avatar(
              face: AvatarFace.chat(
                one.peer,
                one.peer < 0 ? ChatKind.channel : ChatKind.person,
                name,
                photo: one.photo,
              ),
              size: 36,
            ),
          ),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: <Widget>[
                Text(
                  name,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: look.text(TextRole.body, ColorRole.windowBoldFg),
                ),
                if (one.date != 0)
                  Text(
                    momentText(one.date),
                    style: look.text(TextRole.small, ColorRole.windowSubFg),
                  ),
              ],
            ),
          ),
          if (one.mark case final ReactionMark mark)
            Semantics(
              label: reactionText(l10n, mark),
              excludeSemantics: true,
              child: ReactionFace(mark, style: look.text(TextRole.title)),
            ),
        ],
      ),
    );
  }
}

/// Календар із кнопкою: зміна місяця чи року — ще не вибір.
class _DatePicker extends StatefulWidget {
  const _DatePicker({required this.onDate});

  final ValueChanged<int> onDate;

  @override
  State<_DatePicker> createState() => _DatePickerState();
}

class _DatePickerState extends State<_DatePicker> {
  /// Раніше за Telegram повідомлень не буває.
  static final DateTime _first = DateTime(2013, 8);

  final DateTime _last = DateTime.now();
  late DateTime _day = _last;

  @override
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: <Widget>[
      CalendarDatePicker(
        initialDate: _day,
        firstDate: _first,
        lastDate: _last,
        onDateChanged: (DateTime day) => _day = day,
      ),
      FilledButton(
        onPressed: () => widget.onDate(
          DateTime(_day.year, _day.month, _day.day).millisecondsSinceEpoch ~/
              1000,
        ),
        child: Text(AppLocalizations.of(context).actGo),
      ),
    ],
  );
}

/// Скарга: сервер веде від питання до питання.
class _Report extends StatefulWidget {
  const _Report({required this.acts, super.key});

  final Acts acts;

  @override
  State<_Report> createState() => _ReportState();
}

class _ReportState extends State<_Report> {
  final TextEditingController _why = TextEditingController();

  @override
  void dispose() {
    _why.dispose();
    super.dispose();
  }

  void _send() => widget.acts.goOnReport(comment: _why.text.trim());

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final ReportChanged? report = widget.acts.report;
    if (report == null) {
      return SheetText(l10n.chatLoading, quiet: true);
    }
    final bool must = report.step == ReportStep.mustExplain;
    return switch (report.step) {
      ReportStep.choose => Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: <Widget>[
          for (final (int index, String option) in report.options.indexed)
            SettingsRow(
              label: option,
              onTap: () => widget.acts.goOnReport(option: index),
            ),
        ],
      ),
      ReportStep.explain || ReportStep.mustExplain => Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        spacing: 12,
        children: <Widget>[
          EntryField(
            controller: _why,
            label: must ? l10n.actReportWhy : l10n.actReportWhyMaybe,
            maxLines: 5,
            maxLength: reportCommentMax,
            onChanged: () => setState(() {}),
            onSubmitted: _send,
          ),
          FilledButton(
            onPressed: must && _why.text.trim().isEmpty ? null : _send,
            child: Text(l10n.actReportSend),
          ),
        ],
      ),
      ReportStep.done => SheetText(l10n.actReported),
      ReportStep.failed => ErrorNote(l10n.chatFailedOther),
    };
  }
}

/// Список чатів із позначками «взяти».
class _Chosen extends StatelessWidget {
  const _Chosen({
    required this.chats,
    required this.chosen,
    required this.locked,
    required this.onChanged,
  });

  final List<InviteChat> chats;
  final Set<int> chosen;

  /// Чого не змінити: ним не поділитись або він уже наш.
  final bool Function(InviteChat chat) locked;
  final void Function(int chat, {required bool on}) onChanged;

  @override
  Widget build(BuildContext context) => Column(
    children: <Widget>[
      for (final InviteChat chat in chats)
        CheckboxListTile(
          title: Text(
            chat.title.isEmpty
                ? AppLocalizations.of(context).chatDeleted
                : chat.title,
          ),
          value: chosen.contains(chat.chat),
          controlAffinity: ListTileControlAffinity.leading,
          onChanged: locked(chat)
              ? null
              : (bool? on) => onChanged(chat.chat, on: on!),
        ),
    ],
  );
}

/// Запрошення у свою папку: які є й нове.
class _Invites extends StatefulWidget {
  const _Invites({required this.acts, required this.folder});

  final Acts acts;
  final int folder;

  @override
  State<_Invites> createState() => _InvitesState();
}

class _InvitesState extends State<_Invites> {
  /// `null` — людина ще не чіпала: беремо все, чим можна поділитись.
  Set<int>? _chosen;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final InvitesChanged? now = widget.acts.invites;
    if (now == null) {
      return SheetText(l10n.chatLoading, quiet: true);
    }
    final Set<int> chosen =
        _chosen ??
        <int>{
          for (final InviteChat chat in now.chats)
            if (chat.on) chat.chat,
        };
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: 12,
      children: <Widget>[
        if (now.trouble case final ChatRefusal trouble)
          ErrorNote(
            trouble == ChatRefusal.forbidden
                ? l10n.actInvitesNot
                : refusalText(l10n, trouble),
          ),
        for (final (int at, Invite invite) in now.invites.indexed)
          SettingsRow(
            icon: AppIcon.link,
            label: invite.url,
            onTap: () =>
                unawaited(Clipboard.setData(ClipboardData(text: invite.url))),
            trailing: IconAction(
              icon: AppIcon.delete,
              tip: l10n.actInviteDrop,
              onPressed: () => widget.acts.dropInvite(widget.folder, at),
            ),
          ),
        if (now.invites.isNotEmpty) SheetText(l10n.dutyCopyHint, quiet: true),
        if (now.chats.isNotEmpty) ...<Widget>[
          SheetText(l10n.actInvitesHint, quiet: true),
          _Chosen(
            chats: now.chats,
            chosen: chosen,
            locked: (InviteChat chat) => !chat.on,
            onChanged: (int chat, {required bool on}) => setState(
              () => _chosen = on
                  ? <int>{...chosen, chat}
                  : chosen.difference(<int>{chat}),
            ),
          ),
          FilledButton(
            onPressed: chosen.isEmpty || now.loading
                ? null
                : () =>
                      widget.acts.createInvite(widget.folder, chosen.toList()),
            child: Text(l10n.actInviteNew),
          ),
        ],
      ],
    );
  }
}

/// Чуже запрошення: що додасться, вирішує людина.
class _Invited extends StatefulWidget {
  const _Invited({required this.acts, required this.invited});

  final Acts acts;
  final InvitedFound invited;

  @override
  State<_Invited> createState() => _InvitedState();
}

class _InvitedState extends State<_Invited> {
  late Set<int> _chosen = <int>{
    for (final InviteChat chat in widget.invited.chats) chat.chat,
  };

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final InvitedFound invited = widget.invited;
    if (!invited.found) {
      return SheetText(l10n.actInvitedGone);
    }
    final List<int> fresh = <int>[
      for (final InviteChat chat in invited.chats)
        if (!chat.on && _chosen.contains(chat.chat)) chat.chat,
    ];
    final bool nothing = invited.chats.every((InviteChat chat) => chat.on);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: 12,
      children: <Widget>[
        SheetText(
          invited.joined
              ? l10n.actInvitedMore(invited.title)
              : l10n.actInvitedAsk(invited.title),
        ),
        _Chosen(
          chats: invited.chats,
          chosen: _chosen,
          locked: (InviteChat chat) => chat.on,
          onChanged: (int chat, {required bool on}) => setState(
            () => _chosen = on
                ? <int>{..._chosen, chat}
                : _chosen.difference(<int>{chat}),
          ),
        ),
        if (nothing && invited.joined)
          SheetText(l10n.actInvitedAll, quiet: true)
        else
          FilledButton(
            onPressed: fresh.isEmpty && !nothing
                ? null
                : () => widget.acts.acceptInvite(fresh),
            child: Text(l10n.actInvitedTake),
          ),
      ],
    );
  }
}
