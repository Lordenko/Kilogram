import 'package:material_ui/material_ui.dart';

import '../chats/attachment.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/app_icon.dart';
import '../design/parts/icon_action.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/screen_body.dart';
import 'chat_texts.dart';

/// Вибраний файл над полем: що це, як його надіслати й скільки вже пройшло.
class AttachPanel extends StatelessWidget {
  const AttachPanel({
    required this.attachment,
    required this.file,
    required this.kind,
    required this.tooLong,
    required this.onChanged,
    super.key,
  });

  static const double _preview = 72;

  final Attachment attachment;
  final FilePicked file;

  /// З ким чат: одноразове — лише людині.
  final ChatKind kind;

  /// Текст у полі не вліз би в підпис.
  final bool tooLong;

  /// Вибір зроблено: фокус — назад у поле, щоб Enter надсилав.
  final VoidCallback onChanged;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    final TextStyle small = look.text(TextRole.small, ColorRole.windowSubFg);
    final FileMoving? moving = attachment.moving;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: 8,
      children: <Widget>[
        Row(
          spacing: 8,
          children: <Widget>[
            SizedBox.square(
              dimension: _preview,
              child: attachment.preview == null
                  ? Center(
                      child: AppIconView(
                        AppIcon.file,
                        color: look.color(ColorRole.composerIcon),
                      ),
                    )
                  : Semantics(
                      image: true,
                      label: l10n.contentPhoto,
                      child: RawImage(
                        image: attachment.preview,
                        fit: BoxFit.contain,
                        filterQuality: FilterQuality.medium,
                      ),
                    ),
            ),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: <Widget>[
                  Text(
                    file.name,
                    maxLines: 2,
                    overflow: TextOverflow.ellipsis,
                    style: look.text(TextRole.body, ColorRole.windowBoldFg),
                  ),
                  Text(
                    attachment.isChecking
                        ? l10n.chatLoading
                        : moving == null
                        ? sizeText(l10n, file.size)
                        : progressText(l10n, moving),
                    style: small,
                  ),
                ],
              ),
            ),
            IconAction(
              icon: AppIcon.close,
              tip: l10n.attachRemove,
              onPressed: () {
                attachment.cancel();
                onChanged();
              },
            ),
          ],
        ),
        if (attachment.isSending)
          LinearProgressIndicator(
            value: moving?.fraction,
            semanticsLabel: moving == null
                ? file.name
                : l10n.fileSending(progressText(l10n, moving)),
          )
        else if (attachment.preview != null)
          _choices(l10n),
        // Інваріант 15: сказати до надсилання, а не після.
        if (attachment.once)
          Text(l10n.attachOneTimeNote, style: small)
        // Фото ми перекодовуємо без метаданих, а файл іде байт у байт.
        else if (attachment.preview != null && !attachment.asPhoto)
          Text(l10n.attachPhotoAsFileNote, style: small),
        if (tooLong) ErrorNote(l10n.attachCaptionTooLong(captionMax)),
      ],
    );
  }

  /// Ряд, що переноситься: у малому вікні з великим шрифтом інше не влізло б.
  Widget _choices(AppLocalizations l10n) => Wrap(
    spacing: 8,
    runSpacing: 8,
    children: <Widget>[
      for (final (bool photo, String label) in <(bool, String)>[
        (true, l10n.contentPhoto),
        (false, l10n.contentFile),
      ])
        ChoiceChip(
          label: Text(label),
          selected: attachment.asPhoto == photo,
          onSelected: (_) {
            attachment.asPhoto = photo;
            onChanged();
          },
        ),
      if (attachment.asPhoto && kind == ChatKind.person)
        FilterChip(
          label: Text(l10n.attachOneTime),
          selected: attachment.once,
          onSelected: (bool once) {
            attachment.once = once;
            onChanged();
          },
        ),
    ],
  );
}
