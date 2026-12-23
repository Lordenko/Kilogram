/// Реакції, опитування, відкладене, реклама, картка чату, бізнес-боти й посилання. Те саме, що
/// `kg_ipc::duty` і `extra`; лише показуване (інваріант 17).
///
/// Рекламу, відповіді опитування й посилання UI називає номером: адреси він лише показує, а
/// відкриває їх ядро.
library;

import 'package:flutter/foundation.dart';

import 'chats.dart';
import 'talk.dart';

/// Дата «щойно людина з'явиться в мережі» (`api/scheduled-messages`).
const int whenOnline = 0x7ffffffe;

/// Команди. Відмову ядро каже подією `ChatRefused`; про своє без чату — з чатом 0.
abstract interface class DutyClient {
  /// Чим можна відреагувати на повідомлення. Відповідь — [ReactionChoice].
  void askReactions(int chat, int id);

  /// Поставити реакцію чи забрати. `false` — зіркою не можна: це гроші.
  bool setReaction(int chat, int id, ReactionMark mark, {required bool on});

  /// Проголосувати: номери відповідей; порожньо — забрати голос.
  bool votePoll(int chat, int id, List<int> answers);

  /// Закрити своє опитування.
  void closePoll(int chat, int id);

  /// Відповідь — [PostAnswered] із тим самим [number]. `false` — питання чи відповідь порожні або
  /// задовгі, відповідей замало чи забагато.
  bool createPoll(int number, NewPoll poll);

  /// Показувати відкладені повідомлення чату; 0 — вже ні. Відповідь — [LaterChanged], і далі
  /// щоразу, як вони зміняться.
  void watchLater(int chat);

  /// Відкласти повідомлення до [date], Unix; `null` — доки людина не з'явиться в мережі. Відповідь —
  /// [PostAnswered] із тим самим [number]. `false` — текст задовгий.
  bool sendLater(int number, Draft message, {required int? date});

  void moveLater(int chat, int id, int date);

  void sendLaterNow(int chat, int id);

  void deleteLater(int chat, int id);

  /// Текст реклами видно цілим.
  void adSeen(int ad);

  /// Рекламу натиснули: [media] — на фото чи відео, [full] — відео на весь екран. Відповідь —
  /// [LinkFollowed].
  void clickAd(int ad, {bool media = false, bool full = false});

  /// Людина згодна відкрити адресу реклами.
  void openAd(int ad);

  /// Поскаржитись на рекламу; без [option] — спитати варіанти. Відповідь — [AdReported].
  void reportAd(int ad, {int? option});

  /// Картка чату. Відповідь — [CardChanged], і далі щоразу, як вона зміниться.
  void showCard(int chat);

  /// Подробиці повідомлення. Відповідь — [FactsShown].
  void showFacts(int chat, int id);

  /// Заборонити чи дозволити копіювати й пересилати.
  void protectChat(int chat, {required bool on});

  /// Відповісти на прохання зняти заборону.
  void answerUnprotect(int chat, int id, {required bool yes});

  /// Спинити бізнес-бота в чаті чи пустити далі.
  void pauseBot(int chat, {required bool on});

  /// Прибрати бізнес-бота з чату назовсім.
  void removeBot(int chat);

  /// Відкрити керування ботом; [sure] — людина вже бачила адресу. Відповідь — [LinkFollowed].
  void manageBot(int chat, {bool sure = false});

  /// Підключені бізнес-боти. Відповідь — [BotsChanged].
  void askBots();

  /// Знайти бота за @ім'ям. Відповідь — [BotsChanged]. `false` — ім'я задовге.
  bool findBot(String name);

  /// Підключити бота чи змінити підключення; ім'я, дата й пристрій не потрібні. `false` — людей
  /// забагато.
  bool connectBot(BusinessBot bot);

  void disconnectBot(int bot);

  /// Відкрити посилання: [at] — котра мітка повідомлення, [sure] — людина вже бачила адресу.
  /// Відповідь — [LinkFollowed].
  void openLink(int chat, int id, int at, {bool sure = false});

  /// Почати розмову з ботом, на якого привело посилання.
  void startBot(int chat);
}

