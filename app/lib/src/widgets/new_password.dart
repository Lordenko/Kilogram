import 'package:material_ui/material_ui.dart';

import '../l10n/generated/app_localizations.dart';
import 'password_field.dart';
import 'screen_body.dart';

/// Новий пароль і його повтор.
class NewPasswordController extends ChangeNotifier {
  NewPasswordController({required this.minChars}) {
    _password.addListener(notifyListeners);
    _repeat.addListener(notifyListeners);
  }

  /// Найменша довжина: її каже ядро, і останнє слово за ним. Прив'язка до чипа її міняє.
  int minChars;

  final PasswordController _password = PasswordController();
  final PasswordController _repeat = PasswordController();
  final FocusNode _repeatFocus = FocusNode();

  bool get _longEnough => _password.length >= minChars;

  bool get isEmpty => _password.length == 0 && _repeat.length == 0;

  bool get isReady => _longEnough && _password.matches(_repeat);

  /// Поки повтор коротший, він ще не помилка, а недописаний.
  bool get _mismatch =>
      _repeat.length >= _password.length &&
      _repeat.length > 0 &&
      !_password.matches(_repeat);

  /// Так само й довжина: помилкою вона стає, коли людина вже пише повтор. Без цього кнопка
  /// лишалась сірою, а чому — не казало ніщо (AUDIT.md U27).
  bool get _tooShort => _repeat.length > 0 && !_longEnough;

  /// Як [PasswordController.take]: чистить обидва поля.
  String take() {
    _repeat.take();
    return _password.take();
  }

  @override
  void dispose() {
    _repeatFocus.dispose();
    _password.dispose();
    _repeat.dispose();
    super.dispose();
  }
}

class NewPasswordFields extends StatelessWidget {
  const NewPasswordFields({
    required this.controller,
    required this.label,
    required this.onSubmitted,
    this.focusNode,
    this.autofocus = false,
    this.enabled = true,
    super.key,
  });

  final NewPasswordController controller;
  final String label;
  final VoidCallback onSubmitted;

  /// Фокус першого поля.
  final FocusNode? focusNode;
  final bool autofocus;
  final bool enabled;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: controller,
    builder: (BuildContext context, Widget? child) {
      final AppLocalizations l10n = AppLocalizations.of(context);
      return Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        spacing: screenGap,
        children: <Widget>[
          PasswordField(
            controller: controller._password,
            focusNode: focusNode,
            label: label,
            helperText: l10n.passwordMinChars(controller.minChars),
            errorText: controller._tooShort
                ? l10n.passwordTooFewChars(controller.minChars)
                : null,
            enabled: enabled,
            autofocus: autofocus,
            textInputAction: TextInputAction.next,
            onSubmitted: controller._repeatFocus.requestFocus,
          ),
          PasswordField(
            controller: controller._repeat,
            focusNode: controller._repeatFocus,
            label: l10n.passwordRepeatLabel,
            errorText: controller._mismatch ? l10n.passwordMismatch : null,
            enabled: enabled,
            onSubmitted: onSubmitted,
          ),
        ],
      );
    },
  );
}
