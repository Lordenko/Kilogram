import 'package:flutter/foundation.dart';

import '../core/core_client.dart';
import 'chat_window.dart';
import 'pictures.dart';

/// Де стояв список, коли чат закрили.
@immutable
class ChatSpot {
  const ChatSpot({
    required this.pixels,
    required this.follows,
    required this.middle,
  });

  /// Від верху опори вікна до верху екрана.
  final double pixels;

  /// Чат стояв на кінці.
  final bool follows;

  /// Повідомлення посередині екрана: відповідь ядра довкола нього накриє весь екран.
  final int middle;
}

/// Те від закритого чату, з чого він наступного разу покажеться першим же кадром. Шапка, закріплені,
/// чернетка й картка — теж: прийшли б пізніше — зсунули б повідомлення.
class KeptChat {
  KeptChat({
    required this.chat,
    required this.topic,
    int? asked,
    required this.window,
    required this.pictures,
    required this.info,
    required this.spot,
    this.pins,
    this.pinAt = 0,
    this.pinsClosed = false,
    this.draft,
    this.dress,
    this.card,
    this.board,
    this.commands,
  }) : asked = asked ?? topic;

  final int chat;
  final int topic;

  /// Під якою темою цю розмову просили в ядра: групу, що завела теми, вже відкритою, воно знає без
  /// теми.
  final int asked;
  final ChatWindow window;
  final Pictures pictures;
  final ChatInfo info;
  final ChatSpot spot;
  PinsChanged? pins;
  final int pinAt;
  final bool pinsClosed;
  final Draft? draft;
  final DressChanged? dress;
  final ChatCard? card;
  BoardChanged? board;
  final CommandsChanged? commands;

  void _gone(List<int> ids) {
    window.remove(ids);
    pictures.forgetAll(ids);
    if (pins?.messages.any((Message m) => ids.contains(m.id)) ?? false) {
      pins = null;
    }
    if (ids.contains(board?.id)) {
      board = null;
    }
  }
}

/// Останні закриті чати. Лише в пам'яті UI: блокування вбиває її разом із процесом, інший акаунт —
/// разом із `Chats` (`ARCHITECTURE.md` §1.16). Яких не тримаємо, вирішує `OpenChat.leave`.
class KeptChats {
  static const int most = 10;

  /// Одна межа на картинки всіх: і відкритого чату, і цих.
  final PictureRoom room = PictureRoom();

  /// Від найдавніше закритого.
  final List<KeptChat> _all = <KeptChat>[];

  int get length => _all.length;

  /// Як вдягнені залишені.
  Iterable<DressChanged> get dresses =>
      _all.map((KeptChat kept) => kept.dress).nonNulls;

  void keep(KeptChat chat) {
    take(chat.chat, chat.topic)?.pictures.dispose();
    _all.add(chat);
    if (_all.length > most) {
      _all.removeAt(0).pictures.dispose();
    }
  }

  /// Віддає залишене: далі воно — відкритого чату.
  KeptChat? take(int chat, int topic) {
    final int index = _all.indexWhere(
      (KeptChat kept) => kept.chat == chat && kept.topic == topic,
    );
    return index < 0 ? null : _all.removeAt(index);
  }

  /// Стерте, поки чат закривали: його не мусить бути ні в пам'яті, ні на екрані після повернення.
  void gone(int chat, List<int> ids) {
    for (final KeptChat kept in _all) {
      if (kept.chat == chat) {
        kept._gone(ids);
      }
    }
    _all.removeWhere((KeptChat kept) {
      final bool empty = kept.window.messages.isEmpty;
      if (empty) {
        kept.pictures.dispose();
      }
      return empty;
    });
  }

  /// Ядро каже: показане вже не те, або за ним більше ніхто не стежить. Без теми — чат увесь: група
  /// могла завести теми вже відкритою.
  void forget(int chat, int topic) => _drop(
    (KeptChat kept) =>
        kept.chat == chat &&
        (topic == 0 || kept.asked == topic || kept.topic == topic),
  );

  /// Чат відкривають заради нового в ньому: прогорнутий показав би старе.
  void unroll(int chat) =>
      _drop((KeptChat kept) => kept.chat == chat && !kept.spot.follows);

  /// Повідомлення змінили, коли чат саме закривали: ядро ще казало про нього як про відкритий.
  void changed(int chat, List<Message> messages) => _drop(
    (KeptChat kept) =>
        kept.chat == chat &&
        messages.any((Message message) => kept.window[message.id] != null),
  );

  void _drop(bool Function(KeptChat kept) isWrong) =>
      _all.removeWhere((KeptChat kept) {
        final bool wrong = isWrong(kept);
        if (wrong) {
          kept.pictures.dispose();
        }
        return wrong;
      });

  void dispose() {
    for (final KeptChat kept in _all) {
      kept.pictures.dispose();
    }
    _all.clear();
  }
}
