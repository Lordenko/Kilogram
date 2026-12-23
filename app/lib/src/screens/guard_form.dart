import 'package:material_ui/material_ui.dart';

import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/parts/app_icon.dart';
import '../l10n/generated/app_localizations.dart';
import '../security/safety.dart';
import '../widgets/countdown.dart';
import '../widgets/new_password.dart';
import '../widgets/password_field.dart';
import '../widgets/screen_body.dart';

/// Дія, яка питає поточний пароль: що вона зробить, поля й відповідь ядра.
///
/// Тексти однакові в кожному профілі, а про те, що вже є, форма не каже нічого: інакше чужий
/// погляд на цей екран видав би прихований профіль чи пароль-примус (інваріант 6).
class GuardForm extends StatefulWidget {
  const GuardForm({
    required this.safety,
    required this.title,
    required this.intro,
    required this.submitLabel,
    required this.onSubmit,
    required this.onBack,
    this.warnings = const <String>[],
    this.freshLabel,
    this.minChars = 0,
    this.options = const <Widget>[],
    this.more = const <Widget>[],
    super.key,
  });

  final Safety safety;
  final String title;
  final String intro;
  final List<String> warnings;
  final String submitLabel;

  /// Поточний пароль і новий; порожній, коли нового не питають.
  final void Function(String current, String fresh) onSubmit;
  final VoidCallback onBack;

  /// Назва поля нового пароля; `null` — нового не питають.
  final String? freshLabel;
  final int minChars;

  /// Вибір перед паролями.
  final List<Widget> options;

  /// Що ще можна зробити на цьому екрані.
  final List<Widget> more;

  @override
  State<GuardForm> createState() => _GuardFormState();
}

class _GuardFormState extends State<GuardForm> {
  final PasswordController _current = PasswordController();
  late final NewPasswordController _fresh = NewPasswordController(
    minChars: widget.minChars,
  );
  final FocusNode _currentFocus = FocusNode();
  final FocusNode _freshFocus = FocusNode();
  final Countdown _wait = Countdown();

  /// Відповідь, яку вже враховано: дві однакові поспіль — дві відповіді.
  GuardAnswer? _answer;

  /// Чи набирали тут щось: тоді рядки лишились у купі процесу, хоч поля вже й порожні.
  bool _typed = false;

  @override
  void initState() {
    super.initState();
    widget.safety.forgetAnswer();
    _current.addListener(_onTyped);
    _fresh.addListener(_onTyped);
    _wait.addListener(_rebuild);
    widget.safety.addListener(_onSafety);
  }

  @override
  void dispose() {
    widget.safety.removeListener(_onSafety);
    if (_typed) {
      widget.safety.leavePassword();
    }
    _wait.dispose();
    _freshFocus.dispose();
    _currentFocus.dispose();
    _fresh.dispose();
    _current.dispose();
    super.dispose();
  }

  void _rebuild() => setState(() {});

  void _onTyped() => setState(() {
    _typed = _typed || _current.length > 0 || !_fresh.isEmpty;
  });

