/// Кнопки ботів, картки посилань, місця й контакти, inline-боти, коментарі, «Збережене»,
/// запрошення й точний пошук. Те саме, що `kg_ipc::reach`; лише показуване (інваріант 17): адреси
/// кнопки чи даних для бота тут немає, лише номер (`ARCHITECTURE.md` §1.18).
library;

import 'package:flutter/foundation.dart';

import 'acts.dart' show ReplySpot, Room;
import 'chats.dart' show ChatKind;
import 'duty.dart' show ReactionMark, Trust;
import 'panel.dart' show StockDoc;
import 'talk.dart' show SearchFilter;

/// Найдовший запит до бота, одиниць UTF-16: стільки бере сервер.
const int inlineMax = 256;

enum KeyKind {
  /// Надсилає свій напис.
  text,

  /// Відповідає бот.
  data,

  /// Відкриває адресу.
  url,

  /// Входить на сайт від імені людини.
  login,

  /// Вставляє запит до бота.
  inline,

  /// Просить телефон.
  phone,

  /// Просить місце.
  place,

  /// Просить опитування.
  poll,

  /// Просить вибрати людину чи чат.
  peer,

  /// Копіює.
  copy,

  /// Відкриває людину.
  person,

  /// Міні-застосунок.
  app,

  /// Оплата.
  pay,

  /// Гра.
  game,

  /// Вимкнена ботом або така, якої ми не знаємо.
  off,
}

enum KeyLook {
  /// Звичайна.
  plain,

  /// Головна.
  primary,

  /// Небезпечна.
  danger,

  /// Згода.
  success,
}

/// Кнопка бота.
final class BotKey {
  const BotKey(
    this.text, {
    this.kind = KeyKind.data,
    this.look = KeyLook.plain,
  });

  final String text;
  final KeyKind kind;

  /// Якого кольору просить бот.
  final KeyLook look;
}

/// Кнопки рядами. Номер кнопки рахують підряд: [keyAt].
typedef BotKeys = List<List<BotKey>>;

/// Котра кнопка: [column] у ряді [row].
int keyAt(BotKeys keys, int row, int column) => keys
    .take(row)
    .fold(column, (int all, List<BotKey> one) => all + one.length);

/// Картка посилання: усе, що на ній, прийшло в самому повідомленні.
final class WebCard {
  const WebCard({
    this.site = '',
    this.title = '',
    this.text = '',
    this.url = '',
    this.large = false,
    this.seconds = 0,
  });

  final String site;
  final String title;
  final String text;

  /// Адреса, як її показує сервер.
  final String url;

  /// Картинка — на всю ширину, а не збоку.
  final bool large;

  /// Скільки триває відео за посиланням, секунд; 0 — не відео.
  final int seconds;
}

/// Точка на карті, мільйонні частки градуса.
@immutable
final class Spot {
  const Spot(
    this.lat,
    this.long, {
    this.title = '',
    this.address = '',
    this.until = 0,
  });

  final int lat;
  final int long;

  /// Порожня — просто точка.
  final String title;
  final String address;

  /// До якого часу місце рухається, Unix; 0 — стоїть.
  final int until;

  /// `50.45, 30.52`.
  String get degrees => '${_degrees(lat)}, ${_degrees(long)}';

  static String _degrees(int all) {
    final String part = '${all.abs() % 1000000}'
        .padLeft(6, '0')
        .replaceFirst(RegExp(r'0+$'), '');
    final String whole = '${all < 0 ? '-' : ''}${all.abs() ~/ 1000000}';
    return part.isEmpty ? whole : '$whole.$part';
  }

  @override
  bool operator ==(Object other) =>
      other is Spot && other.lat == lat && other.long == long;

  @override
  int get hashCode => Object.hash(lat, long);
}

/// Контакт у повідомленні.
final class ContactCard {
  const ContactCard({
    this.name = '',
    this.phone = '',
    this.user = 0,
    this.known = false,
  });

  final String name;

  /// Телефон, як його прислали.
  final String phone;

  /// Людина в Telegram; 0 — такої немає.
  final int user;

  /// Вона вже в контактах.
  final bool known;
}

/// Коментарі до допису.
final class Comments {
  const Comments(this.count, {this.fresh = false});

  final int count;

  /// Є новіші за прочитані.
  final bool fresh;
}

