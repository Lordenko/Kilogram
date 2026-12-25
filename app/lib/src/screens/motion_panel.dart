import 'package:material_ui/material_ui.dart';

import '../core/scene.dart';
import '../design/parts/settings.dart';
import '../l10n/generated/app_localizations.dart';
import '../motion/motion.dart';

/// «Рух» у «Вигляді»: увесь одразу чи частинами. Що діє, каже ядро, і лише після запису.
class MotionPanel extends StatelessWidget {
  const MotionPanel({required this.onChanged, super.key});

  final ValueChanged<MotionOff> onChanged;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Motion motion = Motion.chosen(context);
    final MotionOff off = motion.off;
    Widget row(
      String label,
      MotionOff turned, {
      required bool on,
      bool part = true,
    }) {
      // Поки стоїть усе, частини нічого не міняють.
      final VoidCallback? turn = motion.calm || part && off.all
          ? null
          : () => onChanged(turned);
      return MergeSemantics(
        child: SettingsRow(
          label: label,
          onTap: turn,
          trailing: ExcludeFocus(
            child: Switch(
              value: on && !motion.calm && !(part && off.all),
              onChanged: turn == null ? null : (_) => turn(),
            ),
          ),
        ),
      );
    }

    return SettingsSection(
      title: l10n.motionTitle,
      about: motion.calm ? l10n.motionCalm : l10n.motionHint,
      children: <Widget>[
        row(
          l10n.motionAll,
          off.copyWith(all: !off.all),
          on: !off.all,
          part: false,
        ),
        row(
          l10n.motionStickers,
          off.copyWith(stickers: !off.stickers),
          on: !off.stickers,
        ),
        row(l10n.motionEmoji, off.copyWith(emoji: !off.emoji), on: !off.emoji),
        row(l10n.motionChat, off.copyWith(chat: !off.chat), on: !off.chat),
        row(l10n.motionCalls, off.copyWith(calls: !off.calls), on: !off.calls),
      ],
    );
  }
}
