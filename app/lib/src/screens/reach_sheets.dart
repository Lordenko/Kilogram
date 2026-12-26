import 'package:material_ui/material_ui.dart';

import '../chats/chats.dart';
import '../chats/duties.dart';
import '../chats/following.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/avatar.dart';
import '../design/parts/settings.dart';
import '../design/parts/trust_badge.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/cancel_button.dart';
import '../widgets/entry_field.dart';
import '../widgets/screen_body.dart';
import '../widgets/sheet_layer.dart';
import 'ask_panel.dart';
import 'chat_texts.dart';
import 'duty_strips.dart' show trustWarning;
import 'peer_picker.dart';

/// Кнопка бота просить відповіді. Телефон, місце, вхід на сайт і вибраний чат ідуть звідси лише
/// після слів про те, що й кому.
(String, List<Widget>) pressSheet(
  AppLocalizations l10n,
  Chats chats,
  OpenChat chat,
  KeyPressed press,
) {
  final Duties duties = chat.duties;
  final String bot = press.bot.isEmpty
      ? chatTitle(l10n, chat.kind, chat.title)
      : press.bot;
  switch (press.step) {
    case PressStep.askPhone:
      return (
        l10n.reachPhoneTitle,
        <Widget>[
          AskPanel(
            text: l10n.reachPhoneAsk(bot),
            action: l10n.reachPhoneGive,
            onNo: duties.close,
            onYes: (_) {
              chat.reach.givePhone(press);
              duties.close();
            },
          ),
        ],
      );
    case PressStep.askPlace:
      return (
        l10n.reachSpotTitle,
        <Widget>[
          SheetText(l10n.reachSpotAsk(bot)),
          SpotForm(
            chat: chat,
            onDone: (Spot spot) {
              chat.reach.giveSpot(press, spot);
              duties.close();
            },
          ),
        ],
      );
    case PressStep.askLogin:
      return (
        l10n.reachLoginTitle,
        <Widget>[_Login(chat: chat, press: press, bot: bot)],
      );
    case PressStep.askPeer:
      return (
        switch (press.whom) {
          PeerWanted.group => l10n.reachPeerGroup,
          PeerWanted.channel => l10n.reachPeerChannel,
          _ => l10n.reachPeerPerson,
        },
        <Widget>[_Give(chats: chats, chat: chat, press: press, bot: bot)],
      );
    case PressStep.fill:
      return (
        l10n.reachPeerChat,
        <Widget>[
          PeerPicker(
            chats: chats,
            kinds: const <ChatKind>{
              ChatKind.person,
              ChatKind.bot,
              ChatKind.saved,
              ChatKind.group,
              ChatKind.channel,
            },
            onPick: (PickedPeer to) {
              duties.close();
              chats.writeTo(to.chat, press.text, title: to.title);
            },
          ),
        ],
      );
    case PressStep.later:
      return (
        l10n.reachLater,
        <Widget>[
          SheetText(switch (press.later) {
            KeyKind.pay => l10n.reachLaterPay,
            KeyKind.app => l10n.reachLaterApp,
            KeyKind.game => l10n.reachLaterGame,
            KeyKind.data => l10n.reachLaterPassword,
            KeyKind.login => l10n.reachLaterLogin,
            _ => l10n.reachLaterOther,
          }),
        ],
      );
    case PressStep.done ||
        PressStep.toast ||
        PressStep.alert ||
        PressStep.failed ||
        PressStep.copy ||
        PressStep.poll:
      return (l10n.reachSays, <Widget>[SheetText(press.text)]);
  }
}

/// Точка, яку вписали чи вставили: де сам пристрій, ніхто не питає.
class SpotForm extends StatefulWidget {
  const SpotForm({required this.chat, required this.onDone, super.key});

  final OpenChat chat;
  final ValueChanged<Spot> onDone;

  @override
  State<SpotForm> createState() => _SpotFormState();
}

class _SpotFormState extends State<SpotForm> {
  /// Посилання карт бувають довгими.
  static const int _most = 2048;

