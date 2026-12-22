import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../core/core_client.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/password_field.dart';
import '../widgets/screen_body.dart';

/// Екран блокування. Відповіді ядра показує як є: здогадок про те, що за пароль, тут немає
/// (інваріант 6).
class LockView extends StatefulWidget {
  const LockView({
    required this.screen,
    required this.failure,
    required this.onUnlock,
    super.key,
  });

  final LockScreen screen;

  /// Остання невдала спроба; `null` — спроб ще не було.
  final UnlockFailed? failure;
  final ValueChanged<String> onUnlock;

  @override
  State<LockView> createState() => _LockViewState();
}

class _LockViewState extends State<LockView> {
  final PasswordController _password = PasswordController();
  final FocusNode _focus = FocusNode();
  bool _checking = false;
  Duration _wait = Duration.zero;
  final Stopwatch _waited = Stopwatch();
  Timer? _tick;

  @override
  void initState() {
    super.initState();
    _password.addListener(_rebuild);
    _startWait(widget.failure?.wait ?? widget.screen.wait);
  }

  @override
  void didUpdateWidget(LockView old) {
    super.didUpdateWidget(old);
    // За екземпляром: дві однакові невдачі поспіль — дві відповіді.
    final UnlockFailed? failure = widget.failure;
    if (failure != null && !identical(failure, old.failure)) {
      _checking = false;
      _startWait(failure.wait);
      _focusField();
    }
  }

  @override
  void dispose() {
    _tick?.cancel();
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

  void _startWait(Duration wait) {
    _tick?.cancel();
    _wait = wait;
    _waited
      ..reset()
      ..start();
    if (wait > Duration.zero) {
      _tick = Timer.periodic(const Duration(seconds: 1), (Timer timer) {
        if (_left == Duration.zero) {
          timer.cancel();
        }
        _rebuild();
      });
    }
  }

  Duration get _left {
    final Duration left = _wait - _waited.elapsed;
    return left.isNegative ? Duration.zero : left;
  }

  bool get _canSubmit =>
      !_checking && _left == Duration.zero && _password.length > 0;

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
    return ScreenBody(
      children: <Widget>[
        ScreenTitle(l10n.lockTitle),
        PasswordField(
          controller: _password,
          focusNode: _focus,
          label: l10n.passwordLabel,
          enabled: !_checking,
          autofocus: true,
          onSubmitted: _submit,
        ),
        if (error != null) ErrorNote(error),
        FilledButton(
          onPressed: _canSubmit ? _submit : null,
          child: Text(l10n.lockUnlock),
        ),
        if (_checking) const LinearProgressIndicator(),
      ],
    );
  }

  String? _error(AppLocalizations l10n) {
    if (_checking) {
      return null;
    }
    final Duration left = _left;
    if (left > Duration.zero) {
      return l10n.lockWait(_clock(left));
    }
    return switch (widget.failure?.reason) {
      UnlockFailure.wrongPassword => l10n.lockWrongPassword,
      UnlockFailure.damaged => l10n.lockDamaged,
      UnlockFailure.newer => l10n.lockNewer,
      UnlockFailure.other => l10n.lockFailed,
      // Час минув — можна пробувати.
      UnlockFailure.tooEarly || null => null,
    };
  }
}

/// `4:59`. Угору: «0:00», поки чекати ще треба, збивало б.
String _clock(Duration left) {
  final int seconds = (left.inMilliseconds / Duration.millisecondsPerSecond)
      .ceil();
  final int minutes = seconds ~/ Duration.secondsPerMinute;
  final int rest = seconds % Duration.secondsPerMinute;
  return '$minutes:${rest.toString().padLeft(2, '0')}';
}
