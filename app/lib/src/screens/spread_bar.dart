import 'package:material_ui/material_ui.dart';

import '../chats/chats.dart';
import '../chats/forwarding.dart';
import '../core/core_client.dart';
import '../l10n/generated/app_localizations.dart';
import 'forward_bar.dart';

/// Над списком, доки вибирають, куди переслати: у який чат — досить натиснути, а в кілька — спершу
/// позначити (F355).
class SpreadBar extends StatefulWidget {
  const SpreadBar({required this.chats, required this.what, super.key});

  final Chats chats;
  final Forwarding what;

  @override
  State<SpreadBar> createState() => _SpreadBarState();
}

class _SpreadBarState extends State<SpreadBar> {
  ForwardLook _look = ForwardLook.whole;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Chats chats = widget.chats;
    final int count = chats.picks.count;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        ForwardBar(
          what: widget.what,
          title: l10n.talkForwardPick,
          look: _look,
          onLook: (ForwardLook look) => setState(() => _look = look),
          onClose: chats.stopForwarding,
        ),
        Padding(
          padding: const EdgeInsets.fromLTRB(8, 0, 8, 8),
          child: chats.picks.isOn
              ? FilledButton(
                  onPressed: count == 0 ? null : () => chats.spread(_look),
                  child: Text(l10n.actForwardTo(count)),
                )
              : OutlinedButton(
                  onPressed: chats.picks.start,
                  child: Text(l10n.actForwardMany),
                ),
        ),
      ],
    );
  }
}
