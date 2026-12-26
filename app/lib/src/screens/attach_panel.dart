import 'package:material_ui/material_ui.dart';

import '../chats/attachment.dart';
import '../chats/chats.dart';
import '../core/core_client.dart';
import '../design/generated.dart';
import '../design/look.dart';
import '../design/parts/app_icon.dart';
import '../design/parts/icon_action.dart';
import '../l10n/generated/app_localizations.dart';
import '../widgets/countdown.dart' show durationText;
import '../widgets/message_field.dart';
import '../widgets/screen_body.dart';
import 'chat_texts.dart';

/// Вибрані файли над полем: що це, як їх надіслати й скільки вже пройшло.
class AttachPanel extends StatefulWidget {
  const AttachPanel({
    required this.attachment,
    required this.file,
    required this.kind,
    required this.timer,
    required this.tooLong,
    required this.noPlace,
    required this.onChanged,
    required this.onSend,
    super.key,
  });

  final Attachment attachment;

  /// Перший із вибраних.
  final FilePicked file;

  /// З ким чат: одноразове — лише людині, а в секретному чаті ні спойлера, ні HD не обіцяємо.
  final ChatKind kind;

  /// Таймер секретного чату, секунд; 0 — немає.
  final int timer;

  /// Текст у полі не вліз би в підпис.
  final bool tooLong;

  /// Текст у полі нема чому підписати: свій підпис має кожен файл.
  final bool noPlace;

  /// Вибір зроблено: фокус — назад у поле, щоб Enter надсилав.
  final VoidCallback onChanged;

  /// Enter у підписі одного з файлів.
  final VoidCallback onSend;

  @override
  State<AttachPanel> createState() => _AttachPanelState();
}

class _AttachPanelState extends State<AttachPanel> {
  static const double _preview = 72;

  /// Фото й відео з таймером, не довшим за цей, — одноразові.
  static const int _shortTimer = 60;

  final MessageController _caption = MessageController();
  final FocusNode _captionFocus = FocusNode();

  /// Кому зараз пишуть підпис; `null` — нікому, підпис спільний.
  PickedFile? _chosen;

  Attachment get _attachment => widget.attachment;
  bool get _many => widget.file.count > 1;

  @override
  void dispose() {
    _caption.dispose();
    _captionFocus.dispose();
    super.dispose();
  }

