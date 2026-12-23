import 'package:material_ui/material_ui.dart';

import '../chats/business.dart';
import '../chats/chats.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/parts/icon_action.dart';
import '../design/parts/settings.dart';
import '../design/parts/trust_badge.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/entry_field.dart';
import '../widgets/screen_body.dart';
import 'ask_panel.dart';
import 'chat_texts.dart';
import 'duty_strips.dart';

/// Право бота словами: людина мусить бачити, що саме дозволяє (F315).
String rightText(AppLocalizations l10n, BotRight right) => switch (right) {
  BotRight.reply => l10n.dutyRightReply,
  BotRight.read => l10n.dutyRightRead,
  BotRight.deleteSent => l10n.dutyRightDeleteSent,
  BotRight.deleteReceived => l10n.dutyRightDeleteReceived,
  BotRight.name => l10n.dutyRightName,
  BotRight.bio => l10n.dutyRightBio,
  BotRight.photo => l10n.dutyRightPhoto,
  BotRight.username => l10n.dutyRightUsername,
  BotRight.gifts => l10n.dutyRightGifts,
  BotRight.sellGifts => l10n.dutyRightSellGifts,
  BotRight.giftSettings => l10n.dutyRightGiftSettings,
  BotRight.moveGifts => l10n.dutyRightMoveGifts,
  BotRight.stars => l10n.dutyRightStars,
  BotRight.stories => l10n.dutyRightStories,
};

/// Права, з якими бот може щось забрати назавжди: гроші, подарунки, чужі повідомлення, ім'я.
const Set<BotRight> _costly = <BotRight>{
  BotRight.deleteReceived,
  BotRight.username,
  BotRight.sellGifts,
  BotRight.moveGifts,
  BotRight.stars,
};

/// «Бізнес-бот»: який підключено, з ким він працює і що йому дозволено.
class BotsView extends StatefulWidget {
  const BotsView({required this.chats, required this.onBack, super.key});

  final Chats chats;
  final VoidCallback onBack;

  @override
  State<BotsView> createState() => _BotsViewState();
}

class _BotsViewState extends State<BotsView> {
  final TextEditingController _name = TextEditingController();

  /// Бот, якого підключають чи міняють.
  BusinessBot? _editing;

  Business get _business => widget.chats.business;

  @override
  void initState() {
    super.initState();
    // Після кадру: відповідь одразу перебудувала б те, що саме будується.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) {
        _business.ask();
      }
    });
  }

  @override
  void dispose() {
    _name.dispose();
    super.dispose();
  }

  void _find() {
    if (_name.text.trim().isNotEmpty) {
      _business.find(_name.text.trim());
    }
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: _business,
    builder: (BuildContext context, Widget? _) {
      final AppLocalizations l10n = AppLocalizations.of(context);
      final BusinessBot? editing = _editing;
      return ScreenBody(
        key: ValueKey<int?>(editing?.bot),
        children: editing == null
            ? _all(l10n)
            : <Widget>[
                BotEditor(
                  chats: widget.chats,
                  bot: editing,
                  known: _business.bots.any(
                    (BusinessBot bot) => bot.bot == editing.bot,
                  ),
                  onDone: () => setState(() => _editing = null),
                ),
              ],
      );
    },
  );

  List<Widget> _all(AppLocalizations l10n) {
    final FoundBot? found = _business.found;
    return <Widget>[
      ScreenTitle(l10n.dutyBots),
      Text(l10n.dutyBotsHint, textAlign: TextAlign.center),
      if (_business.trouble case final ChatRefusal trouble)
        ErrorNote(refusalText(l10n, trouble)),
      if (_business.loading) const LinearProgressIndicator(minHeight: 2),
      for (final BusinessBot bot in _business.bots)
        SettingsRow(
          icon: AppIcon.bot,
          label: bot.name.isEmpty ? l10n.chatDeleted : bot.name,
          value: l10n.dutyBotRights(bot.rights.length),
          trailing: TrustBadge.of(bot.trust),
          onTap: () => setState(() => _editing = bot),
        ),
      EntryField(
        controller: _name,
        label: l10n.dutyBotName,
        autofocus: false,
        onChanged: () => setState(() {}),
        onSubmitted: _find,
      ),
      OutlinedButton(
        onPressed: _name.text.trim().isEmpty ? null : _find,
        child: Text(l10n.dutyBotFind),
      ),
      if (found != null)
        if (found.bot == 0)
          Text(l10n.dutyBotNone, textAlign: TextAlign.center)
        else if (!found.business)
          Text(l10n.dutyBotUnfit(found.name), textAlign: TextAlign.center)
        else
          SettingsRow(
            icon: AppIcon.bot,
            label: found.name,
            value: l10n.dutyBotConnect,
            trailing: TrustBadge.of(found.trust),
            onTap: () => setState(
              () => _editing = BusinessBot(
                bot: found.bot,
                name: found.name,
                trust: found.trust,
                // Без жодного права: дозволяє людина, а не ми.
                reach: const BotReach(),
              ),
            ),
          ),
      // Сервер приймає одного: новий замінить старого.
      if (_business.bots.isNotEmpty && (found?.business ?? false))
        Text(l10n.dutyBotReplaces, textAlign: TextAlign.center),
      OutlinedButton(onPressed: widget.onBack, child: Text(l10n.actionBack)),
    ];
  }
}

