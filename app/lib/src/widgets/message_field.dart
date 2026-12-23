import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../design/generated.dart';
import '../design/look.dart';

/// Текст повідомлення в полі.
class MessageController extends ChangeNotifier {
  MessageController() {
    _text.addListener(notifyListeners);
  }

  final TextEditingController _text = TextEditingController();

  /// Росте з кожною заміною тексту: поле будується наново, бо історія Ctrl+Z старого повернула б
  /// у нього вже надіслане — може, і в інший чат.
  int _generation = 0;

  String get text => _text.text;

  set text(String text) {
    _generation++;
    _text.value = TextEditingValue(
      text: text,
      selection: TextSelection.collapsed(offset: text.length),
    );
    // І тоді, коли текст той самий: поле однаково нове.
    notifyListeners();
  }

  bool get _isComposing =>
      _text.value.composing.isValid && !_text.value.composing.isCollapsed;

  @override
  void dispose() {
    _text.dispose();
    super.dispose();
  }
}

/// Поле повідомлення: Enter надсилає, Shift+Enter — новий рядок.
///
/// Клавіатура не вчиться на введеному й нічого не підказує (інваріант 7). Метод вводу Linux про
/// це не просимо: способу немає (AUDIT.md D61).
class MessageField extends StatefulWidget {
  const MessageField({
    required this.controller,
    required this.label,
    required this.maxLength,
    required this.onChanged,
    required this.onSubmitted,
    required this.focusNode,
    super.key,
  });

  /// Скільки символів до межі показувати лічильник: вставлене понад неї обрізається, і мовчати
  /// про це не можна.
  static const int _nearLimit = 200;

  final MessageController controller;

  /// Кому пишеш. Зразок каже лише «Написати повідомлення», а тут адресат обов'язковий і дизайн його
  /// не ховає (ARCHITECTURE.md §9.2): у порожньому полі — підказкою, а щойно є текст — рядком над
  /// ним, бо саме тоді помилитись чатом і можна (SECURITY.md, інваріант 14).
  final String label;

  /// Символів UTF-16, як їх рахує сервер.
  final int maxLength;

  /// Введене через IME інакше лишилось би непоміченим (AUDIT.md D45).
  final VoidCallback onChanged;
  final VoidCallback onSubmitted;
  final FocusNode focusNode;

  @override
  State<MessageField> createState() => _MessageFieldState();
}

class _MessageFieldState extends State<MessageField> {
  /// Не `late` із початковим значенням: воно прочиталось би аж після першої заміни тексту, і поле
  /// її не помітило б.
  int _generation = 0;

  @override
  void initState() {
    super.initState();
    _generation = widget.controller._generation;
    widget.controller.addListener(_onChange);
  }

  @override
  void dispose() {
    widget.controller.removeListener(_onChange);
    super.dispose();
  }

