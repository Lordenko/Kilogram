/// Чати, якими їх віддає ядро: рядки списку, шапка, частина історії, фото й файли. Те саме, що
/// `kg_ipc::chats` і `kg_ipc::files`; лише показуване (інваріант 17).
library;

import 'dart:typed_data';

import 'media.dart';
import 'talk.dart';

/// З ким чат.
enum ChatKind {
  person,
  bot,
  saved,
  group,
  channel,

  /// Наскрізь зашифрований, із людиною; живе лише на двох пристроях.
  secret,
}

/// Чи відкривали одноразове.
enum OnceStage {
  /// Не одноразове або невідомо: казати нічого.
  no,

  /// Чуже фото, яке можна відкрити тут.
  fresh,

  /// Чуже, вже відкрите.
  viewed,

  /// Чуже, ще не відкрите, але ця версія його не показує.
  foreign,

  /// Своє; сервер ще не казав, що його відкрили.
  waiting,

  /// Своє, і співрозмовник його відкрив.
  seen,
}

/// Що в повідомленні. Чого показати ще не вміємо (`content/contents.dart`), те зберігаємо у файл.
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

  /// Автовидалення; у секретному чаті подробиця — секунди.
  timerChanged,
  service,

  /// Запрошення в секретний чат.
  secretInvite,

  /// У секретному чаті зроблено знімок екрана.
  screenshot,

  /// Копіювати й пересилати заборонено чи знову можна; подробиця — `1` чи `0`.
  guarded,

  /// Просять знову дозволити копіювати; подробиця `1` — відповіді вже не треба.
  guardAsked,

  /// Історію очищено: сервер лишає це замість останнього стертого.
  cleared;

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
    this.more = const ChatRowMore(),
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
  final ChatRowMore more;
}

/// Вікно списку чатів: рядки від [first] з [total].
final class ChatList {
  const ChatList({
    this.place = ChatPlace.all,
    this.first = 0,
    this.total = 0,
    this.loading = true,
    this.rows = const <ChatRow>[],
  });

  final ChatPlace place;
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
    this.secret,
    this.more = const ChatMore(),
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

  /// Лише в секретного чату.
  final SecretInfo? secret;
  final ChatMore more;
}

/// На якому кроці секретний чат.
enum SecretStage {
  /// Ми запросили й чекаємо на згоду.
  waiting,

  /// Запросили нас.
  invited,

  /// Ми згодились, а сервер ще не підтвердив.
  joining,

  /// Можна писати.
  open,

  /// Назавжди: лишилась історія.
  closed,
}

/// Чим секретний чат відрізняється від решти.
final class SecretInfo {
  const SecretInfo({
    required this.stage,
    this.timer = 0,
    this.keyPrint = const <int>[],
  });

  /// Байтів у відбитку (`PRINT_LEN` у `kg-ipc`).
  static const int printLength = 36;

  final SecretStage stage;

  /// Скільки секунд живуть нові повідомлення після прочитання; 0 — завжди.
  final int timer;

  /// Відбиток ключа, а не ключ: за ним двоє звіряють, що посередині нікого. Порожній — ключа ще
  /// немає.
  final List<int> keyPrint;

  /// Неповний відбиток гірший за жоден: звіряти за ним означало б повірити недоказаному.
  bool get hasPrint => keyPrint.length == printLength;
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
    this.authorPhoto = 0,
    this.content = Content.text,
    this.text = '',
    this.detail = '',
    this.reply,
    this.canEdit = false,
    this.canRevoke = false,
    this.canDelete = false,
    this.protected = false,
    this.media,
    this.once = OnceStage.no,
    this.album = 0,
    this.more = const MessageMore(),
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

  /// Номер фото автора; 0 — немає.
  final int authorPhoto;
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

  /// Фото чи файл, який можна забрати.
  final Media? media;

  /// Чи відкривали одноразове.
  final OnceStage once;
  final MessageMore more;

  /// Однаковий у сусідніх, надісланих разом; 0 — не в альбомі.
  final int album;

  /// Своє, якого сервер ще не прийняв. У секретному чаті номер у такого вже справжній.
  bool get isLeaving => id < 0 || delivery == Delivery.pending;

