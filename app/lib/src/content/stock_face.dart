import 'dart:ui' as ui;

import 'package:flutter/widgets.dart';

import '../chats/films.dart';
import '../chats/library.dart';
import '../chats/pictures.dart';
import '../chats/stickers.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/app_icon.dart';
import 'emoji.dart';
import 'film.dart';
import 'sticker.dart';

/// Стікер, GIF чи власне емодзі в панелі. Рухається, лише поки на нього вказують.
class StockFace extends StatefulWidget {
  const StockFace({
    required this.library,
    required this.doc,
    required this.side,
    super.key,
  });

  final Library library;
  final StockDoc doc;
  final double side;

  @override
  State<StockFace> createState() => _StockFaceState();
}

class _StockFaceState extends State<StockFace> {
  @override
  void initState() {
    super.initState();
    widget.library.hold(widget.doc.id);
  }

  @override
  void didUpdateWidget(StockFace old) {
    super.didUpdateWidget(old);
    if (old.doc.id != widget.doc.id) {
      widget.library
        ..hold(widget.doc.id)
        ..release(old.doc.id);
    }
  }

  @override
  void dispose() {
    widget.library.release(widget.doc.id);
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final Library library = widget.library;
    final StockDoc doc = widget.doc;
    final Look look = Look.of(context);
    if (doc.tint) {
      return EmojiFace(
        doc.id,
        text: doc.emoji,
        style: look.text(TextRole.message, ColorRole.composerFg),
        side: widget.side,
      );
    }
    return ExcludeSemantics(
      child: SizedBox.square(
        dimension: widget.side,
        child: ListenableBuilder(
          listenable: Listenable.merge(<Listenable>[
            library.pictures,
            library.stickers,
            library.films,
          ]),
          builder: (BuildContext context, _) => Stack(
            fit: StackFit.expand,
            children: <Widget>[
              _picture(look, library, doc),
              if (library.waits(doc.id))
                Align(
                  alignment: Alignment.bottomRight,
                  child: AppIconView(
                    AppIcon.download,
                    size: 14,
                    color: look.color(ColorRole.composerIcon),
                  ),
                ),
            ],
          ),
        ),
      ),
    );
  }

  Widget _picture(Look look, Library library, StockDoc doc) {
    if (library.stickers.frameOf(doc.id) case final StickerFrame frame) {
      return StickerFrameView(frame: frame);
    }
    if (library.films.of(libraryChat, doc.id)?.frame
        case final FilmFrame frame) {
      return FilmFrameView(frame: frame, fit: BoxFit.cover);
    }
    final Pictures pictures = library.pictures;
    final ui.Image? image =
        pictures[(doc.id, PictureSize.small)] ??
        pictures[(doc.id, PictureSize.tiny)];
    if (image != null) {
      return RawImage(
        image: image,
        fit: doc.media.kind == MediaKind.gif ? BoxFit.cover : BoxFit.contain,
        filterQuality: FilterQuality.medium,
      );
    }
    return Center(
      // Мініатюри в GIF може не бути, а порожнє місце людина не помітила б.
      child: doc.media.kind == MediaKind.gif
          ? AppIconView(AppIcon.gif, color: look.color(ColorRole.composerIcon))
          : Text(
              doc.emoji,
              maxLines: 1,
              style: look.text(TextRole.title, ColorRole.composerFg),
            ),
    );
  }
}