  final TextEditingController _text = TextEditingController();
  final FocusNode _focus = FocusNode();
  Spot? _spot;

  @override
  void initState() {
    super.initState();
    // Після кадру: сама картка вже взяла фокус своїй кнопці.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) {
        _focus.requestFocus();
      }
    });
  }

  @override
  void dispose() {
    _text.dispose();
    _focus.dispose();
    super.dispose();
  }

  void _done() {
    if (_spot case final Spot spot) {
      widget.onDone(spot);
    }
  }

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Spot? spot = _spot;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: 12,
      children: <Widget>[
        EntryField(
          controller: _text,
          focusNode: _focus,
          label: l10n.reachSpotField,
          helperText: l10n.reachSpotHint,
          maxLength: _most,
          onChanged: () => setState(
            () => _spot = widget.chat.reach.readSpot(_text.text.trim()),
          ),
          onSubmitted: _done,
        ),
        if (spot != null)
          Text(spot.degrees, style: Look.of(context).text(TextRole.mono))
        else if (_text.text.trim().isNotEmpty)
          ErrorNote(l10n.reachSpotBad),
        FilledButton(
          onPressed: spot == null ? null : _done,
          child: Text(l10n.reachSpotGive),
        ),
      ],
    );
  }
}

/// Надіслати місце в чат: форма чекає, доки сервер його візьме.
class SpotSender extends StatefulWidget {
  const SpotSender({required this.chat, super.key});

  final OpenChat chat;

  @override
  State<SpotSender> createState() => _SpotSenderState();
}

class _SpotSenderState extends State<SpotSender> with _Waits<SpotSender> {
  @override
  OpenChat get chat => widget.chat;

  @override
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    spacing: 12,
    children: <Widget>[
      if (_trouble case final ChatRefusal trouble)
        ErrorNote(refusalText(AppLocalizations.of(context), trouble)),
      if (_sent != null) const LinearProgressIndicator(minHeight: 2),
      SpotForm(
        chat: chat,
        onDone: (Spot spot) => _wait(() => chat.sendSpot(spot)),
      ),
    ],
  );
}

/// Чекає на відповідь на своє прохання: вийшло — закриває картку, ні — каже чому.
mixin _Waits<T extends StatefulWidget> on State<T> {
  OpenChat get chat;

  int? _sent;
  ChatRefusal? _trouble;

  @override
  void initState() {
    super.initState();
    chat.duties.addListener(_onAnswer);
  }

  @override
  void dispose() {
    chat.duties.removeListener(_onAnswer);
    super.dispose();
  }

  /// Друге натискання надіслало б те саме двічі.
  void _wait(int Function() send) {
    if (_sent == null) {
      setState(() {
        _trouble = null;
        _sent = send();
      });
    }
  }

  void _onAnswer() {
    final PostAnswered? posted = chat.duties.posted;
    if (posted == null || posted.number != _sent) {
      return;
    }
    _sent = null;
    if (posted.reason case final ChatRefusal reason) {
      setState(() => _trouble = reason);
    } else {
      chat.duties.close();
    }
  }
}

/// Надіслати контакт: номер побачать усі, хто в чаті, тож спершу питаємо.
class ContactSender extends StatefulWidget {
  const ContactSender({required this.chats, required this.chat, super.key});

  final Chats chats;
  final OpenChat chat;

  @override
  State<ContactSender> createState() => _ContactSenderState();
}