/// Одне підключення: усі права й усі, кого бот бачитиме.
class BotEditor extends StatefulWidget {
  const BotEditor({
    required this.chats,
    required this.bot,
    required this.known,
    required this.onDone,
    super.key,
  });

  final Chats chats;
  final BusinessBot bot;

  /// Уже підключений.
  final bool known;
  final VoidCallback onDone;

  @override
  State<BotEditor> createState() => _BotEditorState();
}

class _BotEditorState extends State<BotEditor> {
  late Set<BotRight> _rights = <BotRight>{...widget.bot.rights};
  late BotReach _reach = widget.bot.reach;

  /// Кого бот бачитиме також і кого — ніколи. Це різні переліки, хоч сервер і кладе їх у режимі
  /// «усі, крім» в один: інакше перемикач зробив би з прихованих видимих (AUDIT.md S132).
  late List<NamedChat> _seen = widget.bot.reach.except
      ? const <NamedChat>[]
      : widget.bot.chosen;
  late List<NamedChat> _hidden = <NamedChat>[
    if (widget.bot.reach.except) ...widget.bot.chosen,
    ...widget.bot.except,
  ];
  bool _removing = false;

  /// Прохання пішло: відповідь закриє сторінку, відмова — лишить.
  bool _sent = false;

  Business get _business => widget.chats.business;

  @override
  void initState() {
    super.initState();
    _business.addListener(_onAnswer);
    // Людей вибирають зі списку чатів, а ядро дає лише видиму його частину.
    widget.chats.showRows(0, chatRowsMax);
  }

  @override
  void dispose() {
    _business.removeListener(_onAnswer);
    super.dispose();
  }

  void _onAnswer() {
    if (_sent && !_business.saving) {
      if (_business.trouble == null) {
        widget.onDone();
      } else {
        setState(() => _sent = false);
      }
    }
  }

  /// Бот, який ні з ким не працює, — лише зайві права.
  bool get _isFull =>
      _reach.except ||
      _reach.existing ||
      _reach.fresh ||
      _reach.contacts ||
      _reach.strangers ||
      _seen.isNotEmpty;

