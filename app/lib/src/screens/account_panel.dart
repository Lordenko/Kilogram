import 'package:material_ui/material_ui.dart';

import '../core/core_client.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/screen_body.dart';
import 'login_panel.dart';

/// Акаунт, що увійшов. Чатів ще немає (PR B фази 2).
class AccountPanel extends StatefulWidget {
  const AccountPanel({
    required this.name,
    required this.link,
    required this.failure,
    required this.busy,
    required this.onLogOut,
    super.key,
  });

  final String name;
  final LinkState link;

  /// Чому не вдалося вийти.
  final LoginRefused? failure;

  /// Вихід триває.
  final bool busy;
  final VoidCallback onLogOut;

  @override
  State<AccountPanel> createState() => _AccountPanelState();
}

class _AccountPanelState extends State<AccountPanel> {
  /// Вихід стирає ключ акаунта назавжди, тож лише після другої згоди.
  bool _confirms = false;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final LoginRefused? failure = widget.failure;
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: screenGap,
      children: <Widget>[
        ScreenTitle(widget.name),
        Text(switch (widget.link) {
          LinkState.off => l10n.linkOff,
          LinkState.connecting => l10n.linkConnecting,
          LinkState.online => l10n.linkOnline,
        }, textAlign: TextAlign.center),
        Text(l10n.sessionEmpty, textAlign: TextAlign.center),
        if (failure != null && !widget.busy)
          ErrorNote(loginFailureText(l10n, failure.reason)),
        if (widget.busy) const LinearProgressIndicator(),
        if (_confirms) ...<Widget>[
          ErrorNote(l10n.accountLogOutConfirm),
          Wrap(
            alignment: WrapAlignment.center,
            spacing: screenGap / 2,
            runSpacing: screenGap / 2,
            children: <Widget>[
              TextButton(
                onPressed: () => setState(() => _confirms = false),
                child: Text(l10n.actionCancel),
              ),
              FilledButton(
                onPressed: () {
                  setState(() => _confirms = false);
                  widget.onLogOut();
                },
                child: Text(l10n.accountLogOut),
              ),
            ],
          ),
        ] else
          TextButton(
            onPressed: widget.busy
                ? null
                : () => setState(() => _confirms = true),
            child: Text(l10n.accountLogOut),
          ),
      ],
    );
  }
}
