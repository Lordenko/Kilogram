import 'package:material_ui/material_ui.dart';

import '../l10n/generated/app_localizations.dart';
import '../security/safety.dart';
import '../widgets/screen_body.dart';
import 'guard_form.dart';

/// Зміна пароля профілю.
class ChangePasswordPage extends StatelessWidget {
  const ChangePasswordPage({
    required this.safety,
    required this.minChars,
    required this.onBack,
    super.key,
  });

  final Safety safety;
  final int minChars;
  final VoidCallback onBack;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    return GuardForm(
      safety: safety,
      title: l10n.changePasswordTitle,
      intro: l10n.changePasswordIntro,
      freshLabel: l10n.passwordNewLabel,
      minChars: minChars,
      submitLabel: l10n.changePasswordTitle,
      onSubmit: (String current, String fresh) =>
          safety.changePassword(current: current, fresh: fresh),
      onBack: onBack,
    );
  }
}

/// Послабити межу невдалих спроб.
class WeakerLimitPage extends StatelessWidget {
  const WeakerLimitPage({
    required this.safety,
    required this.times,
    required this.onBack,
    super.key,
  });

  final Safety safety;

  /// Нова межа; 0 — не стирати.
  final int times;
  final VoidCallback onBack;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    return GuardForm(
      safety: safety,
      title: l10n.eraseAfterWeaker,
      intro: l10n.eraseAfterWeakerIntro(times),
      submitLabel: l10n.eraseAfterWeaker,
      onSubmit: (String current, _) =>
          safety.weakenEraseAfter(times, current: current),
      onBack: onBack,
    );
  }
}

/// Паролі-примуси: додати один чи прибрати всі.
class DuressPage extends StatefulWidget {
  const DuressPage({
    required this.safety,
    required this.minChars,
    required this.onBack,
    super.key,
  });

  final Safety safety;
  final int minChars;
  final VoidCallback onBack;

  @override
  State<DuressPage> createState() => _DuressPageState();
}

class _DuressPageState extends State<DuressPage> {
  bool _removes = false;
  bool _logOut = false;
  bool _endOthers = false;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Safety safety = widget.safety;
    if (_removes) {
      return GuardForm(
        key: const ValueKey<bool>(true),
        safety: safety,
        title: l10n.duressRemove,
        intro: l10n.duressRemoveIntro,
        submitLabel: l10n.duressRemoveSubmit,
        onSubmit: (String current, _) => safety.removeDuress(current: current),
        onBack: () => setState(() => _removes = false),
      );
    }
    return GuardForm(
      key: const ValueKey<bool>(false),
      safety: safety,
      title: l10n.duressTitle,
      intro: l10n.duressIntro,
      warnings: <String>[l10n.duressReserveFirst, l10n.duressSamePassword],
      options: <Widget>[
        SwitchListTile(
          title: Text(l10n.duressLogOut),
          subtitle: Text(l10n.duressLogOutHint),
          value: _logOut,
          onChanged: (bool on) => setState(() => _logOut = on),
        ),
        SwitchListTile(
          title: Text(l10n.duressEndOthers),
          subtitle: Text(l10n.duressEndOthersHint),
          value: _endOthers,
          onChanged: (bool on) => setState(() => _endOthers = on),
        ),
      ],
      freshLabel: l10n.duressPasswordLabel,
      minChars: widget.minChars,
      submitLabel: l10n.duressAdd,
      onSubmit: (String current, String fresh) => safety.addDuress(
        current: current,
        fresh: fresh,
        logOut: _logOut,
        endOthers: _endOthers,
      ),
      onBack: widget.onBack,
      more: <Widget>[
        const Divider(),
        TextButton(
          onPressed: safety.isChecking
              ? null
              : () => setState(() => _removes = true),
          child: Text(l10n.duressRemove),
        ),
      ],
    );
  }
}

/// Резервний акаунт: увійти в нього або побачити, чий він. Видно його лише з основного профілю, а
/// решта каже те саме, що й основний, у якому його ще немає (інваріант 6).
class ReservePage extends StatelessWidget {
  const ReservePage({required this.safety, required this.onBack, super.key});

  final Safety safety;
  final VoidCallback onBack;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    if (safety.reserve case final String name) {
      return ScreenBody(
        children: <Widget>[
          ScreenTitle(l10n.reserveTitle),
          Text(l10n.reserveIs(name), textAlign: TextAlign.center),
          Text(l10n.reserveIsHint, textAlign: TextAlign.center),
          FilledButton(
            autofocus: true,
            onPressed: onBack,
            child: Text(l10n.actionBack),
          ),
        ],
      );
    }
    return GuardForm(
      safety: safety,
      title: l10n.reserveTitle,
      intro: l10n.reserveIntro,
      warnings: <String>[l10n.reserveBeforeDuress, l10n.reserveShows],
      submitLabel: l10n.reserveSubmit,
      onSubmit: (String current, _) => safety.enterReserve(current: current),
      onBack: onBack,
    );
  }
}

/// Прихований профіль: його можна лише створити.
class HiddenPage extends StatelessWidget {
  const HiddenPage({
    required this.safety,
    required this.minChars,
    required this.onBack,
    super.key,
  });

  final Safety safety;
  final int minChars;
  final VoidCallback onBack;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    return GuardForm(
      safety: safety,
      title: l10n.hiddenTitle,
      intro: l10n.hiddenIntro,
      warnings: <String>[l10n.hiddenReplaces, l10n.hiddenErasedToo],
      freshLabel: l10n.hiddenPasswordLabel,
      minChars: minChars,
      submitLabel: l10n.hiddenCreate,
      onSubmit: (String current, String fresh) =>
          safety.createHidden(current: current, fresh: fresh),
      onBack: onBack,
    );
  }
}
