import 'package:material_ui/material_ui.dart';

import '../core/core_client.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/countdown.dart';
import '../widgets/entry_field.dart';
import '../widgets/password_field.dart';
import '../widgets/qr_image.dart';
import '../widgets/screen_body.dart';

/// Вхід у Telegram: показує крок, який назвало ядро.
class LoginPanel extends StatefulWidget {
  const LoginPanel({
    required this.step,
    required this.failure,
    required this.busy,
    required this.commands,
    required this.onActive,
    super.key,
  });

  final LoginStep step;

  /// Чому не вдалося минулого разу; `null` — ще не пробували.
  final LoginRefused? failure;

  /// Введене надіслано, відповіді ще немає.
  final bool busy;
  final LoginCommands commands;
  final VoidCallback onActive;

  @override
  State<LoginPanel> createState() => _LoginPanelState();
}

/// Що людина може зробити під час входу.
final class LoginCommands {
  const LoginCommands({
    required this.phone,
    required this.qr,
    required this.code,
    required this.password,
    required this.resend,
    required this.back,
  });

  final ValueChanged<String> phone;
  final VoidCallback qr;
  final ValueChanged<String> code;
  final ValueChanged<String> password;
  final VoidCallback resend;
  final VoidCallback back;
}

class _LoginPanelState extends State<LoginPanel> {
  final TextEditingController _text = TextEditingController();
  final PasswordController _password = PasswordController();
  final FocusNode _focus = FocusNode();
  final Countdown _resend = Countdown();
  final Countdown _flood = Countdown();

  @override
  void initState() {
    super.initState();
    for (final Listenable changing in <Listenable>[
      _text,
      _password,
      _resend,
      _flood,
    ]) {
      changing.addListener(_rebuild);
    }
    _onStep();
    _flood.start(widget.failure?.wait ?? Duration.zero);
  }

