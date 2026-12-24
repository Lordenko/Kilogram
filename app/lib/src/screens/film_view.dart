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
import '../widgets/window_layer.dart';
import 'record_panel.dart';

/// Рядок над кнопками програвача: сюди «Чати-2» кладе спонсорське повідомлення до відео
/// (`ARCHITECTURE.md` §12.3); `null` — немає.
Widget? underFilm(BuildContext context, OpenChat chat, Message message) => null;

/// Відео з чату на все вікно: кадр, під ним — місце, час і «грати».
class FilmLayer extends StatelessWidget {
  const FilmLayer({required this.chat, required this.message, super.key});

  final OpenChat chat;
  final Message message;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Films films = chat.films;
    final int id = message.id;
    final FileMoving? moving = chat.movingOf(id);
    return ListenableBuilder(
      listenable: films,
      builder: (BuildContext context, _) {
        final Film? film = films.of(chat.chat, id);
        final Widget? under = underFilm(context, chat, message);
        return WindowLayer(
          label: message.file?.kind == MediaKind.gif
              ? l10n.contentAnimation
              : l10n.contentVideo,
          closeLabel: l10n.actionClose,
          onClose: chat.closePhoto,
          buttons: <Widget>[
            FileButton(
              leaving: message.isLeaving,
              save: message.file?.save ?? false,
              moving: moving,
              commands: chat.commandsFor(message),
            ),
          ],
          note: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 560),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              children: <Widget>[
                ?under,
                ?FileNotice.of(chat),
                // Рядок під чатом цей шар закриває.
                ?playNotice(context, chat),
                FilmControls(
                  films: films,
                  film: film,
                  onStart: () => chat.openPhoto(message),
                ),
              ],
            ),
          ),
          child: GestureDetector(
            behavior: HitTestBehavior.opaque,
            excludeFromSemantics: true,
            onTap: film == null ? null : () => films.toggle(film),
            child: Stack(
              fit: StackFit.expand,
              children: <Widget>[
                FilmPicture(
                  id: id,
                  pictures: chat.pictures,
                  frame: film?.frame,
                ),
                if (film?.state == FilmState.waiting)
                  Center(
                    child: CircularProgressIndicator(
                      value: moving?.fraction,
                      semanticsLabel: l10n.filmLoading,
                    ),
                  ),
              ],
            ),
          ),
        );
      },
    );
  }
}

/// «Грати», місце й час. Без відео — лише «грати»: не вийшло, і можна спробувати ще раз.
class FilmControls extends StatefulWidget {
  const FilmControls({
    required this.films,
    required this.film,
    required this.onStart,
    super.key,
  });

  final Films films;
  final Film? film;
  final VoidCallback onStart;

  @override
  State<FilmControls> createState() => _FilmControlsState();
}

class _FilmControlsState extends State<FilmControls> {
  /// Куди тягнуть: просимо лише те місце, де відпустили.
  double? _drag;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Films films = widget.films;
    final Film? film = widget.film;
    final bool on = film?.isOn ?? false;
    return ListenableBuilder(
      listenable: films.clock,
      builder: (BuildContext context, _) {
        final int length = film?.length ?? 0;
        final double at =
            _drag ??
            (film == null
                ? 0
                : films.positionOf(film).clamp(0, length).toDouble());
        String said(double at) =>
            durationText(at ~/ Duration.millisecondsPerSecond);
        final String whole = durationText(
          (length / Duration.millisecondsPerSecond).round(),
        );
        return Row(
          spacing: 8,
          children: <Widget>[
            IconButton(
              onPressed: film == null
                  ? widget.onStart
                  : () => films.toggle(film),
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
          ],
        );
      },
    );
  }
}
