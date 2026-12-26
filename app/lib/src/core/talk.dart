/// Теми, папки, закріплене, чернетки, пересилання й пошук. Те саме, що `kg_ipc::talk`, `marks` і
/// `search`; лише показуване (інваріант 17).
library;

import 'package:flutter/foundation.dart';

import 'acts.dart';
import 'chats.dart';
import 'duty.dart';
import 'reach.dart' show Deed, MessageReach;

/// Символів у назві папки: довшої сервер не бере.
const int folderTitleMax = 12;

/// Команди розмов. Відмову ядро каже подією `ChatRefused`; про папки — з чатом 0.
abstract interface class TalkClient {
  /// Яке вікно списку тем групи видно; рядків 0 — уже не видно. Відповідь — [TopicsChanged], і
  /// далі щоразу, як воно зміниться.
  void showTopics(int chat, {required int first, required int count});

  /// Відкрити тему біля повідомлення [at]; 0 — з кінця. Далі все як із чатом.
  void openTopic(int chat, int topic, {int at = 0});

  /// Створити тему. `false` — назва задовга: ядру нічого не надіслано.
  bool createTopic(int chat, String title, {int color = 0, int icon = 0});

  /// `false` — як у [createTopic].
  bool renameTopic(int chat, int topic, String title, {int icon = 0});

  /// Закрити тему чи відкрити знову.
  void closeTopic(int chat, int topic, {required bool on});

  void pinTopic(int chat, int topic, {required bool on});

  /// Сховати «General» чи показати.
  void hideTopic(int chat, int topic, {required bool on});

  /// Видалити тему з усіма повідомленнями — в усіх.
  void deleteTopic(int chat, int topic);

  /// Показувати папки. Відповідь — [FoldersChanged], і далі щоразу, як вони зміняться.
  void watchFolders();

  /// Склад папки. Відповідь — [FolderShown].
  void showFolder(int id);

  /// Створити папку (номер 0) чи змінити; [local] — лише на цьому пристрої, діє для нової.
  /// `false` — назва задовга чи чатів забагато.
  bool saveFolder(FolderBody folder, {bool local = false});

  /// Видалити папку; чати лишаються.
  void deleteFolder(int id);

  /// Новий порядок папок; 0 — «усі чати». `false` — їх забагато.
  bool orderFolders(List<int> ids);

  /// Усі закріплені чати списку, від верхнього. `false` — їх забагато.
  bool orderPinnedChats(ChatPlace place, List<int> chats);

  /// Приєднатись до каналу чи групи або вийти.
  void joinChat(int chat, {required bool on});

  /// Закріпити повідомлення: [loud] — сповістити всіх, [both] — у чаті удвох і в співрозмовника.
  void pinMessage(int chat, int id, {required bool loud, required bool both});

  void unpinMessage(int chat, int id);

  void unpinAll(int chat);

  /// Переслати повідомлення [ids] одного чату; чат [to] 0 — «Збережене». `false` — їх забагато.
  bool forward(
    List<int> ids, {
    required int from,
    required int to,
    int topic = 0,
    ForwardLook look = ForwardLook.whole,
  });

  /// Набране й не надіслане; порожній текст — стерте. `false` — задовге.
  bool saveDraft(Draft draft);

  /// Шукати; [chat] 0 — усюди. Номер [search] дає UI: з ним приходить [Found]. `false` — запит
  /// задовгий.
  bool search(
    int search,
    String query, {
    int chat = 0,
    int topic = 0,
    SearchFilter filter = SearchFilter.all,
  });

  /// Наступні повідомлення цього пошуку.
  void moreFound(int search);

  void stopSearch();

  /// Відповідь — [ChatPrefsChanged].
  void askChatPrefs();

  /// Відповідь — [ChatPrefsChanged]: показувати слід її.
  void setChatPrefs(ChatPrefs prefs);
}

/// Вид списку чатів.
enum ChatPlaceKind {
  /// Усе: архівні — після решти.
  all,

  /// Без архіву.
  main,
  archive,
  folder,
}

/// Який список чатів.
@immutable
final class ChatPlace {
  const ChatPlace(this.kind, {this.folder = 0});

  const ChatPlace.folder(this.folder) : kind = ChatPlaceKind.folder;

  static const ChatPlace all = ChatPlace(ChatPlaceKind.all);
  static const ChatPlace main = ChatPlace(ChatPlaceKind.main);
  static const ChatPlace archive = ChatPlace(ChatPlaceKind.archive);

  final ChatPlaceKind kind;

  /// Номер папки; у решти 0.
  final int folder;

  @override
  bool operator ==(Object other) =>
      other is ChatPlace && other.kind == kind && other.folder == folder;

