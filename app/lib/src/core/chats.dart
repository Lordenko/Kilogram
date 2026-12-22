/// Чати, якими їх віддає ядро: рядки списку, шапка, частина історії. Те саме, що `kg_ipc::chats`;
/// лише показуване (інваріант 17).
library;

/// З ким чат.
enum ChatKind { person, bot, saved, group, channel }

/// Що в повідомленні. Медіа поки лише названо.
enum Content {
  text,
  photo,
  video,
  videoNote,
  voice,
  audio,
  animation,
  sticker,
  file,
  contact,
  location,
  poll,
  story,

  /// Зникає після перегляду: ні вмісту, ні збереження (інваріант 15).
  oneTime,

  /// Те, чого ця версія не показує.
  unsupported,
  joined,
  left,
  created,
  renamed,
  photoChanged,
  pinned,
  call,
  timerChanged,
  service;

  /// Не чиєсь повідомлення, а подія чату: рядок посередині.
  bool get isService => index >= joined.index;
}

/// Чи дійшло своє повідомлення до сервера.
enum Delivery {
  /// На сервері; і всі чужі — теж.
  sent,

  /// Чекає на зв'язок.
  pending,

  /// Сервер відмовив: надіслати ще раз чи прибрати.
  failed,
}

/// Рядок списку чатів.
final class ChatRow {
  const ChatRow({
    required this.chat,
    required this.kind,
    required this.title,
    this.author = '',
    this.out = false,
    this.read = false,
    this.delivery = Delivery.sent,
    this.content = Content.text,
    this.text = '',
    this.date = 0,
    this.unread = 0,
    this.marked = false,
    this.pinned = false,
    this.archived = false,
  });

  final int chat;
  final ChatKind kind;

  /// Порожня — акаунт видалено.
  final String title;

  /// Хто написав останнє повідомлення групи; порожнє — не показувати.
  final String author;

  /// Чи своє останнє повідомлення.
  final bool out;

  /// Чи прочитала його інша сторона.
  final bool read;
  final Delivery delivery;
  final Content content;

  /// Уривок тексту без переносів чи подробиця вмісту.
  final String text;

  /// Час останнього повідомлення, Unix; 0 — повідомлень немає.
  final int date;
  final int unread;

  /// Позначено непрочитаним руками.
  final bool marked;
  final bool pinned;

  /// Такі йдуть після решти.
  final bool archived;
}

/// Вікно списку чатів: рядки від [first] з [total].
final class ChatList {
  const ChatList({
    this.first = 0,
    this.total = 0,
    this.loading = true,
    this.rows = const <ChatRow>[],
  });

  final int first;
  final int total;

  /// Ще завантажується: чатів буде більше.
  final bool loading;
  final List<ChatRow> rows;
}

/// Шапка відкритого чату.
final class ChatInfo {
  const ChatInfo({
    required this.chat,
    required this.kind,
    required this.title,
    this.canWrite = true,
    this.protected = false,
    this.readOut = 0,
    this.readIn = 0,
    this.unread = 0,
  });

  final int chat;
  final ChatKind kind;

  /// Порожня — акаунт видалено.
  final String title;
  final bool canWrite;

  /// Копіювати звідси заборонено.
  final bool protected;

  /// До якого повідомлення прочитала інша сторона.
  final int readOut;

  /// До якого прочитали ми.
  final int readIn;
  final int unread;
}

/// Повідомлення.
final class Message {
  const Message({
    required this.id,
    required this.date,
    this.was = 0,
    this.edited = false,
    this.out = false,
    this.delivery = Delivery.sent,
    this.author = '',
    this.authorId = 0,
    this.content = Content.text,
    this.text = '',
    this.detail = '',
    this.reply,
    this.canEdit = false,
    this.canRevoke = false,
    this.canDelete = false,
    this.protected = false,
  });

  /// Додатний — від сервера; від'ємний — ще не надіслане, що менший, то новіше.
  final int id;

  /// Номер, який було, доки не дійшло; 0 — не було.
  final int was;

  /// Unix.
  final int date;
  final bool edited;

  /// Чи своє.
  final bool out;
  final Delivery delivery;

  /// Порожнє — зрозуміло й так.
  final String author;

  /// Однакове в одного автора.
  final int authorId;
  final Content content;

  /// Текст чи підпис.
  final String text;

  /// Подробиця вмісту: ім'я файла, питання, емодзі стікера.
  final String detail;
  final Reply? reply;
  final bool canEdit;

  /// Чи можна видалити в усіх.
  final bool canRevoke;

  /// Чи можна видалити лише в себе.
  final bool canDelete;

  /// Копіювати заборонено.
  final bool protected;
}

/// Повідомлення, на яке відповідають.
final class Reply {
  const Reply({
    required this.id,
    this.author = '',
    this.content = Content.text,
    this.text = '',
  });

  /// 0 — перейти нема куди.
  final int id;

  /// Порожнє — невідомо.
  final String author;

  /// `null` — самого повідомлення тут немає.
  final Content? content;
  final String text;
}

enum HistoryPart {
  /// Чат відкрито: попереднє вікно забути.
  opened,
  older,
  newer,
}

/// Частина історії, від старіших до новіших, без пропусків.
final class History {
  const History({
    required this.chat,
    required this.part,
    this.start = false,
    this.end = false,
    this.at = 0,
    this.messages = const <Message>[],
  });

  final int chat;
  final HistoryPart part;

  /// Старіших немає.
  final bool start;

  /// Новіших немає: наступні прийдуть самі.
  final bool end;

  /// До якого повідомлення прокрутити; 0 — до кінця.
  final int at;
  final List<Message> messages;
}

enum ChatRefusal { offline, forbidden, tooLong, gone, tooMany, other }
