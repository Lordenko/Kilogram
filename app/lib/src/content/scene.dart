import 'package:flutter/widgets.dart';

import '../chats/marks.dart';
import '../chats/pictures.dart';
import '../core/core_client.dart';
import '../design/look.dart';

/// Що можна зробити з медіа повідомлення просто в бульбашці.
typedef MediaCommands = ({
  VoidCallback open,
  VoidCallback retry,
  VoidCallback save,
  VoidCallback stop,
});

/// Усе, що вміст бульбашки знає про своє повідомлення.
@immutable
class MessageScene {
  const MessageScene({
    required this.message,
    required this.peer,
    required this.pictures,
    required this.moving,
    required this.commands,
    required this.meta,
  });

  final Message message;

  /// Назва чату: автор, коли сам він порожній.
  final String peer;
  final Pictures pictures;

  /// Файл повідомлення в дорозі.
  final FileMoving? moving;
  final MediaCommands commands;

  /// Час і стан. Хто кладе їх сам ([BubbleContent.hasMeta]), кладе саме це.
  final Widget meta;

  Tone get tone => Tone(out: message.out);
}

/// Вміст одного повідомлення: блок медіа, під ним текст.
@immutable
class BubbleContent {
  const BubbleContent({
    this.block,
    this.text = Marked.empty,
    this.italic = false,
    this.edge = false,
    this.width,
    this.bare = false,
    this.hasMeta = false,
  });

  /// Картинка, файл, програвач. `null` — лише текст.
  final Widget? block;

  /// Текст чи підпис; час і стан стають у його останній рядок.
  final Marked text;

  /// Не слова автора, а назва вмісту.
  final bool italic;

  /// Блок займає бульбашку від краю до краю, а час без підпису лягає поверх нього.
  final bool edge;

  /// Ширина такого блока: ширшим за неї підпис не буває.
  final double? width;

  /// Без самої бульбашки: стікер, кружечок.
  final bool bare;

  /// Час і стан блок уже показав сам.
  final bool hasMeta;
}