/// Що про чат каже Telegram. Шахрайство й підробку показуємо завжди (F304).
enum Trust {
  none,
  verified,
  scam,

  /// Видає себе за іншого.
  fake,
}

/// Чим відреагували: заповнене одне з трьох.
@immutable
final class ReactionMark {
  const ReactionMark.emoji(this.emoji) : custom = 0, paid = false;

  const ReactionMark.custom(this.custom) : emoji = '', paid = false;

  /// Зірка: показуємо, але не ставимо.
  const ReactionMark.star() : emoji = '', custom = 0, paid = true;

  final String emoji;

  /// Номер картинки свого емодзі.
  final int custom;
  final bool paid;

  @override
  bool operator ==(Object other) =>
      other is ReactionMark &&
      other.emoji == emoji &&
      other.custom == custom &&
      other.paid == paid;

  @override
  int get hashCode => Object.hash(emoji, custom, paid);
}

/// Реакція на повідомлення.
final class Reaction {
  const Reaction(this.mark, {required this.count, this.mine = false});

  final ReactionMark mark;
  final int count;

  /// Є і наша.
  final bool mine;
}

/// Відповідь опитування.
final class PollAnswer {
  const PollAnswer(
    this.text, {
    this.voters,
    this.chosen = false,
    this.correct = false,
  });

  final String text;

  /// `null` — ще не видно.
  final int? voters;

  /// Наш голос.
  final bool chosen;
  final bool correct;
}

/// Опитування.
final class Poll {
  const Poll({
    required this.question,
    required this.answers,
    this.closed = false,
    this.publicVotes = false,
    this.multiple = false,
    this.quiz = false,
    this.hidden = false,
    this.subscribers = false,
    this.countries = false,
    this.voted = false,
    this.canVote = false,
    this.canRetract = false,
    this.canClose = false,
    this.closes = 0,
    this.total = 0,
    this.solution = '',
  });

  final String question;
  final List<PollAnswer> answers;
  final bool closed;

  /// Видно, хто як проголосував: сказати про це до голосування.
  final bool publicVotes;
  final bool multiple;
  final bool quiz;

  /// Результати — лише після закриття.
  final bool hidden;

  /// Голосують лише давні підписники.
  final bool subscribers;

  /// Голосують лише з названих країн.
  final bool countries;
  final bool voted;
  final bool canVote;

  /// Голос можна забрати.
  final bool canRetract;
  final bool canClose;

  /// Unix; 0 — само не закриється.
  final int closes;

  /// Скільки людей проголосувало.
  final int total;

  /// Пояснення вікторини; порожнє — немає чи ще не видно.
  final String solution;
}

/// Нове опитування.
final class NewPoll {
  const NewPoll({
    required this.chat,
    required this.question,
    required this.answers,
    this.topic = 0,
    this.publicVotes = false,
    this.multiple = false,
    this.correct,
    this.solution = '',
  });

  final int chat;
  final int topic;
  final String question;
  final List<String> answers;
  final bool publicVotes;
  final bool multiple;

  /// Номер правильної відповіді вікторини; `null` — звичайне опитування.
  final int? correct;
  final String solution;
}

/// Де показувати рекламу.
enum AdPlace {
  /// Під останнім дописом каналу.
  post,

  /// Панеллю над чатом із ботом.
  bar,

  /// Серед знайдених чатів.
  search,
}

/// Одна реклама. Показувати всю й завжди: так вимагають умови Telegram API (F300).
final class Ad {
  const Ad({
    required this.ad,
    required this.title,
    this.recommended = false,
    this.canReport = false,
    this.text = '',
    this.marks = const <Mark>[],
    this.button = '',
    this.sponsor = '',
    this.more = '',
    this.color = -1,
    this.chat = 0,
    this.trust = Trust.none,
  });

  final int ad;

  /// Позначка «Рекомендоване» замість «Реклама».
  final bool recommended;
  final bool canReport;
  final String title;
  final String text;
  final List<Mark> marks;

  /// Напис на кнопці.
  final String button;

  /// Хто рекламодавець; порожнє — не сказано.
  final String sponsor;

  /// Що ще про нього сказано.
  final String more;

  /// Колір акценту; −1 — звичайний.
  final int color;