  void _connect() {
    _sent = true;
    _business.connect(
      BusinessBot(
        bot: widget.bot.bot,
        name: widget.bot.name,
        rights: _rights,
        reach: _reach,
        // Навпаки — і вилучені стають названими: окремого переліку там немає.
        chosen: _reach.except ? _hidden : _seen,
        except: _reach.except ? const <NamedChat>[] : _hidden,
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final BusinessBot bot = widget.bot;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: screenGap,
      children: <Widget>[
        ScreenTitle(bot.name.isEmpty ? l10n.chatDeleted : bot.name),
        if (bot.date != 0)
          Text(
            l10n.dutyBotSince(
              <String>[
                dateText(bot.date),
                if (bot.device.isNotEmpty) bot.device,
                if (bot.location.isNotEmpty) bot.location,
              ].join(', '),
            ),
            textAlign: TextAlign.center,
          ),
        if (trustWarning(l10n, bot.trust) case final String warning)
          ErrorNote(warning),
        if (!bot.whole) ErrorNote(l10n.dutyBotCut),
        SettingsSection(
          title: l10n.dutyBotMay,
          about: l10n.dutyBotMayHint,
          children: <Widget>[
            for (final BotRight right in BotRight.values)
              SwitchListTile(
                title: Text(rightText(l10n, right)),
                subtitle: _costly.contains(right)
                    ? Text(l10n.dutyRightCostly)
                    : null,
                value: _rights.contains(right),
                onChanged: (bool on) => setState(
                  () => _rights = <BotRight>{
                    for (final BotRight one in _rights)
                      if (one != right) one,
                    if (on) right,
                  },
                ),
              ),
          ],
        ),
        SettingsSection(
          title: l10n.dutyBotWith,
          // Вилучених сервер тут не вирізняє: сказати про це словами мусить екран.
          about: _reach.except ? l10n.dutyReachExceptHint : null,
          children: <Widget>[
            SwitchListTile(
              title: Text(l10n.dutyReachExcept),
              value: _reach.except,
              onChanged: (bool on) =>
                  setState(() => _reach = _with(except: on)),
            ),
            for (final (String label, bool value, BotReach Function(bool) next)
                in <(String, bool, BotReach Function(bool))>[
                  (
                    l10n.dutyReachExisting,
                    _reach.existing,
                    (bool on) => _with(existing: on),
                  ),
                  (
                    l10n.dutyReachFresh,
                    _reach.fresh,
                    (bool on) => _with(fresh: on),
                  ),
                  (
                    l10n.dutyReachContacts,
                    _reach.contacts,
                    (bool on) => _with(contacts: on),
                  ),
                  (
                    l10n.dutyReachStrangers,
                    _reach.strangers,
                    (bool on) => _with(strangers: on),
                  ),
                ])
              CheckboxListTile(
                title: Text(label),
                value: value,
                controlAffinity: ListTileControlAffinity.leading,
                onChanged: (bool? on) => setState(() => _reach = next(on!)),
              ),
          ],
        ),
        if (!_reach.except)
          _People(
            title: l10n.dutyBotChosen,
            people: _seen,
            chats: widget.chats,
            taken: _hidden,
            onChanged: (List<NamedChat> people) =>
                setState(() => _seen = people),
          ),
        _People(
          key: const ValueKey<String>('hidden'),
          title: _reach.except ? l10n.dutyBotNotWith : l10n.dutyBotExcept,
          people: _hidden,
          chats: widget.chats,
          taken: _reach.except ? const <NamedChat>[] : _seen,
          onChanged: (List<NamedChat> people) =>
              setState(() => _hidden = people),
        ),
        if (_business.trouble case final ChatRefusal trouble)
          ErrorNote(refusalText(l10n, trouble)),
        if (_removing)
          AskPanel(
            text: l10n.dutyBotDisconnectAsk,
            action: l10n.dutyBotDisconnect,
            onNo: () => setState(() => _removing = false),
            onYes: (_) {
              _removing = false;
              _sent = true;
              _business.disconnect(bot.bot);
            },
          )
        else ...<Widget>[
          FilledButton(
            onPressed: _isFull && bot.whole && !_business.saving
                ? _connect
                : null,
            child: Text(widget.known ? l10n.composerSave : l10n.dutyBotConnect),
          ),
          if (widget.known)
            OutlinedButton(
              onPressed: () => setState(() => _removing = true),
              child: Text(l10n.dutyBotDisconnect),
            ),
          OutlinedButton(
            onPressed: widget.onDone,
            child: Text(l10n.actionCancel),
          ),
        ],
      ],
    );
  }

  BotReach _with({
    bool? existing,
    bool? fresh,
    bool? contacts,
    bool? strangers,
    bool? except,
  }) => BotReach(
    existing: existing ?? _reach.existing,
    fresh: fresh ?? _reach.fresh,
    contacts: contacts ?? _reach.contacts,
    strangers: strangers ?? _reach.strangers,
    except: except ?? _reach.except,
  );
}

/// Названі прямо люди; додають їх зі списку чатів.
class _People extends StatefulWidget {
  const _People({
    required this.title,
    required this.people,
    required this.taken,
    required this.chats,
    required this.onChanged,
    super.key,
  });

  final String title;
  final List<NamedChat> people;

  /// Хто вже в іншому переліку.
  final List<NamedChat> taken;
  final Chats chats;
  final ValueChanged<List<NamedChat>> onChanged;

  @override
  State<_People> createState() => _PeopleState();
}

class _PeopleState extends State<_People> {
  bool _adding = false;

  bool _has(int chat) => <NamedChat>[
    ...widget.people,
    ...widget.taken,
  ].any((NamedChat one) => one.chat == chat);

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    return SettingsSection(
      title: widget.title,
      children: <Widget>[
        for (final NamedChat person in widget.people)
          SettingsRow(
            label: person.title.isEmpty ? l10n.chatDeleted : person.title,
            onTap: null,
            trailing: IconAction(
              icon: AppIcon.close,
              tip: l10n.dutyBotForget(person.title),
              onPressed: () => widget.onChanged(<NamedChat>[
                for (final NamedChat other in widget.people)
                  if (other.chat != person.chat) other,
              ]),
            ),
          ),
        SettingsRow(
          icon: _adding ? AppIcon.close : AppIcon.add,
          label: _adding ? l10n.actionClose : l10n.dutyBotAdd,
          onTap: () => setState(() => _adding = !_adding),
        ),
        if (_adding)
          ListenableBuilder(
            listenable: widget.chats,
            builder: (BuildContext context, Widget? _) => Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: <Widget>[
                for (final ChatRow row in widget.chats.list.rows)
                  if (row.kind == ChatKind.person && !_has(row.chat))
                    SettingsRow(
                      icon: AppIcon.contacts,
                      label: chatTitle(l10n, row.kind, row.title),
                      onTap: () => widget.onChanged(<NamedChat>[
                        ...widget.people,
                        NamedChat(row.chat, title: row.title),
                      ]),
                    ),
              ],
            ),
          ),
      ],
    );
  }
}