  /// Одноразове, яке можна відкрити тут.
  bool get canOpen => once == OnceStage.fresh;

  /// Коли співрозмовник відкрив одноразове, Unix; 0 — сервер не сказав.
  int get seenAt => once == OnceStage.seen ? int.tryParse(detail) ?? 0 : 0;

  /// Те, що можна показати й зберегти: в одноразового такого немає, навіть якби ядро його дало
  /// (інваріант 15).
  Media? get file => content == Content.oneTime ? null : media;

  /// Те, що людина надіслала сама: картинка картки й карта — лише прикраса до тексту чи місця.
  Media? get sentFile => switch (content) {
    Content.text || Content.location => null,
    _ => file,
  };
}

/// Фото чи файл повідомлення.
final class Media {
  const Media({
    this.width = 0,
    this.height = 0,
    this.size = 0,
    this.picture = false,
    this.save = false,
    this.tiny,
    this.kind = MediaKind.file,
    this.voice,
    this.film,
    this.song,
    this.spoiler = false,
  });

  /// Сторони зі слів відправника: сама картинка може бути й іншою; 0 — невідомо.
  final int width;
  final int height;

  /// Байтів.
  final int size;

  /// Картинку можна показати.
  final bool picture;

  /// Файл можна зберегти.
  final bool save;

  /// Мініатюра: місце під картинку не порожнє, доки її немає.
  final Pixels? tiny;
  final MediaKind kind;

  /// Лише в голосового.
  final Voice? voice;

  /// Лише у відео, кружечка й анімації.
  final FilmPreview? film;

  /// Лише в музики: скільки триває, секунд; 0 — невідомо.
  final int? song;

  /// Відправник сховав: показати — лише з натиску.
  final bool spoiler;

  /// Чи рухається.
  bool get moves => kind == MediaKind.vector || kind == MediaKind.clip;

  /// Чи відкривається на все вікно: кружечок грає там, де він є.
  bool get opens => picture || kind == MediaKind.video || kind == MediaKind.gif;

  /// Стікер будь-якого виду.
  bool get isSticker => moves || kind == MediaKind.sticker;

  /// Чи є нерухома картинка: фото, стікер, один кадр векторного чи обкладинка відео.
  bool get still =>
      picture || kind.isFilm || isSticker && kind != MediaKind.clip;
}

/// Уже декодована картинка: стиснутих байтів UI не бачить (інваріант 10).
final class Pixels {
  const Pixels({required this.width, required this.height, required this.rgba});

  final int width;
  final int height;

  /// Рядок за рядком, кольори помножено на прозорість; прозорим буває лише стікер.
  final Uint8List rgba;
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
    this.topic = 0,
    this.start = false,
    this.end = false,
    this.at = 0,
    this.messages = const <Message>[],
  });

  final int chat;

  /// 0 — без теми.
  final int topic;
  final HistoryPart part;

  /// Старіших немає.
  final bool start;

  /// Новіших немає: наступні прийдуть самі.
  final bool end;

  /// До якого повідомлення прокрутити; 0 — до кінця.
  final int at;
  final List<Message> messages;
}

enum ChatRefusal {
  offline,
  forbidden,
  tooLong,
  gone,
  tooMany,

  /// Файл треба вкласти знову.
  attach,

  /// Приєднатись дозволяє адміністратор: заявку надіслано.
  requested,
  other,
}

/// Чому з файлом не вийшло.
enum FileTrouble {
  /// Людина передумала: казати їй про це нема чого.
  cancelled,
  gone,
  forbidden,
  noSpace,
  tooLarge,
  empty,
  unreadable,

  /// Змінився, поки його читали.
  changed,

  /// Зайнято іншим файлом.
  busy,

  /// Вибрано більше, ніж іде за раз.
  tooMany,

  /// Системного діалогу файлів немає.
  noDialog,

  /// Автозавантаження вимкнено: забирається з натиску.
  off,
  other,
}

/// Наскільки потрібна картинка (`kg_ipc::Need`).
enum PictureNeed {
  /// Ще не видно, але до неї вже недалеко.
  ahead,

  /// Перед очима.
  seen,

  /// Людина натиснула: діє й тоді, коли автозавантаження вимкнено.
  tapped,
}
