import 'package:material_ui/material_ui.dart';

import '../chats/attachment.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/app_icon.dart';
import '../design/parts/icon_action.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/countdown.dart' show durationText;
import '../widgets/screen_body.dart';
import 'chat_texts.dart';

/// Вибрані файли над полем: що це, як їх надіслати й скільки вже пройшло.
class AttachPanel extends StatelessWidget {
  const AttachPanel({
    required this.attachment,
    required this.file,
    required this.kind,
    required this.timer,
    required this.tooLong,
    required this.onChanged,
    super.key,
  });

  static const double _preview = 72;

  /// Фото й відео з таймером, не довшим за цей, — одноразові.
  static const int _shortTimer = 60;

  final Attachment attachment;

  /// Перший із вибраних.
  final FilePicked file;

  /// З ким чат: одноразове — лише людині.
  final ChatKind kind;

  /// Таймер секретного чату, секунд; 0 — немає.
  final int timer;

  /// Текст у полі не вліз би в підпис.
  final bool tooLong;

  /// Вибір зроблено: фокус — назад у поле, щоб Enter надсилав.
  final VoidCallback onChanged;

  bool get _many => file.count > 1;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    final TextStyle small = look.text(TextRole.small, ColorRole.windowSubFg);
    final FileMoving? moving = attachment.moving;
    final String name = _many ? l10n.attachCount(file.count) : file.name;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: 8,
      children: <Widget>[
        if (_many)
          SizedBox(
            height: _preview,
            child: ListView.separated(
              scrollDirection: Axis.horizontal,
              itemCount: attachment.files.length,
              separatorBuilder: (_, _) => const SizedBox(width: 8),
              itemBuilder: (_, int index) =>
                  _face(l10n, look, attachment.files[index]),
            ),
          ),
        Row(
          spacing: 8,
          children: <Widget>[
            if (!_many) _face(l10n, look, attachment.files.first),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: <Widget>[
                  Text(
                    name,
                    maxLines: 2,
                    overflow: TextOverflow.ellipsis,
                    style: look.text(TextRole.body, ColorRole.windowBoldFg),
                  ),
                  Text(
                    attachment.isChecking
                        ? l10n.chatLoading
                        : moving == null
                        ? _what(l10n)
                        : progressText(l10n, moving),
                    style: small,
                  ),
                ],
              ),
            ),
            IconAction(
              icon: AppIcon.close,
              tip: _many ? l10n.attachRemoveAll : l10n.attachRemove,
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
                ? name
                : l10n.fileSending(progressText(l10n, moving)),
          )
        else if (attachment.hasPhotos)
          _choices(l10n),
        if (!attachment.isSending && attachment.once != null) _limits(l10n),
        // Інваріант 15: сказати до надсилання, а не після.
        if (attachment.once != null)
          Text(l10n.attachOneTimeNote, style: small)
        // Решта застосунків показали б таке одноразовим, тож ядро шле його файлом.
        else if (attachment.hasPhotos &&
            attachment.asPhoto &&
            timer > 0 &&
            timer <= _shortTimer)
          Text(l10n.attachShortTimerNote, style: small)
        // Фото ми перекодовуємо без метаданих, а файл іде байт у байт.
        else if (attachment.asIs case final int count when count > 0)
          Text(
            _many ? l10n.attachAsIsNote(count) : l10n.attachPhotoAsFileNote,
            style: small,
          ),
        if (tooLong) ErrorNote(l10n.attachCaptionTooLong(captionMax)),
      ],
    );
  }

  /// Скільки важить, а відео — ще й скільки триває.
  String _what(AppLocalizations l10n) {
    final String size = sizeText(l10n, attachment.size);
    return !_many && attachment.files.first.isVideo
        ? '${durationText(file.length)} · $size'
        : size;
  }

  /// Мініатюра фото чи іконка файла.
  Widget _face(AppLocalizations l10n, Look look, PickedFile picked) =>
      SizedBox.square(
        dimension: _preview,
        child: picked.preview == null
            ? Tooltip(
                message: picked.file.name,
                child: Center(
                  child: AppIconView(
                    AppIcon.file,
                    color: look.color(ColorRole.composerIcon),
                  ),
                ),
              )
            : Semantics(
                image: true,
                label: picked.isVideo ? l10n.contentVideo : l10n.contentPhoto,
                child: RawImage(
                  image: picked.preview,
                  fit: BoxFit.contain,
                  filterQuality: FilterQuality.medium,
                ),
              ),
      );

  /// Ряд, що переноситься: у малому вікні з великим шрифтом інше не влізло б.
  Widget _choices(AppLocalizations l10n) => Wrap(
    spacing: 8,
    runSpacing: 8,
    children: <Widget>[
      for (final (bool photo, String label) in <(bool, String)>[
        (
          true,
          attachment.isMixed
              ? l10n.attachPhotosAndVideos
              : attachment.onlyVideos
              ? l10n.contentVideo
              : l10n.contentPhoto,
        ),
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
      if (attachment.canOnce && kind == ChatKind.person)
        FilterChip(
          label: Text(l10n.attachOneTime),
          selected: attachment.once != null,
          onSelected: (bool once) {
            attachment.once = once ? OnceLimit.view : null;
            onChanged();
          },
        ),
    ],
  );

  /// Скільки одноразове буде на екрані співрозмовника.
  Widget _limits(AppLocalizations l10n) => Semantics(
    container: true,
    explicitChildNodes: true,
    label: l10n.attachOnceLimit,
    child: Wrap(
      spacing: 8,
      runSpacing: 8,
      children: <Widget>[
        for (final OnceLimit limit in OnceLimit.values)
          ChoiceChip(
            label: Text(
              limit == OnceLimit.view
                  ? l10n.attachOnceView
                  : l10n.durationSeconds(limit.seconds),
            ),
            selected: attachment.once == limit,
            onSelected: (_) {
              attachment.once = limit;
              onChanged();
            },
          ),
      ],
    ),
  );
}
