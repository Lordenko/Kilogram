import 'package:material_ui/material_ui.dart';

import '../core/core_client.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/new_password.dart';
import '../widgets/screen_body.dart';

/// Створення сховища.
class SetupView extends StatefulWidget {
  const SetupView({
    required this.screen,
    required this.progress,
    required this.failure,
    required this.chip,
    required this.onCreate,
    required this.onFreeChip,
    super.key,
  });

  final SetupScreen screen;

  /// Частка готового; `null` — ядро ще нічого не створює.
  final double? progress;

  /// Чому не вдалося минулого разу.
  final SetupFailed? failure;

  /// Чип цього комп'ютера; `null` — ще не відповів.
  final ChipChanged? chip;
  final void Function(String password, int gib, {required bool bind}) onCreate;

  /// Звільнити в чипі місця сховищ Kilogram.
  final ValueChanged<int> onFreeChip;

  @override
  State<SetupView> createState() => _SetupViewState();
}

/// Чи звільнити місце в чипі: ключі, які там зникнуть, — від чужих сховищ, тож лише після другої
/// згоди.
enum _Freeing { offered, confirming, going, failed, done }

class _SetupViewState extends State<SetupView> {
  late final NewPasswordController _password = NewPasswordController(
    minChars: widget.screen.minPasswordChars,
  );
  late int? _gib = widget.screen.suggestedGib;
  bool _sent = false;

  /// Чого хоче людина; без чипа не важить нічого.
  bool _wantsChip = true;
  _Freeing _freeing = _Freeing.offered;

  bool get _binds => _wantsChip && (widget.chip?.canBind ?? false);

  @override
  void initState() {
    super.initState();
    _limitPassword();
    _password.addListener(_rebuild);
  }

  void _limitPassword() => _password.minChars =
      (_binds ? widget.chip?.minPasswordChars : null) ??
      widget.screen.minPasswordChars;

  @override
  void didUpdateWidget(SetupView old) {
    super.didUpdateWidget(old);
    if (widget.failure != null && !identical(widget.failure, old.failure)) {
      _sent = false;
      _freeing = _Freeing.offered;
    }
    final ChipChanged? chip = widget.chip;
    if (!identical(chip, old.chip)) {
      _limitPassword();
      if (_freeing == _Freeing.going) {
        _freeing = chip?.places == 0 ? _Freeing.done : _Freeing.failed;
      }
    }
  }

  @override
  void dispose() {
    _password.dispose();
    super.dispose();
  }

  void _rebuild() => setState(() {});

  // Без відповіді чипа сховище вийшло б неприв'язаним, а людина про вибір і не дізналась би.
  bool get _canSubmit =>
      !_sent &&
      _gib != null &&
      widget.chip != null &&
      _freeing != _Freeing.going &&
      _password.isReady;

