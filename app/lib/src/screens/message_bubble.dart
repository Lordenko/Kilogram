import 'package:material_ui/material_ui.dart';

import '../core/core_client.dart';
import '../l10n/generated/app_localizations.dart';
import 'chat_texts.dart';

/// Одне повідомлення. Для зчитувача екрана — один вузол: автор, текст, час і стан.
class MessageBubble extends StatelessWidget {
  const MessageBubble({
    required this.message,
    required this.peer,
    required this.read,
    required this.selected,
    required this.flashed,
    required this.onMenu,
    required this.onQuote,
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

  String _text(AppLocalizations l10n) => switch (message.content) {
    Content.text => message.text,
    Content.oneTime => l10n.messageOneTime,
    final Content content => contentText(
      l10n,
      content,
      name: message.out ? l10n.chatYou : message.author,
      detail: message.detail,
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
      excludeSemantics: true,
      label: _label(l10n),
      selected: selected,
      focused: selected,
      onTap: () => onMenu(_center(context)),
      onTapHint: l10n.messageMenu,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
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
              ? _service(context, l10n)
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
      if (_caption.isNotEmpty) _caption,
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
        Content.oneTime => l10n.messageOneTime,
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
    final bool plain = message.content == Content.text;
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
            Text(
              _text(l10n),
              style: plain
                  ? theme.textTheme.bodyLarge
                  : theme.textTheme.bodyLarge?.copyWith(
                      fontStyle: FontStyle.italic,
                    ),
            ),
            if (_caption.isNotEmpty)
              Text(_caption, style: theme.textTheme.bodyLarge),
            Wrap(
              spacing: 6,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: <Widget>[
                if (message.edited)
                  Text(l10n.messageEdited, style: theme.textTheme.bodySmall),
                Text(clockText(message.date), style: theme.textTheme.bodySmall),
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
          ],
        ),
      ),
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
