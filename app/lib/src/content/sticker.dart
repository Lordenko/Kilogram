import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/widgets.dart';

import '../chats/pictures.dart';
import '../chats/stickers.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../l10n/generated/app_localizations.dart';
import '../screens/chat_texts.dart';
import 'scene.dart';

/// Стікер без бульбашки: рухомий малює `Texture`, нерухомий — картинка з мосту.
BubbleContent stickerContent(BuildContext context, MessageScene scene) {
  final Size size = stickerSize(scene.message.file!);
  return BubbleContent(
    block: SizedBox.fromSize(
      size: size,
      child: StickerFace(
        message: scene.message,
        pictures: scene.pictures,
        stickers: scene.stickers,
        onLoad: scene.commands.retry,
      ),
    ),
    edge: true,
    width: size.width,
    bare: true,
  );
}

/// Місце під стікер. Лише зі слів повідомлення, щоб стрічка не зсувалась, коли він прийде.
@visibleForTesting
Size stickerSize(Media media) {
  const double side = Stickers.side;
  if (media.width <= 0 || media.height <= 0) {
    return const Size.square(side);
  }
  final double ratio = (media.width / media.height).clamp(0.25, 4);
  return Size(math.min(side, side * ratio), math.min(side, side / ratio));
}

class StickerFace extends StatelessWidget {
  const StickerFace({
    required this.message,
    required this.pictures,
    required this.stickers,
    required this.onLoad,
    super.key,
  });

  final Message message;
  final Pictures pictures;
  final Stickers stickers;

  /// Забрати стікер, якого через вимкнене автозавантаження ще немає.
  final VoidCallback onLoad;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: Listenable.merge(<Listenable>[pictures, stickers]),
    builder: (BuildContext context, _) {
      final Widget face = _face();
      if (!_isOff) {
        // Що це стікер, каже саме повідомлення.
        return ExcludeSemantics(child: face);
      }
      return Semantics(
        button: true,
        excludeSemantics: true,
        label: AppLocalizations.of(context).stickerLoad,
        onTap: onLoad,
        child: MouseRegion(
          cursor: SystemMouseCursors.click,
          child: GestureDetector(
            behavior: HitTestBehavior.opaque,
            onTap: onLoad,
            child: face,
          ),
        ),
      );
    },
  );

  bool get _isOff =>
      stickers.troubleOf(message.id) == PlayTrouble.off ||
      pictures[(message.id, PictureSize.small)] == null &&
          !stickers.moves(message.id) &&
          pictures.troubleOf(message.id) == FileTrouble.off;

  Widget _face() {
    final int id = message.id;
    if (stickers.frameOf(id) case final StickerFrame frame) {
      return StickerFrameView(frame: frame);
    }
    final ui.Image? image =
        pictures[(id, PictureSize.small)] ?? pictures[(id, PictureSize.tiny)];
    return image == null
        ? _Words(message: message, trouble: stickers.troubleOf(id))
        : RawImage(image: image, filterQuality: FilterQuality.medium);
  }
}

/// Кадр стікера, який рухається.
class StickerFrameView extends StatelessWidget {
  const StickerFrameView({required this.frame, super.key});

  final StickerFrame frame;

  @override
  Widget build(BuildContext context) => RepaintBoundary(
    child: FittedBox(
      child: SizedBox(
        width: frame.width.toDouble(),
        height: frame.height.toDouble(),
        child: Texture(textureId: frame.texture),
      ),
    ),
  );
}

/// Доки стікера немає — його емодзі; без FFmpeg відеостікера не буде, і про це сказано.
class _Words extends StatelessWidget {
  const _Words({required this.message, required this.trouble});

  final Message message;
  final PlayTrouble? trouble;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    final String emoji = message.detail;
    return Center(
      child: Column(
        mainAxisSize: MainAxisSize.min,
        spacing: 8,
        children: <Widget>[
          SizedBox.square(
            dimension: Stickers.side / 3,
            child: FittedBox(
              child: Text(
                emoji.isEmpty ? l10n.contentSticker : emoji,
                style: look.text(TextRole.message, ColorRole.serviceFg),
              ),
            ),
          ),
          if (trouble == PlayTrouble.noDecoder)
            Flexible(
              child: DecoratedBox(
                decoration: BoxDecoration(
                  color: look.color(ColorRole.serviceBg),
                  borderRadius: BorderRadius.circular(
                    look.metric(Metric.chatServiceRadius),
                  ),
                ),
                child: Padding(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 10,
                    vertical: 4,
                  ),
                  child: Text(
                    playTroubleText(l10n, PlayTrouble.noDecoder),
                    textAlign: TextAlign.center,
                    style: look.text(TextRole.service, ColorRole.serviceFg),
                  ),
                ),
              ),
            ),
        ],
      ),
    );
  }
}