  void _onSafety() {
    final GuardAnswer? answer = widget.safety.answer;
    if (answer is GuardRefused && !identical(answer, _answer)) {
      _wait.start(answer.wait);
      // Після кадру: до нього поле ще вимкнене і фокуса не візьме.
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) {
          _currentFocus.requestFocus();
        }
      });
    }
    setState(() => _answer = answer);
  }

  bool get _asksFresh => widget.freshLabel != null;

  bool get _canSubmit =>
      !widget.safety.isChecking &&
      _wait.isOver &&
      _current.length > 0 &&
      (!_asksFresh || _fresh.isReady);

  void _submit() {
    if (_canSubmit) {
      widget.onSubmit(_current.take(), _asksFresh ? _fresh.take() : '');
    }
  }

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final bool checking = widget.safety.isChecking;
    final String? error = checking ? null : _error(l10n, _answer);
    return ScreenBody(
      children: <Widget>[
        ScreenTitle(widget.title),
        Text(widget.intro, textAlign: TextAlign.center),
        for (final String text in widget.warnings) WarningTile(text),
        ...widget.options,
        PasswordField(
          controller: _current,
          focusNode: _currentFocus,
          label: l10n.passwordCurrentLabel,
          enabled: !checking,
          autofocus: true,
          textInputAction: _asksFresh
              ? TextInputAction.next
              : TextInputAction.done,
          onSubmitted: _asksFresh ? _freshFocus.requestFocus : _submit,
        ),
        if (widget.freshLabel case final String label)
          NewPasswordFields(
            controller: _fresh,
            focusNode: _freshFocus,
            label: label,
            enabled: !checking,
            onSubmitted: _submit,
          ),
        if (error != null) ErrorNote(error),
        if (checking) const LinearProgressIndicator(),
        FilledButton(
          onPressed: _canSubmit ? _submit : null,
          child: Text(widget.submitLabel),
        ),
        // Поки ядро думає, не вийти: відповідь — чи діє вже новий пароль — нікому було б показати.
        OutlinedButton(
          onPressed: checking ? null : widget.onBack,
          child: Text(l10n.actionBack),
        ),
        ...widget.more,
      ],
    );
  }

  String? _error(AppLocalizations l10n, GuardAnswer? answer) {
    if (!_wait.isOver) {
      return l10n.lockWait(_wait.clock);
    }
    return switch (answer) {
      GuardRefused(:final GuardFailure reason) => switch (reason) {
        GuardFailure.wrongPassword => l10n.guardFailedPassword,
        GuardFailure.tooShort => l10n.setupPasswordTooShort,
        GuardFailure.tooLong => l10n.setupPasswordTooLong,
        GuardFailure.forbidden => l10n.setupPasswordForbidden,
        GuardFailure.inUse => l10n.guardFailedInUse,
        GuardFailure.unavailable => l10n.guardFailedUnavailable,
        GuardFailure.duressFirst => l10n.guardFailedDuressFirst,
        GuardFailure.noSpace => l10n.guardFailedNoSpace,
        GuardFailure.other => l10n.guardFailedOther,
        // Час минув — можна пробувати; або людина передумала, і форми вже немає.
        GuardFailure.tooEarly || GuardFailure.closed => null,
      },
      _ => null,
    };
  }
}

/// Дію з паролем зроблено. Показує це вже свіжий процес, а форма лишилась у попередньому.
class GuardDonePage extends StatelessWidget {
  const GuardDonePage({required this.answer, required this.onBack, super.key});

  final GuardSucceeded answer;
  final VoidCallback onBack;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final (String title, String text) = switch (answer.deed) {
      GuardDeed.passwordChanged => (
        l10n.changePasswordTitle,
        l10n.changePasswordDone,
      ),
      GuardDeed.duressAdded => (l10n.duressTitle, l10n.duressAdded),
      GuardDeed.duressRemoved => (l10n.duressTitle, l10n.duressRemoved),
      GuardDeed.hiddenCreated => (l10n.hiddenTitle, l10n.hiddenCreated),
      GuardDeed.reserveReady => (l10n.reserveTitle, l10n.reserveEnter),
      GuardDeed.limitChanged => (
        l10n.eraseAfterWeaker,
        l10n.eraseAfterWeakerDone,
      ),
    };
    return ScreenBody(
      children: <Widget>[
        ScreenTitle(title),
        Semantics(
          liveRegion: true,
          child: Text(text, textAlign: TextAlign.center),
        ),
        if (answer.oldLeft) ErrorNote(l10n.guardOldLeft),
        FilledButton(
          autofocus: true,
          onPressed: onBack,
          child: Text(l10n.actionBack),
        ),
      ],
    );
  }
}

/// Попередження, яке стоїть на екрані завжди: вголос само не читається.
class WarningTile extends StatelessWidget {
  const WarningTile(this.text, {super.key});

  final String text;

  @override
  Widget build(BuildContext context) => ListTile(
    leading: AppIconView(
      AppIcon.report,
      color: Theme.of(context).colorScheme.error,
    ),
    title: Text(text),
  );
}
