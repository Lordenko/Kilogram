import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../core/core_client.dart';
import '../design/design_show.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/settings.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/cancel_button.dart';
import '../widgets/entry_field.dart';
import '../widgets/screen_body.dart';
import 'chat_texts.dart';
import 'design_preview.dart';

/// Вибір дизайну і цикл із нейронкою: побажання — запит — відповідь — перевірка — приклад — проба.
/// Нейронку людина відкриває сама: у мережу звідси не йде нічого (`ARCHITECTURE.md` §9.2).
class DesignPanel extends StatefulWidget {
  const DesignPanel({
    required this.designs,
    required this.onTrial,
    required this.lock,
    super.key,
  });

  final DesignShow designs;

  /// Дизайн пішов на пробу: показати, на чому.
  final VoidCallback onTrial;

  /// Те, що залежить від вибраного: кольори екрана блокування. Під довгим шляхом до нового дизайну
  /// їх ніхто б не знайшов.
  final Widget lock;

  @override
  State<DesignPanel> createState() => _DesignPanelState();
}

class _DesignPanelState extends State<DesignPanel> {
  /// Довше за це `kg-theme` однаково обрізав би.
  static const int _wishMax = 2000;

  /// Скільки зауважень показати: решту нейронка однаково отримає разом із ними.
  static const int _problemsShown = 6;

  final TextEditingController _wish = TextEditingController();

  /// Що стане замість свого дизайну, коли людина погодиться його стерти, і якого саме: про той,
  /// що з'явився потім, вона ще нічого не казала.
  ({VoidCallback use, DesignFile file})? _replacing;

  /// Що саме щойно скопійовано.
  String? _copied;
  bool _nothingToPaste = false;

  /// Відповідь перевірки, до якої екран уже прокручено, і де вона починається.
  DesignFile? _followed;
  final GlobalKey _answer = GlobalKey();

  @override
  void dispose() {
    _wish.dispose();
    super.dispose();
  }

  void _copy(String text, String what) {
    unawaited(Clipboard.setData(ClipboardData(text: text)));
    setState(() => _copied = what);
  }