class _ContactSenderState extends State<ContactSender>
    with _Waits<ContactSender> {
  PickedPeer? _picked;

  @override
  OpenChat get chat => widget.chat;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: 12,
      children: <Widget>[
        if (_trouble case final ChatRefusal trouble)
          ErrorNote(
            trouble == ChatRefusal.forbidden
                ? l10n.reachContactNoPhone
                : refusalText(l10n, trouble),
          ),
        if (_sent != null) const LinearProgressIndicator(minHeight: 2),
        if (_picked case final PickedPeer picked)
          AskPanel(
            key: ValueKey<int>(picked.chat),
            text: l10n.reachContactSure(picked.title, placeTitle(l10n, chat)),
            action: l10n.composerSend,
            onNo: () => setState(() => _picked = null),
            onYes: (_) => _wait(() => chat.sendContact(picked.chat)),
          )
        else
          PeerPicker(
            chats: widget.chats,
            kinds: const <ChatKind>{ChatKind.person},
            head: <PickedPeer>[(chat: 0, title: l10n.reachContactMine)],
            onPick: (PickedPeer peer) => setState(() {
              _trouble = null;
              _picked = peer;
            }),
          ),
      ],
    );
  }
}

/// Назвати боту людину чи чат: спершу вибір, тоді згода.
class _Give extends StatefulWidget {
  const _Give({
    required this.chats,
    required this.chat,
    required this.press,
    required this.bot,
  });

  final Chats chats;
  final OpenChat chat;
  final KeyPressed press;
  final String bot;

  @override
  State<_Give> createState() => _GiveState();
}

class _GiveState extends State<_Give> {
  PickedPeer? _picked;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    if (_picked case final PickedPeer picked) {
      return AskPanel(
        key: ValueKey<int>(picked.chat),
        text: l10n.reachPeerSure(widget.bot, picked.title),
        action: l10n.reachPeerGive,
        onNo: () => setState(() => _picked = null),
        onYes: (_) {
          widget.chat.reach.givePeer(widget.press, picked.chat);
          widget.chat.duties.close();
        },
      );
    }
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: 12,
      children: <Widget>[
        SheetText(l10n.reachPeerAsk(widget.bot), quiet: true),
        PeerPicker(
          chats: widget.chats,
          kinds: switch (widget.press.whom) {
            PeerWanted.group => const <ChatKind>{ChatKind.group},
            PeerWanted.channel => const <ChatKind>{ChatKind.channel},
            _ => const <ChatKind>{ChatKind.person, ChatKind.bot},
          },
          onPick: (PickedPeer peer) => setState(() => _picked = peer),
        ),
      ],
    );
  }
}

/// Вхід на сайт від імені людини. Дозволи вимкнено, доки вона не ввімкне їх сама.
class _Login extends StatefulWidget {
  const _Login({required this.chat, required this.press, required this.bot});

  final OpenChat chat;
  final KeyPressed press;
  final String bot;

  @override
  State<_Login> createState() => _LoginState();
}

class _LoginState extends State<_Login> {
  bool _write = false;
  bool _phone = false;

  void _go(PressConsent how) {
    widget.chat.duties.close();
    widget.chat.reach.press(widget.press.id, widget.press.key, how: how);
  }

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final KeyPressed press = widget.press;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: 12,
      children: <Widget>[
        Text(press.text, style: Look.of(context).text(TextRole.mono)),
        SheetText(l10n.reachLoginAsk(press.text, widget.bot)),
        if (press.write)
          CheckboxListTile(
            value: _write,
            onChanged: (bool? on) => setState(() => _write = on!),
            title: Text(l10n.reachLoginWrite(widget.bot)),
            controlAffinity: ListTileControlAffinity.leading,
          ),
        if (press.phone)
          CheckboxListTile(
            value: _phone,
            onChanged: (bool? on) => setState(() => _phone = on!),
            title: Text(l10n.reachLoginPhone(press.text)),
            controlAffinity: ListTileControlAffinity.leading,
          ),
        Wrap(
          alignment: WrapAlignment.center,
          spacing: 8,
          runSpacing: 8,
          children: <Widget>[
            CancelButton(
              label: l10n.actionCancel,
              onPressed: widget.chat.duties.close,
            ),
            OutlinedButton(
              onPressed: () => _go(const PressConsent(plain: true)),
              child: Text(l10n.reachLoginPlain),
            ),
            FilledButton(
              onPressed: () =>
                  _go(PressConsent(sure: true, write: _write, phone: _phone)),
              child: Text(l10n.reachLoginGo),
            ),
          ],
        ),
      ],
    );
  }
}

