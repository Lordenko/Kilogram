import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../chats/chats.dart';
import '../chats/duties.dart';
import '../chats/following.dart';
import '../content/keys.dart' show KeyRows;
import '../content/reactions.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/avatar.dart';
import '../design/parts/settings.dart';
import '../design/parts/trust_badge.dart';
import '../l10n/generated/app_localizations.dart';
import '../motion/sparks.dart';
import '../widgets/screen_body.dart';
import '../widgets/sheet_layer.dart';
import 'ask_panel.dart';
import 'chat_status.dart';
import 'chat_texts.dart';
import 'duty_strips.dart';
import 'later_sheet.dart';
import 'outfit_sheet.dart';
import 'poll_maker.dart';
import 'reach_sheets.dart';
import 'stock_actions.dart';

/// Ім'я так, як його пишуть усюди.
String _public(String name) => '@$name';

/// Те, що розгорнуто поверх відкритого чату: картка, подробиці, реакції, відкладене, опитування.
class ChatSheets extends StatelessWidget {
  const ChatSheets({required this.chats, required this.chat, super.key});

  final Chats chats;
  final OpenChat chat;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: chat,
    builder: (BuildContext context, Widget? _) => switch (chat.duties.sheet) {
      // Повідомлення у фокусі малює `MessageFocus`.
      null || LiftSheet() => const SizedBox.shrink(),
      // Інший шар — інший і стан: набране в одному в другий не йде.
      final ChatSheet sheet => KeyedSubtree(
        key: ObjectKey(sheet),
        child: _sheet(context, sheet),
      ),
    },
  );

  Widget _sheet(BuildContext context, ChatSheet sheet) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Duties duties = chat.duties;
    final (String title, List<Widget> children) = switch (sheet) {
      CardSheet() => (l10n.dutyCard, _card(l10n)),
      ReactSheet(:final int id) => (l10n.dutyReact, <Widget>[_react(l10n, id)]),
      FactsSheet() => (l10n.dutyFacts, _facts(l10n)),
      LaterSheet() => (l10n.dutyLater, <Widget>[LaterList(chat: chat)]),
      DelaySheet() => (l10n.dutyDelay, <Widget>[DelayPicker(chat: chat)]),
      KitSheet() => (l10n.stockSet, <Widget>[KitView(chat: chat)]),
      PollSheet(:final bool? quiz) => (
        l10n.dutyPollNew,
        <Widget>[PollMaker(chat: chat, quiz: quiz)],
      ),
      PressSheet(:final KeyPressed press) => pressSheet(
        l10n,
        chats,
        chat,
        press,
      ),
      KeysSheet(:final int id) => (
        l10n.reachKeysTitle,
        <Widget>[
          ListenableBuilder(
            listenable: chat.reach,
            builder: (BuildContext context, _) => KeyRows(
              keys: _keys(id),
              id: id,
              reach: chat.reach,
              board: true,
              onPressed: duties.close,
            ),
          ),
        ],
      ),
      PhoneSheet() => (l10n.reachPhoneTitle, phoneSheet(l10n, chat, sheet)),
      SpotSheet() => (l10n.reachSpotTitle, <Widget>[SpotSender(chat: chat)]),
      ContactSheet() => (
        l10n.reachContactTitle,
        <Widget>[ContactSender(chats: chats, chat: chat)],
      ),
      OutfitSheet() => (l10n.dressTitle, <Widget>[OutfitPicker(chat: chat)]),
      PollCloseSheet(:final int id) => (
        l10n.dutyPollClose,
        <Widget>[
          AskPanel(
            text: l10n.dutyPollCloseAsk,
            action: l10n.dutyPollClose,
            onNo: duties.close,
            onYes: (_) {
              duties
                ..closePoll(id)
                ..close();
            },
          ),
        ],
      ),
      BotRemoveSheet() => (
        l10n.dutyBotRemove,
        <Widget>[
          AskPanel(
            text: l10n.dutyBotRemoveAsk(duties.bot?.name ?? ''),
            action: l10n.dutyBotRemove,
            onNo: duties.close,
            onYes: (_) {
              duties
                ..removeBot()
                ..close();
            },
          ),
        ],
      ),
    };
    return SheetLayer(
      title: title,
      onClose: duties.close,
      children: <Widget>[
        // Під карткою смугу відмови в самому чаті не видно.
        if (chat.refusal case final ChatRefused refusal)
          ErrorNote(refusalText(l10n, refusal.reason)),
        ...children,
      ],
    );
  }

  /// Такі, як у розмові зараз: бот міг їх щойно замінити, а кнопку називає її номер.
  BotKeys _keys(int id) =>
      chat.window.messages
          .where((Message message) => message.id == id)
          .firstOrNull
          ?.more
          .reach
          ?.keys ??
      const <List<BotKey>>[];

  List<Widget> _card(AppLocalizations l10n) {
    final ChatCard card =
        chat.duties.card ??
        ChatCard(chat: chat.chat, kind: chat.kind, loading: true);
    final String title = chatTitle(l10n, chat.kind, chat.title);
    return <Widget>[
      _Head(
        face: AvatarFace.chat(
          chat.chat,
          chat.kind,
          title,
          photo: chat.photo,
          tapped: true,
        ),
        title: title,
        name: card.name,
        trust: card.trust,
        presence: PresenceLine(chat: chat.chat),
      ),
      if (trustWarning(l10n, card.trust) case final String warning)
        ErrorNote(warning),
      if (card.risk) ErrorNote(l10n.dutyRisk),
      if (card.loading) const LinearProgressIndicator(minHeight: 2),
      if (card.about.isNotEmpty) SheetText(card.about),
      SettingsSection(
        about: l10n.dutyCopyHint,
        children: <Widget>[
          // Спершу номер людини чи чату (F57), далі — де лежить фото (F77).
          _Fact(l10n.dutyId, '${chat.chat}'),
          if (card.name.isNotEmpty) _Fact(l10n.dutyName, '@${card.name}'),
          if (card.members > 0) _Fact(l10n.dutyMembers, '${card.members}'),
          if (card.dc != 0) _Fact(l10n.dutyDc, '${card.dc}'),
        ],
      ),
      if (card.later)
        SettingsRow(
          icon: AppIcon.scheduled,
          label: l10n.dutyLater,
          onTap: () => chat.openSheet(const LaterSheet()),
        ),
      if (card.guard != Guard.off || card.canGuard) _guard(l10n, card),
    ];
  }

  /// Захист вмісту (F301): хто його поставив і хто може зняти.
  Widget _guard(AppLocalizations l10n, ChatCard card) {
    final bool on = card.guard != Guard.off;
    final String about = switch (card.guard) {
      Guard.off => l10n.dutyGuardHint,
      Guard.mine => l10n.dutyGuardMine,
      Guard.theirs => l10n.dutyGuardTheirs,
      Guard.chat => l10n.dutyGuardChat,
    };
    if (card.guard == Guard.theirs) {
      // Чужий захист знімає лише той, хто його поставив: можна тільки попросити.
      return SettingsSection(
        about: about,
        children: <Widget>[
          SettingsRow(
            icon: AppIcon.lock,
            label: l10n.dutyGuardAsk,
            onTap: card.canGuard ? () => chat.duties.protect(on: false) : null,
          ),
        ],
      );
    }
    return SwitchListTile(
      title: Text(l10n.dutyGuard),
      subtitle: Text(about),
      value: on,
      onChanged: card.canGuard
          ? (bool on) {
              chat.forgetRefusal();
              chat.duties.protect(on: on);
            }
          : null,
    );
  }

  List<Widget> _facts(AppLocalizations l10n) {
    final MessageFacts? facts = chat.duties.facts;
    if (facts == null) {
      return <Widget>[SheetText(l10n.chatLoading, quiet: true)];
    }
    String when(int date) => '${dateText(date)} ${clockText(date)}';
    return <Widget>[
      SettingsSection(
        about: l10n.dutyCopyHint,
        children: <Widget>[
          _Fact(l10n.dutyFactId, '${facts.id}'),
          _Fact(l10n.dutyFactChat, '${facts.chat}'),
          for (final (String label, int value) in <(String, int)>[
            (l10n.dutyFactFrom, facts.from),
            (l10n.dutyFactVia, facts.via),
            (l10n.dutyFactViews, facts.views),
            (l10n.dutyFactForwards, facts.forwards),
            (l10n.dutyFactOrigin, facts.origin),
            (l10n.dutyFactAlbum, facts.album),
            (l10n.dutyDc, facts.dc),
            (l10n.dutyFactFile, facts.file),
          ])
            if (value != 0) _Fact(label, '$value'),
          for (final (String label, int date) in <(String, int)>[
            (l10n.dutyFactDate, facts.date),
            (l10n.dutyFactEdited, facts.edited),
            (l10n.dutyFactOriginDate, facts.originDate),
          ])
            if (date != 0) _Fact(label, when(date)),
          if (facts.size != 0)
            _Fact(l10n.dutyFactSize, sizeText(l10n, facts.size)),
          if (facts.mime.isNotEmpty) _Fact(l10n.dutyFactMime, facts.mime),
        ],
      ),
    ];
  }

  Widget _react(AppLocalizations l10n, int id) {
    final ReactionChoice? choice = chat.duties.choice;
    if (choice == null) {
      return SheetText(l10n.chatLoading, quiet: true);
    }
    if (choice.marks.isEmpty) {
      return SheetText(l10n.dutyReactNone);
    }
    final List<ReactionMark> mine = <ReactionMark>[
      for (final Reaction one
          in chat.window[id]?.more.reactions ?? const <Reaction>[])
        if (one.mine) one.mark,
    ];
    return Wrap(
      spacing: 4,
      runSpacing: 4,
      children: <Widget>[
        for (final ReactionMark mark in choice.marks)
          ReactionButton(
            message: id,
            mark: mark,
            on: mine.contains(mark),
            onTap: () {
              chat.duties
                ..react(id, mark, on: !mine.contains(mark))
                ..close();
            },
          ),
      ],
    );
  }
}

