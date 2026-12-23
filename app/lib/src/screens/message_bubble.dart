import 'package:material_ui/material_ui.dart';

import '../chats/pictures.dart';
import '../core/core_client.dart';
import '../l10n/generated/app_localizations.dart';
import 'chat_texts.dart';
import 'message_media.dart';

/// Одне повідомлення. Для зчитувача екрана — один вузол: автор, текст, час і стан, а в ньому —
/// лише кнопки медіа. Із клавіатури те саме робить меню.
class MessageBubble extends StatelessWidget {
  const MessageBubble({
    required this.message,
    required this.peer,
    required this.read,
    required this.selected,
    required this.flashed,
    required this.onMenu,
    required this.onQuote,
    required this.pictures,
    required this.moving,
    required this.commands,
    super.key,
  });

  static const double _maxWidth = 480;

  final Message message;

  /// Назва чату: автор, коли сам він порожній.
  final String peer;

  /// Чи прочитала інша сторона.
  final bool read;

  /// На ньому стоїть клавіатура.
  final bool selected;

  /// До нього щойно перейшли.
  final bool flashed;

  /// Відкрити меню в точці екрана.
  final ValueChanged<Offset> onMenu;

  /// `null` — перейти до цитати нема куди.
  final VoidCallback? onQuote;
  final Pictures pictures;

  /// Файл повідомлення в дорозі.
  final FileMoving? moving;
  final MediaCommands commands;

  String _text(AppLocalizations l10n) => switch (message.content) {
    Content.text => message.text,
    // Відкрити тут можна лише фото, решта може бути й відео.
    Content.oneTime when message.canOpen => l10n.onceFresh,
    Content.oneTime => l10n.contentOneTime,
    final Content content => contentText(
      l10n,
      content,
      name: message.out ? l10n.chatYou : message.author,
      detail: message.detail,
      out: message.out,
      peer: peer,
    ),
  };