/// Номер телефону з повідомлення: скопіювати або знайти, чий він.
List<Widget> phoneSheet(
  AppLocalizations l10n,
  OpenChat chat,
  PhoneSheet sheet,
) {
  final Message? message = chat.window[sheet.id];
  return <Widget>[
    SheetText(sheet.phone),
    SettingsSection(
      about: l10n.reachPhoneFindHint,
      children: <Widget>[
        if (message != null && chat.canCopy(message))
          SettingsRow(
            icon: AppIcon.copy,
            label: l10n.reachPhoneCopy,
            onTap: () {
              chat.duties.close();
              chat.onCopy?.call(sheet.phone);
              chat.tell(ChatNote.textCopied);
            },
          ),
        SettingsRow(
          icon: AppIcon.search,
          label: l10n.reachPhoneFind,
          onTap: () {
            chat.duties.close();
            chat.following.openMark(chat.chat, sheet.id, sheet.at);
          },
        ),
      ],
    ),
  ];
}

/// Чат, куди кличе запрошення: спершу — що це, і лише тоді вступ.
class InviteSheet extends StatelessWidget {
  const InviteSheet({required this.following, required this.invite, super.key});

  final Following following;
  final JoinAsked invite;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    final bool asks = invite.step == JoinStep.ask;
    return SheetLayer(
      title: l10n.reachJoinTitle,
      onClose: following.close,
      children: <Widget>[
        if (invite.title.isNotEmpty)
          Row(
            spacing: 14,
            children: <Widget>[
              ExcludeSemantics(
                // Номера чату ще ніхто не знає, тож і фото взяти нема звідки: лише літери.
                child: Avatar(
                  face: AvatarFace.chat(
                    0,
                    invite.channel ? ChatKind.channel : ChatKind.group,
                    invite.title,
                  ),
                  size: 56,
                ),
              ),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  spacing: 2,
                  children: <Widget>[
                    Text(
                      invite.title,
                      style: look.text(
                        TextRole.section,
                        ColorRole.windowBoldFg,
                      ),
                    ),
                    if (invite.members > 0)
                      Text(
                        invite.channel
                            ? l10n.reachJoinSubscribers(invite.members)
                            : l10n.reachJoinMembers(invite.members),
                        style: look.text(TextRole.body, ColorRole.windowSubFg),
                      ),
                    ?TrustBadge.of(invite.trust),
                  ],
                ),
              ),
            ],
          ),
        if (trustWarning(l10n, invite.trust) case final String warning)
          ErrorNote(warning),
        if (invite.about.isNotEmpty) SheetText(invite.about),
        if (invite.names.isNotEmpty)
          SheetText(l10n.reachJoinKnown(invite.names.join(', ')), quiet: true),
        if (asks && invite.request)
          SheetText(l10n.reachJoinRequest, quiet: true),
        switch (invite.step) {
          JoinStep.ask => Wrap(
            alignment: WrapAlignment.center,
            spacing: 8,
            runSpacing: 8,
            children: <Widget>[
              CancelButton(
                label: l10n.actionCancel,
                onPressed: following.close,
              ),
              FilledButton(
                onPressed: following.joins ? null : following.join,
                child: Text(
                  invite.request
                      ? l10n.reachJoinAsk
                      : invite.channel
                      ? l10n.talkJoinChannel
                      : l10n.talkJoinGroup,
                ),
              ),
            ],
          ),
          JoinStep.requested => SheetText(l10n.reachJoinRequested),
          JoinStep.expired => ErrorNote(l10n.reachJoinExpired),
          JoinStep.full => ErrorNote(l10n.reachJoinFull),
          JoinStep.failed => ErrorNote(l10n.reachJoinFailed),
          JoinStep.later => SheetText(l10n.reachJoinBot),
          JoinStep.paid => SheetText(l10n.reachJoinPaid),
        },
      ],
    );
  }
}
