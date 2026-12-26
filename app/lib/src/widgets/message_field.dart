import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../chats/marks.dart';
import '../content/marked.dart';
import '../core/talk.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../l10n/generated/app_localizations.dart';

/// Текст повідомлення в полі разом з оформленням.
class MessageController extends ChangeNotifier {
  MessageController() {
    _text.addListener(notifyListeners);
  }

  final _MarkedEditing _text = _MarkedEditing();

  /// Росте з кожною заміною тексту: поле будується наново, бо історія Ctrl+Z старого повернула б
  /// у нього вже надіслане — може, і в інший чат.
  int _generation = 0;

  String get text => _text.text;

  set text(String text) => value = Marked(text);

  Marked get value => Marked(_text.text, _text.marks);

  set value(Marked value) {
    _generation++;
    _text
      ..marks = const <Mark>[]
      ..value = TextEditingValue(
        text: value.text,
        selection: TextSelection.collapsed(offset: value.text.length),
      )
      ..marks = value.marks;
    // І тоді, коли текст той самий: поле однаково нове.
    notifyListeners();
  }

  /// Ставить [text] на місце курсора чи вибраного; [emoji] — номер власного емодзі, яким воно є.
  /// `false` — довше за [max].
  bool insert(String text, {required int max, int emoji = 0}) {
    final TextEditingValue old = _text.value;
    final TextSelection at = old.selection.isValid
        ? old.selection
        : TextSelection.collapsed(offset: old.text.length);
    final String next = old.text.replaceRange(at.start, at.end, text);
    if (next.length > max) {
      return false;
    }
    _text.value = TextEditingValue(
      text: next,
      selection: TextSelection.collapsed(offset: at.start + text.length),
    );
    if (emoji != 0) {
      _text.marks = <Mark>[
        ..._text.marks,
        Mark(MarkKind.emoji, at.start, text.length, number: emoji),
      ];
    }
    return true;
  }

  /// Де курсор; −1 — вибрано кілька літер або поле ще не чіпали.
  int get caret => _text.selection.isValid && _text.selection.isCollapsed
      ? _text.selection.end
      : -1;

  /// Чи складає слово метод вводу: клавіші зараз — його.
  bool get isComposing => _isComposing;

  /// Ставить [text] замість слова від [start] до курсора; [person] — кого він згадує номером.
  /// `false` — довше за [max].
  bool complete(int start, String text, {required int max, int person = 0}) {
    final int end = caret;
    if (end < start) {
      return false;
    }
    final String gap = _text.text.startsWith(' ', end) ? '' : ' ';
    final String next = _text.text.replaceRange(start, end, '$text$gap');
    if (next.length > max) {
      return false;
    }
    _text.value = TextEditingValue(
      text: next,
      selection: TextSelection.collapsed(offset: start + text.length + 1),
    );
    if (person != 0) {
      _text.marks = <Mark>[
        ..._text.marks,
        Mark(MarkKind.person, start, text.length, number: person),
      ];
    }
    return true;
  }

  /// Ставить на вибране позначку [kind] чи знімає. `false` — нічого не вибрано.
  bool toggle(MarkKind kind) {
    final TextSelection chosen = _text.selection;
    if (!chosen.isValid || chosen.isCollapsed) {
      return false;
    }
    _text.marks = toggled(_text.marks, kind, chosen.start, chosen.end);
    notifyListeners();
    return true;
  }

  /// Чи вибрано щось у полі.
  bool get hasChosen => _text.selection.isValid && !_text.selection.isCollapsed;

  /// Вибране в полі.
  TextRange get chosen => _text.selection;

  /// Посилання на [part]; `null` — прибрати.
  void link(TextRange part, String? address) {
    if (part.isValid && part.end <= text.length) {
      _text.marks = withLink(_text.marks, address, part.start, part.end);
      notifyListeners();
    }
  }

  bool get _isComposing =>
      _text.value.composing.isValid && !_text.value.composing.isCollapsed;

  @override
  void dispose() {
    _text.dispose();
    super.dispose();
  }
}

/// Оформлення тримається за свої слова: текст міняється — позначки зсуваються разом із ним.
class _MarkedEditing extends TextEditingController {
  List<Mark> _marks = const <Mark>[];

  List<Mark> get marks => _marks;

  set marks(List<Mark> marks) {
    _marks = marks;
    notifyListeners();
  }

  @override
  set value(TextEditingValue next) {
    _marks = marksAfterEdit(text, next.text, _marks);
    super.value = next;
  }

