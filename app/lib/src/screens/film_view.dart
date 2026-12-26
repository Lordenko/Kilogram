import 'package:material_ui/material_ui.dart';

import '../chats/chats.dart';
import '../chats/films.dart';
import '../content/file.dart';
import '../content/film.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/parts/app_icon.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/countdown.dart' show durationText;
import 'record_panel.dart';

/// Рядок над кнопками програвача: сюди «Чати-2» кладе спонсорське повідомлення до відео
/// (`ARCHITECTURE.md` §12.3); `null` — немає.
Widget? underFilm(BuildContext context, OpenChat chat, Message message) => null;

/// Кадр відео на все вікно: натиск спиняє й пускає далі.
class FilmStage extends StatelessWidget {
  const FilmStage({required this.chat, required this.message, super.key});

  final OpenChat chat;
  final Message message;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: chat.films,
    builder: (BuildContext context, _) {
      final Film? film = chat.films.of(chat.chat, message.id);
      return GestureDetector(
        behavior: HitTestBehavior.opaque,
        excludeFromSemantics: true,
        onTap: film == null ? null : () => chat.films.toggle(film),
        child: Stack(
          fit: StackFit.expand,
          children: <Widget>[
            FilmPicture(
              id: message.id,
              pictures: chat.pictures,
              frame: film?.frame,
            ),
            if (film?.state == FilmState.waiting)
              Center(
                child: CircularProgressIndicator(
                  value: chat.movingOf(message.id)?.fraction,
                  semanticsLabel: AppLocalizations.of(context).filmLoading,
                ),
              ),
          ],
        ),
      );
    },
  );
}

/// Те, що під кадром: чому не вийшло, місце, гучність, швидкість.
class FilmNote extends StatelessWidget {
  const FilmNote({required this.chat, required this.message, super.key});

  final OpenChat chat;
  final Message message;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: chat.films,
    builder: (BuildContext context, _) {
      final Films films = chat.films;
      final Film? film = films.of(chat.chat, message.id);
      return ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 640),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: <Widget>[
            ?underFilm(context, chat, message),
            ?FileNotice.of(chat),
            // Рядок під чатом цей шар закриває.
            ?playNotice(context, chat),
            FilmControls(
              films: films,
              film: film,
              onStart: () => chat.openPhoto(message),
              // В анімації звуку немає, а грає вона по колу.
              tuned: message.file?.kind != MediaKind.gif,
            ),
          ],
        ),
      );
    },
  );
}

/// «Грати», місце й час; [tuned] — ще й гучність зі швидкістю. Без відео — лише «грати»: не вийшло,
/// і можна спробувати ще раз.
class FilmControls extends StatefulWidget {
  const FilmControls({
    required this.films,
    required this.film,
    required this.onStart,
    this.tuned = false,
    super.key,
  });

  final Films films;
  final Film? film;
  final VoidCallback onStart;
  final bool tuned;

  @override
  State<FilmControls> createState() => _FilmControlsState();
}

class _FilmControlsState extends State<FilmControls> {
  /// Вужче за це повзунок гучності забрав би все місце в того, що перемотує.
  static const double _roomy = 480;
  static const double _volumeWidth = 96;

  /// Куди тягнуть: просимо лише те місце, де відпустили.
  double? _drag;
  double? _dragVolume;

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (BuildContext context, BoxConstraints box) => ListenableBuilder(
      listenable: widget.films.clock,
      builder: (BuildContext context, _) =>
          _row(context, roomy: box.maxWidth >= _roomy),
    ),
  );

  Widget _row(BuildContext context, {required bool roomy}) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Films films = widget.films;
    final Film? film = widget.film;
    final bool on = film?.isOn ?? false;
    final int length = film?.length ?? 0;
    final double at =
        _drag ??
        (film == null ? 0 : films.positionOf(film).clamp(0, length).toDouble());
    String said(double at) =>
        durationText(at ~/ Duration.millisecondsPerSecond);
    final String whole = durationText(
      (length / Duration.millisecondsPerSecond).round(),
    );
    return Row(
      spacing: 8,
      children: <Widget>[
        IconButton(
          onPressed: film == null ? widget.onStart : () => films.toggle(film),
          tooltip: on ? l10n.filmPause : l10n.filmPlay,
          icon: AppIconView(on ? AppIcon.pause : AppIcon.play),
        ),
        Expanded(
          child: Semantics(
            label: l10n.filmPlace,
            child: Slider(
              max: length == 0 ? 1 : length.toDouble(),
              value: at,
              semanticFormatterCallback: said,
              onChanged: length == 0
                  ? null
                  : (double at) => setState(() => _drag = at),
              onChangeEnd: (double at) {
                setState(() => _drag = null);
                if (film != null) {
                  films.seek(film, at.round());
                }
              },
            ),
          ),
        ),
        ExcludeSemantics(child: Text([said(at), whole].join(' / '))),
        if (widget.tuned) ..._tuning(l10n, films, roomy: roomy),
      ],
    );
  }

  List<Widget> _tuning(
    AppLocalizations l10n,
    Films films, {
    required bool roomy,
  }) {
    final double volume = _dragVolume ?? films.volume.toDouble();
    String said(double volume) => l10n.filmVolumeAt(volume.round());
    return <Widget>[
      IconButton(
        onPressed: films.toggleSound,
        tooltip: films.volume == 0 ? l10n.filmSoundOn : l10n.filmSoundOff,
        icon: AppIconView(volume == 0 ? AppIcon.volumeOff : AppIcon.volume),
      ),
      if (roomy)
        SizedBox(
          width: _volumeWidth,
          child: Semantics(
            label: l10n.filmVolume,
            child: Slider(
              max: 100,
              divisions: 20,
              value: volume,
              semanticFormatterCallback: said,
              onChanged: (double volume) =>
                  setState(() => _dragVolume = volume),
              onChangeEnd: (double volume) {
                setState(() => _dragVolume = null);
                films.setVolume(volume.round());
              },
            ),
          ),
        ),
      Tooltip(
        message: l10n.voiceSpeedChange,
        child: TextButton(
          onPressed: films.speedUp,
          child: Text(l10n.voiceSpeed(films.speed.times)),
        ),
      ),
    ];
  }
}