  void _onChange() {
    setState(() {});
    if (_generation == widget.controller._generation) {
      return;
    }
    _generation = widget.controller._generation;
    // Нове поле з'єднується з методом вводу, лише коли отримує фокус, а не коли вже його має:
    // без цього набране після надсилання пропадало б.
    if (widget.focusNode.hasFocus) {
      widget.focusNode.unfocus();
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) {
          widget.focusNode.requestFocus();
        }
      });
    }
  }

  /// Сам Enter звідси не надсилає: клавіша приходить раніше за текст попередніх, і швидко набране
  /// пішло б без останньої літери. Його, як і текст, по черзі віддає метод вводу — [_onEnter].
  KeyEventResult _onKey(FocusNode _, KeyEvent event) {
    final bool enter =
        event.logicalKey == LogicalKeyboardKey.enter ||
        event.logicalKey == LogicalKeyboardKey.numpadEnter;
    if (!enter || event is KeyUpEvent || widget.controller._isComposing) {
      return KeyEventResult.ignored;
    }
    if (HardwareKeyboard.instance.isShiftPressed) {
      _breakLine();
      return KeyEventResult.handled;
    }
    // Затиснутий Enter після першого разу надсилав би вже наступне, що стало в поле.
    return event is KeyRepeatEvent
        ? KeyEventResult.handled
        : KeyEventResult.ignored;
  }

  void _onEnter(String _) {
    // Поки слово складається, Enter підтверджує вибір.
    if (!widget.controller._isComposing) {
      widget.onSubmitted();
    }
  }

  void _breakLine() {
    final TextEditingController text = widget.controller._text;
    final TextEditingValue value = text.value;
    if (!value.selection.isValid) {
      return;
    }
    text.value = _Limit(widget.maxLength)
        .formatEditUpdate(value, value.replaced(value.selection, '\n'));
    widget.onChanged();
  }

  @override
  Widget build(BuildContext context) {
    final int length = widget.controller.text.length;
    final int max = widget.maxLength;
    final Look look = Look.of(context);
    final bool empty = length == 0;
    final Widget field = Focus(
      canRequestFocus: false,
      skipTraversal: true,
      onKeyEvent: _onKey,
      child: TextField(
        key: ValueKey<int>(widget.controller._generation),
        controller: widget.controller._text,
        focusNode: widget.focusNode,
        minLines: 1,
        maxLines: null,
        style: look.text(TextRole.composer, ColorRole.composerFg),
        cursorColor: look.color(ColorRole.composerFg),
        keyboardType: TextInputType.multiline,
        // Не `newline`: тоді Enter ставив би новий рядок сам.
        textInputAction: TextInputAction.send,
        autocorrect: false,
        enableSuggestions: false,
        enableIMEPersonalizedLearning: false,
        smartDashesType: SmartDashesType.disabled,
        smartQuotesType: SmartQuotesType.disabled,
        stylusHandwritingEnabled: false,
        autofillHints: null,
        inputFormatters: <TextInputFormatter>[_Limit(max)],
        onChanged: (_) => widget.onChanged(),
        // Власний обробник і тоді, коли робити нічого: типовий забрав би фокус.
        onEditingComplete: () {},
        onSubmitted: _onEnter,
        decoration: InputDecoration(
          isDense: true,
          // Ущільнення теми підсунуло б текст униз.
          visualDensity: VisualDensity.standard,
          contentPadding: empty
              ? const EdgeInsets.symmetric(vertical: 12)
              : const EdgeInsets.only(bottom: 6),
          // Невидима підказка однаково лишалась би в дереві, поруч із рядком над текстом.
          hintText: empty ? widget.label : null,
          hintMaxLines: 1,
          hintStyle: look.text(TextRole.composer, ColorRole.composerTo),
          counterText: length > max - MessageField._nearLimit
              ? '$length / $max'
              : null,
          border: InputBorder.none,
          enabledBorder: InputBorder.none,
          focusedBorder: InputBorder.none,
        ),
      ),
    );
    return ConstrainedBox(
      constraints: BoxConstraints(
        minHeight: look.metric(Metric.composerMinHeight),
        maxHeight: look.metric(Metric.composerMaxHeight),
      ),
      // Один рядок — посередині, хоч би який шрифт і розмір задав дизайн.
      child: Align(
        heightFactor: 1,
        child: Semantics(
          label: widget.label,
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: <Widget>[
              if (!empty)
                ExcludeSemantics(
                  child: Padding(
                    padding: const EdgeInsets.only(top: 6),
                    child: Text(
                      widget.label,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: look.text(
                        TextRole.headerStatus,
                        ColorRole.composerTo,
                      ),
                    ),
                  ),
                ),
              // З ключем: рядок над полем, з'являючись, забрав би його стан.
              Flexible(key: const ValueKey<String>('text'), child: field),
            ],
          ),
        ),
      ),
    );
  }
}

/// Межа в символах UTF-16: `LengthLimitingTextInputFormatter` рахує те, що людина бачить як один
/// символ, а в емодзі їх буває з десяток.
class _Limit extends TextInputFormatter {
  _Limit(this.max);

  final int max;

  @override
  TextEditingValue formatEditUpdate(
    TextEditingValue oldValue,
    TextEditingValue newValue,
  ) {
    // Недописане слово не чіпаємо: метод вводу збився б. Обріжемо, коли він його віддасть.
    if (newValue.text.length <= max ||
        newValue.composing.isValid && !newValue.composing.isCollapsed) {
      return newValue;
    }
    // Половина сурогатної пари — вже не текст.
    final bool splits = newValue.text.codeUnitAt(max - 1) & 0xFC00 == 0xD800;
    final String text = newValue.text.substring(0, splits ? max - 1 : max);
    return TextEditingValue(
      text: text,
      selection: TextSelection.collapsed(
        offset: newValue.selection.end.clamp(0, text.length),
      ),
    );
  }
}