enum DeedKind {
  /// Додали названих.
  added,

  /// Прибрали названого.
  removed,

  /// Прийшов за посиланням.
  byLink,

  /// Прийшов, бо заявку схвалили.
  byRequest,

  /// Група стала супергрупою.
  grown,

  /// Прибрали фото.
  photoGone,

  /// Історію очищено.
  cleared,

  /// Набрав у грі стільки очок.
  score,

  /// Оплата; текст — сума.
  paid,

  /// Оплату повернуто; текст — сума.
  refunded,

  /// Дозволив боту писати; текст — сайт чи застосунок.
  botAllowed,

  /// Людина тепер у Telegram.
  signedUp,

  /// Двоє зблизились; число — метри.
  near,

  /// Почався дзвінок у групі.
  talkBegan,

  /// Скінчився; число — секунди.
  talkEnded,

  /// Покликали до нього.
  talkInvite,

  /// Заплановано; число — коли, Unix.
  talkPlanned,

  /// Тема чату; текст — емодзі.
  theme,

  /// Тему прибрано.
  themeGone,

  /// Шпалери.
  wall,

  /// Боту передано дані; текст — кнопка.
  appData,

  /// Подарунок: Premium; число — днів.
  premium,

  /// Тему групи створено.
  topicMade,

  /// Перейменовано.
  topicNamed,

  /// Значок теми змінено.
  topicIcon,

  /// Тему закрито.
  topicClosed,

  /// Відкрито знову.
  topicOpened,

  /// Схована.
  topicHidden,

  /// Показана знову.
  topicShown,

  /// Пропонує фото профілю.
  photoOffer,

  /// Поділився з ботом людьми чи чатами; число — скількома.
  shared,

  /// Розіграш почався.
  giveaway,

  /// Розіграш скінчився; число — переможців.
  winners,

  /// Підсилив групу; число — скільки разів.
  boost,

  /// Подарунок: зірки; число — скільки.
  stars,

  /// Подарунок.
  gift,

  /// Скільки коштує написати; число — зірок, 0 — нічого.
  price,

  /// Виконано пунктів; число — скільки.
  todoDone,

  /// Пункт знову не виконано.
  todoUndone,

  /// Додано пунктів; число — скільки.
  todoMore,

  /// Запропонований допис прийнято.
  postTaken,

  /// Відхилено; текст — чому.
  postRefused,

  /// Нагадує вписати день народження.
  birthday,

  /// Група матиме нового власника.
  ownerSoon,

  /// Має.
  owner,

  /// До опитування додано відповідь; текст — яку.
  answerMore,

  /// Прибрано.
  answerGone,

  /// Створено бота.
  botMade,

  /// Бота додано.
  botAdded,

  /// Дзвінок удвох; число — секунди.
  call,

  /// Не відповіли.
  callMissed,

  /// Відхилили.
  callRefused,

  /// Таймер; число — секунди, 0 — вимкнено.
  timer,

  /// Сказане ботом чи Telegram, як воно є.
  said,

  /// Зробив знімок екрана.
  screenshot,

  /// Передав боту документи з Telegram Passport.
  documents,

  /// Операція з гаманцем.
  wallet,

  /// Пропозиція щодо подарунка.
  giftOffer,

  /// Група перейшла до іншої спільноти.
  community,

  /// Прийшов через спільноту.
  viaCommunity,

  /// Написав без плати, хоч вона тут є.
  free,
}

/// Подробиці службового повідомлення.
final class Deed {
  const Deed(
    this.kind, {
    this.number = 0,
    this.text = '',
    this.names = const <String>[],
  });

  final DeedKind kind;

  /// Скільки чи коли.
  final int number;
  final String text;

  /// Кого стосується, окрім автора.
  final List<String> names;
}

/// Те, що є лише в декотрих повідомлень.
final class MessageReach {
  const MessageReach({
    this.keys = const <List<BotKey>>[],
    this.card,
    this.spot,
    this.contact,
    this.comments,
    this.deed,
    this.via = '',
  });

  /// Кнопки під повідомленням.
  final BotKeys keys;
  final WebCard? card;
  final Spot? spot;
  final ContactCard? contact;
  final Comments? comments;
  final Deed? deed;

  /// Бот, через якого це надіслано; порожнє — сам.
  final String via;
}

