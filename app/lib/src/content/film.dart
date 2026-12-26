import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../chats/films.dart';
import '../chats/marks.dart';
import '../chats/pictures.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/app_icon.dart';
import '../l10n/generated/app_localizations.dart';
import '../screens/chat_texts.dart';
import '../widgets/countdown.dart' show durationText;
import 'photo.dart';
import 'scene.dart';
import 'veil.dart';

/// Відео — обкладинка з кнопкою, анімація — одразу в русі; на все вікно обоє розгортає натиск.
BubbleContent filmContent(BuildContext context, MessageScene scene) {
  final Marked caption = markedCaption(scene.message);
  return BubbleContent(
    block: ExcludeFocus(
      child: FilmBox(
        message: scene.message,
        minWidth: caption.isEmpty ? 0 : captionMin,
        films: scene.films,
        chat: scene.chat,
        pictures: scene.pictures,
        moving: scene.moving,
        commands: scene.commands,
      ),
    ),
    text: caption,
    edge: true,
    width: math.max(photoPlace(scene.message.file!).width, captionMin),
  );
}

/// Кружечок без бульбашки: грає тут-таки, зі звуком.
BubbleContent roundContent(BuildContext context, MessageScene scene) =>
    BubbleContent(
      block: ExcludeFocus(
        child: RoundFace(
          message: scene.message,
          films: scene.films,
          chat: scene.chat,
          pictures: scene.pictures,
          moving: scene.moving,
          commands: scene.commands,
        ),
      ),
      edge: true,
      width: RoundFace.side,
      bare: true,
    );

/// Кадр відео, а доки його немає — обкладинка. Обкладинка лишається під кадром: перший з'являється
/// на ній, без порожнечі.
class FilmPicture extends StatelessWidget {
  const FilmPicture({
    required this.id,
    required this.pictures,
    required this.frame,
    this.fit = BoxFit.contain,
    super.key,
  });

  final int id;
  final Pictures pictures;
  final FilmFrame? frame;
  final BoxFit fit;

  @override
  Widget build(BuildContext context) => Stack(
    fit: StackFit.expand,
    children: <Widget>[
      // Обкладинки може й не бути: відправник її не дав.
      if (pictures[(id, PictureSize.small)] != null ||
          pictures[(id, PictureSize.tiny)] != null)
        MessagePicture(pictures: pictures, id: id, fit: fit),
      if (frame case final FilmFrame frame)
        FilmFrameView(frame: frame, fit: fit),
    ],
  );
}

/// Сам кадр; `null` — його ще немає.
class FilmFrameView extends StatelessWidget {
  const FilmFrameView({
    required this.frame,
    this.fit = BoxFit.contain,
    super.key,
  });

  final FilmFrame? frame;
  final BoxFit fit;

  @override
  Widget build(BuildContext context) => switch (frame) {
    null => const SizedBox.shrink(),
    final FilmFrame frame => RepaintBoundary(
      child: ClipRect(
        child: FittedBox(
          fit: fit,
          child: SizedBox(
            width: frame.width.toDouble(),
            height: frame.height.toDouble(),
            child: Texture(textureId: frame.texture),
          ),
        ),
      ),
    ),
  };
}

/// Відео в бульбашці: місце під нього — як під фото.
class FilmBox extends StatelessWidget {
  const FilmBox({
    required this.message,
    required this.films,
    required this.chat,
    required this.pictures,
    required this.moving,
    required this.commands,
    this.minWidth = 0,
    super.key,
  });

  final Message message;
  final Films films;
  final int chat;
  final Pictures pictures;
  final FileMoving? moving;
  final MediaCommands commands;
  final double minWidth;

  @override
  Widget build(BuildContext context) {
    final ({double width, double ratio}) place = photoPlace(message.file!);
    final double width = math.max(place.width, minWidth);
    return SizedBox(
      width: width,
      child: AspectRatio(
        aspectRatio: width * place.ratio / place.width,
        child: FilmFace(
          message: message,
          films: films,
          chat: chat,
          pictures: pictures,
          moving: moving,
          commands: commands,
        ),
      ),
    );
  }
}

/// Саме відео, яким би не було місце під нього.
class FilmFace extends StatelessWidget {
  const FilmFace({
    required this.message,
    required this.films,
    required this.chat,
    required this.pictures,
    required this.moving,
    required this.commands,
    super.key,
  });

  final Message message;
  final Films films;
  final int chat;
  final Pictures pictures;
  final FileMoving? moving;
  final MediaCommands commands;

  @override
  Widget build(BuildContext context) =>
      SpoilerVeil(message: message, pictures: pictures, child: _film());

