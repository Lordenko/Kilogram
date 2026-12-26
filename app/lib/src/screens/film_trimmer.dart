import 'dart:async';
import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../chats/attachment.dart';
import '../chats/films.dart';
import '../content/film.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/parts/app_icon.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/countdown.dart' show durationText;
import '../widgets/screen_body.dart';
import '../widgets/window_layer.dart';

/// Що лишити від вибраного відео. Ріже ядро й щойно відпустили межу: звідки починати, вирішує
/// опорний кадр, і людина мусить побачити це тут, а не в надісланому.
class FilmTrimmer extends StatefulWidget {
  const FilmTrimmer({
    required this.attachment,
    required this.file,
    required this.films,
    super.key,
  });

  final Attachment attachment;
  final PickedFile file;
  final Films films;

  @override
  State<FilmTrimmer> createState() => _FilmTrimmerState();
}

class _FilmTrimmerState extends State<FilmTrimmer> {
  static const double _side = 1280;

  /// Коротшого не лишаємо, мілісекунд.
  static const int _least = 500;

  /// Посунули кінець — видно, чим воно тепер скінчиться.
  static const int _ending = 2000;

  /// Зупинитись точно на межі показ не вміє.
  static const int _near = 150;

  /// Те, що було, коли редактор відкрили: сюди вертає «Скасувати».
  late final TrimBounds _before;
  Film? _film;

  /// Куди тягнуть; `null` — межі такі, які сказало ядро.
  RangeValues? _drag;

  /// Тягнуть саме кінець.
  bool _ends = false;

  Films get _films => widget.films;
  PickedFile get _file => widget.file;

  /// Уся довжина, мілісекунд: точну каже показ.
  int get _whole => switch (_film?.length) {
    final int length when length > 0 => length,
    _ => _file.file.length * Duration.millisecondsPerSecond,
  };
  int get _from => _drag?.start.round() ?? _file.bounds.from;
  int get _to =>
      math.min(_drag?.end.round() ?? _file.bounds.to ?? _whole, _whole);

  @override
  void initState() {
    super.initState();
    _before = _file.bounds;
    _films.clock.addListener(_watch);
    _play(_from);
  }

  @override
  void dispose() {
    _films.clock.removeListener(_watch);
    if (_film case final Film film) {
      unawaited(_films.stop(film));
    }
    super.dispose();
  }

  void _play(int from) {
    final Film? film = _film;
    if (film == null || film.isGone) {
      _film = _films.play(
        pickedChat,
        _file.file.place,
        FilmUse.trim,
        side: _side,
        from: from,
      );
    } else {
      _films.seek(film, from);
    }
  }

  /// Відрізаного наприкінці не показуємо.
  void _watch() {
    if (_film case final Film film
        when film.state == FilmState.playing &&
            _to < _whole &&
            _films.positionOf(film) >= _to) {
      _films.toggle(film);
    }
  }

  void _toggle() {
    final Film? film = _film;
    if (film == null || film.isGone) {
      setState(() => _play(_from));
      return;
    }
    final int at = _films.positionOf(film);
    final bool outside = at + _near < _from || at + _near >= _to;
    if (!film.isOn && (film.state == FilmState.over || outside)) {
      _films.seek(film, _from);
    } else {
      _films.toggle(film);
    }
  }

  void _pull(RangeValues now) {
    final RangeValues was =
        _drag ?? RangeValues(_from.toDouble(), _to.toDouble());
    if (now.end - now.start < math.min(_least, _whole)) {
      return;
    }
    setState(() {
      _drag = now;
      _ends |= now.end != was.end;
    });
    final double moved = now.start != was.start ? now.start : now.end;
    _play(moved.round());
  }

  void _drop() {
    if (_drag case final RangeValues drag) {
      final bool ends = _ends;
      final int to = drag.end.round();
      _cut(
        drag.start.round(),
        ends ? (to < _whole ? to : null) : _file.bounds.to,
      );
      setState(() {
        _drag = null;
        _ends = false;
      });
      _play(ends ? math.max(_from, drag.end.round() - _ending) : _from);
    }
  }

  void _cut(int from, int? to) =>
      widget.attachment.trim(_file, from: from, to: to);

