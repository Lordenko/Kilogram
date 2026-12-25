import 'package:material_ui/material_ui.dart';

import '../chats/marks.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/cancel_button.dart';
import '../widgets/entry_field.dart';
import '../widgets/screen_body.dart';

/// Адреса під вибраними словами поля повідомлення.
class LinkPanel extends StatefulWidget {
  const LinkPanel({
    required this.now,
    required this.onDone,
    required this.onClose,
    super.key,
  });

  /// Яке посилання там уже стоїть; порожньо — жодного.
  final String now;

  /// Нова адреса; `null` — прибрати.
  final ValueChanged<String?> onDone;
  final VoidCallback onClose;

  @override
  State<LinkPanel> createState() => _LinkPanelState();
}

class _LinkPanelState extends State<LinkPanel> {
  late final TextEditingController _address = TextEditingController(
    text: widget.now,
  );
  final FocusNode _focus = FocusNode();
  bool _bad = false;

  @override
  void initState() {
    super.initState();
    // Меню, з якого сюди прийшли, саме повертає фокус полю повідомлення.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) {
        _focus.requestFocus();
      }
    });
  }

  @override
  void dispose() {
    _address.dispose();
    _focus.dispose();
    super.dispose();
  }

  void _done() {
    final String? address = webAddress(_address.text);
    if (address == null) {
      setState(() => _bad = true);
    } else {
      widget.onDone(address);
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
          controller: _address,
          focusNode: _focus,
          label: l10n.actLinkWordUrl,
          maxLength: maxAddress,
          onChanged: () => setState(() => _bad = false),
          onSubmitted: _done,
        ),
        if (_bad) ErrorNote(l10n.actLinkWordBad),
        Wrap(
          alignment: WrapAlignment.center,
          spacing: 8,
          runSpacing: 8,
          children: <Widget>[
            CancelButton(
              label: l10n.actionCancel,
              onPressed: widget.onClose,
              takesFocus: false,
            ),
            if (widget.now.isNotEmpty)
              TextButton(
                onPressed: () => widget.onDone(null),
                child: Text(l10n.actLinkWordRemove),
              ),
            FilledButton(onPressed: _done, child: Text(l10n.composerSave)),
          ],
        ),
      ],
    );
  }
}