  Widget _film() => ListenableBuilder(
    listenable: Listenable.merge(<Listenable>[pictures, films]),
    builder: (BuildContext context, _) {
      final AppLocalizations l10n = AppLocalizations.of(context);
      final Media media = message.file!;
      final bool gif = media.kind == MediaKind.gif;
      final Film? film = gif ? films.of(chat, message.id) : null;
      final FilmFrame? frame = film?.frame;
      return Semantics(
        button: true,
        excludeSemantics: true,
        label: l10n.filmPlay,
        onTap: commands.open,
        child: MouseRegion(
          cursor: SystemMouseCursors.click,
          child: GestureDetector(
            onTap: commands.open,
            child: ColoredBox(
              color: Look.of(context).color(ColorRole.windowBgOver),
              child: Stack(
                fit: StackFit.expand,
                children: <Widget>[
                  FilmPicture(
                    id: message.id,
                    pictures: pictures,
                    frame: frame,
                    fit: BoxFit.cover,
                  ),
                  if (frame == null) Center(child: _center(film)),
                  Positioned(
                    left: 6,
                    top: 6,
                    child: FilmChip(
                      gif
                          ? l10n.contentAnimation
                          : durationText(media.film?.seconds ?? 0),
                    ),
                  ),
                ],
              ),
            ),
          ),
        ),
      );
    },
  );

  Widget _center(Film? film) => switch (moving) {
    final FileMoving moving => MovingRing(moving.fraction),
    null when film != null => const MovingRing(null),
    null => const PlayBadge(),
  };
}

/// Кружечок: натиск — грати чи спинити.
class RoundFace extends StatelessWidget {
  const RoundFace({
    required this.message,
    required this.films,
    required this.chat,
    required this.pictures,
    required this.moving,
    required this.commands,
    super.key,
  });

  static const double side = 240;
  static const double _line = 4;

  final Message message;
  final Films films;
  final int chat;
  final Pictures pictures;
  final FileMoving? moving;
  final MediaCommands commands;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: Listenable.merge(<Listenable>[pictures, films]),
    builder: (BuildContext context, _) {
      final AppLocalizations l10n = AppLocalizations.of(context);
      final Look look = Look.of(context);
      final Film? film = films.of(chat, message.id);
      final bool on = film?.isOn ?? false;
      final FilmPreview preview = message.file!.film ?? const FilmPreview();
      return SizedBox.square(
        dimension: side,
        child: Stack(
          fit: StackFit.expand,
          children: <Widget>[
            Semantics(
              button: true,
              excludeSemantics: true,
              label: on ? l10n.filmPause : l10n.filmPlay,
              onTap: commands.open,
              child: ClipOval(
                child: MouseRegion(
                  cursor: SystemMouseCursors.click,
                  child: GestureDetector(
                    onTap: commands.open,
                    child: ColoredBox(
                      color: look.color(ColorRole.windowBgOver),
                      child: Stack(
                        fit: StackFit.expand,
                        children: <Widget>[
                          FilmPicture(
                            id: message.id,
                            pictures: pictures,
                            frame: film?.frame,
                            fit: BoxFit.cover,
                          ),
                          if (moving case final FileMoving moving)
                            Center(child: MovingRing(moving.fraction))
                          else if (film?.state == FilmState.waiting)
                            const Center(child: MovingRing(null))
                          else if (!on)
                            const Center(child: PlayBadge()),
                        ],
                      ),
                    ),
                  ),
                ),
              ),
            ),
            if (film != null)
              IgnorePointer(
                child: ExcludeSemantics(
                  child: ListenableBuilder(
                    listenable: films.clock,
                    builder: (BuildContext context, _) =>
                        CircularProgressIndicator(
                          value: film.length == 0
                              ? 0
                              : films.positionOf(film) / film.length,
                          strokeWidth: _line,
                          strokeAlign: BorderSide.strokeAlignInside,
                          color: look.color(ColorRole.mediaFg),
                          backgroundColor: look.color(ColorRole.mediaBg),
                        ),
                  ),
                ),
              ),
            Positioned(
              left: 0,
              bottom: 0,
              child: ExcludeSemantics(
                child: FilmChip(
                  '${durationText(preview.seconds)}${preview.unseen ? ' ●' : ''}',
                ),
              ),
            ),
          ],
        ),
      );
    },
  );
}

/// Напис поверх кадру: видно на будь-якому.
class FilmChip extends StatelessWidget {
  const FilmChip(this.text, {super.key});

  final String text;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    return DecoratedBox(
      decoration: BoxDecoration(
        color: look.color(ColorRole.mediaBg),
        borderRadius: BorderRadius.circular(10),
      ),
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 7, vertical: 2),
        child: Text(text, style: look.text(TextRole.small, ColorRole.mediaFg)),
      ),
    );
  }
}

/// «Грати» посеред обкладинки.
class PlayBadge extends StatelessWidget {
  const PlayBadge({super.key});

  static const double _side = 48;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    return DecoratedBox(
      decoration: BoxDecoration(
        color: look.color(ColorRole.mediaBg),
        shape: BoxShape.circle,
      ),
      child: SizedBox.square(
        dimension: _side,
        child: Center(
          child: AppIconView(
            AppIcon.play,
            color: look.color(ColorRole.mediaFg),
          ),
        ),
      ),
    );
  }
}