  @override
  int get hashCode => Object.hash(kind, folder);
}

/// Чим позначено частину тексту.
enum MarkKind {
  bold,
  italic,
  underline,
  strike,

  /// Сховане, доки не торкнутись.
  spoiler,
  code,

  /// Блок коду; подробиця — мова.
  pre,
  quote,
  foldedQuote,

  /// Посилання, текст якого — не адреса: перед переходом показати адресу з подробиці.
  link,

  /// Людина без @імені; число — її номер.
  person,

  /// Власний емодзі; число — номер картинки.
  emoji,
  mention,
  hashtag,
  command,
  url,
  email,
  phone,
  cashtag,
  card,
}

/// Оформлення частини тексту: [len] одиниць UTF-16 від [start], тобто як у `String`.
final class Mark {
  const Mark(
    this.kind,
    this.start,
    this.len, {
    this.detail = '',
    this.number = 0,
  });

  final MarkKind kind;
  final int start;
  final int len;
  final String detail;
  final int number;

  int get end => start + len;
}

/// Від кого переслано.
final class Origin {
  const Origin({this.name = '', this.chat = 0});

  /// Порожнє — невідоме.
  final String name;

  /// Чат, куди можна перейти; 0 — нікуди.
  final int chat;
}

/// Подробиці повідомлення.
final class MessageMore {
  const MessageMore({
    this.topic = 0,
    this.marks = const <Mark>[],
    this.origin,
    this.pinned = false,
    this.canForward = false,
    this.canPin = false,
    this.rank = '',
    this.reactions = const <Reaction>[],
    this.poll,
    this.stirs = false,
    this.reach,
  });

  /// 0 — без теми.
  final int topic;
  final List<Mark> marks;

  /// `null` — не переслане.
  final Origin? origin;
  final bool pinned;
  final bool canForward;

  /// Закріпити чи відкріпити.
  final bool canPin;

  /// Звання автора в групі; порожнє — немає (F73).
  final String rank;
  final List<Reaction> reactions;
  final Poll? poll;

  /// Згадка чи реакція, якої людина ще не бачила.
  final bool stirs;

  /// Кнопки, картка, місце, контакт, коментарі, подія; `null` — нічого з цього.
  final MessageReach? reach;
}

/// Подробиці відкритого чату.
final class ChatMore {
  const ChatMore({
    this.forum = false,
    this.topic,
    this.canPin = false,
    this.muted = false,
    this.canJoin = false,
    this.canLeave = false,
    this.trust = Trust.none,
    this.photo = 0,
    this.acts = const ChatActs(),
    this.mentions = 0,
    this.reactions = 0,
    this.lives = 0,
    this.flat = false,
  });

  /// Група з темами.
  final bool forum;

  /// Відкрита тема; `null` — розмова без тем.
  final Topic? topic;
  final bool canPin;
  final bool muted;

  /// Нас тут немає, але приєднатись можна.
  final bool canJoin;
  final bool canLeave;

  final Trust trust;

  /// Номер фото; 0 — немає.
  final int photo;

  final ChatActs acts;

  /// Скільки згадок, яких людина ще не бачила.
  final int mentions;
  final int reactions;

  /// Скільки секунд живуть нові повідомлення; 0 — завжди.
  final int lives;

  /// Група з темами, яку людина показує одним чатом.
  final bool flat;
}

/// Подробиці рядка списку чатів.
final class ChatRowMore {
  const ChatRowMore({
    this.forum = false,
    this.muted = false,
    this.draft = '',
    this.trust = Trust.none,
    this.photo = 0,
    this.acts = const ChatActs(),
    this.tags = const <int>[],
    this.mentions = 0,
    this.reactions = 0,
    this.deed,
  });

  /// Група з темами: відкривати список тем, а не історію.
  final bool forum;
  final bool muted;

  /// Уривок чернетки; порожній — її немає.
  final String draft;
  final Trust trust;

  /// Номер фото; 0 — немає.
  final int photo;

  final ChatActs acts;

  /// Папки, теги яких тут показати.
  final List<int> tags;

  /// Скількох згадок і реакцій на своє людина ще не бачила.
  final int mentions;
  final int reactions;

  /// Що сталось, якщо останнє — подія.
  final Deed? deed;
}

/// Тема групи.
final class Topic {
  const Topic({
    required this.topic,
    required this.title,
    this.color = 0,
    this.icon = 0,
    this.closed = false,
    this.hidden = false,
    this.pinned = false,
    this.muted = false,
    this.canEdit = false,
  });

  /// 1 — «General».
  final int topic;
  final String title;

  /// Колір значка, RGB.
  final int color;

