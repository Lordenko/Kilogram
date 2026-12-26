import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:material_ui/material_ui.dart';

import '../chats/marks.dart';
import '../chats/pictures.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/app_icon.dart';
import '../l10n/generated/app_localizations.dart';
import '../motion/activity.dart';
import '../motion/photo_zoom.dart';
import '../screens/chat_texts.dart';
import 'scene.dart';
import 'veil.dart';

/// Фото від краю до краю, підпис під ним.
BubbleContent photoContent(BuildContext context, MessageScene scene) {
  final Marked caption = markedCaption(scene.message);
  final Media media = scene.message.file!;
  return BubbleContent(
    // Кнопки тут — для миші й зчитувача екрана: за Tab довелося б обходити кожне повідомлення.
    block: ExcludeFocus(
      child: PhotoBox(
        message: scene.message,
        minWidth: caption.isEmpty ? 0 : captionMin,
        pictures: scene.pictures,
        moving: scene.moving,
        commands: scene.commands,
      ),
    ),
    text: caption,
    edge: true,
    width: math.max(photoPlace(media).width, captionMin),
  );
}

/// Вужчим за це стовпчик підпису читати незручно.
const double captionMin = 200;

const double _photoMin = 120;

/// Ширина місця під фото і його співвідношення сторін. Лише зі слів повідомлення: місце, що
/// мінялося б разом із картинкою, зсувало б усю стрічку.
({double width, double ratio}) photoPlace(Media media) {
  final int width = media.width;
  final int height = media.height;
  if (width <= 0 || height <= 0) {
    return (width: photoSide, ratio: 4 / 3);
  }
  // Смужку чи нитку показуємо цілою, але в місці, у яке можна влучити.
  final double ratio = (width / height).clamp(0.5, 2.5);
  final double side = math
      .max(width, height)
      .clamp(_photoMin, photoSide)
      .toDouble();
  return (width: ratio >= 1 ? side : side * ratio, ratio: ratio);
}

/// Найкраща з картинок, які вже є: велика ([full]), для чату або розмита мініатюра.
class MessagePicture extends StatelessWidget {
  const MessagePicture({
    required this.pictures,
    required this.id,
    this.full = false,
    this.fit = BoxFit.contain,
    super.key,
  });

  final Pictures pictures;
  final int id;
  final bool full;
  final BoxFit fit;

  @override
  Widget build(BuildContext context) {
    final ui.Image? sharp =
        (full ? pictures[(id, PictureSize.full)] : null) ??
        pictures[(id, PictureSize.small)];
    if (sharp != null) {
      return RawImage(
        image: sharp,
        fit: fit,
        filterQuality: FilterQuality.medium,
      );
    }
    final ui.Image? tiny = pictures[(id, PictureSize.tiny)];
    if (tiny == null) {
      return const Center(child: AppIconView(AppIcon.image));
    }
    return ClipRect(
      child: ImageFiltered(
        imageFilter: ui.ImageFilter.blur(
          sigmaX: 8,
          sigmaY: 8,
          tileMode: TileMode.clamp,
        ),
        child: RawImage(
          image: tiny,
          fit: full ? BoxFit.contain : BoxFit.cover,
          filterQuality: FilterQuality.medium,
        ),
      ),
    );
  }
}

/// Фото в бульбашці.
class PhotoBox extends StatelessWidget {
  const PhotoBox({
    required this.message,
    required this.pictures,
    required this.moving,
    required this.commands,
    this.minWidth = 0,
    super.key,
  });

  final Message message;

  /// Вужче фото лишає поля по боках.
  final double minWidth;
  final Pictures pictures;
  final FileMoving? moving;
  final MediaCommands commands;

  @override
  Widget build(BuildContext context) {
    final ({double width, double ratio}) place = photoPlace(message.file!);
    final double width = math.max(place.width, minWidth);
    return SizedBox(
      width: width,
      child: AspectRatio(
        aspectRatio: width * place.ratio / place.width,
        child: PhotoSpot(
          pictures: pictures,
          id: message.id,
          child: PhotoFace(
            message: message,
            pictures: pictures,
            moving: moving,
            commands: commands,
          ),
        ),
      ),
    );
  }
}

/// Саме фото, яким би не було місце під нього: картинка, поступ, «ще раз».
class PhotoFace extends StatelessWidget {
  const PhotoFace({
    required this.message,
    required this.pictures,
    required this.moving,
    required this.commands,
    this.fit = BoxFit.contain,
    super.key,
  });

  final Message message;
  final Pictures pictures;
  final FileMoving? moving;
  final MediaCommands commands;
  final BoxFit fit;

  @override
  Widget build(BuildContext context) => SpoilerVeil(
    message: message,
    pictures: pictures,
    child: ListenableBuilder(
      listenable: pictures,
      builder: (BuildContext context, _) => _photo(context),
    ),
  );

  Widget _photo(BuildContext context) {
    final int id = message.id;
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Color back = Look.of(context).color(ColorRole.windowBgOver);
    final FileTrouble? trouble = pictures[(id, PictureSize.small)] == null
        ? pictures.troubleOf(id)
        : null;
    final bool failed = trouble != null;
    // Вимкнене автозавантаження — не помилка.
    final String again = trouble == FileTrouble.off
        ? l10n.photoLoad
        : l10n.photoRetry;
    final VoidCallback onTap = failed ? commands.retry : commands.open;
    return Semantics(
      button: true,
      excludeSemantics: true,
      label: failed ? again : l10n.photoOpen,
      onTap: onTap,
      child: MouseRegion(
        cursor: SystemMouseCursors.click,
        child: GestureDetector(
          onTap: onTap,
          child: ColoredBox(
            color: back,
            child: Stack(
              fit: StackFit.expand,
              children: <Widget>[
                MessagePicture(pictures: pictures, id: id, fit: fit),
                if (failed)
                  ColoredBox(
                    color: back.withAlpha(200),
                    // Довгий переклад чи великий шрифт місця не міняє.
                    child: FittedBox(
                      fit: BoxFit.scaleDown,
                      child: SizedBox(
                        width: _photoMin * 1.5,
                        child: Column(
                          mainAxisSize: MainAxisSize.min,
                          children: <Widget>[
                            const AppIconView(AppIcon.fileDownload),
                            Text(again, textAlign: TextAlign.center),
                          ],
                        ),
                      ),
                    ),
                  ),
                if (moving case final FileMoving moving)
                  Center(child: MovingRing(moving.fraction)),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// Поступ поверх картинки: видно на будь-якій. Словами він — у підписі повідомлення.
class MovingRing extends StatelessWidget {
  const MovingRing(this.fraction, {super.key});

  /// `null` — скільки лишилось, невідомо.
  final double? fraction;

  @override
  Widget build(BuildContext context) {
    final Look look = Look.of(context);
    return DecoratedBox(
      decoration: BoxDecoration(
        color: look.color(ColorRole.mediaBg),
        shape: BoxShape.circle,
      ),
      child: Padding(
        padding: const EdgeInsets.all(4),
        child: SmoothFraction(
          fraction,
          builder: (_, double? now) => CircularProgressIndicator(
            value: now,
            strokeWidth: 3,
            color: look.color(ColorRole.mediaFg),
          ),
        ),
      ),
    );
  }
}
