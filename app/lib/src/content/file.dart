import 'package:material_ui/material_ui.dart';

import '../chats/chats.dart';
import '../chats/marks.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/app_icon.dart';
import '../l10n/generated/app_localizations.dart';
import '../screens/chat_texts.dart';
import '../widgets/meta_text.dart';
import '../widgets/screen_body.dart';
import 'scene.dart';

/// Файл і медіа, які поки лише зберігаємо.
BubbleContent fileContent(BuildContext context, MessageScene scene) {
  final Message message = scene.message;
  final Marked caption = markedCaption(message);
  return BubbleContent(
    block: ExcludeFocus(
      child: FileRow(
        leaving: message.isLeaving,
        name: fileName(AppLocalizations.of(context), message, peer: scene.peer),
        media: message.file!,
        moving: scene.moving,
        commands: scene.commands,
        tone: scene.tone,
        meta: caption.isEmpty ? scene.meta : null,
      ),
    ),
    text: caption,
    hasMeta: caption.isEmpty,
  );
}

/// Ім'я файла, а немає його — що це таке.
String fileName(
  AppLocalizations l10n,
  Message message, {
  required String peer,
}) => message.content == Content.file && message.detail.isNotEmpty
    ? message.detail
    : messageText(l10n, message, peer: peer);

/// Файл у бульбашці: кругла кнопка «зберегти» чи «зупинити», назва, розмір чи поступ. Висота від
/// стану не залежить.
class FileRow extends StatelessWidget {
  const FileRow({
    required this.leaving,
    required this.name,
    required this.media,
    required this.moving,
    required this.commands,
    this.tone = const Tone(),
    this.meta,
    super.key,
  });

  final bool leaving;
  final String name;
  final Media media;
  final FileMoving? moving;
  final MediaCommands commands;
  final Tone tone;

  /// Час і стан — у рядку розміру; `null` — вони під підписом.
  final Widget? meta;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    final FileMoving? moving = this.moving;
    final Widget status = Text(
      moving == null ? sizeText(l10n, media.size) : progressText(l10n, moving),
      maxLines: 1,
      overflow: TextOverflow.ellipsis,
      style: look.text(TextRole.body, ColorRole.bubbleDate, tone),
    );
    return Row(
      mainAxisSize: MainAxisSize.min,
      spacing: 12,
      children: <Widget>[
        FileButton(
          leaving: leaving,
          save: media.save,
          moving: moving,
          commands: commands,
          tone: tone,
        ),
        Flexible(
          child: ExcludeSemantics(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              spacing: 2,
              children: <Widget>[
                Text(
                  name,
                  maxLines: 2,
                  overflow: TextOverflow.ellipsis,
                  style: look.text(TextRole.author, ColorRole.bubbleText, tone),
                ),
                if (meta case final Widget meta)
                  MetaText(body: status, meta: meta)
                else
                  status,
              ],
            ),
          ),
        ),
      ],
    );
  }
}

/// Кругла кнопка файла: «зберегти», поки він нікуди не йде, і «зупинити» з поступом довкола, поки
/// йде.
class FileButton extends StatelessWidget {
  const FileButton({
    required this.leaving,
    required this.save,
    required this.moving,
    required this.commands,
    this.tone = const Tone(),
    super.key,
  });

  static const double _size = 44;

  /// Іде від нас: таке прибирають разом із повідомленням, а не зупиняють.
  final bool leaving;
  final bool save;
  final FileMoving? moving;
  final MediaCommands commands;
  final Tone tone;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    final Color fg = look.color(ColorRole.bubbleFileFg, tone);
    final FileMoving? moving = this.moving;
    final (AppIcon icon, String tip, VoidCallback run)? action = moving != null
        ? leaving
              ? null
              : (AppIcon.fileCancel, l10n.fileStop, commands.stop)
        : save
        ? (AppIcon.fileDownload, l10n.fileSave, commands.save)
        : null;
    return SizedBox.square(
      dimension: _size,
      child: DecoratedBox(
        decoration: BoxDecoration(
          color: look.color(ColorRole.bubbleFileBg, tone),
          shape: BoxShape.circle,
        ),
        child: Stack(
          alignment: Alignment.center,
          children: <Widget>[
            if (moving != null)
              Positioned.fill(
                child: ExcludeSemantics(
                  child: Padding(
                    padding: const EdgeInsets.all(3),
                    child: CircularProgressIndicator(
                      value: moving.fraction,
                      strokeWidth: 3,
                      color: fg,
                    ),
                  ),
                ),
              ),
            if (action case (
              final AppIcon icon,
              final String tip,
              final VoidCallback run,
            ))
              IconButton(
                onPressed: run,
                tooltip: tip,
                padding: EdgeInsets.zero,
                icon: AppIconView(icon, color: fg),
              )
            else if (moving == null)
              AppIconView(AppIcon.file, color: fg),
          ],
        ),
      ),
    );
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
        child: Text(
          l10n.fileSaved,
          textAlign: TextAlign.center,
          style: Look.of(context).text(TextRole.body, ColorRole.goodFg),
        ),
      ),
    };
  }
}