class _Head extends StatelessWidget {
  const _Head({
    required this.face,
    required this.title,
    required this.name,
    required this.trust,
    required this.presence,
  });

  final AvatarFace face;
  final String title;
  final String name;
  final Trust trust;

  /// Коли бачили в мережі.
  final Widget presence;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    return Row(
      spacing: 14,
      children: <Widget>[
        ExcludeSemantics(child: Avatar(face: face, size: 56)),
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            spacing: 2,
            children: <Widget>[
              Text(
                title,
                style: look.text(TextRole.section, ColorRole.windowBoldFg),
              ),
              if (name.isNotEmpty)
                Text(
                  _public(name),
                  style: look.text(TextRole.body, ColorRole.windowSubFg),
                ),
              presence,
              ?TrustBadge.of(trust),
            ],
          ),
        ),
      ],
    );
  }
}

/// Рядок «що — значення»; натиск копіює значення.
class _Fact extends StatelessWidget {
  const _Fact(this.label, this.value);

  final String label;
  final String value;

  @override
  Widget build(BuildContext context) => SettingsRow(
    label: label,
    value: value,
    onTap: () => unawaited(Clipboard.setData(ClipboardData(text: value))),
  );
}

/// Реакція, яку можна поставити чи забрати.
class ReactionButton extends StatelessWidget {
  const ReactionButton({
    required this.message,
    required this.mark,
    required this.on,
    required this.onTap,
    super.key,
  });