  /// Підпис до медіа: одноразове не показує й його (інваріант 15).
  String get _caption =>
      message.content == Content.text || message.content == Content.oneTime
      ? ''
      : message.text;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = AppLocalizations.of(context);
    final ColorScheme colors = Theme.of(context).colorScheme;
    return Semantics(
      container: true,
      explicitChildNodes: true,
      label: _label(l10n),
      selected: selected,
      focused: selected,
      onTap: () => onMenu(_center(context)),
      onTapHint: l10n.messageMenu,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        excludeFromSemantics: true,
        onSecondaryTapUp: (TapUpDetails tap) => onMenu(tap.globalPosition),
        onLongPressStart: (LongPressStartDetails press) =>
            onMenu(press.globalPosition),
        child: AnimatedContainer(
          duration: const Duration(milliseconds: 200),
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 3),
          decoration: BoxDecoration(
            color: flashed
                ? colors.tertiaryContainer
                : colors.tertiaryContainer.withAlpha(0),
            border: Border.all(
              color: selected ? colors.primary : Colors.transparent,
              width: 2,
            ),
          ),
          child: message.content.isService
              ? ExcludeSemantics(child: _service(context, l10n))
              : _bubble(context, l10n),
        ),
      ),
    );
  }

  static Offset _center(BuildContext context) {
    final RenderBox box = context.findRenderObject()! as RenderBox;
    return box.localToGlobal(box.size.center(Offset.zero));
  }

  String _label(AppLocalizations l10n) {
    final String author = message.author.isEmpty ? peer : message.author;
    final Reply? reply = message.reply;
    return <String>[
      if (!message.content.isService) message.out ? l10n.chatYou : author,
      if (reply != null) '${_replyTo(l10n, reply)}: ${_quoted(l10n, reply)}',
      _text(l10n),
      if (message.file case final Media media when !media.picture)
        sizeText(l10n, media.size),
      if (_caption.isNotEmpty) _caption,
      if (onceText(l10n, message) case final String once when once.isNotEmpty)
        once,
      if (moving case final FileMoving moving)
        message.id > 0
            ? l10n.fileSaving(progressText(l10n, moving))
            : l10n.fileSending(progressText(l10n, moving)),
      clockText(message.date),
      if (message.edited) l10n.messageEdited,
      if (message.out && !message.content.isService)
        deliveryText(l10n, message.delivery, read: read),
    ].join(', ');
  }

  static String _replyTo(AppLocalizations l10n, Reply reply) => l10n
      .messageReplyTo(reply.author.isEmpty ? l10n.chatSomeone : reply.author);

  static String _quoted(AppLocalizations l10n, Reply reply) =>
      switch (reply.content) {
        null => l10n.messageReplyMissing,
        // Із власним підписом назва вмісту зайва; одноразове лише називаємо (інваріант 15).
        Content.oneTime => l10n.contentOneTime,
        final Content content when reply.text.isEmpty => contentText(
          l10n,
          content,
          name: reply.author,
          detail: '',
        ),
        _ => reply.text,
      };

  Widget _service(BuildContext context, AppLocalizations l10n) => Text(
    _text(l10n),
    textAlign: TextAlign.center,
    style: Theme.of(context).textTheme.bodySmall,
  );

  Widget _bubble(BuildContext context, AppLocalizations l10n) {
    final ThemeData theme = Theme.of(context);
    final ColorScheme colors = theme.colorScheme;
    final Reply? reply = message.reply;
    return Align(
      alignment: message.out ? Alignment.centerRight : Alignment.centerLeft,
      child: Container(
        constraints: const BoxConstraints(maxWidth: _maxWidth),
        padding: const EdgeInsets.fromLTRB(12, 8, 12, 6),
        decoration: BoxDecoration(
          color: message.out
              ? colors.primaryContainer
              : colors.surfaceContainerHigh,
          borderRadius: BorderRadius.circular(14),
        ),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            ..._silent(<Widget>[
              if (message.author.isNotEmpty && !message.out)
                Text(
                  message.author,
                  style: theme.textTheme.labelLarge?.copyWith(
                    color: colors.primary,
                  ),
                ),
              if (reply != null)
                GestureDetector(
                  onTap: onQuote,
                  child: Container(
                    margin: const EdgeInsets.symmetric(vertical: 4),
                    padding: const EdgeInsets.only(left: 8),
                    decoration: BoxDecoration(
                      border: Border(
                        left: BorderSide(color: colors.primary, width: 3),
                      ),
                    ),
                    child: Text(
                      <String>[
                        if (reply.author.isEmpty)
                          l10n.chatSomeone
                        else
                          reply.author,
                        _quoted(l10n, reply),
                      ].join('\n'),
                      maxLines: 3,
                      overflow: TextOverflow.ellipsis,
                      style: theme.textTheme.bodySmall,
                    ),
                  ),
                ),
            ]),
            _content(theme, l10n),
            ..._silent(<Widget>[
              if (_caption.isNotEmpty)
                Text(_caption, style: theme.textTheme.bodyLarge),
              Wrap(
                spacing: 6,
                crossAxisAlignment: WrapCrossAlignment.center,
                children: <Widget>[
                  if (message.edited)
                    Text(l10n.messageEdited, style: theme.textTheme.bodySmall),
                  Text(
                    clockText(message.date),
                    style: theme.textTheme.bodySmall,
                  ),
                  if (message.out)
                    DeliveryIcon(delivery: message.delivery, read: read),
                  if (message.delivery == Delivery.failed)
                    Text(
                      l10n.messageFailed,
                      style: theme.textTheme.bodySmall?.copyWith(
                        color: colors.error,
                      ),
                    ),
                ],
              ),
            ]),
          ],
        ),
      ),
    );
  }

  /// Усе це вже сказано в підписі вузла.
  static Iterable<Widget> _silent(List<Widget> parts) =>
      parts.map((Widget part) => ExcludeSemantics(child: part));

  /// Кнопки тут — для миші й зчитувача екрана: за Tab довелося б обходити кожне повідомлення.
  Widget _content(ThemeData theme, AppLocalizations l10n) {
    final Media? file = message.file;
    final FileMoving? moving = this.moving;
    if (file != null) {
      return ExcludeFocus(
        child: file.picture
            ? PhotoBox(
                id: message.id,
                media: file,
                pictures: pictures,
                moving: moving,
                commands: commands,
              )
            : FileRow(
                id: message.id,
                name:
                    message.content == Content.file && message.detail.isNotEmpty
                    ? message.detail
                    : _text(l10n),
                media: file,
                moving: moving,
                commands: commands,
              ),
      );
    }
    final TextStyle? style = theme.textTheme.bodyLarge;
    final Widget text = ExcludeSemantics(
      child: Text(
        _text(l10n),
        style: message.content == Content.text
            ? style
            : style?.copyWith(fontStyle: FontStyle.italic),
      ),
    );
    final String once = onceText(l10n, message);
    if (!message.canOpen && moving == null && once.isEmpty) {
      return text;
    }
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: <Widget>[
        text,
        if (once.isNotEmpty)
          ExcludeSemantics(child: Text(once, style: theme.textTheme.bodySmall)),
        if (message.canOpen)
          ExcludeFocus(
            child: TextButton.icon(
              onPressed: commands.open,
              icon: const Icon(Icons.visibility_outlined),
              label: Text(l10n.onceOpen),
            ),
          ),
        if (moving != null)
          ExcludeSemantics(
            child: Text(
              progressText(l10n, moving),
              style: theme.textTheme.bodySmall,
            ),
          ),
      ],
    );
  }
}

/// Чекає, дійшло, прочитано чи не дійшло.
class DeliveryIcon extends StatelessWidget {
  const DeliveryIcon({required this.delivery, required this.read, super.key});

  final Delivery delivery;
  final bool read;

  @override
  Widget build(BuildContext context) {
    final ColorScheme colors = Theme.of(context).colorScheme;
    return Icon(
      switch (delivery) {
        Delivery.pending => Icons.schedule,
        Delivery.failed => Icons.error_outline,
        Delivery.sent => read ? Icons.done_all : Icons.done,
      },
      size: 16,
      color: delivery == Delivery.failed ? colors.error : colors.primary,
    );
  }
}
