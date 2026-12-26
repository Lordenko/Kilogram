import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../chats/chats.dart';
import '../chats/films.dart';
import '../content/film.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/app_icon.dart';
import '../l10n/generated/app_localizations.dart';

/// «Картинка в картинці»: відео грає маленьким поверх чатів, доки людина читає щось інше. Не окреме
/// вікно: воно пережило б блокування чи потребувало б другого UI-процесу (`ARCHITECTURE.md` §1.19).
class FilmWindow extends StatefulWidget {
  const FilmWindow({required this.chats, super.key});

  final Chats chats;

  @override
  State<FilmWindow> createState() => _FilmWindowState();
}

class _FilmWindowState extends State<FilmWindow> {
  static const double _side = 320;
  static const double _gap = 12;
  static const double _head = 72;

  /// Від правого нижнього кута; `null` — людина його ще не тягла, і воно вгорі праворуч: під шапкою
  /// старіше листування, а внизу — нове, поле й панель стікерів.
  Offset? _from;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: widget.chats.films,
    builder: (BuildContext context, _) {
      final Film? film = widget.chats.films.small;
      return film == null
          ? const SizedBox.shrink()
          : LayoutBuilder(
              builder: (BuildContext context, BoxConstraints box) =>
                  _window(context, film, box.biggest),
            );
    },
  );

  Widget _window(BuildContext context, Film film, Size room) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Films films = widget.chats.films;
    final FilmFrame? frame = film.frame;
    final double ratio = frame == null || frame.width == 0 || frame.height == 0
        ? 16 / 9
        : (frame.width / frame.height).clamp(0.5, 2.5);
    final double side = math.min(_side, room.width - 2 * _gap);
    final Size size = ratio >= 1
        ? Size(side, side / ratio)
        : Size(side * ratio, side);
    final Offset wanted =
        _from ?? Offset(_gap, room.height - size.height - _head);
    // Вікно могло стати меншим: відео мусить лишитись там, де його можна спинити.
    final Offset from = Offset(
      wanted.dx.clamp(0, math.max(0, room.width - size.width)).toDouble(),
      wanted.dy.clamp(0, math.max(0, room.height - size.height)).toDouble(),
    );
    return Stack(
      children: <Widget>[
        Positioned(
          right: from.dx,
          bottom: from.dy,
          width: size.width,
          height: size.height,
          child: Semantics(
            container: true,
            explicitChildNodes: true,
            label: l10n.contentVideo,
            child: Material(
              color: Look.of(context).color(ColorRole.mediaBg),
              elevation: 8,
              borderRadius: BorderRadius.circular(8),
              clipBehavior: Clip.antiAlias,
              child: Stack(
                fit: StackFit.expand,
                children: <Widget>[
                  // Не довкола кнопок: кожна чекала б, чи не друге це клацання.
                  GestureDetector(
                    behavior: HitTestBehavior.opaque,
                    excludeFromSemantics: true,
                    onPanUpdate: (DragUpdateDetails drag) =>
                        setState(() => _from = from - drag.delta),
                    onDoubleTap: widget.chats.enlargeFilm,
                    child: FilmFrameView(frame: frame),
                  ),
                  Align(
                    alignment: Alignment.topCenter,
                    child: _buttons(l10n, films, film),
                  ),
                ],
              ),
            ),
          ),
        ),
      ],
    );
  }

  Widget _buttons(AppLocalizations l10n, Films films, Film film) => Row(
    mainAxisAlignment: MainAxisAlignment.end,
    spacing: 4,
    children: <Widget>[
      for (final (AppIcon icon, String tip, VoidCallback run)
          in <(AppIcon, String, VoidCallback)>[
            (
              film.isOn ? AppIcon.pause : AppIcon.play,
              film.isOn ? l10n.filmPause : l10n.filmPlay,
              () => films.toggle(film),
            ),
            (
              films.volume == 0 ? AppIcon.volumeOff : AppIcon.volume,
              films.volume == 0 ? l10n.filmSoundOn : l10n.filmSoundOff,
              films.toggleSound,
            ),
            (AppIcon.fullscreen, l10n.filmEnlarge, widget.chats.enlargeFilm),
            (AppIcon.close, l10n.actionClose, () => films.leave()),
          ])
        IconButton.filledTonal(
          onPressed: run,
          tooltip: tip,
          visualDensity: VisualDensity.compact,
          icon: AppIconView(icon, size: 18),
        ),
    ],
  );
}