  /// Відповідь з'являється під кнопками, і в невеликому вікні її не було б видно.
  void _follow(DesignFile? checked) {
    if (identical(_followed, checked)) {
      return;
    }
    _followed = checked;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (_answer.currentContext case final BuildContext answer) {
        unawaited(
          Scrollable.ensureVisible(
            answer,
            duration: MediaQuery.disableAnimationsOf(answer)
                ? Duration.zero
                : const Duration(milliseconds: 200),
          ),
        );
      }
    });
  }

  /// Поки перевірка йде, кнопка лишається ввімкненою: вимкнена губить фокус клавіатури.
  Future<void> _paste() async {
    if (widget.designs.isChecking) {
      return;
    }
    final ClipboardData? data = await Clipboard.getData(Clipboard.kTextPlain);
    if (!mounted) {
      return;
    }
    final String answer = data?.text?.trim() ?? '';
    setState(() {
      _copied = null;
      _nothingToPaste = answer.isEmpty;
    });
    if (answer.isNotEmpty) {
      widget.designs.check(answer);
    }
  }

  void _pick() {
    if (widget.designs.isChecking) {
      return;
    }
    setState(() {
      _copied = null;
      _nothingToPaste = false;
    });
    widget.designs.pick();
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: widget.designs,
    builder: (BuildContext context, Widget? _) {
      final AppLocalizations l10n = AppLocalizations.of(context);
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        spacing: screenGap,
        children: <Widget>[
          _choice(l10n),
          widget.lock,
          ..._maker(l10n),
          // Ще є що сказати про щойно скопійоване.
          if (_copied case final String copied)
            Semantics(
              liveRegion: true,
              child: Text(
                copied,
                textAlign: TextAlign.center,
                style: Look.of(context).text(TextRole.body, ColorRole.goodFg),
              ),
            ),
        ],
      );
    },
  );

  Widget _choice(AppLocalizations l10n) {
    final DesignShow designs = widget.designs;
    final DesignFile file = designs.file;
    final bool own = file.kind == DesignKind.own;
    final bool isPaused = designs.state == DesignState.paused;
    final bool inForce = designs.state == DesignState.kept && file.isAccepted;
    // Поки триває проба, питання про неї — вгорі вікна.
    final bool free = designs.state != DesignState.trial;
    void choose(VoidCallback use) => own
        ? setState(() {
            _replacing = (use: use, file: file);
            _copied = null;
          })
        : use();
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: screenGap / 2,
      children: <Widget>[
        SettingsSection(
          title: l10n.design,
          about: l10n.designScope,
          children: <Widget>[
            SettingsRow(
              label: l10n.designStandard,
              selected: designs.state != DesignState.trial && !inForce,
              onTap: free ? () => choose(designs.reset) : null,
            ),
            SettingsRow(
              label: l10n.designContrast,
              selected: inForce && file.kind == DesignKind.contrast,
              onTap: free ? () => choose(designs.useContrast) : null,
            ),
            if (own)
              SettingsRow(
                label: file.name.isEmpty
                    ? l10n.designOwnUnnamed
                    : l10n.designOwn(file.name),
                selected: inForce,
                // З ним падало вікно, тож ядро його ще не розбирало: спершу перевірка й приклад.
                onTap: free && !designs.isChecking && !inForce && isPaused
                    ? () => designs.check(file.text)
                    : null,
              ),
          ],
        ),
        if (isPaused)
          ErrorNote(l10n.designPaused)
        else if (own && !file.isAccepted)
          ErrorNote(l10n.designOutdated),
        if (_replacing case (:final VoidCallback use, file: final DesignFile of)
            when own && free && identical(of, file)) ...<Widget>[
          ErrorNote(l10n.designReplace),
          Wrap(
            alignment: WrapAlignment.center,
            spacing: screenGap / 2,
            runSpacing: screenGap / 2,
            children: <Widget>[
              CancelButton(
                label: l10n.actionCancel,
                onPressed: () => setState(() => _replacing = null),
              ),
              FilledButton(
                onPressed: () {
                  setState(() => _replacing = null);
                  use();
                },
                child: Text(l10n.designErase),
              ),
            ],
          ),
        ],
        if (own)
          OutlinedButton(
            onPressed: () => _copy(file.text, l10n.designFileCopied),
            child: Text(l10n.designCopyFile),
          ),
      ],
    );
  }

  List<Widget> _maker(AppLocalizations l10n) {
    final DesignShow designs = widget.designs;
    final bool free = designs.state != DesignState.trial;
    _follow(designs.checked);
    return <Widget>[
      SettingsSection(
        title: l10n.designNew,
        about: l10n.designNewAbout,
        children: const <Widget>[],
      ),
      EntryField(
        controller: _wish,
        label: l10n.designWish,
        helperText: l10n.designWishHint,
        maxLength: _wishMax,
        maxLines: 4,
        autofocus: false,
        onChanged: () {},
        onSubmitted: () {},
      ),
      FilledButton(
        onPressed: () =>
            _copy(designs.prompt(_wish.text), l10n.designPromptCopied),
        child: Text(l10n.designCopyPrompt),
      ),
      Wrap(
        alignment: WrapAlignment.center,
        spacing: screenGap / 2,
        runSpacing: screenGap / 2,
        children: <Widget>[
          OutlinedButton(
            onPressed: free ? () => unawaited(_paste()) : null,
            child: Text(l10n.designPaste),
          ),
          OutlinedButton(
            onPressed: free ? _pick : null,
            child: Text(l10n.designPickFile),
          ),
        ],
      ),
      if (designs.isChecking)
        LinearProgressIndicator(semanticsLabel: l10n.designChecking),
      if (_nothingToPaste) ErrorNote(l10n.designNothingToPaste),
      if (designs.trouble case final FileTrouble trouble)
        ErrorNote(troubleText(l10n, trouble)),
      if (designs.checked case final DesignFile file)
        ...file.isAccepted ? _accepted(l10n, file) : _refused(l10n, file),
    ];
  }

  List<Widget> _refused(AppLocalizations l10n, DesignFile file) => <Widget>[
    ErrorNote(
      key: _answer,
      file.problems.isEmpty
          ? l10n.designUnreadable
          : l10n.designRefused(file.problems.length),
    ),
    if (file.problems.isNotEmpty) ...<Widget>[
      _problems(l10n, file),
      FilledButton(
        onPressed: () => _copy(file.retry, l10n.designProblemsCopied),
        child: Text(l10n.designCopyProblems),
      ),
    ],
    TextButton(onPressed: widget.designs.forget, child: Text(l10n.actionClose)),
  ];

  List<Widget> _accepted(AppLocalizations l10n, DesignFile file) {
    final DesignShow designs = widget.designs;
    final LookPair looks = designs.preview!;
    return <Widget>[
      Semantics(
        key: _answer,
        liveRegion: true,
        child: ScreenTitle(l10n.designPreview(file.name)),
      ),
      DesignPreview(look: looks.light, label: l10n.designPreviewLight),
      DesignPreview(look: looks.dark, label: l10n.designPreviewDark),
      if (file.problems.isNotEmpty) ...<Widget>[
        Text(
          l10n.designNotes(file.problems.length),
          textAlign: TextAlign.center,
        ),
        _problems(l10n, file),
      ],
      if (file.pictures.isNotEmpty)
        Text(l10n.designPictures, textAlign: TextAlign.center),
      if (designs.file.kind == DesignKind.own && designs.file.text != file.text)
        Text(l10n.designReplaceLater, textAlign: TextAlign.center),
      FilledButton(
        onPressed: () {
          designs.tryOut(file);
          widget.onTrial();
        },
        child: Text(l10n.designTry),
      ),
      Text(
        l10n.designTryAbout,
        textAlign: TextAlign.center,
        style: Look.of(context).text(TextRole.small, ColorRole.windowSubFg),
      ),
      TextButton(onPressed: designs.forget, child: Text(l10n.actionCancel)),
    ];
  }

  Widget _problems(AppLocalizations l10n, DesignFile file) {
    final TextStyle style = Look.of(context)
        .text(TextRole.small, ColorRole.windowSubFg);
    final int more = file.problems.length - _problemsShown;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: 4,
      children: <Widget>[
        for (final DesignProblem problem in file.problems.take(_problemsShown))
          Text(
            l10n.designProblem(
              problem.pointer.isEmpty ? '/' : problem.pointer,
              problem.expected,
              problem.got,
            ),
            style: style,
          ),
        if (more > 0) Text(l10n.designProblemsMore(more), style: style),
      ],
    );
  }
}