  final int message;
  final ReactionMark mark;

  /// Уже наша: натиск її забере.
  final bool on;
  final VoidCallback onTap;

  /// Нова полетить на повідомлення звідси.
  void _tap(BuildContext context) {
    if (!on) {
      final RenderBox box = context.findRenderObject()! as RenderBox;
      Sparks.of(context)?.launch(
        message,
        mark.emoji,
        box.localToGlobal(box.size.center(Offset.zero)),
      );
    }
    onTap();
  }

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    return Semantics(
      button: true,
      selected: on,
      label: reactionText(AppLocalizations.of(context), mark),
      excludeSemantics: true,
      onTap: () => _tap(context),
      child: Material(
        color: look.color(on ? ColorRole.windowBgRipple : ColorRole.windowBg),
        borderRadius: BorderRadius.circular(8),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          onTap: () => _tap(context),
          child: SizedBox.square(
            dimension: 44,
            child: Center(
              child: ReactionFace(mark, style: look.text(TextRole.title)),
            ),
          ),
        ),
      ),
    );
  }
}

/// Питання про адресу, відповідь на натиснуте й хід скарги: вони можуть бути й без відкритого чату.
class FollowingSheet extends StatelessWidget {
  const FollowingSheet({required this.following, super.key});

  final Following following;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: following,
    builder: (BuildContext context, Widget? _) {
      final AppLocalizations l10n = AppLocalizations.of(context);
      if (following.asked case final LinkFollowed link) {
        return _link(context, l10n, link);
      }
      if (following.invite case final JoinAsked invite) {
        return InviteSheet(
          // Інший крок — інший і фокус.
          key: ValueKey<JoinStep>(invite.step),
          following: following,
          invite: invite,
        );
      }
      if (following.report case final AdReported report) {
        return SheetLayer(
          // Інший крок — інший і фокус.
          key: ValueKey<AdReportStep>(report.step),
          title: report.title.isEmpty ? l10n.dutyAdReport : report.title,
          onClose: following.close,
          children: <Widget>[
            if (report.step == AdReportStep.choose)
              for (final (int index, String option) in report.options.indexed)
                SettingsRow(label: option, onTap: () => following.choose(index))
            else
              SheetText(_step(l10n, report.step)),
          ],
        );
      }
      if (following.about case final Ad ad) {
        return SheetLayer(
          title: l10n.dutyAdSponsor,
          onClose: following.close,
          children: <Widget>[
            if (ad.sponsor.isNotEmpty) SheetText(ad.sponsor),
            if (ad.more.isNotEmpty) SheetText(ad.more),
          ],
        );
      }
      return const SizedBox.shrink();
    },
  );

  Widget _link(BuildContext context, AppLocalizations l10n, LinkFollowed link) {
    final bool asks = link.step == LinkStep.confirm;
    return SheetLayer(
      title: l10n.dutyLink,
      onClose: following.close,
      children: <Widget>[
        SheetText(switch (link.step) {
          LinkStep.confirm => l10n.dutyLinkAsk,
          LinkStep.unsupported => l10n.dutyLinkUnsupported,
          _ => l10n.dutyLinkFailed,
        }),
        // Уся адреса, як вона є: за нею людина й вирішує.
        if (link.url.isNotEmpty)
          Text(link.url, style: Look.of(context).text(TextRole.mono)),
        if (asks)
          AskPanel(
            text: l10n.dutyLinkHint,
            action: l10n.dutyLinkOpen,
            danger: false,
            onNo: following.close,
            onYes: (_) => following.agree(),
          ),
      ],
    );
  }

  static String _step(AppLocalizations l10n, AdReportStep step) =>
      switch (step) {
        AdReportStep.choose => '',
        AdReportStep.done => l10n.dutyAdReported,
        AdReportStep.hidden => l10n.dutyAdHidden,
        AdReportStep.premium => l10n.dutyAdPremium,
        AdReportStep.expired => l10n.dutyAdExpired,
        AdReportStep.failed => l10n.chatFailedOther,
      };
}
