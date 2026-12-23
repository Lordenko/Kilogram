import 'package:flutter/widgets.dart';

import '../../core/duty.dart';
import '../../l10n/generated/app_localizations.dart';
import '../generated.dart';
import '../look.dart';
import 'app_icon.dart';

/// Слово, яким Telegram позначив чат; порожнє — нічого не позначив.
String trustText(AppLocalizations l10n, Trust trust) => switch (trust) {
  Trust.none => '',
  Trust.verified => l10n.dutyVerified,
  Trust.scam => l10n.dutyScam,
  Trust.fake => l10n.dutyFake,
};

/// Справжній, шахрай чи підробка (F304). Де стоїть позначка, вирішує дизайн, а сховати її чи
/// поставити самому не може (інваріант 14).
class TrustBadge extends StatelessWidget {
  const TrustBadge(this.trust, {this.tone = const Tone(), super.key});

  final Trust trust;
  final Tone tone;

  /// `null` — позначати нічого.
  static Widget? of(Trust trust, {Tone tone = const Tone()}) =>
      trust == Trust.none ? null : TrustBadge(trust, tone: tone);

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    final String text = trustText(AppLocalizations.of(context), trust);
    if (trust == Trust.verified) {
      return Semantics(
        label: text,
        child: Stack(
          alignment: Alignment.center,
          children: <Widget>[
            AppIconView(
              AppIcon.verifiedStar,
              color: look.color(ColorRole.listVerifiedBg, tone),
            ),
            AppIconView(
              AppIcon.verifiedCheck,
              color: look.color(ColorRole.listVerifiedFg, tone),
            ),
          ],
        ),
      );
    }
    return DecoratedBox(
      decoration: BoxDecoration(
        border: Border.all(color: look.color(ColorRole.listScam, tone)),
        borderRadius: BorderRadius.circular(2),
      ),
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 4, vertical: 1),
        child: Text(
          text,
          maxLines: 1,
          style: look.text(TextRole.badge, ColorRole.listScam, tone),
        ),
      ),
    );
  }
}