/// Команда бота.
final class BotCommand {
  const BotCommand(this.command, {this.about = '', this.bot = ''});

  /// Без косої риски.
  final String command;
  final String about;

  /// @ім'я бота без знаку: у групі ботів буває кілька.
  final String bot;
}

enum MenuKind {
  /// Меню немає.
  none,

  /// Перелік команд.
  commands,

  /// Міні-застосунок.
  app,
}

enum PressStep {
  /// Бот відповів, казати нічого.
  done,

  /// Коротке слово бота: `text`.
  toast,

  /// Те саме, але треба, щоб людина прочитала.
  alert,

  /// Цього ще не вміємо: `later`.
  later,

  /// Бот не відповів або сервер відмовив.
  failed,

  /// Бот `bot` просить телефон: спитати людину.
  askPhone,

  /// Бот просить місце.
  askPlace,

  /// Сайт `text` просить увійти.
  askLogin,

  /// Скопіювати `text`.
  copy,

  /// Вставити `text` у поле.
  fill,

  /// Скласти опитування.
  poll,

  /// Вибрати, ким поділитись із ботом: `whom`.
  askPeer,
}

enum PeerWanted {
  /// Людину чи бота.
  person,

  /// Групу.
  group,

  /// Канал.
  channel,
}

/// На що погодилась людина, натискаючи кнопку.
@immutable
final class PressConsent {
  const PressConsent({
    this.sure = false,
    this.write = false,
    this.phone = false,
    this.plain = false,
  });

  /// Прочитала й погодилась.
  final bool sure;

  /// Дозволяє боту писати.
  final bool write;

  /// Дає сайту свій телефон.
  final bool phone;

  /// Відкрити сайт, але не входити.
  final bool plain;

  @override
  String toString() => <String>[
    if (sure) 'sure',
    if (write) 'write',
    if (phone) 'phone',
    if (plain) 'plain',
  ].join('+');
}

enum ThingKind {
  /// Посилання картки.
  card,

  /// Місце — на карті в браузері.
  place,

  /// Додати контакт до своїх.
  contact,

  /// Коментарі до допису.
  comments,
}

enum InlineStep {
  /// Такого бота немає або питати його нічого: місце для знайденого сховати.
  none,

  /// Перший запит до цього бота: спершу сказати людині, що він побачить набране.
  ask,

  /// Питаємо.
  loading,

  /// Відповів.
  ready,

  /// Не відповів.
  failed,
}

/// Одне зі знайденого ботом.
final class InlineItem {
  const InlineItem({
    this.title = '',
    this.about = '',
    this.doc,
    this.seconds = 0,
  });

  final String title;
  final String about;

  /// Картинка чи файл; `null` — лише слова.
  final StockDoc? doc;

  /// Скільки триває, секунд; 0 — не триває.
  final int seconds;
}

enum InlineAct {
  /// Наступна частина.
  more,

  /// Людина знає, що бот бачить набране: можна питати. Лише після [InlineStep.ask].
  trust,

  /// Натиснуто кнопку над знайденим: перейти до бота.
  button,
}

enum HintKind {
  /// Учасників чату.
  people,

  /// Хештеги, які людина писала сама.
  tags,

  /// Ботів, якими вже користувались у полі.
  bots,
}

/// Підказка, що дописати.
final class Hint {
  const Hint(this.title, {this.chat = 0, this.name = '', this.photo = 0});

  /// Людина чи бот; 0 — це слово.
  final int chat;

  /// Ім'я чи хештег без знаку.
  final String title;

  /// @ім'я без знаку; порожнє — немає, тоді згадка несе номер.
  final String name;

  /// Номер фото; 0 — немає.
  final int photo;
}

enum JoinStep {
  /// Ось що це за чат: спитати людину.
  ask,

  /// Заявку надіслано: пускає адміністратор.
  requested,

  /// Запрошення більше не діє.
  expired,

  /// Забагато чатів чи учасників.
  full,

  /// Сервер просить зачекати чи не відповів.
  failed,

  /// Спершу бот чату хоче показати своє вікно, а цього ще не вміємо.
  later,

  /// Туди пускають лише за оплату, а цього ще не вміємо.
  paid,
}

/// Тег «Збереженого».
final class SavedTag {
  const SavedTag(this.mark, {this.title = '', this.count = 0});

