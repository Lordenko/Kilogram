import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

/// Поле для номера телефону, коду, посилання на проксі й побажання до дизайну. Паролі — лише в
/// `PasswordField`.
///
/// Клавіатура не вчиться на введеному й нічого не підказує (інваріант 7), але вставити код із
/// буфера можна.
class EntryField extends StatelessWidget {
  const EntryField({
    required this.controller,
    required this.label,
    required this.onChanged,
    required this.onSubmitted,
    this.focusNode,
    this.helperText,
    this.keyboardType = TextInputType.text,
    this.enabled = true,
    this.autofocus = true,
    this.maxLength = _codeMax,
    this.maxLines = 1,
    super.key,
  });

  /// Довше за найдовшу фразу з SMS; решту ядро однаково не взяло б.
  static const int _codeMax = 128;

  final TextEditingController controller;
  final String label;

  /// Введене через IME інакше лишилось би непоміченим (`AUDIT.md` D45).
  final VoidCallback onChanged;
  final VoidCallback onSubmitted;
  final FocusNode? focusNode;
  final String? helperText;
  final TextInputType keyboardType;
  final bool enabled;
  final bool autofocus;

  /// Більше за один — Enter починає новий рядок.
  final int maxLines;

  /// Типова — довша за найдовшу фразу з SMS; решту ядро однаково не взяло б.
  final int maxLength;

  @override
  Widget build(BuildContext context) => TextField(
    controller: controller,
    focusNode: focusNode,
    enabled: enabled,
    autofocus: autofocus,
    minLines: 1,
    maxLines: maxLines,
    keyboardType: maxLines > 1 ? TextInputType.multiline : keyboardType,
    autocorrect: false,
    enableSuggestions: false,
    enableIMEPersonalizedLearning: false,
    stylusHandwritingEnabled: false,
    autofillHints: null,
    inputFormatters: <TextInputFormatter>[
      LengthLimitingTextInputFormatter(maxLength),
    ],
    textInputAction: maxLines > 1
        ? TextInputAction.newline
        : TextInputAction.done,
    onChanged: (_) => onChanged(),
    // Власний обробник і тоді, коли робити нічого: типовий забрав би фокус.
    onEditingComplete: () {},
    onSubmitted: (_) => onSubmitted(),
    decoration: InputDecoration(
      labelText: label,
      helperText: helperText,
      helperMaxLines: 4,
      border: const OutlineInputBorder(),
    ),
  );
}