  @override
  TextSpan buildTextSpan({
    required BuildContext context,
    required bool withComposing,
    TextStyle? style,
  }) {
    final Look look = Look.of(context);
    final Color link = look.color(ColorRole.composerTitle);
    return TextSpan(
      style: style,
      children: markedSpans(
        Marked(text, _marks),
        style: style!,
        colors: (link: link, mono: style.color!, quote: link),
        monospace: look.text(TextRole.mono).fontFamily!,
        composing: withComposing ? value.composing : TextRange.empty,
      ),
    );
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
    this.onLink,
    this.onPastePicture,
    this.onKey,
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

  /// Спитати адресу для вибраних слів; `null` — питати нема де.
  final VoidCallback? onLink;

  /// Просять вставити, а тексту в буфері немає: може, там картинка. `null` — вона тут ні до чого.
  final VoidCallback? onPastePicture;

  /// Перша черга на клавіші — у підказок над полем; `true` — узято. Поки слово складає метод вводу,
  /// не питаємо: клавіші — його.
  final bool Function(KeyEvent event)? onKey;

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
    if (event is! KeyUpEvent &&
        !widget.controller._isComposing &&
        (widget.onKey?.call(event) ?? false)) {
      return KeyEventResult.handled;
    }
    if (event is KeyDownEvent && _markKey(event.logicalKey)) {
      return KeyEventResult.handled;
    }
    if (event is KeyDownEvent && _isPaste(event.logicalKey)) {
      // Текст поле вставить саме: картинку просимо, лише коли його немає.
      unawaited(_pastePicture());
      return KeyEventResult.ignored;
    }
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

  static bool _isPaste(LogicalKeyboardKey key) {
    final HardwareKeyboard keys = HardwareKeyboard.instance;
    return key == LogicalKeyboardKey.keyV &&
            keys.isControlPressed &&
            !keys.isShiftPressed &&
            !keys.isAltPressed ||
        key == LogicalKeyboardKey.insert && keys.isShiftPressed ||
        key == LogicalKeyboardKey.paste;
  }

  Future<void> _pastePicture() async {
    if (widget.onPastePicture != null && !await Clipboard.hasStrings()) {
      widget.onPastePicture?.call();
    }
  }

  /// Ті самі клавіші, що в Telegram Desktop.
  bool _markKey(LogicalKeyboardKey key) {
    final HardwareKeyboard keys = HardwareKeyboard.instance;
    if (!keys.isControlPressed || keys.isAltPressed) {
      return false;
    }
    if (key == LogicalKeyboardKey.keyK &&
        !keys.isShiftPressed &&
        widget.onLink != null &&
        widget.controller.hasChosen) {
      widget.onLink!();
      return true;
    }
    final MarkKind? kind = keys.isShiftPressed
        ? switch (key) {
            LogicalKeyboardKey.keyX => MarkKind.strike,
            LogicalKeyboardKey.keyM => MarkKind.code,
            LogicalKeyboardKey.keyP => MarkKind.spoiler,
            _ => null,
          }
        : switch (key) {
            LogicalKeyboardKey.keyB => MarkKind.bold,
            LogicalKeyboardKey.keyI => MarkKind.italic,
            LogicalKeyboardKey.keyU => MarkKind.underline,
            _ => null,
          };
    return kind != null && _toggle(kind);
  }

  bool _toggle(MarkKind kind) {
    final bool done = widget.controller.toggle(kind);
    if (done) {
      widget.onChanged();
    }
    return done;
  }

  Widget _menu(BuildContext context, EditableTextState field) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final bool chosen = !field.textEditingValue.selection.isCollapsed;
    return AdaptiveTextSelectionToolbar.buttonItems(
      anchors: field.contextMenuAnchors,
      buttonItems: <ContextMenuButtonItem>[
        ...field.contextMenuButtonItems,
        if (widget.onPastePicture case final VoidCallback paste)
          ContextMenuButtonItem(
            label: l10n.attachPaste,
            onPressed: () {
              field.hideToolbar();
              paste();
            },
          ),
        if (chosen && widget.onLink != null)
          ContextMenuButtonItem(
            label: l10n.actLinkWord,
            onPressed: () {
              field.hideToolbar();
              widget.onLink!();
            },
          ),
        if (chosen)
          for (final (MarkKind kind, String label) in <(MarkKind, String)>[
            (MarkKind.bold, l10n.talkBold),
            (MarkKind.italic, l10n.talkItalic),
            (MarkKind.underline, l10n.talkUnderline),
            (MarkKind.strike, l10n.talkStrike),
            (MarkKind.code, l10n.talkMono),
            (MarkKind.quote, l10n.talkQuote),
            (MarkKind.spoiler, l10n.talkSpoiler),
          ])
            ContextMenuButtonItem(
              label: label,
              onPressed: () {
                field.hideToolbar();
                _toggle(kind);
              },
            ),
      ],
    );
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
        contextMenuBuilder: _menu,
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
          // Плаваючого надпису тут немає, а його рух з кожним фокусом (тобто з кожним чатом)
          // перемальовував би всю нижню панель щокадру.
          floatingLabelBehavior: FloatingLabelBehavior.always,
          hintFadeDuration: Duration.zero,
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
