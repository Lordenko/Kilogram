import 'package:material_ui/material_ui.dart';

import '../chats/chats.dart';
import '../chats/pictures.dart';
import '../content/file.dart';
import '../content/photo.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/parts/app_icon.dart';
import '../l10n/generated/app_localizations.dart';
import '../motion/photo_zoom.dart';
import '../widgets/window_layer.dart';
import 'film_view.dart';

/// Фото чи відео з чату на все вікно; поки жодного не розгорнуто — нічого.
class PhotoView extends StatelessWidget {
  const PhotoView({required this.chat, super.key});

  static const double _maxScale = 8;

  final OpenChat chat;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: Listenable.merge(<Listenable>[chat, chat.pictures]),
    builder: (BuildContext context, _) {
      final Message? message = chat.viewed;
      if (message case Message(
        file: Media(kind: MediaKind.video || MediaKind.gif),
      )) {
        return FilmLayer(chat: chat, message: message);
      }
      final Media? media = message?.file;
      return PhotoZoom(
        pictures: chat.pictures,
        id: message?.id,
        ratio: media == null ? 1 : photoPlace(media).ratio,
        // Стерте, поки на нього дивились, зникає одразу, а секретне — завжди.
        leaves: (int id) =>
            chat.kind != ChatKind.secret && chat.window[id] != null,
        builder: (BuildContext context, Widget Function(Widget) fly) =>
            _layer(context, message!, fly),
      );
    },
  );

  Widget _layer(
    BuildContext context,
    Message message,
    Widget Function(Widget picture) fly,
  ) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Pictures pictures = chat.pictures;
    final int id = message.id;
    final FileMoving? moving = chat.movingOf(id);
    final bool ready = pictures[(id, PictureSize.full)] != null;
    return WindowLayer(
      label: l10n.contentPhoto,
      closeLabel: l10n.actionClose,
      onClose: chat.closePhoto,
      note: FileNotice.of(chat),
      buttons: <Widget>[
        FileButton(
          leaving: message.isLeaving,
          save: message.file?.save ?? false,
          moving: moving,
          commands: chat.commandsFor(message),
        ),
      ],
      child: Stack(
        fit: StackFit.expand,
        children: <Widget>[
          fly(
            InteractiveViewer(
              maxScale: _maxScale,
              child: SizedBox.expand(
                child: MessagePicture(pictures: pictures, id: id, full: true),
              ),
            ),
          ),
          if (!ready)
            Center(
              child: pictures.troubleOf(id) == null
                  ? CircularProgressIndicator(semanticsLabel: l10n.photoLoading)
                  : FilledButton.tonalIcon(
                      onPressed: () => pictures.retry(id),
                      icon: const AppIconView(AppIcon.restart),
                      label: Text(l10n.photoRetry),
                    ),
            ),
        ],
      ),
    );
  }
}