  /// Знайдений чат; 0 — це не пошук.
  final int chat;
  final Trust trust;
}

/// Крок скарги на рекламу.
enum AdReportStep {
  choose,
  done,

  /// Реклами більше не буде: Premium.
  hidden,

  /// Для цього потрібен Premium.
  premium,

  /// Реклама вже недійсна.
  expired,
  failed,
}

/// Хто заборонив копіювати й пересилати.
enum Guard {
  off,
  mine,

  /// Співрозмовник: зняти можна лише його згодою.
  theirs,

  /// Власник групи чи каналу.
  chat,
}

/// Панель «Чатом керує бот» (F315).
@immutable
final class BotBar {
  const BotBar({
    required this.bot,
    required this.name,
    this.canReply = false,
    this.paused = false,
  });

  final int bot;
  final String name;

  /// Може відповідати від нашого імені.
  final bool canReply;
  final bool paused;
}

/// Картка чату.
final class ChatCard {
  const ChatCard({
    required this.chat,
    required this.kind,
    this.loading = false,
    this.name = '',
    this.about = '',
    this.members = 0,
    this.dc = 0,
    this.trust = Trust.none,
    this.risk = false,
    this.guard = Guard.off,
    this.canGuard = false,
    this.later = false,
    this.bot,
  });

  final int chat;
  final ChatKind kind;

  /// Подробиць сервер ще не прислав.
  final bool loading;

  /// @ім'я без @; порожнє — немає.
  final String name;
  final String about;

  /// 0 — невідомо.
  final int members;

  /// Дата-центр фото; 0 — невідомо.
  final int dc;
  final Trust trust;

  /// Людина сидить із застосунку, який не виконує умов безпеки Telegram: сказати про це (F304).
  final bool risk;
  final Guard guard;
  final bool canGuard;

  /// Є відкладені повідомлення.
  final bool later;
  final BotBar? bot;
}

/// Подробиці повідомлення (F56). Нуль і порожнє — такого в нього немає.
final class MessageFacts {
  const MessageFacts({
    required this.chat,
    required this.id,
    this.from = 0,
    this.date = 0,
    this.edited = 0,
    this.via = 0,
    this.views = 0,
    this.forwards = 0,
    this.origin = 0,
    this.originDate = 0,
    this.album = 0,
    this.dc = 0,
    this.file = 0,
    this.size = 0,
    this.mime = '',
  });

  final int chat;
  final int id;
  final int from;
  final int date;
  final int edited;

  /// Через якого бота.
  final int via;
  final int views;
  final int forwards;

  /// Звідки переслано й коли написано там.
  final int origin;
  final int originDate;
  final int album;

  /// Дата-центр файла, його номер, довжина й тип.
  final int dc;
  final int file;
  final int size;
  final String mime;
}

/// Право бізнес-бота: екран підключення показує їх усі (F315).
enum BotRight {
  reply,
  read,
  deleteSent,
  deleteReceived,
  name,
  bio,
  photo,
  username,
  gifts,
  sellGifts,
  giftSettings,
  moveGifts,
  stars,
  stories,
}

/// З ким працює бізнес-бот.
@immutable
final class BotReach {
  const BotReach({
    this.existing = false,
    this.fresh = false,
    this.contacts = false,
    this.strangers = false,
    this.except = false,
  });

  /// Наявні чати.
  final bool existing;

  /// Нові чати.
  final bool fresh;
  final bool contacts;
  final bool strangers;

  /// Навпаки: з усіма, крім названих. Тоді й вилучені люди для сервера — такі самі названі.
  final bool except;
}

/// Чат із назвою.
final class NamedChat {
  const NamedChat(this.chat, {this.title = ''});

  final int chat;
  final String title;
}

/// Підключений бізнес-бот.
final class BusinessBot {
  const BusinessBot({
    required this.bot,
    this.name = '',
    this.trust = Trust.none,
    this.rights = const <BotRight>{},
    this.reach = const BotReach(),
    this.chosen = const <NamedChat>[],
    this.except = const <NamedChat>[],
    this.whole = true,
    this.date = 0,
    this.device = '',
    this.location = '',
  });

  final int bot;
  final String name;
  final Trust trust;
  final Set<BotRight> rights;
  final BotReach reach;