  @override
  void didUpdateWidget(LoginPanel old) {
    super.didUpdateWidget(old);
    if (!identical(widget.step, old.step)) {
      _onStep();
    }
    final LoginRefused? failure = widget.failure;
    if (failure != null && !identical(failure, old.failure)) {
      _flood.start(failure.wait);
      // Після кадру: до нього поле ще вимкнене і фокуса не візьме.
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) {
          _focus.requestFocus();
        }
      });
    }
  }

  @override
  void dispose() {
    _text.dispose();
    _password.dispose();
    _focus.dispose();
    _resend.dispose();
    _flood.dispose();
    super.dispose();
  }

  void _rebuild() => setState(() {});

  void _onStep() {
    if (widget.step case LoginCode(:final Duration? resendAfter)) {
      _resend.start(resendAfter ?? Duration.zero);
    }
  }

  bool get _free => !widget.busy && _flood.isOver;

  bool get _canSubmit =>
      _free &&
      switch (widget.step) {
        LoginPhone() => _text.text.contains(RegExp(r'\d')),
        LoginCode() => _text.text.trim().isNotEmpty,
        LoginPassword() => _password.length > 0,
        LoginQr() => false,
      };

  void _submit() {
    if (!_canSubmit) {
      return;
    }
    switch (widget.step) {
      // Номер лишається в полі: помилку в ньому легше виправити, ніж набрати його знову.
      case LoginPhone():
        widget.commands.phone(_text.text);
      case LoginCode():
        final String code = _text.text;
        _text.clear();
        widget.commands.code(code);
      case LoginPassword():
        widget.commands.password(_password.take());
      case LoginQr():
    }
  }

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final LoginStep step = widget.step;
    final LoginRefused? failure = widget.failure;
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: screenGap,
      children: <Widget>[
        ScreenTitle(l10n.loginTitle),
        ...switch (step) {
          LoginPhone() => _phone(l10n),
          LoginQr() => _qr(l10n, step),
          LoginCode() => _code(l10n, step),
          LoginPassword() => _cloudPassword(l10n, step),
        },
        if (failure != null && !widget.busy)
          ErrorNote(_failureText(l10n, failure)),
        if (step is! LoginQr)
          FilledButton(
            onPressed: _canSubmit ? _submit : null,
            child: Text(l10n.loginNext),
          ),
        if (step is LoginPhone)
          OutlinedButton(
            onPressed: widget.busy ? null : widget.commands.qr,
            child: Text(l10n.loginByQr),
          )
        else
          OutlinedButton(
            onPressed: widget.commands.back,
            child: Text(l10n.actionBack),
          ),
        if (widget.busy) const LinearProgressIndicator(),
      ],
    );
  }

  List<Widget> _phone(AppLocalizations l10n) => <Widget>[
    Text(l10n.loginIntro, textAlign: TextAlign.center),
    EntryField(
      controller: _text,
      focusNode: _focus,
      label: l10n.loginPhoneLabel,
      helperText: l10n.loginPhoneHint,
      keyboardType: TextInputType.phone,
      enabled: !widget.busy,
      onChanged: widget.onActive,
      onSubmitted: _submit,
    ),
  ];

  List<Widget> _qr(AppLocalizations l10n, LoginQr step) => <Widget>[
    Text(l10n.loginQrHint, textAlign: TextAlign.center),
    QrImage(side: step.side, modules: step.modules, label: l10n.loginQrLabel),
  ];

  List<Widget> _code(AppLocalizations l10n, LoginCode step) => <Widget>[
    Text(switch (step.via) {
      CodeVia.app => l10n.loginCodeApp,
      CodeVia.sms => l10n.loginCodeSms,
      CodeVia.call => l10n.loginCodeCall,
      CodeVia.missedCall => l10n.loginCodeMissedCall(step.digits, step.hint),
      CodeVia.email => l10n.loginCodeEmail(step.hint),
      CodeVia.fragment => l10n.loginCodeFragment,
      CodeVia.words => l10n.loginCodeWords,
    }, textAlign: TextAlign.center),
    EntryField(
      controller: _text,
      focusNode: _focus,
      label: step.via == CodeVia.words
          ? l10n.loginWordsLabel
          : l10n.loginCodeLabel,
      // Початок фрази Telegram дає, щоб упізнати потрібне SMS.
      helperText: step.via == CodeVia.words && step.hint.isNotEmpty
          ? l10n.loginWordsHint(step.hint)
          : null,
      keyboardType: step.via == CodeVia.words
          ? TextInputType.text
          : TextInputType.visiblePassword,
      enabled: !widget.busy,
      onChanged: widget.onActive,
      onSubmitted: _submit,
    ),
    if (step.resendAfter != null)
      TextButton(
        onPressed: _free && _resend.isOver ? widget.commands.resend : null,
        child: Text(
          _resend.isOver ? l10n.loginResend : l10n.loginResendIn(_resend.clock),
          textAlign: TextAlign.center,
        ),
      ),
  ];

  List<Widget> _cloudPassword(
    AppLocalizations l10n,
    LoginPassword step,
  ) => <Widget>[
    Text(l10n.loginPasswordIntro, textAlign: TextAlign.center),
    PasswordField(
      controller: _password,
      focusNode: _focus,
      label: l10n.loginPasswordLabel,
      helperText: step.hint.isEmpty ? null : l10n.loginPasswordHint(step.hint),
      enabled: !widget.busy,
      autofocus: true,
      onSubmitted: _submit,
    ),
  ];

  String _failureText(AppLocalizations l10n, LoginRefused failure) =>
      failure.reason == LoginFailure.tooMany && !_flood.isOver
      ? l10n.lockWait(_flood.clock)
      : loginFailureText(l10n, failure.reason);
}

String loginFailureText(AppLocalizations l10n, LoginFailure reason) =>
    switch (reason) {
      LoginFailure.phone => l10n.loginFailedPhone,
      LoginFailure.banned => l10n.loginFailedBanned,
      LoginFailure.code => l10n.loginFailedCode,
      LoginFailure.codeExpired => l10n.loginFailedCodeExpired,
      LoginFailure.password => l10n.loginFailedPassword,
      LoginFailure.tooMany => l10n.loginFailedTooMany,
      LoginFailure.noAccount => l10n.loginFailedNoAccount,
      LoginFailure.officialOnly => l10n.loginFailedOfficialOnly,
      LoginFailure.offline => l10n.loginFailedOffline,
      LoginFailure.signedOut => l10n.loginFailedSignedOut,
      LoginFailure.noApiId => l10n.loginFailedNoApiId,
      LoginFailure.other => l10n.loginFailedOther,
    };
