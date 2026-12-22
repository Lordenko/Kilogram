import 'package:material_ui/material_ui.dart';

/// Пароль у полі. Назовні текст виходить один раз — через [take], що заразом чистить поле.
///
/// Стерти рядок у Dart не можна: він незмінний, а збирач сміття лише забуває копії, і після
/// [take] вони ще лежать у купі. Тому екран блокування живе в одноразовому процесі, який ядро
/// вбиває, а тут — лише менше копій і менше місць, де їх видно (інваріанти 3 і 17).
class PasswordController extends ChangeNotifier {
  PasswordController() {
    _text.addListener(notifyListeners);
  }

  final TextEditingController _text = TextEditingController();

  /// Росте з кожним [take]: поле будується наново, бо історія Ctrl+Z старого тримає текст і
  /// повернула б його в очищене поле.
  int _generation = 0;

  /// Символів Unicode, як їх рахує ядро, — без нормалізації: останнє слово за ним.
  int get length => _text.text.runes.length;

  bool matches(PasswordController other) => _text.text == other._text.text;

  String take() {
    final String password = _text.text;
    _generation++;
    _text.clear();
    return password;
  }

  @override
  void dispose() {
    _text.dispose();
    super.dispose();
  }
}

/// Єдине поле пароля в застосунку і єдине місце з `TextField` (`test/source_rules_test.dart`).
class PasswordField extends StatelessWidget {
  const PasswordField({
    required this.controller,
    required this.label,
    this.focusNode,
    this.helperText,
    this.errorText,
    this.enabled = true,
    this.autofocus = false,
    this.textInputAction = TextInputAction.done,
    this.onSubmitted,
    super.key,
  });

  final PasswordController controller;
  final String label;
  final FocusNode? focusNode;
  final String? helperText;
  final String? errorText;
  final bool enabled;
  final bool autofocus;
  final TextInputAction textInputAction;
  final VoidCallback? onSubmitted;

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: controller,
      builder: (BuildContext context, Widget? child) => TextField(
        key: ValueKey<int>(controller._generation),
        controller: controller._text,
        focusNode: focusNode,
        enabled: enabled,
        autofocus: autofocus,
        obscureText: true,
        // Лише ця мета дає на Linux підказку `sensitive_data` методу вводу; самого
        // `obscureText` для цього мало (docs/research/ui.md §1.3).
        keyboardType: TextInputType.visiblePassword,
        autocorrect: false,
        enableSuggestions: false,
        enableIMEPersonalizedLearning: false,
        stylusHandwritingEnabled: false,
        // `null`, а не порожній список: порожній лишає поле видимим для автозаповнення.
        autofillHints: null,
        // Без виділення немає ні копіювання, ні перетягування, ні меню.
        enableInteractiveSelection: false,
        contextMenuBuilder: null,
        magnifierConfiguration: TextMagnifierConfiguration.disabled,
        textInputAction: textInputAction,
        // Власний обробник і тоді, коли робити нічого: типовий забрав би фокус.
        onSubmitted: (_) => onSubmitted?.call(),
        decoration: InputDecoration(
          labelText: label,
          helperText: helperText,
          helperMaxLines: _maxHintLines,
          errorText: errorText,
          errorMaxLines: _maxHintLines,
          border: const OutlineInputBorder(),
        ),
      ),
    );
  }
}

/// Підказка в перекладі довша за поле переноситься, а не обрізається.
const int _maxHintLines = 4;
