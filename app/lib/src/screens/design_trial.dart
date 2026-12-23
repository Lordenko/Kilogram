import 'package:material_ui/material_ui.dart';

import '../core/core_client.dart';
import '../design/design_show.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../l10n/generated/app_localizations.dart';

/// Питання «лишити цей дизайн?» над усім вікном, доки триває проба. Намальоване стандартним: у
/// самому новому дизайні кнопок могло б бути й не видно.
class DesignTrial extends StatelessWidget {
  const DesignTrial({required this.designs, super.key});

  final DesignShow designs;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: designs,
    builder: (BuildContext context, Widget? _) =>
        designs.state == DesignState.trial
        ? _bar(context)
        : const SizedBox.shrink(),
  );

  Widget _bar(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    // Тло — те, на якому кнопки всюди й стоять: на кольоровому друга з них зливалась із ним.
    return Material(
      color: look.color(ColorRole.windowBg),
      shape: Border(
        bottom: BorderSide(color: look.color(ColorRole.accentBg), width: 2),
      ),
      child: SafeArea(
        bottom: false,
        child: Container(
          width: double.infinity,
          padding: const EdgeInsets.all(8),
          child: Wrap(
            alignment: WrapAlignment.center,
            crossAxisAlignment: WrapCrossAlignment.center,
            spacing: 12,
            runSpacing: 8,
            children: <Widget>[
              // Питання — вголос і раз, а не щосекунди.
              Semantics(liveRegion: true, child: Text(l10n.designTrial)),
              ListenableBuilder(
                listenable: designs.trial,
                builder: (BuildContext context, Widget? _) =>
                    ExcludeSemantics(child: Text(designs.trial.clock)),
              ),
              FilledButton(
                onPressed: designs.keep,
                child: Text(l10n.designKeep),
              ),
              TextButton(onPressed: designs.back, child: Text(l10n.designBack)),
            ],
          ),
        ),
      ),
    );
  }
}