  void _choose(PickedFile file) {
    if (identical(file, _chosen)) {
      setState(() => _chosen = null);
      widget.onChanged();
      return;
    }
    _caption.value = file.caption;
    setState(() => _chosen = file);
    _captionFocus.requestFocus();
  }

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final Look look = Look.of(context);
    final TextStyle small = look.text(TextRole.small, ColorRole.windowSubFg);
    final FileMoving? moving = _attachment.moving;
    final String name = _many
        ? l10n.attachCount(widget.file.count)
        : widget.file.name;
    if (!_attachment.files.contains(_chosen)) {
      _chosen = null;
    }
    final bool idle = !_attachment.isSending;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: 8,
      children: <Widget>[
        if (_many)
          SizedBox(
            height: _preview,
            child: ListView.separated(
              scrollDirection: Axis.horizontal,
              itemCount: _attachment.files.length,
              separatorBuilder: (_, _) => const SizedBox(width: 8),
              itemBuilder: (_, int index) =>
                  _tile(l10n, look, _attachment.files[index], idle: idle),
            ),
          ),
        if (_chosen case final PickedFile chosen when idle)
          MessageField(
            controller: _caption,
            focusNode: _captionFocus,
            label: l10n.attachCaptionOf(chosen.file.place + 1),
            canMark: widget.kind != ChatKind.secret,
            maxLength: captionMax,
            onChanged: () => _attachment.describe(chosen, _caption.value),
            onSubmitted: widget.onSend,
          ),
        Row(
          spacing: 8,
          children: <Widget>[
            if (!_many) _face(l10n, look, _attachment.files.first),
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
                    _attachment.isChecking
                        ? l10n.chatLoading
                        : moving == null
                        ? _what(l10n)
                        : progressText(l10n, moving),
                    style: small,
                  ),
                  if (_many && idle && _chosen == null)
                    Text(l10n.attachCaptionHint, style: small),
                ],
              ),
            ),
            if (_edited case final PickedFile file when idle)
              IconAction(
                icon: AppIcon.edit,
                tip: switch ((file.isVideo, _many)) {
                  (false, false) => l10n.attachEdit,
                  (false, true) => l10n.attachEditOf(file.file.place + 1),
                  (true, false) => l10n.attachTrim,
                  (true, true) => l10n.attachTrimOf(file.file.place + 1),
                },
                onPressed: _attachment.isReady
                    ? () => _attachment.openEditor(file)
                    : null,
              ),
            IconAction(
              icon: AppIcon.close,
              tip: _many ? l10n.attachRemoveAll : l10n.attachRemove,
              onPressed: () {
                _attachment.cancel();
                widget.onChanged();
              },
            ),
          ],
        ),
        if (!idle)
          LinearProgressIndicator(
            value: moving?.fraction,
            semanticsLabel: moving == null
                ? name
                : l10n.fileSending(progressText(l10n, moving)),
          )
        else if (_attachment.hasPhotos)
          _choices(l10n),
        if (idle && _attachment.once != null) _limits(l10n),
        // Інваріант 15: сказати до надсилання, а не після.
        if (_attachment.once != null)
          Text(l10n.attachOneTimeNote, style: small)
        // Решта застосунків показали б таке одноразовим, тож ядро шле його файлом.
        else if (_attachment.hasPhotos &&
            _attachment.asPhoto &&
            widget.timer > 0 &&
            widget.timer <= _shortTimer)
          Text(l10n.attachShortTimerNote, style: small)
        // Фото ми перекодовуємо без метаданих, а файл іде байт у байт.
        else if (_attachment.asIs case final int count when count > 0)
          Text(
            _many ? l10n.attachAsIsNote(count) : l10n.attachPhotoAsFileNote,
            style: small,
          ),
        if (_attachment.editFailed) ErrorNote(l10n.attachEditFailed),
        if (_attachment.trimFailed) ErrorNote(l10n.attachTrimFailed),
        if (widget.tooLong)
          ErrorNote(l10n.attachCaptionTooLong(captionMax))
        else if (widget.noPlace)
          ErrorNote(l10n.attachCaptionNoPlace),
      ],
    );
  }

  /// Котре фото чи відео відкриє редактор; `null` — жодне.
  PickedFile? get _edited {
    final PickedFile? file = _many ? _chosen : _attachment.files.firstOrNull;
    return file != null && file.canEdit ? file : null;
  }

  /// Скільки важить, а відео — ще й скільки триває.
  String _what(AppLocalizations l10n) {
    final String size = sizeText(l10n, _attachment.size);
    return !_many && _attachment.files.first.isVideo
        ? '${durationText((_attachment.files.first.length / 1000).round())} · $size'
        : size;
  }

  /// Один із кількох: натиск відкриває його підпис.
  Widget _tile(
    AppLocalizations l10n,
    Look look,
    PickedFile picked, {
    required bool idle,
  }) {
    final bool on = identical(picked, _chosen);
    final VoidCallback? choose = idle ? () => _choose(picked) : null;
    return Semantics(
      button: true,
      selected: on,
      excludeSemantics: true,
      onTap: choose,
      label: <String>[
        l10n.attachCaptionOf(picked.file.place + 1),
        picked.file.name,
      ].join(', '),
      child: Material(
        color: look.color(ColorRole.composerBg),
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(6),
          side: BorderSide(
            color: look.color(on ? ColorRole.focus : ColorRole.composerBg),
            width: 2,
          ),
        ),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          onTap: choose,
          child: Stack(
            children: <Widget>[
              _face(l10n, look, picked),
              // Підпис уже є, спойлер уже стоїть: інакше довелось би відкривати кожен.
              Positioned(
                right: 2,
                bottom: 2,
                child: Row(
                  spacing: 2,
                  children: <Widget>[
                    if (picked.caption.text.isNotEmpty)
                      AppIconView(
                        AppIcon.edit,
                        size: 16,
                        color: look.color(ColorRole.accentFg),
                      ),
                    if (_spoils &&
                        picked.preview != null &&
                        _attachment.isSpoiler(picked.file.place))
                      AppIconView(
                        AppIcon.spoiler,
                        size: 16,
                        color: look.color(ColorRole.accentFg),
                      ),
                  ],
                ),
              ),
            ],
          ),
        ),
      ),
    );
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

  /// Спойлер у секретний чат ядро не бере (AUDIT.md D241), а одноразове й так закрите.
  bool get _spoils =>
      _attachment.asPhoto &&
      _attachment.once == null &&
      widget.kind != ChatKind.secret;

  /// Ряд, що переноситься: у малому вікні з великим шрифтом інше не влізло б.
  Widget _choices(AppLocalizations l10n) {
    // Вибрано один із кількох — про нього й мова, але відкритого файла під спойлером не буває.
    final int? place = _chosen?.preview == null ? null : _chosen?.file.place;
    return Wrap(
      spacing: 8,
      runSpacing: 8,
      children: <Widget>[
        for (final (bool photo, String label) in <(bool, String)>[
          (
            true,
            _attachment.isMixed
                ? l10n.attachPhotosAndVideos
                : _attachment.onlyVideos
                ? l10n.contentVideo
                : l10n.contentPhoto,
          ),
          (false, l10n.contentFile),
        ])
          ChoiceChip(
            label: Text(label),
            tooltip: !photo && _attachment.hasEdits
                ? l10n.attachEditedNote
                : null,
            selected: _attachment.asPhoto == photo,
            onSelected: !photo && _attachment.hasEdits
                ? null
                : (_) {
                    _attachment.asPhoto = photo;
                    widget.onChanged();
                  },
          ),
        if (_attachment.canHd)
          FilterChip(
            label: Text(l10n.attachHd),
            tooltip: l10n.attachHdHint,
            selected: _attachment.hd,
            onSelected: (bool hd) {
              _attachment.hd = hd;
              widget.onChanged();
            },
          ),
        if (_spoils)
          FilterChip(
            label: Text(
              place == null
                  ? l10n.attachSpoiler
                  : l10n.attachSpoilerOf(place + 1),
            ),
            selected: _attachment.isSpoiler(place),
            onSelected: (bool on) {
              _attachment.setSpoiler(on: on, place: place);
              widget.onChanged();
            },
          ),
        if (_attachment.canOnce && widget.kind == ChatKind.person)
          FilterChip(
            label: Text(l10n.attachOneTime),
            selected: _attachment.once != null,
            onSelected: (bool once) {
              _attachment.once = once ? OnceLimit.view : null;
              widget.onChanged();
            },
          ),
      ],
    );
  }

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
            selected: _attachment.once == limit,
            onSelected: (_) {
              _attachment.once = limit;
              widget.onChanged();
            },
          ),
      ],
    ),
  );
}

/// Поверх повідомлень, поки над вікном тримають файли: куди їх кидати.
Widget? dropHint(BuildContext context, OpenChat chat) {
  if (!chat.attachment.isAimed) {
    return null;
  }
  final Look look = Look.of(context);
  return IgnorePointer(
    child: ColoredBox(
      color: look.color(ColorRole.layerBg),
      child: Center(
        child: Material(
          color: look.color(ColorRole.windowBg),
          borderRadius: BorderRadius.circular(look.metric(Metric.menuRadius)),
          child: Padding(
            padding: const EdgeInsets.all(20),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              spacing: 12,
              children: <Widget>[
                AppIconView(
                  AppIcon.attach,
                  color: look.color(ColorRole.windowBoldFg),
                ),
                Flexible(
                  child: Text(
                    AppLocalizations.of(context).attachDrop,
                    style: look.text(TextRole.body, ColorRole.windowBoldFg),
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    ),
  );
}
