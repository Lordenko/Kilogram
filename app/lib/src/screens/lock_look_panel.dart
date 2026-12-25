import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../design/lock_look.dart';
import '../design/parts/settings.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/cancel_button.dart';
import '../widgets/screen_body.dart';

/// Кольори екрана блокування. Його видно без пароля, тож власні — лише після попередження і лише
/// кольори (`ARCHITECTURE.md` §1.11).
class LockLookPanel extends StatefulWidget {
  const LockLookPanel({
    required this.shown,
    required this.own,
    required this.onChanged,
    super.key,
  });

  final LockLook shown;

  /// Кольори, що зараз на чатах; порожньо — такі самі, як стандартні.
  final List<int> own;

  /// `null` — зараз не можна: триває проба чи ще записується попередній вибір.
  final ValueChanged<List<int>>? onChanged;

  @override
  State<LockLookPanel> createState() => _LockLookPanelState();
}

class _LockLookPanelState extends State<LockLookPanel> {
  /// На що чекає згода; про інші кольори людина ще нічого не казала.
  List<int>? _asked;
  final GlobalKey _answers = GlobalKey();

  /// Попередження з'являється під рядком, і в невеликому вікні його не було б видно.
  void _ask(List<int> own) {
    setState(() => _asked = own);
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (_answers.currentContext case final BuildContext answers) {
        unawaited(
          Scrollable.ensureVisible(
            answers,
            alignmentPolicy: ScrollPositionAlignmentPolicy.keepVisibleAtEnd,
          ),
        );
      }
    });
  }

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final LockLook shown = widget.shown;
    final List<int> own = widget.own;
    final ValueChanged<List<int>>? onChanged = widget.onChanged;
    final bool isOwn = !shown.isStandard && shown.isSame(own);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: screenGap / 2,
      children: <Widget>[
        SettingsSection(
          title: l10n.lockLook,
          about: l10n.lockLookAbout,
          children: <Widget>[
            SettingsRow(
              label: l10n.lockLookStandard,
              selected: shown.isStandard,
              onTap: onChanged == null
                  ? null
                  : () {
                      setState(() => _asked = null);
                      onChanged(const <int>[]);
                    },
            ),
            if (own.isNotEmpty)
              SettingsRow(
                label: l10n.lockLookOwn,
                selected: isOwn,
                onTap: onChanged == null || isOwn ? null : () => _ask(own),
              ),
            if (!shown.isStandard && !isOwn)
              SettingsRow(
                label: l10n.lockLookOlder,
                selected: true,
                onTap: null,
              ),
          ],
        ),
        if (_asked != null &&
            identical(_asked, own) &&
            !isOwn &&
            onChanged != null) ...<Widget>[
          ErrorNote(l10n.lockLookWarning),
          Wrap(
            key: _answers,
            alignment: WrapAlignment.center,
            spacing: screenGap / 2,
            runSpacing: screenGap / 2,
            children: <Widget>[
              CancelButton(
                label: l10n.actionCancel,
                onPressed: () => setState(() => _asked = null),
              ),
              FilledButton(
                onPressed: () {
                  setState(() => _asked = null);
                  onChanged(own);
                },
                child: Text(l10n.lockLookUse),
              ),
            ],
          ),
        ],
      ],
    );
  }
}
