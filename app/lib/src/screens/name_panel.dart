import 'package:material_ui/material_ui.dart';

import '../l10n/generated/app_localizations.dart';
import '../widgets/entry_field.dart';
import '../widgets/screen_body.dart';

/// Дати назву темі чи папці.
class NamePanel extends StatefulWidget {
  const NamePanel({
    required this.label,
    required this.action,
    required this.text,
    required this.tooLong,
    required this.onDone,
    required this.onCancel,
    this.under,
    super.key,
  });

  final String label;
  final String action;

  /// Теперішня назва.
  final String text;
  final bool tooLong;
  final ValueChanged<String> onDone;
  final VoidCallback onCancel;

  /// Що ще вибрати, крім назви.
  final Widget? under;

  @override
  State<NamePanel> createState() => _NamePanelState();
}

class _NamePanelState extends State<NamePanel> {
  late final TextEditingController _text = TextEditingController(
    text: widget.text,
  );
  final FocusNode _focus = FocusNode();

  @override
  void initState() {
    super.initState();
    // Не `autofocus`: меню, з якого прийшли, вертає фокус собі (AUDIT.md U17).
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) {
        _focus.requestFocus();
      }
    });
  }

  @override
  void dispose() {
    _text.dispose();
    _focus.dispose();
    super.dispose();
  }

  void _done() {
    final String name = _text.text.trim();
    if (name.isNotEmpty) {
      widget.onDone(name);
    }
  }

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: 8,
      children: <Widget>[
        EntryField(
          controller: _text,
          focusNode: _focus,
          label: widget.label,
          onChanged: () => setState(() {}),
          onSubmitted: _done,
        ),
        if (widget.tooLong) ErrorNote(l10n.talkNameTooLong),
        ?widget.under,
        Wrap(
          alignment: WrapAlignment.center,
          spacing: 8,
          runSpacing: 8,
          children: <Widget>[
            TextButton(
              onPressed: widget.onCancel,
              child: Text(l10n.actionCancel),
            ),
            FilledButton(
              onPressed: _text.text.trim().isEmpty ? null : _done,
              child: Text(widget.action),
            ),
          ],
        ),
      ],
    );
  }
}