  void _submit() {
    final int? gib = _gib;
    if (!_canSubmit || gib == null) {
      return;
    }
    setState(() => _sent = true);
    widget.onCreate(_password.take(), gib, bind: _binds);
  }

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    if (widget.screen.gibLevels.isEmpty) {
      return ScreenBody(
        children: <Widget>[
          ScreenTitle(l10n.setupTitle),
          ErrorNote(l10n.vaultNoSpace),
        ],
      );
    }
    final double? progress = widget.progress;
    if (_sent) {
      return ScreenBody(
        children: <Widget>[
          ScreenTitle(l10n.setupTitle),
          Text(l10n.setupProgress(progress ?? 0), textAlign: TextAlign.center),
          LinearProgressIndicator(value: progress),
        ],
      );
    }
    final SetupFailure? failure = widget.failure?.reason;
    return ScreenBody(
      children: <Widget>[
        ScreenTitle(l10n.setupTitle),
        if (widget.screen.headerLeft) ErrorNote(l10n.setupHeaderLeft),
        // Після відмови екран складається наново й починається згори: унизу її сховала б межа вікна.
        if (failure == SetupFailure.chipFull)
          ..._full(l10n)
        else if (failure != null)
          ErrorNote(_failureText(l10n, failure)),
        Text(l10n.setupIntro, textAlign: TextAlign.center),
        NewPasswordFields(
          controller: _password,
          label: l10n.passwordLabel,
          autofocus: true,
          onSubmitted: _submit,
        ),
        Text(
          l10n.vaultSizeLabel,
          style: Theme.of(context).textTheme.titleMedium,
          textAlign: TextAlign.center,
        ),
        Wrap(
          alignment: WrapAlignment.center,
          spacing: screenGap / 2,
          runSpacing: screenGap / 2,
          children: <Widget>[
            for (final int gib in widget.screen.gibLevels)
              ChoiceChip(
                label: Text(l10n.vaultSizeGib(gib)),
                selected: gib == _gib,
                onSelected: (_) => setState(() => _gib = gib),
              ),
          ],
        ),
        Text(
          l10n.vaultSizeHint,
          style: Theme.of(context).textTheme.bodySmall,
          textAlign: TextAlign.center,
        ),
        ..._chip(l10n),
        FilledButton(
          onPressed: _canSubmit ? _submit : null,
          child: Text(l10n.setupCreate),
        ),
      ],
    );
  }

  List<Widget> _chip(AppLocalizations l10n) {
    final ChipChanged? chip = widget.chip;
    final TextStyle? small = Theme.of(context).textTheme.bodySmall;
    if (chip == null || !chip.canBind) {
      return <Widget>[
        Text(
          chip == null ? l10n.setupChipLooking : l10n.setupChipNone,
          style: small,
          textAlign: TextAlign.center,
        ),
      ];
    }
    return <Widget>[
      SwitchListTile(
        contentPadding: EdgeInsets.zero,
        title: Text(l10n.setupChipBind),
        subtitle: Text(l10n.setupChipBindHint),
        value: _wantsChip,
        onChanged: (bool on) => setState(() {
          _wantsChip = on;
          _limitPassword();
        }),
      ),
      Text(
        _wantsChip ? l10n.setupChipPrice : l10n.setupChipOff,
        textAlign: TextAlign.center,
      ),
    ];
  }

  /// У чипі немає місця. Своє Kilogram звільнити може, чуже — ні.
  List<Widget> _full(AppLocalizations l10n) {
    final int places = widget.chip?.places ?? 0;
    if (_freeing == _Freeing.done) {
      return const <Widget>[];
    }
    return <Widget>[
      ErrorNote(l10n.setupChipFull),
      if (_freeing == _Freeing.failed) ErrorNote(l10n.setupChipFreeFailed),
      if (_freeing == _Freeing.going)
        const LinearProgressIndicator()
      else if (_freeing == _Freeing.confirming) ...<Widget>[
        Text(l10n.setupChipFreeConfirm(places), textAlign: TextAlign.center),
        Wrap(
          alignment: WrapAlignment.center,
          spacing: screenGap / 2,
          runSpacing: screenGap / 2,
          children: <Widget>[
            TextButton(
              onPressed: () => setState(() => _freeing = _Freeing.offered),
              child: Text(l10n.actionCancel),
            ),
            FilledButton(
              onPressed: () {
                setState(() => _freeing = _Freeing.going);
                widget.onFreeChip(places);
              },
              child: Text(l10n.setupChipFree),
            ),
          ],
        ),
      ] else if (places > 0)
        OutlinedButton(
          onPressed: () => setState(() => _freeing = _Freeing.confirming),
          child: Text(l10n.setupChipFree),
        ),
    ];
  }
}

String _failureText(AppLocalizations l10n, SetupFailure failure) =>
    switch (failure) {
      SetupFailure.passwordTooShort => l10n.setupPasswordTooShort,
      SetupFailure.passwordTooLong => l10n.setupPasswordTooLong,
      SetupFailure.passwordForbidden => l10n.setupPasswordForbidden,
      SetupFailure.noSpace => l10n.vaultNoSpace,
      SetupFailure.chip => l10n.setupChipFailed,
      SetupFailure.chipFull => l10n.setupChipFull,
      SetupFailure.other => l10n.setupFailed,
    };