  final ReactionMark mark;

  /// Як його назвала людина.
  final String title;
  final int count;
}

/// Усе, що збережено з одного чату.
final class SavedChat {
  const SavedChat({
    required this.topic,
    this.from = 0,
    this.kind = ChatKind.person,
    this.title = '',
    this.photo = 0,
    this.pinned = false,
    this.date = 0,
    this.text = '',
  });

  /// Тема, якою його відкрити.
  final int topic;

  /// Звідки збережено.
  final int from;
  final ChatKind kind;
  final String title;
  final int photo;
  final bool pinned;

  /// Коли збережено останнє, Unix.
  final int date;

  /// Уривок останнього.
  final String text;
}

/// Межі точного пошуку, без слів.
final class Quest {
  const Quest({
    this.room = const Room(0),
    this.filter = SearchFilter.all,
    this.from = 0,
    this.since = 0,
    this.until = 0,
    this.public = false,
    this.tag,
  });

  /// Чат 0 — усюди.
  final Room room;
  final SearchFilter filter;

  /// Чиї повідомлення; 0 — усіх.
  final int from;

  /// Не раніше, Unix; 0 — без межі.
  final int since;

  /// Раніше за це, Unix; 0 — без межі.
  final int until;

  /// Серед відкритих дописів усього Telegram: запит — хештег.
  final bool public;

  /// З цим тегом у «Збереженому».
  final ReactionMark? tag;

  @override
  String toString() => <String>[
    'chat ${room.chat}/${room.topic}',
    filter.name,
    if (from != 0) 'from $from',
    if (since != 0) 'since $since',
    if (until != 0) 'until $until',
    if (public) 'public',
    if (tag != null) 'tag ${tag!.emoji}${tag!.custom}',
  ].join(' ');
}

/// Команди цієї частини. Адреси, даних кнопки й запрошення тут немає: ядро знає їх саме.
abstract interface class ReachClient {
  /// Кнопка [key] під повідомленням [id] чи на клавіатурі, яку воно принесло. Відповідь —
  /// [KeyPressed] або `LinkFollowed`.
  void press(int chat, int id, int key, {PressConsent how});

  /// Дати боту свій телефон: лише після [PressStep.askPhone] і згоди людини.
  void givePhone(int chat, int id, int key);

  void giveSpot(int chat, int id, int key, Spot spot);

  /// Поділитись із ботом людиною чи чатом.
  void givePeer(int chat, int id, int key, int peer);

  /// Відкрити картку, карту чи коментарі або додати контакт. [sure] — людина бачила адресу.
  void open(int chat, int id, ThingKind what, {bool sure = false});

  /// У полі — «@бот запит»; порожнє — вже ні. Відповідь — [InlineFound]. `false` — задовге.
  bool askInline(int number, int chat, String text);

  void actInline(int number, InlineAct act);

  /// Надіслати знайдене: котре, від нуля.
  void pickInline(
    int number,
    int item,
    Room room, {
    ReplySpot reply = ReplySpot.none,
    bool quiet = false,
  });

  /// [text] — початок слова без знаку перед ним. Відповідь — [HintsFound].
  bool askHints(int number, Room room, HintKind what, String text);

  /// Відповідь — `PostAnswered` із цим номером.
  void sendSpot(int number, Room room, Spot spot, {ReplySpot reply});

  /// Людину зі своїх контактів; 0 — себе. Відповідь — так само.
  void sendContact(int number, Room room, int user, {ReplySpot reply});

  /// Показувати групу з темами одним чатом.
  void showFlat(int chat, {required bool on});

  /// Закріплені теми, від верхньої. `false` — їх забагато.
  bool orderTopics(int chat, List<int> topics);

  /// Чи видно розмови й теги «Збереженого». Відповідь — [SavedChanged].
  void showSaved({required bool on});

  /// Відповідь на [JoinAsked].
  void answerJoin(int number, {required bool yes});

  /// Відповідь — `Found` із цим номером. `false` — запит задовгий.
  bool find(int number, Quest quest, String query);

  /// Точка з набраного: координати або посилання карт. `null` — її там немає.
  Spot? readSpot(String text);
}

/// Що каже ядро.
sealed class ReachNews {
  const ReachNews();
}

