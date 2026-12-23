import 'package:material_ui/material_ui.dart';

import '../core/core_client.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/password_field.dart';
import '../widgets/screen_body.dart';

/// Створення сховища.
class SetupView extends StatefulWidget {
  const SetupView({
    required this.screen,
    required this.progress,
    required this.failure,
    required this.onCreate,
    super.key,
  });

  final SetupScreen screen;

  /// Частка готового; `null` — ядро ще нічого не створює.
  final double? progress;

  /// Чому не вдалося минулого разу.
  final SetupFailed? failure;
  final void Function(String password, int gib) onCreate;

  @override
  State<SetupView> createState() => _SetupViewState();
}

class _SetupViewState extends State<SetupView> {
  final PasswordController _password = PasswordController();
  final PasswordController _repeat = PasswordController();
  final FocusNode _repeatFocus = FocusNode();
  late int? _gib = widget.screen.suggestedGib;
  bool _sent = false;

  @override
  void initState() {
    super.initState();
    _password.addListener(_rebuild);
    _repeat.addListener(_rebuild);
  }

  @override
  void didUpdateWidget(SetupView old) {
    super.didUpdateWidget(old);
    if (widget.failure != null && !identical(widget.failure, old.failure)) {
      _sent = false;
    }
  }

  @override
  void dispose() {
    _repeatFocus.dispose();
    _password.dispose();
    _repeat.dispose();
    super.dispose();
  }

  void _rebuild() => setState(() {});

  bool get _longEnough => _password.length >= widget.screen.minPasswordChars;

  bool get _canSubmit =>
      !_sent && _gib != null && _longEnough && _password.matches(_repeat);

  void _submit() {
    final int? gib = _gib;
    if (!_canSubmit || gib == null) {
      return;
    }
    setState(() => _sent = true);
    _repeat.take();
    widget.onCreate(_password.take(), gib);
  }

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    if (widget.screen.gibLevels.isEmpty) {
      return ScreenBody(
        children: <Widget>[
          ScreenTitle(l10n.setupTitle),
          ErrorNote(l10n.vaultNoSpace),
        ],
      );
    }
    final double? progress = widget.progress;
    if (_sent) {
      return ScreenBody(
        children: <Widget>[
          ScreenTitle(l10n.setupTitle),
          Text(l10n.setupProgress(progress ?? 0), textAlign: TextAlign.center),
          LinearProgressIndicator(value: progress),
        ],
      );
    }
    final SetupFailure? failure = widget.failure?.reason;
    // Поки повтор коротший, він ще не помилка, а недописаний.
    final bool mismatch =
        _repeat.length >= _password.length &&
        _repeat.length > 0 &&
        !_password.matches(_repeat);
    // Так само й довжина: помилкою вона стає, коли людина вже пише повтор. Без цього кнопка
    // лишалась сірою, а чому — не казало ніщо (AUDIT.md U27).
    final bool tooShort = _repeat.length > 0 && !_longEnough;
    return ScreenBody(
      children: <Widget>[
        ScreenTitle(l10n.setupTitle),
        if (widget.screen.headerLeft) ErrorNote(l10n.setupHeaderLeft),
        Text(l10n.setupIntro, textAlign: TextAlign.center),
        PasswordField(
          controller: _password,
          label: l10n.passwordLabel,
          helperText: l10n.passwordMinChars(widget.screen.minPasswordChars),
          errorText: tooShort
              ? l10n.passwordTooFewChars(widget.screen.minPasswordChars)
              : null,
          autofocus: true,
          textInputAction: TextInputAction.next,
          onSubmitted: _repeatFocus.requestFocus,
        ),
        PasswordField(
          controller: _repeat,
          focusNode: _repeatFocus,
          label: l10n.passwordRepeatLabel,
          errorText: mismatch ? l10n.passwordMismatch : null,
          onSubmitted: _submit,
        ),
        Text(
          l10n.vaultSizeLabel,
          style: Theme.of(context).textTheme.titleMedium,
          textAlign: TextAlign.center,
        ),
        Wrap(
          alignment: WrapAlignment.center,
          spacing: screenGap / 2,
          runSpacing: screenGap / 2,
          children: <Widget>[
            for (final int gib in widget.screen.gibLevels)
              ChoiceChip(
                label: Text(l10n.vaultSizeGib(gib)),
                selected: gib == _gib,
                onSelected: (_) => setState(() => _gib = gib),
              ),
          ],
        ),
        Text(
          l10n.vaultSizeHint,
          style: Theme.of(context).textTheme.bodySmall,
          textAlign: TextAlign.center,
        ),
        if (failure != null) ErrorNote(_failureText(l10n, failure)),
        FilledButton(
          onPressed: _canSubmit ? _submit : null,
          child: Text(l10n.setupCreate),
        ),
      ],
    );
  }
}

String _failureText(AppLocalizations l10n, SetupFailure failure) =>
    switch (failure) {
      SetupFailure.passwordTooShort => l10n.setupPasswordTooShort,
      SetupFailure.passwordTooLong => l10n.setupPasswordTooLong,
      SetupFailure.passwordForbidden => l10n.setupPasswordForbidden,
      SetupFailure.noSpace => l10n.vaultNoSpace,
      SetupFailure.other => l10n.setupFailed,
    };
