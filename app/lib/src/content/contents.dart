import 'package:flutter/widgets.dart';

import '../core/core_client.dart';
import 'album.dart';
import 'file.dart';
import 'film.dart';
import 'forwarded.dart';
import 'once.dart';
import 'photo.dart';
import 'plain.dart';
import 'poll.dart';
import 'reactions.dart';
import 'scene.dart';
import 'song.dart';
import 'sticker.dart';
import 'things.dart';
import 'voice.dart';

typedef ContentBuilder = BubbleContent Function(
  BuildContext context,
  MessageScene scene,
);

/// Вид вмісту → чим його показати (`ARCHITECTURE.md` §9.3). Свій вид — рядок тут і файл поруч;
/// автора, цитату, час, стан і саму бульбашку малює рендерер.
///
/// Чого немає в переліку, показуємо фото чи файлом, якщо ядро дало медіа, інакше — назвою.
const Map<Content, ContentBuilder> _contents = <Content, ContentBuilder>{
  Content.text: linkedContent,
  Content.location: placeContent,
  Content.contact: contactContent,
  Content.oneTime: onceContent,
  Content.poll: pollContent,
};

BubbleContent contentOf(BuildContext context, MessageScene scene) {
  if (scene.album.isNotEmpty) {
    return albumContent(context, scene);
  }
  final Media? file = scene.message.file;
  final ContentBuilder build =
      _contents[scene.message.content] ??
      switch (file) {
        null => namedContent,
        Media(picture: true) => photoContent,
        Media(voice: Voice()) => voiceContent,
        Media(song: int()) => songContent,
        Media(isSticker: true) => stickerContent,
        Media(kind: MediaKind.round) => roundContent,
        Media(kind: MediaKind.video || MediaKind.gif) => filmContent,
        _ => fileContent,
      };
  return build(context, scene);
}

/// Звідки переслано й через якого бота: над вмістом; `null` — нізвідки.
Widget? forwardedOf(BuildContext context, MessageScene scene) =>
    _stacked(forwardedFrom(context, scene), viaRow(context, scene));

/// Реакції й коментарі під вмістом; `null` — їх немає.
Widget? reactionsOf(BuildContext context, MessageScene scene) =>
    _stacked(reactionRow(context, scene), commentsRow(context, scene));

Widget? _stacked(Widget? top, Widget? bottom) => top == null || bottom == null
    ? top ?? bottom
    : Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        mainAxisSize: MainAxisSize.min,
        children: <Widget>[top, bottom],
      );
