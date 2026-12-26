import 'package:flutter/widgets.dart';

import '../chats/albums.dart';
import '../chats/marks.dart';
import '../chats/pictures.dart' show photoSide;
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../l10n/generated/app_localizations.dart';
import '../screens/chat_texts.dart';
import 'file.dart';
import 'film.dart';
import 'photo.dart';
import 'scene.dart';
import 'song.dart';

/// Альбом однією бульбашкою: самі фото й відео — рядами від краю до краю, решта — стовпчиком.
BubbleContent albumContent(BuildContext context, MessageScene scene) {
  final List<AlbumPart> album = scene.album;
  final Marked caption = albumCaption(album);
  if (album.every(_isPhoto)) {
    return BubbleContent(
      block: ExcludeFocus(child: _Photos(scene: scene)),
      text: caption,
      edge: true,
      width: photoSide,
    );
  }
  final bool ends = caption.isEmpty && !(_isPhoto(album.last));
  return BubbleContent(
    block: ExcludeFocus(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        spacing: 8,
        children: <Widget>[
          for (final AlbumPart part in album)
            _Part(
              part: part,
              child: _block(
                context,
                scene,
                part,
                meta: ends && part == album.last ? scene.meta : null,
              ),
            ),
        ],
      ),
    ),
    text: caption,
    hasMeta: ends,
  );
}

/// Фото чи відео: те, що має картинку й відкривається на все вікно.
bool _isPhoto(AlbumPart part) => part.message.file?.opens ?? false;

Widget _block(
  BuildContext context,
  MessageScene scene,
  AlbumPart part, {
  required Widget? meta,
}) {
  final Message message = part.message;
  final Media media = message.file ?? const Media();
  if (media.kind.isFilm) {
    return FilmBox(
      message: message,
      films: scene.films,
      chat: scene.chat,
      pictures: scene.pictures,
      moving: part.moving,
      commands: part.commands,
    );
  }
  if (media.picture) {
    return PhotoBox(
      message: message,
      pictures: scene.pictures,
      moving: part.moving,
      commands: part.commands,
    );
  }
  if (media.song != null) {
    return SongRow(
      chat: scene.chat,
      message: message,
      music: scene.music,
      tone: scene.tone,
      meta: meta,
    );
  }
  return FileRow(
    leaving: message.isLeaving,
    name: fileName(AppLocalizations.of(context), message, peer: scene.peer),
    media: media,
    moving: part.moving,
    commands: part.commands,
    tone: scene.tone,
    meta: meta,
  );
}

/// Фото рядами: кожен ряд — на всю ширину, тож висоту йому дають самі картинки.
class _Photos extends StatelessWidget {
  const _Photos({required this.scene});

  static const double _gap = 2;

  /// Гнучкість цілими числами: дрібнішої частки на екрані не видно.
  static const double _parts = 1000;

  final MessageScene scene;

  @override
  Widget build(BuildContext context) {
    final List<AlbumPart> album = scene.album;
    final List<double> ratios = <double>[
      for (final AlbumPart part in album) photoPlace(part.message.file!).ratio,
    ];
    final List<Widget> rows = <Widget>[];
    double height = 0;
    int first = 0;
    for (final int count in albumRows(ratios)) {
      final double wide = ratios
          .skip(first)
          .take(count)
          .fold(0, (double sum, double ratio) => sum + ratio);
      height += 1 / wide;
      rows.add(
        Expanded(
          flex: (_parts / wide).round(),
          child: Row(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            spacing: _gap,
            children: <Widget>[
              for (int i = first; i < first + count; i++)
                Expanded(
                  flex: (_parts * ratios[i]).round(),
                  child: _Part(
                    part: album[i],
                    child: album[i].message.file!.kind.isFilm
                        ? FilmFace(
                            message: album[i].message,
                            films: scene.films,
                            chat: scene.chat,
                            pictures: scene.pictures,
                            moving: album[i].moving,
                            commands: album[i].commands,
                          )
                        : PhotoFace(
                            message: album[i].message,
                            pictures: scene.pictures,
                            moving: album[i].moving,
                            commands: album[i].commands,
                            // Місце — за словами відправника, і ряд заповнює їх усі.
                            fit: BoxFit.cover,
                          ),
                  ),
                ),
            ],
          ),
        ),
      );
      first += count;
    }
    return SizedBox(
      width: photoSide,
      child: AspectRatio(
        aspectRatio: 1 / height,
        child: Column(spacing: _gap, children: rows),
      ),
    );
  }
}

/// Одне з альбому: меню — саме про нього.
class _Part extends StatelessWidget {
  const _Part({required this.part, required this.child});

  final AlbumPart part;
  final Widget child;

  @override
  Widget build(BuildContext context) => GestureDetector(
    excludeFromSemantics: true,
    onSecondaryTapUp: (TapUpDetails tap) => part.onMenu(tap.globalPosition),
    onLongPressStart: (LongPressStartDetails press) =>
        part.onMenu(press.globalPosition),
    child: DecoratedBox(
      position: DecorationPosition.foreground,
      decoration: BoxDecoration(
        border: part.selected
            ? Border.all(
                color: Look.of(context).color(ColorRole.focus),
                width: 3,
              )
            : null,
      ),
      child: child,
    ),
  );
}
