import 'package:flutter/foundation.dart';

import '../core/core_client.dart';

/// Що розгорнуто поверх чату: водночас — одне.
@immutable
sealed class ChatSheet {
  const ChatSheet();
}

/// Картка чату.
final class CardSheet extends ChatSheet {
  const CardSheet();
}

/// Чим відреагувати на повідомлення.
base class ReactSheet extends ChatSheet {
  const ReactSheet(this.id);

  final int id;
}

/// Повідомлення у фокусі (F451); [id] — на якому ставити реакцію, 0 — не можна. Малює його не картка,
/// а `MessageFocus`: тут — лише те, що чат накрито, і саме прохання про реакції.
final class LiftSheet extends ReactSheet {
  const LiftSheet(super.id);
}

/// Подробиці повідомлення (F56).
final class FactsSheet extends ChatSheet {
  const FactsSheet(this.id);

  final int id;
}

/// Відкладені повідомлення.
final class LaterSheet extends ChatSheet {
  const LaterSheet();
}

/// Коли надіслати набране.
final class DelaySheet extends ChatSheet {
  const DelaySheet();
}

/// Нове опитування.
final class PollSheet extends ChatSheet {
  const PollSheet({this.quiz});

  /// Бот просить вікторину чи звичайне; `null` — вирішує людина.
  final bool? quiz;
}

/// Вигляд чату.
final class OutfitSheet extends ChatSheet {
  const OutfitSheet();
}

/// Закрити опитування: назад не відкрити.
final class PollCloseSheet extends ChatSheet {
  const PollCloseSheet(this.id);

  final int id;
}

/// Набір, із якого стікер повідомлення: який саме, знає `Library.met`.
final class KitSheet extends ChatSheet {
  const KitSheet();
}

/// Кнопка бота просить відповіді: телефон, місце, вхід, кого вибрати — або каже щось важливе.
final class PressSheet extends ChatSheet {
  const PressSheet(this.press);

  final KeyPressed press;
}

/// Натиснутий номер телефону: мітка [at] повідомлення [id].
final class PhoneSheet extends ChatSheet {
  const PhoneSheet(this.id, this.at, this.phone);

  final int id;
  final int at;
  final String phone;
}

/// Кнопки бота під повідомленням [id]: до тих, що в розмові, клавіатура не дістається.
final class KeysSheet extends ChatSheet {
  const KeysSheet(this.id);

  final int id;
}

/// Надіслати місце.
final class SpotSheet extends ChatSheet {
  const SpotSheet();
}

/// Надіслати контакт.
final class ContactSheet extends ChatSheet {
  const ContactSheet();
}

/// Прибрати бізнес-бота з чату: назад сам він не вернеться.
final class BotRemoveSheet extends ChatSheet {
  const BotRemoveSheet();
}

/// Те про відкритий чат, що ядро каже понад саму розмову: реклама, картка, відкладене.
class Duties extends ChangeNotifier {
  Duties(this._core, this.chat);

  final DutyClient _core;
  final int chat;

  /// Реклама панеллю над чатом із ботом і та, що під дописами каналу.
  AdsChanged? bar;
  AdsChanged? posts;
  ChatCard? card;
  ChatSheet? sheet;
  ReactionChoice? choice;
  MessageFacts? facts;
  LaterChanged? later;

  /// Що сервер сказав про останнє відкладене чи опитування.
  PostAnswered? posted;

  /// Номер на все вікно: відповідь на прохання з попереднього чату не мусить збігтися з цим.
  static int _number = 0;

  /// Номер для прохання, на яке відповість [posted].
  static int nextNumber() => ++_number;

  /// Посилання привело до бота, якому є що передати: параметр іде лише з кнопкою «Почати».
  bool starts = false;

  BotBar? get bot => card?.bot;

  /// `true` — є що показати.
  bool apply(DutyNews news) {
    switch (news) {
      case AdsChanged(:final int chat) when chat == this.chat:
        if (news.place == AdPlace.bar) {
          bar = news;
        } else {
          posts = news;
        }
      case CardChanged(:final ChatCard card) when card.chat == chat:
        this.card = card;
        if (card.bot == null && sheet is BotRemoveSheet) {
          sheet = null;
        }
      case ReactionChoice(:final int id)
          when news.chat == chat && _asks(ReactSheet, id):
        choice = news;
      case FactsShown(:final MessageFacts facts)
          when facts.chat == chat && _asks(FactsSheet, facts.id):
        this.facts = facts;
      case LaterChanged(:final int chat)
          when chat == this.chat && sheet is LaterSheet:
        later = news;
      case PostAnswered():
        posted = news;
      default:
        return false;
    }
    notifyListeners();
    return true;
  }

  /// Чи відповідь — про те, що відкрито зараз, а не про попереднє повідомлення.
  bool _asks(Type kind, int id) => switch (sheet) {
    ReactSheet(id: final int asked) => kind == ReactSheet && asked == id,
    FactsSheet(id: final int asked) => kind == FactsSheet && asked == id,
    _ => false,
  };

  void open(ChatSheet next) {
    _forget();
    sheet = next;
    switch (next) {
      case CardSheet():
        _core.showCard(chat);
      case LiftSheet(id: 0):
        break;
      case ReactSheet(:final int id):
        _core.askReactions(chat, id);
      case FactsSheet(:final int id):
        _core.showFacts(chat, id);
      case LaterSheet():
        _core.watchLater(chat);
      case DelaySheet() ||
          PollSheet() ||
          OutfitSheet() ||
          PollCloseSheet() ||
          BotRemoveSheet() ||
          PressSheet() ||
          PhoneSheet() ||
          KeysSheet() ||
          SpotSheet() ||
          ContactSheet() ||
          KitSheet():
        break;
    }
    notifyListeners();
  }

  void close() {
    _forget();
    notifyListeners();
  }

  /// Відповіді одного шару в наступному були б чужими.
  void _forget() {
    if (sheet is LaterSheet) {
      _core.watchLater(0);
    }
    sheet = null;
    choice = null;
    facts = null;
    later = null;
  }

  void react(int id, ReactionMark mark, {required bool on}) =>
      _core.setReaction(chat, id, mark, on: on);

  void vote(int id, List<int> answers) => _core.votePoll(chat, id, answers);

  void closePoll(int id) => _core.closePoll(chat, id);

  /// Номер, з яким прийде [posted]; `null` — ядро й не взялось: текст задовгий.
  int? createPoll(NewPoll poll) =>
      _core.createPoll(++_number, poll) ? _number : null;

  /// Так само; без [date] — щойно людина з'явиться в мережі.
  int? sendLater(Draft message, {required int? date}) =>
      _core.sendLater(++_number, message, date: date) ? _number : null;

  void moveLater(int id, int date) => _core.moveLater(chat, id, date);

  void sendNow(int id) => _core.sendLaterNow(chat, id);

  void deleteLater(int id) => _core.deleteLater(chat, id);

  void protect({required bool on}) => _core.protectChat(chat, on: on);

  void answerUnprotect(int id, {required bool yes}) =>
      _core.answerUnprotect(chat, id, yes: yes);

  void pauseBot({required bool on}) => _core.pauseBot(chat, on: on);

  void removeBot() => _core.removeBot(chat);

  void offerStart() {
    starts = true;
    notifyListeners();
  }

  void start() {
    starts = false;
    _core.startBot(chat);
    notifyListeners();
  }

  @override
  void dispose() {
    if (sheet is LaterSheet) {
      _core.watchLater(0);
    }
    super.dispose();
  }
}
