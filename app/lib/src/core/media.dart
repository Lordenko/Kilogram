/// Голосові, стікери й вибрані файли, якими їх віддає ядро. Те саме, що `kg_ipc::play` і
/// `kg_ipc::files`; лише показуване (інваріант 17).
library;

import 'talk.dart' show Mark;

/// Чим медіа є для екрана.
enum MediaKind {
  /// Лише файл.
  file,

  /// Фото чи картинка.
  picture,

  /// Нерухомий стікер.
  sticker,

  /// Векторний стікер: у русі або одним кадром.
  vector,

  /// Відеостікер: лише в русі.
  clip,

  voice,
  video,

  /// Кружечок: коротке відео зі звуком, яке грає просто в чаті.
  round,

  /// Анімація: відео без звуку, яке повторюється.
  gif,

  /// Музика: грає чергою.
  music;

  /// Кадрами, а не одною картинкою; картинкою в нього — обкладинка.
  bool get isFilm => this == video || this == round || this == gif;
}

/// Відео: те, що відомо й без файла.
final class FilmPreview {
  const FilmPreview({this.seconds = 0, this.unseen = false});

  final int seconds;

  /// Кружечок ще не переглянуто: чужий — нами, свій — співрозмовником.
  final bool unseen;
}

/// Показ відео: його номер і місце — номер каналу `Texture`.
typedef FilmTake = ({int take, int place});

/// Голосове: те, що відомо й без файла.
final class Voice {
  const Voice({
    this.seconds = 0,
    this.wave = const <int>[],
    this.unheard = false,
  });

  /// Найвищий стовпчик хвилі (`LEVEL_MAX` у `kg-ipc`).
  static const int levelMax = 31;

  final int seconds;

  /// Стовпчики від 0 до [levelMax]; порожнє — відправник хвилі не дав.
  final List<int> wave;

  /// Ще не прослухано: чуже — нами, своє — співрозмовником.
  final bool unheard;
}

enum VoiceSpeed {
  usual(1),
  fast(1.5),
  twice(2);

  const VoiceSpeed(this.times);

  final double times;
}

/// Чому не грає чи не записується (`kg_ipc::PlayTrouble`).
enum PlayTrouble {
  /// Бракує пакета FFmpeg.
  noDecoder,

  /// Немає ні динаміків, ні мікрофона.
  noDevice,

  /// Камери немає, або її тримає дзвінок чи інша програма.
  noCamera,

  /// Записано замало.
  tooShort,
  gone,
  unreadable,
  noSpace,
  tooLarge,

  /// Автозавантаження вимкнено: піде з натиску.
  off,
  other;

  /// Повтор цього не змінить. Решту — мережу чи чергу, що підвели на мить, — варто просити знову.
  bool get isFinal => this == noDecoder || this == gone || this == unreadable;
}

/// Як надіслати один із вибраних файлів.
final class PickedLook {
  const PickedLook(
    this.place, {
    this.photo = false,
    this.spoiler = false,
    this.text = '',
    this.marks = const <Mark>[],
  });

  /// Котрий, від 0.
  final int place;

  /// Як фото чи відео: зменшене, без координат і решти метаданих. Ні — файлом, яким він є.
  final bool photo;

  /// Сховати під спойлером: лише фото й відео.
  final bool spoiler;

  /// Свій підпис; порожній — спільний.
  final String text;
  final List<Mark> marks;
}

/// Скільки показувати одноразове фото.
enum OnceLimit {
  /// Доки не закриють.
  view(0),
  three(3),
  ten(10),
  thirty(30);

  const OnceLimit(this.seconds);

  /// 0 — доки не закриють.
  final int seconds;
}

/// Вид забраного, яким його бачить людина.
enum CacheKind { photos, films, stickers, faces, other }

/// Скільки місця можна забраним фото й файлам.
enum CacheLimit {
  mib256(256 << 20),
  gib1(1 << 30),
  gib4(4 << 30),

  /// Скільки є в сховищі.
  whole(0);

  const CacheLimit(this.bytes);

  final int bytes;
}
