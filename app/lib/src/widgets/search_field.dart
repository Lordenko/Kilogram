import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/app_icon.dart';
import '../design/parts/icon_action.dart';
import '../l10n/generated/app_localizations.dart';

/// Поле пошуку над списком чатів. Клавіатура не вчиться на введеному (інваріант 7): запит каже, з
/// ким і про що говорять.
class SearchField extends StatelessWidget {
  const SearchField({
    required this.controller,
    required this.focusNode,
    required this.onChanged,
    required this.onSubmitted,
    required this.onDown,
    required this.onClose,
    required this.closes,
    super.key,
  });

  /// Довшого запиту ядро не візьме.
  static const int _maxLength = 256;

  final TextEditingController controller;
  final FocusNode focusNode;
  final VoidCallback onChanged;
  final VoidCallback onSubmitted;

  /// Стрілка вниз: до знайденого.
  final VoidCallback onDown;
  final VoidCallback onClose;

  /// Чи є що закривати.
  final bool closes;

  KeyEventResult _onKey(FocusNode _, KeyEvent event) {
    if (event is! KeyDownEvent) {
      return KeyEventResult.ignored;
    }
    switch (event.logicalKey) {
      case LogicalKeyboardKey.escape when closes:
        onClose();
      case LogicalKeyboardKey.arrowDown when closes:
        onDown();
      default:
        return KeyEventResult.ignored;
    }
    return KeyEventResult.handled;
  }

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    return Focus(
      canRequestFocus: false,
      skipTraversal: true,
      onKeyEvent: _onKey,
      child: ListenableBuilder(
        listenable: focusNode,
        builder: (BuildContext context, Widget? _) => DecoratedBox(
          decoration: BoxDecoration(
            color: look.color(
              focusNode.hasFocus
                  ? ColorRole.searchBgActive
                  : ColorRole.searchBg,
            ),
            borderRadius: BorderRadius.circular(18),
            border: Border.all(
              color: look.color(
                focusNode.hasFocus ? ColorRole.focus : ColorRole.searchBg,
              ),
            ),
          ),
          child: Row(
            children: <Widget>[
              const SizedBox(width: 10),
              Expanded(
                child: TextField(
                  controller: controller,
                  focusNode: focusNode,
                  style: look.text(TextRole.body),
                  cursorColor: look.color(ColorRole.windowFg),
                  textInputAction: TextInputAction.search,
                  autocorrect: false,
                  enableSuggestions: false,
                  enableIMEPersonalizedLearning: false,
                  smartDashesType: SmartDashesType.disabled,
                  smartQuotesType: SmartQuotesType.disabled,
                  stylusHandwritingEnabled: false,
                  autofillHints: null,
                  inputFormatters: <TextInputFormatter>[
                    LengthLimitingTextInputFormatter(_maxLength),
                  ],
                  onChanged: (_) => onChanged(),
                  onEditingComplete: () {},
                  onSubmitted: (_) => onSubmitted(),
                  decoration: InputDecoration(
                    isDense: true,
                    visualDensity: VisualDensity.standard,
                    contentPadding: const EdgeInsets.symmetric(vertical: 8),
                    hintText: l10n.talkSearch,
                    hintMaxLines: 1,
                    hintStyle: look.text(
                      TextRole.body,
                      ColorRole.placeholderFg,
                    ),
                    border: InputBorder.none,
                    enabledBorder: InputBorder.none,
                    focusedBorder: InputBorder.none,
                  ),
                ),
              ),
              if (closes)
                IconAction(
                  icon: AppIcon.close,
                  tip: l10n.talkSearchClose,
                  size: const Size.square(32),
                  onPressed: onClose,
                )
              else
                SizedBox.square(
                  dimension: 32,
                  child: Center(
                    child: AppIconView(
                      AppIcon.search,
                      color: look.color(ColorRole.placeholderFg),
                    ),
                  ),
                ),
            ],
          ),
        ),
      ),
    );
  }
}
