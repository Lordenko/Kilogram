import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:material_ui/material_ui.dart';

import '../chats/chats.dart';
import '../chats/pictures.dart';
import '../core/core_client.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/screen_body.dart';
import 'chat_texts.dart';

/// Що можна зробити з медіа повідомлення просто в бульбашці.
typedef MediaCommands = ({
  VoidCallback open,
  VoidCallback retry,
  VoidCallback save,
  VoidCallback stop,
});

/// Довша сторона фото в чаті.
const double _photoSide = 360;
const double _photoMin = 120;

/// Ширина місця під фото і його співвідношення сторін. Лише зі слів повідомлення: місце, що
/// мінялося б разом із картинкою, зсувало б усю стрічку.
@visibleForTesting
({double width, double ratio}) photoPlace(Media media) {
  final int width = media.width;
  final int height = media.height;
  if (width <= 0 || height <= 0) {
    return (width: _photoSide, ratio: 4 / 3);
  }
  // Смужку чи нитку показуємо цілою, але в місці, у яке можна влучити.
  final double ratio = (width / height).clamp(0.5, 2.5);
  final double side = math
      .max(width, height)
      .clamp(_photoMin, _photoSide)
      .toDouble();
  return (width: ratio >= 1 ? side : side * ratio, ratio: ratio);
}

/// Найкраща з картинок, які вже є: велика ([full]), для чату або розмита мініатюра.
class MessagePicture extends StatelessWidget {
  const MessagePicture({
    required this.pictures,
    required this.id,
    this.full = false,
    super.key,
  });

  final Pictures pictures;
  final int id;
  final bool full;

  @override
  Widget build(BuildContext context) {
    final ui.Image? sharp =
        (full ? pictures[(id, PictureSize.full)] : null) ??
        pictures[(id, PictureSize.small)];
    if (sharp != null) {
      return RawImage(
        image: sharp,
        fit: BoxFit.contain,
        filterQuality: FilterQuality.medium,
      );
    }
    final ui.Image? tiny = pictures[(id, PictureSize.tiny)];
    if (tiny == null) {
      return const Center(child: Icon(Icons.photo_outlined));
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
    required this.id,
    required this.media,
    required this.pictures,
    required this.moving,
    required this.commands,
    super.key,
  });

  final int id;
  final Media media;
  final Pictures pictures;
  final FileMoving? moving;
  final MediaCommands commands;