  /// Названі прямо.
  final List<NamedChat> chosen;

  /// Вилучені.
  final List<NamedChat> except;

  /// Названо всіх. Урізаний перелік не зберегти: кого в ньому немає, того бот побачив би.
  final bool whole;

  /// Коли підключено; 0 — невідомо.
  final int date;
  final String device;
  final String location;
}

/// Бот, знайдений за @ім'ям.
final class FoundBot {
  const FoundBot({
    required this.bot,
    this.name = '',
    this.trust = Trust.none,
    this.business = false,
  });

  /// 0 — такого немає.
  final int bot;
  final String name;
  final Trust trust;

  /// Його можна підключити.
  final bool business;
}

/// Що сталось із посиланням.
enum LinkStep {
  /// Показати адресу й спитати.
  confirm,

  /// Відкрито поза застосунком.
  opened,

  /// Веде в чат: відкрити його.
  chat,

  /// Веде в бота, якому є що передати: спершу кнопка «Почати».
  start,

  /// Такого ще не вміємо.
  unsupported,

  /// Нічого не знайшли або не відкрилось.
  failed,
}

/// Новина.
sealed class DutyNews {
  const DutyNews();
}

/// Чим можна відреагувати.
final class ReactionChoice extends DutyNews {
  const ReactionChoice({
    required this.chat,
    required this.id,
    required this.limit,
    required this.marks,
  });

  final int chat;
  final int id;

  /// Скільки різних можна поставити.
  final int limit;

  /// Порожньо — тут не можна.
  final List<ReactionMark> marks;
}

/// Відкладені повідомлення чату: замінюють попередні. Номери в них свої, а дата — коли підуть.
final class LaterChanged extends DutyNews {
  const LaterChanged({
    required this.chat,
    this.loading = false,
    this.messages = const <Message>[],
  });

  final int chat;

  /// Сервер ще не відповів.
  final bool loading;
  final List<Message> messages;
}

/// Чи взяв сервер нове відкладене чи опитування.
final class PostAnswered extends DutyNews {
  const PostAnswered(this.number, {this.reason});

  /// Номер, з яким його надсилали.
  final int number;

  /// Чому не взяв; `null` — узяв.
  final ChatRefusal? reason;
}

/// Реклама чату чи пошуку: замінює попередню.
final class AdsChanged extends DutyNews {
  const AdsChanged({
    required this.chat,
    required this.place,
    this.between = 0,
    this.ads = const <Ad>[],
  });

  /// 0 — пошук.
  final int chat;
  final AdPlace place;

  /// Скільки дописів мусить бути між двома; 0 — реклама лише одна.
  final int between;
  final List<Ad> ads;
}

/// Хід скарги на рекламу.
final class AdReported extends DutyNews {
  const AdReported({
    required this.ad,
    required this.step,
    this.title = '',
    this.options = const <String>[],
  });

  final int ad;
  final AdReportStep step;
  final String title;

  /// Варіанти, як їх назвав сервер.
  final List<String> options;
}

/// Картка чату.
final class CardChanged extends DutyNews {
  const CardChanged(this.card);

  final ChatCard card;
}

/// Подробиці повідомлення, про які питали.
final class FactsShown extends DutyNews {
  const FactsShown(this.facts);

  final MessageFacts facts;
}

/// Бізнес-боти акаунта.
final class BotsChanged extends DutyNews {
  const BotsChanged({
    this.loading = false,
    this.bots = const <BusinessBot>[],
    this.found,
  });

  /// Сервер ще не відповів.
  final bool loading;
  final List<BusinessBot> bots;

  /// Що знайшли; `null` — не питали.
  final FoundBot? found;
}

/// Куди привело посилання.
final class LinkFollowed extends DutyNews {
  const LinkFollowed({
    required this.step,
    this.ad = 0,
    this.url = '',
    this.chat = 0,
    this.topic = 0,
    this.at = 0,
  });

  final LinkStep step;

  /// Реклама, з якої воно; 0 — з повідомлення.
  final int ad;
  final String url;
  final int chat;
  final int topic;

  /// Повідомлення; 0 — чат від місця, де спинились.
  final int at;
}