/// Клавіатура бота замість звичайної.
final class BoardChanged extends ReachNews {
  const BoardChanged({
    required this.chat,
    this.topic = 0,
    this.id = 0,
    this.once = false,
    this.fixed = false,
    this.small = false,
    this.reply = false,
    this.used = false,
    this.hint = '',
    this.keys = const <List<BotKey>>[],
  });

  final int chat;
  final int topic;

  /// Повідомлення, яке її принесло; 0 — клавіатури немає.
  final int id;

  /// Ховається після першого натискання.
  final bool once;

  /// Завжди розгорнута.
  final bool fixed;

  /// Невисокі кнопки.
  final bool small;

  /// Бот чекає на відповідь саме на це повідомлення.
  final bool reply;

  /// Нею вже скористались.
  final bool used;

  /// Що написати в порожньому полі.
  final String hint;

  /// Порожньо — бот лише чекає на відповідь.
  final BotKeys keys;

  bool get isEmpty => id == 0;
}

/// Команди ботів чату.
final class CommandsChanged extends ReachNews {
  const CommandsChanged({
    required this.chat,
    this.menu = MenuKind.none,
    this.commands = const <BotCommand>[],
  });

  final int chat;

  /// Кнопка меню: лише в розмові з самим ботом.
  final MenuKind menu;
  final List<BotCommand> commands;
}

/// Відповідь на натиснуту кнопку.
final class KeyPressed extends ReachNews {
  const KeyPressed({
    required this.chat,
    required this.id,
    required this.key,
    required this.step,
    this.text = '',
    this.bot = '',
    this.later,
    this.whom,
    this.choose = false,
    this.write = false,
    this.phone = false,
    this.quiz,
  });

  final int chat;
  final int id;
  final int key;
  final PressStep step;

  /// Слова кроку: що сказав бот, що скопіювати чи вставити, на який сайт увійти.
  final String text;

  /// Хто отримає те, про що питаємо.
  final String bot;

  /// Чого не вміємо.
  final KeyKind? later;

  /// Кого вибрати.
  final PeerWanted? whom;

  /// Вставити — у чат, який людина ще вибере.
  final bool choose;

  /// Бот хоче писати.
  final bool write;

  /// Сайт хоче телефон.
  final bool phone;

  /// Опитування мусить бути вікториною; `null` — вирішує людина.
  final bool? quiz;
}

/// Відповідь бота на набране.
final class InlineFound extends ReachNews {
  const InlineFound({
    required this.number,
    required this.step,
    this.bot = '',
    this.hint = '',
    this.gallery = false,
    this.start = true,
    this.more = false,
    this.button = '',
    this.items = const <InlineItem>[],
  });

  final int number;
  final InlineStep step;
  final String bot;

  /// Що бот підказує написати.
  final String hint;

  /// Сіткою, а не рядками.
  final bool gallery;

  /// Перша частина: попереднє забути.
  final bool start;
  final bool more;

  /// Кнопка над знайденим; порожня — її немає.
  final String button;
  final List<InlineItem> items;
}

final class HintsFound extends ReachNews {
  const HintsFound(this.number, this.hints);

  final int number;

  /// Від найдоречнішої.
  final List<Hint> hints;
}

/// Чат, куди кличе посилання.
final class JoinAsked extends ReachNews {
  const JoinAsked({
    required this.number,
    this.step = JoinStep.ask,
    this.title = '',
    this.about = '',
    this.channel = false,
    this.members = 0,
    this.names = const <String>[],
    this.request = false,
    this.trust = Trust.none,
  });

  final int number;
  final JoinStep step;
  final String title;
  final String about;
  final bool channel;
  final int members;

  /// Кого з учасників людина знає.
  final List<String> names;

  /// Приєднатись — це лише подати заявку.
  final bool request;
  final Trust trust;
}

/// Розмови й теги «Збереженого».
final class SavedChanged extends ReachNews {
  const SavedChanged({
    this.chat = 0,
    this.loading = false,
    this.premium = false,
    this.tags = const <SavedTag>[],
    this.chats = const <SavedChat>[],
  });

  /// Сам чат «Збережене».
  final int chat;
  final bool loading;

  /// Чи вміє сервер шукати за тегом: без Premium — ні.
  final bool premium;
  final List<SavedTag> tags;

  /// Від закріплених і новіших.
  final List<SavedChat> chats;
}