  @override
  Widget build(BuildContext context) {
    final ({double width, double ratio}) place = photoPlace(media);
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 4),
      child: SizedBox(
        width: place.width,
        child: AspectRatio(
          aspectRatio: place.ratio,
          child: ListenableBuilder(
            listenable: pictures,
            builder: (BuildContext context, _) => _photo(context),
          ),
        ),
      ),
    );
  }

  Widget _photo(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final ColorScheme colors = Theme.of(context).colorScheme;
    final bool failed =
        pictures[(id, PictureSize.small)] == null &&
        pictures.troubleOf(id) != null;
    final VoidCallback onTap = failed ? commands.retry : commands.open;
    return Semantics(
      button: true,
      excludeSemantics: true,
      label: failed ? l10n.photoRetry : l10n.photoOpen,
      onTap: onTap,
      child: MouseRegion(
        cursor: SystemMouseCursors.click,
        child: GestureDetector(
          onTap: onTap,
          child: ClipRRect(
            borderRadius: BorderRadius.circular(8),
            child: ColoredBox(
              color: colors.surfaceContainerHighest,
              child: Stack(
                fit: StackFit.expand,
                children: <Widget>[
                  MessagePicture(pictures: pictures, id: id),
                  if (failed)
                    ColoredBox(
                      color: colors.surfaceContainerHighest.withAlpha(200),
                      // Довгий переклад чи великий шрифт місця не міняє.
                      child: FittedBox(
                        fit: BoxFit.scaleDown,
                        child: SizedBox(
                          width: _photoMin * 1.5,
                          child: Column(
                            mainAxisSize: MainAxisSize.min,
                            children: <Widget>[
                              const Icon(Icons.refresh),
                              Text(
                                l10n.photoRetry,
                                textAlign: TextAlign.center,
                              ),
                            ],
                          ),
                        ),
                      ),
                    ),
                  if (moving case final FileMoving moving)
                    Center(child: _Ring(moving.fraction)),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// Поступ поверх картинки: видно на будь-якій. Словами він — у підписі повідомлення.
class _Ring extends StatelessWidget {
  const _Ring(this.fraction);

  final double fraction;

  @override
  Widget build(BuildContext context) => DecoratedBox(
    decoration: const BoxDecoration(
      color: Colors.black54,
      shape: BoxShape.circle,
    ),
    child: Padding(
      padding: const EdgeInsets.all(8),
      child: CircularProgressIndicator(value: fraction, color: Colors.white),
    ),
  );
}

/// Файл у бульбашці: назва, розмір чи поступ, «зберегти» чи «зупинити». Висота від стану не
/// залежить.
class FileRow extends StatelessWidget {
  const FileRow({
    required this.id,
    required this.name,
    required this.media,
    required this.moving,
    required this.commands,
    super.key,
  });

  final int id;
  final String name;
  final Media media;
  final FileMoving? moving;
  final MediaCommands commands;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final TextTheme text = Theme.of(context).textTheme;
    final FileMoving? moving = this.moving;
    return Row(
      mainAxisSize: MainAxisSize.min,
      spacing: 8,
      children: <Widget>[
        const Icon(Icons.insert_drive_file_outlined),
        Flexible(
          child: ExcludeSemantics(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: <Widget>[
                Text(
                  name,
                  maxLines: 2,
                  overflow: TextOverflow.ellipsis,
                  style: text.bodyLarge,
                ),
                Text(
                  moving == null
                      ? sizeText(l10n, media.size)
                      : progressText(l10n, moving),
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: text.bodySmall,
                ),
              ],
            ),
          ),
        ),
        SizedBox.square(
          dimension: 48,
          child: FileButton(
            id: id,
            save: media.save,
            moving: moving,
            commands: commands,
          ),
        ),
      ],
    );
  }
}

/// «Зберегти», поки файл нікуди не йде, і «зупинити» з поступом довкола, поки йде.
class FileButton extends StatelessWidget {
  const FileButton({
    required this.id,
    required this.save,
    required this.moving,
    required this.commands,
    super.key,
  });

  final int id;
  final bool save;
  final FileMoving? moving;
  final MediaCommands commands;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    if (moving case final FileMoving moving) {
      return Stack(
        alignment: Alignment.center,
        children: <Widget>[
          ExcludeSemantics(
            child: CircularProgressIndicator(value: moving.fraction),
          ),
          // Своє в черзі прибирають разом із повідомленням, а не зупиняють.
          if (id > 0)
            IconButton(
              onPressed: commands.stop,
              tooltip: l10n.fileStop,
              icon: const Icon(Icons.close),
            ),
        ],
      );
    }
    return save
        ? IconButton(
            onPressed: commands.save,
            tooltip: l10n.fileSave,
            icon: const Icon(Icons.download_outlined),
          )
        : const SizedBox.shrink();
  }
}

/// Чим скінчилось із файлом: невдача чи «збережено».
class FileNotice extends StatelessWidget {
  const FileNotice({required this.trouble, super.key});

  /// Для [chat]; `null` — казати нема чого.
  static FileNotice? of(OpenChat chat) => chat.trouble == null && !chat.saved
      ? null
      : FileNotice(trouble: chat.trouble);

  /// `null` — збережено.
  final FileTrouble? trouble;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    return switch (trouble) {
      final FileTrouble trouble => ErrorNote(troubleText(l10n, trouble)),
      null => Semantics(
        liveRegion: true,
        child: Text(l10n.fileSaved, textAlign: TextAlign.center),
      ),
    };
  }
}