  /// Емодзі замість значка; 0 — немає.
  final int icon;

  /// Писати можуть лише адміністратори.
  final bool closed;
  final bool hidden;
  final bool pinned;
  final bool muted;

  /// Перейменувати, закрити й відкрити.
  final bool canEdit;
}

/// Рядок списку тем: поля — як у [ChatRow].
final class TopicRow {
  const TopicRow({
    required this.info,
    this.author = '',
    this.out = false,
    this.read = false,
    this.delivery = Delivery.sent,
    this.content = Content.text,
    this.text = '',
    this.date = 0,
    this.unread = 0,
    this.draft = '',
    this.mentions = 0,
    this.reactions = 0,
    this.deed,
  });

  final Topic info;
  final String author;
  final bool out;
  final bool read;
  final Delivery delivery;
  final Content content;
  final String text;
  final int date;
  final int unread;
  final String draft;
  final int mentions;
  final int reactions;
  final Deed? deed;
}

/// Папка.
final class Folder {
  const Folder({
    required this.id,
    this.title = '',
    this.emoticon = '',
    this.unread = 0,
  });

  /// 0 — «усі чати», від'ємний — лише на цьому пристрої.
  final int id;

  /// В «усіх чатів» порожня.
  final String title;

  /// Емодзі-значок; порожній — немає.
  final String emoticon;

  /// Скільки в ній чатів із непрочитаним.
  final int unread;
}

/// Кого папка бере сама і кого минає.
final class FolderRules {
  const FolderRules({
    this.contacts = false,
    this.strangers = false,
    this.groups = false,
    this.channels = false,
    this.bots = false,
    this.noMuted = false,
    this.noRead = false,
    this.noArchived = false,
  });

  final bool contacts;
  final bool strangers;
  final bool groups;
  final bool channels;
  final bool bots;
  final bool noMuted;
  final bool noRead;
  final bool noArchived;

  FolderRules copyWith({
    bool? contacts,
    bool? strangers,
    bool? groups,
    bool? channels,
    bool? bots,
    bool? noMuted,
    bool? noRead,
    bool? noArchived,
  }) => FolderRules(
    contacts: contacts ?? this.contacts,
    strangers: strangers ?? this.strangers,
    groups: groups ?? this.groups,
    channels: channels ?? this.channels,
    bots: bots ?? this.bots,
    noMuted: noMuted ?? this.noMuted,
    noRead: noRead ?? this.noRead,
    noArchived: noArchived ?? this.noArchived,
  );
}

/// Чат, названий у папці прямо.
final class FolderChat {
  const FolderChat(this.chat, {this.how = 0, this.title = ''});

  final int chat;

  /// −1 — вилучено, 0 — додано, більше — закріплено, більше — вище.
  final int how;
  final String title;
}

/// Склад папки.
final class FolderBody {
  const FolderBody({
    this.id = 0,
    this.title = '',
    this.emoticon = '',
    this.rules = const FolderRules(),
    this.shared = false,
    this.chats = const <FolderChat>[],
  });

  final int id;
  final String title;
  final String emoticon;
  final FolderRules rules;

  /// Спільна за посиланням: складу змінити не можна.
  final bool shared;
  final List<FolderChat> chats;
}

/// Набране й не надіслане.
final class Draft {
  const Draft({
    required this.chat,
    this.topic = 0,
    this.reply = ReplySpot.none,
    this.text = '',
    this.marks = const <Mark>[],
  });

  final int chat;
  final int topic;

  final ReplySpot reply;

  /// Порожній — чернетки немає.
  final String text;
  final List<Mark> marks;
}

/// Що робить той, хто набирає.
enum TypingAct {
  nothing,
  text,
  voice,
  video,
  round,
  photo,
  file,
  sticker,
  game,
}

/// Чим шукати.
enum SearchFilter { all, media, files, links, voice, music }

/// Що прибрати з пересланого.
enum ForwardLook {
  /// Нічого: видно, від кого.
  whole,
  noAuthor,

  /// Автора й підписи.
  noCaption,
}

/// Знайдений чат.
final class FoundChat {
  const FoundChat({
    required this.chat,
    required this.kind,
    this.title = '',
    this.name = '',
    this.known = false,
    this.trust = Trust.none,
    this.photo = 0,
  });

  final int chat;
  final ChatKind kind;
  final String title;

  /// Публічне ім'я; порожнє — немає.
  final String name;

  /// Свій: зі списку чатів чи контактів.
  final bool known;

  /// Що про нього каже Telegram.
  final Trust trust;

  /// Номер фото; 0 — немає чи його не дадуть.
  final int photo;
}