  /// Межа — там, де відео зараз: точніше, ніж тягнути, і з клавіатури теж.
  void _here({required bool start}) {
    final Film? film = _film;
    if (film == null) {
      return;
    }
    final int at = _films.positionOf(film);
    final int from = start ? at : _from;
    if ((start ? _to : at) - from >= _least) {
      _cut(from, start ? _file.bounds.to : at);
    }
  }

  void _cancel() {
    if (_file.bounds != _before) {
      _cut(_before.from, _before.to);
    }
    widget.attachment.closeEditor();
  }

  static String _moment(int at) =>
      '${durationText(at ~/ Duration.millisecondsPerSecond)}'
      '.${at % Duration.millisecondsPerSecond ~/ 100}';

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    return WindowLayer(
      label: l10n.trimEditor,
      closeLabel: l10n.actionCancel,
      onClose: _cancel,
      child: ListenableBuilder(
        listenable: _films,
        builder: (BuildContext context, _) => Column(
          children: <Widget>[
            Expanded(
              child: Padding(
                padding: const EdgeInsets.fromLTRB(24, 64, 24, 16),
                child: _stage(),
              ),
            ),
            Padding(
              padding: const EdgeInsets.fromLTRB(16, 0, 16, 16),
              child: ConstrainedBox(
                constraints: const BoxConstraints(maxWidth: 640),
                child: _tools(l10n),
              ),
            ),
          ],
        ),
      ),
    );
  }

  Widget _stage() => GestureDetector(
    behavior: HitTestBehavior.opaque,
    excludeFromSemantics: true,
    onTap: _toggle,
    child: Stack(
      fit: StackFit.expand,
      children: <Widget>[
        if (_file.preview case final Image? _ when _film?.frame == null)
          RawImage(
            image: _file.preview,
            fit: BoxFit.contain,
            filterQuality: FilterQuality.medium,
          ),
        FilmFrameView(frame: _film?.frame),
      ],
    ),
  );

  Widget _tools(AppLocalizations l10n) {
    final Film? film = _film;
    final bool on = film?.isOn ?? false;
    final double whole = _whole.toDouble();
    final double from = math.min(_from.toDouble(), whole);
    final double to = math.max(from, _to.toDouble());
    return Column(
      mainAxisSize: MainAxisSize.min,
      spacing: 8,
      children: <Widget>[
        Row(
          spacing: 8,
          children: <Widget>[
            IconButton(
              onPressed: _toggle,
              tooltip: on ? l10n.filmPause : l10n.filmPlay,
              icon: AppIconView(on ? AppIcon.pause : AppIcon.play),
            ),
            Expanded(
              child: Semantics(
                label: l10n.trimRange,
                child: RangeSlider(
                  max: whole,
                  values: RangeValues(from, to),
                  semanticFormatterCallback: (double at) => _moment(at.round()),
                  onChanged: _pull,
                  onChangeEnd: (_) => _drop(),
                ),
              ),
            ),
            ExcludeSemantics(
              child: ListenableBuilder(
                listenable: _films.clock,
                builder: (_, _) => Text(
                  _moment(film == null ? _from : _films.positionOf(film)),
                ),
              ),
            ),
          ],
        ),
        Text(
          l10n.trimLeft(_moment(from.round()), _moment(to.round())),
          textAlign: TextAlign.center,
        ),
        if (widget.attachment.trimFailed) ErrorNote(l10n.attachTrimFailed),
        if (film == null || film.isGone) Text(l10n.trimNoPreview),
        Text(l10n.trimNote, textAlign: TextAlign.center),
        Wrap(
          alignment: WrapAlignment.center,
          crossAxisAlignment: WrapCrossAlignment.center,
          spacing: 8,
          runSpacing: 8,
          children: <Widget>[
            OutlinedButton(
              onPressed: film == null ? null : () => _here(start: true),
              child: Text(l10n.trimFromHere),
            ),
            OutlinedButton(
              onPressed: film == null ? null : () => _here(start: false),
              child: Text(l10n.trimToHere),
            ),
            TextButton(
              onPressed: _file.part == null ? null : () => _cut(0, null),
              child: Text(l10n.photoReset),
            ),
            FilledButton(
              onPressed: widget.attachment.closeEditor,
              child: Text(l10n.photoDone),
            ),
          ],
        ),
      ],
    );
  }
}
