import 'package:material_ui/material_ui.dart';

import '../design/generated.dart';
import '../design/look.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/cancel_button.dart';
import '../widgets/screen_body.dart';

/// Питання про те, чого назад не повернути, — на екрані, а не діалогом: він лишився б поверх
/// екрана, який змінило ядро.
class AskPanel extends StatefulWidget {
  const AskPanel({
    required this.text,
    required this.action,
    required this.onYes,
    required this.onNo,
    this.check,
    this.checked = false,
    this.danger = true,
    super.key,
  });

  final String text;

  /// Що станеться.
  final String action;

  /// Чи стоїть галочка [check].
  final ValueChanged<bool> onYes;
  final VoidCallback onNo;

  /// Уточнення до дії; `null` — уточнювати нема чого.
  final String? check;
  final bool checked;

  /// Чи втрачається щось.
  final bool danger;

  @override
  State<AskPanel> createState() => _AskPanelState();
}

class _AskPanelState extends State<AskPanel> {
  late bool _checked = widget.checked;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: 8,
      children: <Widget>[
        if (widget.danger)
          ErrorNote(widget.text)
        else
          Text(
            widget.text,
            textAlign: TextAlign.center,
            style: Look.of(context).text(TextRole.body),
          ),
        if (widget.check case final String check)
          CheckboxListTile(
            value: _checked,
            onChanged: (bool? value) => setState(() => _checked = value!),
            title: Text(check),
            controlAffinity: ListTileControlAffinity.leading,
          ),
        Wrap(
          alignment: WrapAlignment.center,
          spacing: 8,
          runSpacing: 8,
          children: <Widget>[
            CancelButton(label: l10n.actionCancel, onPressed: widget.onNo),
            FilledButton(
              onPressed: () => widget.onYes(_checked),
              child: Text(widget.action),
            ),
          ],
        ),
      ],
    );
  }
}
