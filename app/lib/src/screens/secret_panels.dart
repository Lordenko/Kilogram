import 'package:material_ui/material_ui.dart';

import '../chats/chats.dart';
import '../core/core_client.dart';
import '../l10n/generated/app_localizations.dart';
import 'chat_texts.dart';

/// Про що питаємо, перш ніж просити ядро.
enum SecretQuestion {
  /// Почати секретний чат із цією людиною.
  start,

  /// Скільки житимуть нові повідомлення.
  timer,

  /// Закрити назавжди.
  close,

  /// Прибрати історію вже закритого.
  forget,
}

/// Питання над полем, а не діалогом: він лишився б поверх екрана, який змінило ядро.
class SecretPanel extends StatefulWidget {
  const SecretPanel({
    required this.question,
    required this.chat,
    required this.name,
    required this.onDone,
    super.key,
  });

  final SecretQuestion question;
  final OpenChat chat;

  /// З ким чат.
  final String name;

  /// Відповідь — що просити в ядра; без неї — передумали.
  final void Function([VoidCallback? answer]) onDone;

  @override
  State<SecretPanel> createState() => _SecretPanelState();
}

class _SecretPanelState extends State<SecretPanel> {
  /// Скільки пропонуємо, секунд; 0 — вимкнено.
  static const List<int> _timers = <int>[
    0,
    5,
    10,
    30,
    Duration.secondsPerMinute,
    Duration.secondsPerHour,
    Duration.secondsPerDay,
    7 * Duration.secondsPerDay,
  ];

  bool _forget = false;
  bool _forAll = false;

  OpenChat get _chat => widget.chat;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    return switch (widget.question) {
      SecretQuestion.start => _panel(
        l10n,
        note: l10n.secretStartNote(widget.name),
        action: l10n.secretInvite,
        onAction: _chat.startSecret,
      ),
      SecretQuestion.timer => _panel(
        l10n,
        note: l10n.secretTimerNote,
        body: <Widget>[_choices(l10n)],
      ),
      SecretQuestion.close => _panel(
        l10n,
        note: l10n.secretCloseNote,
        body: _ways(l10n),
        action: l10n.secretClose,
        onAction: () =>
            _chat.closeSecret(forget: _forget, forAll: _forget && _forAll),
      ),
      SecretQuestion.forget => _panel(
        l10n,
        note: l10n.secretForgetNote,
        action: l10n.secretForget,
        onAction: () => _chat.closeSecret(forget: true),
      ),
    };
  }

  Widget _panel(
    AppLocalizations l10n, {
    required String note,
    List<Widget> body = const <Widget>[],
    String? action,
    VoidCallback? onAction,
  }) => Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    spacing: 8,
    children: <Widget>[
      Text(note, textAlign: TextAlign.center),
      ...body,
      _buttons(<Widget>[
        TextButton(
          autofocus: true,
          onPressed: widget.onDone,
          child: Text(l10n.actionCancel),
        ),
        if (action != null)
          FilledButton(
            onPressed: () => widget.onDone(onAction),
            child: Text(action),
          ),
      ]),
    ],
  );

  /// Вибране — те, що сказало ядро; інше число міг поставити співрозмовник.
  Widget _choices(AppLocalizations l10n) {
    final int now = _chat.secret?.timer ?? 0;
    return Wrap(
      alignment: WrapAlignment.center,
      spacing: 8,
      runSpacing: 8,
      children: <Widget>[
        for (final int seconds in <int>{..._timers, now})
          ChoiceChip(
            label: Text(
              seconds == 0 ? l10n.secretTimerOff : durationText(l10n, seconds),
            ),
            selected: seconds == now,
            onSelected: (_) =>
                widget.onDone(() => _chat.setSecretTimer(seconds)),
          ),
      ],
    );
  }

  List<Widget> _ways(AppLocalizations l10n) => <Widget>[
    RadioGroup<bool>(
      groupValue: _forget,
      onChanged: (bool? forget) => setState(() => _forget = forget ?? false),
      child: Column(
        children: <Widget>[
          RadioListTile<bool>(value: false, title: Text(l10n.secretCloseKeep)),
          RadioListTile<bool>(value: true, title: Text(l10n.secretCloseForget)),
        ],
      ),
    ),
    // Доки чат не почався, у співрозмовника історії немає.
    if (_chat.secret?.stage == SecretStage.open)
      CheckboxListTile(
        controlAffinity: ListTileControlAffinity.leading,
        title: Text(l10n.secretCloseForAll),
        value: _forget && _forAll,
        onChanged: _forget
            ? (bool? forAll) => setState(() => _forAll = forAll ?? false)
            : null,
      ),
  ];
}

Widget _buttons(List<Widget> buttons) => Wrap(
  alignment: WrapAlignment.center,
  spacing: 8,
  runSpacing: 8,
  children: buttons,
);

/// Чому в секретному чаті не можна писати й що з цим робити; стоїть замість поля.
class SecretBand extends StatelessWidget {
  const SecretBand({
    required this.chat,
    required this.stage,
    required this.name,
    required this.onForget,
    super.key,
  });

  final OpenChat chat;
  final SecretStage stage;

  /// З ким чат.
  final String name;

  /// `null` — про це вже питаємо, і друга така сама кнопка лише заважала б.
  final VoidCallback? onForget;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: 8,
      children: <Widget>[
        // Крок міняється сам, без дії людини: зчитувач екрана мусить про це сказати.
        Semantics(
          liveRegion: true,
          child: Text(switch (stage) {
            SecretStage.waiting => l10n.secretWaiting(name),
            SecretStage.invited => l10n.secretInvited(name),
            SecretStage.joining => l10n.secretJoining,
            SecretStage.open => '',
            SecretStage.closed => l10n.secretClosed,
          }, textAlign: TextAlign.center),
        ),
        if (stage == SecretStage.invited)
          _buttons(<Widget>[
            OutlinedButton(
              onPressed: chat.closeSecret,
              child: Text(l10n.secretDecline),
            ),
            FilledButton(
              onPressed: chat.accepting ? null : chat.acceptSecret,
              child: Text(l10n.secretAccept),
            ),
          ]),
        if (stage == SecretStage.closed && onForget != null)
          _buttons(<Widget>[
            OutlinedButton(onPressed: onForget, child: Text(l10n.secretForget)),
          ]),
      ],
    );
  }
}