/// Знайдене повідомлення.
final class FoundMessage {
  const FoundMessage({
    required this.chat,
    required this.id,
    required this.kind,
    this.topic = 0,
    this.title = '',
    this.author = '',
    this.out = false,
    this.content = Content.text,
    this.text = '',
    this.date = 0,
  });

  final int chat;
  final int topic;
  final int id;

  /// Хто цей чат.
  final ChatKind kind;
  final String title;
  final String author;
  final bool out;
  final Content content;

  /// Уривок біля знайденого слова.
  final String text;
  final int date;
}

/// Про що перепитувати.
final class ChatPrefs {
  const ChatPrefs({
    this.confirm = false,
    this.forAll = true,
    this.previews = false,
  });

  /// Перед надсиланням.
  final bool confirm;

  /// «Видалити в усіх» вибрано одразу.
  final bool forAll;

  /// Просити Telegram показати, що за посиланням: тоді він ходить туди сам (F28).
  final bool previews;

  ChatPrefs copyWith({bool? confirm, bool? forAll, bool? previews}) =>
      ChatPrefs(
        confirm: confirm ?? this.confirm,
        forAll: forAll ?? this.forAll,
        previews: previews ?? this.previews,
      );
}

/// Новина про розмови.
sealed class TalkNews {
  const TalkNews();
}

/// Вікно списку тем: рядки від [first] з [total]. Замінює попереднє.
final class TopicsChanged extends TalkNews {
  const TopicsChanged({
    required this.chat,
    this.first = 0,
    this.total = 0,
    this.loading = false,
    this.canCreate = false,
    this.canManage = false,
    this.rows = const <TopicRow>[],
  });

  final int chat;
  final int first;
  final int total;

  /// Ще завантажується.
  final bool loading;
  final bool canCreate;

  /// Закріплювати, ховати й видаляти.
  final bool canManage;
  final List<TopicRow> rows;
}

/// Папки в порядку людини.
final class FoldersChanged extends TalkNews {
  const FoldersChanged({
    this.folders = const <Folder>[],
    this.archived = 0,
    this.archivedUnread = 0,
  });

  final List<Folder> folders;

  /// Скільки чатів в архіві.
  final int archived;

  /// Скільки з них із непрочитаним.
  final int archivedUnread;
}

/// Склад папки, про яку питали.
final class FolderShown extends TalkNews {
  const FolderShown(this.folder);

  final FolderBody folder;
}

/// Закріплені повідомлення відкритої розмови, від найновішого.
final class PinsChanged extends TalkNews {
  const PinsChanged({
    required this.chat,
    this.topic = 0,
    this.total = 0,
    this.messages = const <Message>[],
  });

  final int chat;
  final int topic;

  /// Усього; у [messages] їх може бути менше.
  final int total;
  final List<Message> messages;
}

/// Чернетка: після відкриття розмови й коли її змінив інший пристрій.
final class DraftChanged extends TalkNews {
  const DraftChanged(this.draft);

  final Draft draft;
}

/// Хтось набирає. Кінця сервер може й не сказати: діє [lasts].
final class TypingChanged extends TalkNews {
  const TypingChanged({
    required this.chat,
    required this.who,
    required this.act,
    this.topic = 0,
    this.name = '',
  });

  /// Стільки ж чекають і офіційні клієнти: доки людина набирає, про це кажуть частіше.
  static const Duration lasts = Duration(seconds: 6);

  final int chat;
  final int topic;

  /// Однакове в однієї людини.
  final int who;

  /// Порожнє — зрозуміло й так.
  final String name;
  final TypingAct act;
}

/// Слово самого Telegram.
final class NoticeArrived extends TalkNews {
  const NoticeArrived(
    this.text, {
    this.marks = const <Mark>[],
    this.popup = false,
  });

  final String text;
  final List<Mark> marks;

  /// Показати одразу поверх усього.
  final bool popup;
}

/// Знайдене: кожна наступна з тим самим [search] додає до попередньої.
final class Found extends TalkNews {
  const Found({
    required this.search,
    this.loading = false,
    this.more = false,
    this.total = 0,
    this.trouble,
    this.chats = const <FoundChat>[],
    this.messages = const <FoundMessage>[],
  });

  final int search;
  final bool loading;

  /// Є ще: [TalkClient.moreFound].
  final bool more;

  /// Скільки повідомлень усього; 0 — невідомо чи немає.
  final int total;
  final ChatRefusal? trouble;
  final List<FoundChat> chats;
  final List<FoundMessage> messages;
}

/// Про що перепитувати.
final class ChatPrefsChanged extends TalkNews {
  const ChatPrefsChanged(this.prefs);

  final ChatPrefs prefs;
}
