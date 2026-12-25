import 'package:material_ui/material_ui.dart';

import '../core/core_client.dart';
import '../design/look.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/countdown.dart';
import '../widgets/password_field.dart';
import '../widgets/screen_body.dart';
import 'lock_scene.dart';

/// Екран блокування. Відповіді ядра показує як є: здогадок про те, що за пароль, тут немає
/// (інваріант 6).
class LockView extends StatefulWidget {
  const LockView({
    required this.looks,
    required this.screen,
    required this.failure,
    required this.onUnlock,
    required this.onStartOver,
    required this.call,
    required this.onHangUp,
    super.key,
  });

  /// Кольори цього екрана.
  final LookPair looks;
  final LockScreen screen;

  /// Остання невдала спроба; `null` — спроб ще не було.
  final UnlockFailed? failure;
  final ValueChanged<String> onUnlock;

  /// Стерти сховище, якого вже не відкрити.
  final VoidCallback onStartOver;

  /// Чи є дзвінок. З ким він, тут не знає ніхто.
  final CoveredCall call;
  final VoidCallback onHangUp;

  @override
  State<LockView> createState() => _LockViewState();
}

class _LockViewState extends State<LockView> {
  final PasswordController _password = PasswordController();
  final FocusNode _focus = FocusNode();
  bool _checking = false;
  final Countdown _wait = Countdown();

  /// Стирання — лише після другої згоди.
  bool _confirmsStartOver = false;

  @override
  void initState() {
    super.initState();
    _password.addListener(_rebuild);
    _wait.addListener(_rebuild);
    _wait.start(widget.failure?.wait ?? widget.screen.wait);
  }

  @override
  void didUpdateWidget(LockView old) {
    super.didUpdateWidget(old);
    // За екземпляром: дві однакові невдачі поспіль — дві відповіді.
    final UnlockFailed? failure = widget.failure;
    if (failure != null && !identical(failure, old.failure)) {
      _checking = false;
      _wait.start(failure.wait);
      _focusField();
    }
  }

  @override
  void dispose() {
    _wait.dispose();
    _focus.dispose();
    _password.dispose();
    super.dispose();
  }

  void _rebuild() => setState(() {});

  /// Після кадру: до нього поле ще вимкнене і фокуса не візьме.
  void _focusField() {
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) {
        _focus.requestFocus();
      }
    });
  }

  bool get _canSubmit => !_checking && _wait.isOver && _password.length > 0;

  void _submit() {
    if (!_canSubmit) {
      return;
    }
    setState(() => _checking = true);
    widget.onUnlock(_password.take());
  }

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final String? error = _error(l10n);
    return LockScene(
      looks: widget.looks,
      checking: _checking,
      refusal: widget.failure,
      children: <Widget>[
        ScreenTitle(l10n.lockTitle),
        if (widget.call != CoveredCall.nothing) ..._call(l10n),
        if (widget.screen.notErased) ErrorNote(l10n.lockNotErased),
        PasswordField(
          controller: _password,
          focusNode: _focus,
          label: l10n.passwordLabel,
          enabled: !_checking,
          autofocus: true,
          onSubmitted: _submit,
        ),
        FilledButton(
          onPressed: _canSubmit ? _submit : null,
          child: Text(l10n.lockUnlock),
        ),
        // Місце під відповідь є завжди: інакше поле підстрибувало б під руками.
        if (error != null || !widget.screen.dead) ErrorNote(error ?? ''),
        if (widget.screen.dead)
          ..._startOver(l10n, l10n.lockDamaged, l10n.lockStartOverConfirm)
        else if (error != null &&
            widget.failure?.reason == UnlockFailure.chipGone)
          ..._startOver(l10n, null, l10n.lockStartOverChip),
      ],
    );
  }

  /// Мікрофон під час розмови працює й тут, тож покласти слухавку можна без пароля.
  List<Widget> _call(AppLocalizations l10n) {
    final bool incoming = widget.call == CoveredCall.incoming;
    return <Widget>[
      Semantics(
        liveRegion: true,
        child: Text(
          incoming ? l10n.lockCallIncoming : l10n.lockCallGoing,
          textAlign: TextAlign.center,
        ),
      ),
      OutlinedButton.icon(
        onPressed: widget.onHangUp,
        icon: const Icon(Icons.call_end),
        label: Text(incoming ? l10n.callDecline : l10n.callHangUp),
      ),
    ];
  }

  /// [why] — чому без цього ніяк; `null` — уже сказано вище. [confirm] — що саме зникне: ключ у
  /// чипі, якого тут немає, може бути живий в іншому, і тоді стирання — втрата (`AUDIT.md` D17).
  List<Widget> _startOver(AppLocalizations l10n, String? why, String confirm) =>
      <Widget>[
        const Divider(),
        if (_confirmsStartOver ? confirm : why case final String text)
          Text(text, textAlign: TextAlign.center),
        if (_confirmsStartOver)
          Wrap(
            alignment: WrapAlignment.center,
            spacing: screenGap / 2,
            runSpacing: screenGap / 2,
            children: <Widget>[
              TextButton(
                onPressed: () => setState(() => _confirmsStartOver = false),
                child: Text(l10n.actionCancel),
              ),
              FilledButton(
                onPressed: () {
                  setState(() => _confirmsStartOver = false);
                  widget.onStartOver();
                },
                child: Text(l10n.lockStartOver),
              ),
            ],
          )
        else
          OutlinedButton(
            onPressed: () => setState(() => _confirmsStartOver = true),
            child: Text(l10n.lockStartOver),
          ),
      ];

  String? _error(AppLocalizations l10n) {
    if (_checking) {
      return null;
    }
    if (!_wait.isOver) {
      return l10n.lockWait(_wait.clock);
    }
    return switch (widget.failure?.reason) {
      UnlockFailure.wrongPassword => l10n.lockWrongPassword,
      UnlockFailure.damaged => l10n.lockDamaged,
      UnlockFailure.newer => l10n.lockNewer,
      UnlockFailure.chip => l10n.lockChip,
      UnlockFailure.chipGone => l10n.lockChipGone,
      UnlockFailure.other => l10n.lockFailed,
      // Час минув — можна пробувати.
      UnlockFailure.tooEarly || null => null,
    };
  }
}
